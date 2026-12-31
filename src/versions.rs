//! Updates of the local PengVIn build, and the way back.
//!
//! A new release is built and tested beside the one in use. Only then are they swapped, with the
//! old one kept whole: program, graphics driver and preset files. Saves are backed up and never
//! replaced.

use std::collections::{BTreeSet, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStderr, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};
use std::{fmt, thread};

use chrono::{SecondsFormat, Utc};
use clap::ValueEnum;
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::archive;
use crate::components::{self, Component, State};
use crate::folders::Folders;
use crate::logs::{pattern, tail};
use crate::original::Original;

/// Earlier versions kept for going back.
pub const KEEP: usize = 2;
/// Releases remembered from the history, at least.
const LISTED: usize = 30;
/// Starts each progress line for the app.
pub const MARK: &str = "::overpass ";
/// The exit code of a stopped update.
pub const STOPPED: u8 = 130;

#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// A step failed in a way the user should read.
    Failed(String),
    /// The release itself does not work here. Trying it again by itself would only repeat that.
    Broken(String),
    /// Another updater is at work.
    Busy(String),
    /// A signal asked for it.
    Stopped,
}

impl fmt::Display for Trouble {
    fn fmt(&self, out: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Failed(text) | Self::Broken(text) | Self::Busy(text) => out.write_str(text),
            Self::Stopped => out.write_str("Stopped. The build continues from here next time."),
        }
    }
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        Self::Failed(error.to_string())
    }
}

pub type Result<T = ()> = std::result::Result<T, Trouble>;

pub fn failed<T>(text: impl Into<String>) -> Result<T> {
    Err(Trouble::Failed(text.into()))
}

/// Name the file in an error.
pub fn at<T>(path: &Path, result: io::Result<T>) -> Result<T> {
    result.map_err(|error| Trouble::Failed(format!("{}: {error}", path.display())))
}

pub fn short(commit: &str) -> &str {
    commit.get(..8).unwrap_or(commit)
}

/// How the folders of kept versions are named.
pub fn folder_name(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

pub fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, false)
}

pub fn remove_folder(path: &Path) -> Result {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => at(path, Err(error)),
        _ => Ok(()),
    }
}

/// Replace a file whole, so that a crash never leaves half of it.
fn replace(path: &Path, temporary: &str, text: &str) -> Result {
    let temp = path.with_file_name(temporary);
    let write = || {
        let mut file = File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, path)
    };
    at(path, write())
}

fn read_json(path: &Path) -> Map<String, Value> {
    let data = fs::read(path)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok());
    data.unwrap_or_default()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Release {
    pub commit: String,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub changes: Option<Vec<String>>,
}

/// `version.json` of a kept version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Info {
    #[serde(flatten)]
    pub release: Release,
    /// The program's folder in the separate PengVIn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// When it was last left. Missing for a build that was never used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<String>,
}

impl Info {
    pub fn read(folder: &Path) -> Option<Self> {
        serde_json::from_value(Value::Object(read_json(&folder.join("version.json")))).ok()
    }

    pub fn write(&self, folder: &Path) -> Result {
        let text = serde_json::to_string_pretty(self).map_err(io::Error::from)?;
        at(folder, fs::write(folder.join("version.json"), text + "\n"))
    }

    /// The folders of kept versions that were in use, the most recently used first.
    pub fn used(kept: &Path) -> Vec<(PathBuf, Self)> {
        let folders = fs::read_dir(kept)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path());
        let mut found: Vec<_> = folders
            .filter_map(|path| Some((path.clone(), Self::read(&path)?)))
            .collect();
        found.retain(|(_, info)| info.used.as_ref().is_some_and(|used| !used.is_empty()));
        found.sort_by(|(_, a), (_, b)| b.used.cmp(&a.used));
        found
    }
}

/// Read what the installer prints: the newest commit, then a record for each release.
fn parse_history(text: &str) -> Result<Vec<Release>> {
    let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
    if !is_commit(first) {
        return failed("The update check gave no usable answer.");
    }
    let mut releases = Vec::new();
    for record in rest.split('\0') {
        let fields: Vec<_> = record.trim_matches('\n').splitn(4, '\t').collect();
        let [commit, date, _, message] = fields[..] else {
            continue;
        };
        if is_commit(commit) {
            let lines = message.lines().filter(|line| !line.trim().is_empty());
            let changes = lines.map(|line| line.strip_prefix("- ").unwrap_or(line).trim().to_owned());
            releases.push(Release {
                commit: commit.to_owned(),
                date: Some(date.to_owned()),
                changes: Some(changes.collect()),
            });
        }
    }
    if releases.first().is_none_or(|release| release.commit != first) {
        let (date, changes) = (Some(String::new()), Some(Vec::new()));
        releases.insert(
            0,
            Release {
                commit: first.to_owned(),
                date,
                changes,
            },
        );
    }
    Ok(releases)
}

/// What a signal may stop. Shared with the thread that waits for signals.
#[derive(Default)]
pub struct Control {
    stopped: AtomicBool,
    swapping: AtomicBool,
    /// The process group of the step that is running.
    child: Mutex<Option<Pid>>,
}

impl Control {
    /// Stop a build at once. A swap in progress finishes first.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(child) = child.filter(|_| !self.swapping.load(Ordering::SeqCst)) {
            let _ = kill_process_group(child, Signal::TERM);
        }
    }

    fn set_child(&self, child: Option<Pid>) {
        *self.child.lock().unwrap_or_else(PoisonError::into_inner) = child;
    }

    /// An error when a signal came and nothing must be finished first.
    fn check(&self) -> Result {
        let stop = self.stopped.load(Ordering::SeqCst) && !self.swapping.load(Ordering::SeqCst);
        if stop { Err(Trouble::Stopped) } else { Ok(()) }
    }
}

/// The part of the progress bar that a step fills.
pub struct Span {
    pub stage: String,
    pub start: u64,
    pub end: u64,
}

/// A program to run, and what it means when it fails.
pub struct Step<'a> {
    command: Vec<OsString>,
    why: String,
    cwd: Option<&'a Path>,
    env: Vec<(&'static str, OsString)>,
    capture: bool,
    quiet: bool,
    span: Option<Span>,
    broken: bool,
    passing: &'static [i32],
}

/// Collect words of different types into a command.
macro_rules! words {
    ($($word:expr),* $(,)?) => { vec![$(std::ffi::OsString::from($word)),*] };
}
pub(crate) use words;

impl<'a> Step<'a> {
    pub fn new(command: Vec<OsString>, why: impl Into<String>) -> Self {
        Self {
            command,
            why: why.into(),
            cwd: None,
            env: Vec::new(),
            capture: false,
            quiet: false,
            span: None,
            broken: false,
            passing: &[],
        }
    }

    fn cwd(mut self, folder: &'a Path) -> Self {
        self.cwd = Some(folder);
        self
    }

    pub fn env(mut self, name: &'static str, value: impl Into<OsString>) -> Self {
        self.env.push((name, value.into()));
        self
    }

    /// Return its output instead of passing it on.
    fn capture(mut self) -> Self {
        self.capture = true;
        self
    }

    /// Drop its complaints.
    fn quiet(mut self) -> Self {
        self.quiet = true;
        self
    }

    /// Show cargo's counter as progress.
    pub fn span(mut self, stage: &str, start: u64, end: u64) -> Self {
        self.span = Some(Span {
            stage: stage.to_owned(),
            start,
            end,
        });
        self.env("CARGO_TERM_PROGRESS_WHEN", "always")
            .env("CARGO_TERM_PROGRESS_WIDTH", "100")
    }

    /// Failing means that the release does not work here.
    pub fn broken(mut self) -> Self {
        self.broken = true;
        self
    }

    /// Exit codes for troubles that may be gone next time, like a lost connection.
    pub fn passing(mut self, codes: &'static [i32]) -> Self {
        self.passing = codes;
        self
    }
}

pub struct Versions {
    pub folders: Folders,
    pub control: Arc<Control>,
    pub home: PathBuf,
    pub kept: PathBuf,
    source: PathBuf,
    target: PathBuf,
    native: PathBuf,
    binary: PathBuf,
    revision: PathBuf,
    deps: PathBuf,
    config: PathBuf,
}

impl Versions {
    pub fn new(folders: Folders) -> Self {
        let (root, local) = (folders.root.clone(), folders.local());
        let home = local.join("updates");
        Self {
            control: Arc::default(),
            kept: home.join("versions"),
            source: home.join("source"),
            target: home.join("target"),
            home,
            native: root.join("native"),
            binary: root.join("bin/vi-rtx8"),
            revision: root.join("bin/vi-rtx8.revision"),
            deps: local.join("deps"),
            config: local.join("config"),
            folders,
        }
    }

    pub fn original(&self) -> Original<'_> {
        Original::new(self)
    }

    // What is known

    pub fn state(&self) -> Map<String, Value> {
        read_json(&self.home.join("state.json"))
    }

    /// Change some values, and remove those that are null.
    pub fn remember(&self, values: Value) -> Result {
        let mut state = self.state();
        state.extend(values.as_object().cloned().unwrap_or_default());
        state.retain(|_, value| !value.is_null());
        at(&self.home, fs::create_dir_all(&self.home))?;
        let text = serde_json::to_string_pretty(&state).map_err(io::Error::from)?;
        replace(&self.home.join("state.json"), "state.tmp", &(text + "\n"))
    }

    /// The commit in use, or an empty text.
    pub fn current(&self) -> String {
        let text = tail(&self.revision, 128).trim().to_owned();
        if is_commit(&text) { text } else { String::new() }
    }

    /// The known history, the newest first.
    pub fn releases(&self) -> Vec<Release> {
        let state = self.state();
        let releases = state
            .get("releases")
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        releases
            .filter_map(|release| Release::deserialize(release).ok())
            .collect()
    }

    /// Kept versions other than the one in use, the most recently used first.
    pub fn earlier(&self) -> Vec<Info> {
        let current = self.current();
        let found = Info::used(&self.kept).into_iter().filter(|(folder, info)| {
            let commit = &info.release.commit;
            let whole = folder.join("vi-rtx8").is_file() && folder.join("deps").is_dir();
            is_commit(commit) && *commit != current && whole
        });
        found.map(|(_, info)| info).collect()
    }

    /// Known releases that follow the version in use, the newest first.
    pub fn newer(&self) -> Vec<Release> {
        let (current, mut releases) = (self.current(), self.releases());
        let used = releases.iter().position(|release| release.commit == current);
        releases.truncate(used.unwrap_or(0));
        releases
    }

    /// Whether the version in use is one of PengVIn's releases. Only those can be updated.
    pub fn released(&self) -> bool {
        let current = self.current();
        self.releases().iter().any(|release| release.commit == current)
    }

    /// The newest release after the version in use.
    pub fn available(&self) -> Option<Release> {
        self.newer().into_iter().next()
    }

    /// The release that an automatic update would install.
    fn pending(&self) -> Option<Release> {
        let state = self.state();
        self.available()
            .filter(|release| !left_or_failed(&state, &release.commit))
    }

    // Running the steps

    pub fn say(&self, stage: &str, percent: Option<u64>) {
        println!("{MARK}{}", json!({"stage": stage, "percent": percent}));
    }

    /// Run a step, which must succeed. Returns its output if captured.
    pub fn run(&self, step: Step) -> Result<Vec<u8>> {
        let (code, output) = self.finish(&step)?;
        match code {
            0 => Ok(output),
            code if step.broken && !step.passing.contains(&code) => Err(Trouble::Broken(step.why)),
            _ => Err(Trouble::Failed(step.why)),
        }
    }

    /// Run a step in its own process group, so that stopping it also stops its children.
    fn finish(&self, step: &Step) -> Result<(i32, Vec<u8>)> {
        self.control.check()?;
        let program = &step.command[0];
        let mut command = Command::new(program);
        command
            .args(&step.command[1..])
            .current_dir(step.cwd.unwrap_or(&self.folders.root));
        command
            .env_clear()
            .envs(&self.folders.vars)
            .envs(step.env.iter().map(|(key, value)| (key, value)));
        command.stdin(Stdio::null()).process_group(0);
        if step.capture {
            command.stdout(Stdio::piped());
        }
        if step.quiet {
            command.stderr(Stdio::null());
        }
        if step.span.is_some() {
            command.stderr(Stdio::piped());
        }
        let mut child = at(Path::new(program), command.spawn())?;
        let pid = Pid::from_child(&child);
        self.control.set_child(Some(pid));
        if self.control.stopped.load(Ordering::SeqCst) {
            self.control.stop(); // The signal came while the step was starting.
        }
        let mut output = Vec::new();
        let mut read = || -> io::Result<()> {
            if let (Some(stream), Some(span)) = (child.stderr.take(), &step.span) {
                self.follow(stream, span)?;
            }
            if let Some(mut stream) = child.stdout.take() {
                stream.read_to_end(&mut output)?;
            }
            // Forget the process before its number can belong to another one.
            while waitid(WaitId::Pid(pid), WaitIdOptions::EXITED | WaitIdOptions::NOWAIT)
                .is_err_and(|error| error == rustix::io::Errno::INTR)
            {}
            Ok(())
        };
        let read = read();
        self.control.set_child(None);
        let status = child.wait()?;
        read?;
        self.control.check()?;
        Ok((status.code().unwrap_or(-1), output))
    }

    /// Pass cargo's output on, and turn its counter into a percentage.
    fn follow(&self, mut stream: ChildStderr, span: &Span) -> io::Result<()> {
        let (mut shown, mut line, mut piece) = (None, Vec::new(), [0; 4096]);
        loop {
            let size = match stream.read(&mut piece) {
                Ok(0) => return Ok(()),
                Ok(size) => size,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            for &byte in &piece[..size] {
                if byte != b'\r' && byte != b'\n' {
                    line.push(byte);
                    continue;
                }
                let text = String::from_utf8_lossy(&line).into_owned();
                line.clear();
                if let Some(found) = pattern!(r"Building \[.*?\] ([0-9]+)/([0-9]+)").captures(&text) {
                    let [done, total] = [1, 2].map(|index| found[index].parse::<u64>().unwrap_or_default());
                    let value = span.start + (span.end - span.start) * done / total.max(1);
                    if shown != Some(value) {
                        shown = Some(value);
                        self.say(&span.stage, shown);
                    }
                } else if !text.trim().is_empty() {
                    println!("{text}");
                }
            }
        }
    }

    /// Hold a lock until the result is dropped.
    pub fn lock(&self, path: &Path, busy: Trouble) -> Result<File> {
        at(path, path.parent().map_or(Ok(()), fs::create_dir_all))?;
        let file = at(path, File::options().append(true).create(true).open(path))?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => Err(busy),
            Err(TryLockError::Error(error)) => at(path, Err(error)),
        }
    }

    // Finding a release

    /// Ask PengVIn's own installer for the newest signed release. It installs nothing here.
    fn check(&self) -> Result {
        self.say("Checking for a new PengVIn", None);
        let mut command = words!["timeout", "240", "bash", self.native.join("install.sh")];
        command.extend(words!["--check", "--unstable", "--refresh", "--history"]);
        let why = "Could not check for updates. Look at your connection and try again.";
        let step = Step::new(command, why)
            .env("XDG_DATA_HOME", self.home.join("data"))
            .capture();
        let mut releases = parse_history(&String::from_utf8_lossy(&self.run(step)?))?;
        let mut wanted = HashSet::from([self.current()]);
        wanted.extend(self.earlier().into_iter().map(|info| info.release.commit));
        let last = releases
            .iter()
            .rposition(|release| wanted.contains(&release.commit))
            .unwrap_or(0);
        releases.truncate(LISTED.max(last + 1));
        self.remember(json!({"checked": now(), "releases": releases, "error": null}))
    }

    fn git(&self, folder: &Path, args: &[&str]) -> Vec<OsString> {
        let mut command = words!["git", "-C", folder];
        command.extend(args.iter().map(OsString::from));
        command
    }

    fn radicle(&self) -> PathBuf {
        let radicle = self.folders.vars.get(OsStr::new("RAD_HOME")).map(PathBuf::from);
        radicle.unwrap_or_else(|| self.folders.home.join(".radicle"))
    }

    /// Whether the program that connects to Radicle answers.
    fn node_runs(&self) -> bool {
        UnixStream::connect(self.radicle().join("node/control.sock")).is_ok()
    }

    /// PengVIn's installer leaves it running, where it would take CPU time from the game.
    fn stop_node(&self) {
        let own = self.radicle().join("bin/rad");
        let program = if own.is_file() { own } else { "rad".into() };
        let mut command = Command::new(program);
        command
            .args(["node", "stop"])
            .env_clear()
            .envs(&self.folders.vars);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = command.status();
    }

    /// Bring in a commit whose signature the installer has verified.
    fn fetch(&self, commit: &str) -> Result {
        let native = &self.native;
        let have = self.git(native, &["cat-file", "-e", &format!("{commit}^{{commit}}")]);
        if self.finish(&Step::new(have, "").quiet())?.0 == 0 {
            return Ok(());
        }
        let radicle = self.radicle().join("storage/z2K8fticzSEZb5PF9YDFk2GHY3V3b");
        for store in [self.home.join("data/PengVIn/mirrors/radicle"), radicle] {
            if store.is_dir() {
                let args = [
                    "-c",
                    "fetch.fsckObjects=true",
                    "fetch",
                    "-q",
                    "--no-tags",
                    "--no-write-fetch-head",
                ];
                let mut command = self.git(native, &args);
                command.extend(words![store, commit]);
                if self.finish(&Step::new(command, ""))?.0 == 0 {
                    return Ok(());
                }
            }
        }
        failed("The new PengVIn could not be downloaded.")
    }

    /// This project's changes to PengVIn, new files included. The checkout stays as it is.
    fn changes(&self) -> Result<Vec<u8>> {
        let index = self.home.join("index");
        let step = |args: &[&str]| {
            let why = "This project's changes to PengVIn could not be read.";
            Step::new(self.git(&self.native, args), why).env("GIT_INDEX_FILE", &index)
        };
        let read = || {
            self.run(step(&["read-tree", "HEAD"]))?;
            self.run(step(&["add", "-A"]))?;
            self.run(step(&["diff", "--cached", "--binary", "HEAD"]).capture())
        };
        let changes = read();
        let _ = fs::remove_file(&index);
        changes
    }

    // Building it beside the version in use

    /// Stay out of the way: about 2 GB of free memory for each build job.
    pub fn jobs() -> String {
        let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let free = text
            .lines()
            .find_map(|line| line.strip_prefix("MemAvailable:")?.split_whitespace().next());
        let free: u64 = free.and_then(|free| free.parse().ok()).unwrap_or_default();
        (free >> 21).clamp(1, 4).to_string()
    }

    /// The source of a release with this project's changes. Returns the changes.
    fn prepare_source(&self, commit: &str) -> Result<PathBuf> {
        let why = "Could not prepare the source folder.";
        let patch = self.home.join("changes.patch");
        let changes = self.changes()?;
        at(&patch, fs::write(&patch, &changes))?;
        if !self.source.join(".git").exists() {
            self.run(Step::new(self.git(&self.native, &["worktree", "prune"]), why))?;
            let mut add = self.git(&self.native, &["worktree", "add", "-q", "--detach"]);
            add.extend(words![&self.source, commit]);
            self.run(Step::new(add, why))?;
        }
        self.run(Step::new(
            self.git(&self.source, &["reset", "-q", "--hard", commit]),
            why,
        ))?;
        self.run(Step::new(self.git(&self.source, &["clean", "-qfd"]), why))?;
        if !changes.is_empty() {
            let mut apply = self.git(&self.source, &["apply", "--3way", "--whitespace=nowarn"]);
            apply.push(patch.clone().into());
            let name = short(commit);
            let why =
                format!("PengVIn {name} conflicts with this project's changes, so it needs work by hand.");
            self.run(Step::new(apply, why).broken())?;
        }
        Ok(patch)
    }

    fn cargo<'a>(&'a self, args: &[&str], why: impl Into<String>) -> Step<'a> {
        let mut path = self.folders.home.join(".cargo/bin").into_os_string();
        path.push(":");
        path.push(
            self.folders
                .vars
                .get(OsStr::new("PATH"))
                .cloned()
                .unwrap_or_default(),
        );
        let mut command = words!["nice", "-n", "19", "ionice", "-c", "3", "cargo"];
        command.extend(args.iter().map(OsString::from));
        Step::new(command, why)
            .cwd(&self.source)
            .env("CARGO_TARGET_DIR", &self.target)
            .env("PATH", path)
    }

    fn build(&self, release: &Release) -> Result<PathBuf> {
        let commit = release.commit.as_str();
        let name = short(commit);
        let folder = self.kept.join(folder_name(commit));
        if folder.join("vi-rtx8").is_file() {
            return Ok(folder);
        }
        self.say(&format!("Downloading PengVIn {name}"), None);
        self.fetch(commit)?;
        let patch = self.prepare_source(commit)?;
        let why = "Could not download what the build needs. Check your connection.";
        self.run(self.cargo(
            &["fetch", "--locked", "--target", "x86_64-unknown-linux-gnu"],
            why,
        ))?;
        let stage = format!("Building PengVIn {name}");
        self.say(&stage, Some(0));
        let jobs = Self::jobs();
        let flags = ["--locked", "--offline", "--release", "-j", &jobs, "-p"];
        let build = [&["build"], &flags[..], &["pengvin", "--no-default-features"]].concat();
        self.run(
            self.cargo(&build, format!("PengVIn {name} did not build."))
                .span(&stage, 0, 80)
                .broken(),
        )?;
        let stage = format!("Testing PengVIn {name}");
        for (tests, start) in [(["--test", "rtx8"], 80), (["--lib", "mips::"], 90)] {
            let test = [&["test"], &flags[..], &["pengvin-game"], &tests].concat();
            let why = format!("PengVIn {name} failed its tests.");
            self.run(self.cargo(&test, why).span(&stage, start, start + 10).broken())?;
        }
        let staging = self.home.join("staged");
        remove_folder(&staging)?;
        at(&staging, fs::create_dir_all(&staging))?;
        let program = staging.join("vi-rtx8");
        let strip = words![
            "strip",
            "--strip-debug",
            self.target.join("release/pengvin"),
            "-o",
            &program
        ];
        self.run(Step::new(strip, "The new program could not be saved."))?;
        at(
            &program,
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)),
        )?;
        at(&patch, fs::copy(&patch, staging.join("changes.patch")))?;
        Info {
            release: release.clone(),
            program: None,
            used: None,
        }
        .write(&staging)?;
        self.check_game(&program, name)?;
        at(&self.kept, fs::create_dir_all(&self.kept))?;
        remove_folder(&folder)?;
        at(&folder, fs::rename(&staging, &folder))?;
        Ok(folder)
    }

    fn check_game(&self, binary: &Path, name: &str) -> Result {
        self.say(&format!("Checking PengVIn {name} with the game"), None);
        drop(self.game_lock()?); // A running game would look like a failed check.
        let why = format!("PengVIn {name} did not pass the check with your game files.");
        let check = words![self.folders.root.join("vi"), "check"];
        self.run(Step::new(check, why).env("VI_CORE", binary).broken())?;
        Ok(())
    }

    // Swapping versions

    /// A copy that shares disk space where the file system can.
    pub fn copy(&self, source: &Path, target: &Path) -> Result {
        let command = words!["cp", "-a", "--reflink=auto", "--", source, target];
        self.run(Step::new(
            command,
            "A version could not be copied. Check the free space.",
        ))?;
        Ok(())
    }

    /// Copy a folder over another one, which stays whole until the copy is.
    pub fn replace_folder(&self, source: &Path, target: &Path, names: [&str; 2]) -> Result {
        let [fresh, old] = names.map(|name| target.with_file_name(name));
        remove_folder(&fresh)?;
        remove_folder(&old)?;
        self.copy(source, &fresh)?;
        if target.exists() {
            at(target, fs::rename(target, &old))?;
        }
        at(target, fs::rename(&fresh, target))?;
        remove_folder(&old)
    }

    fn copy_presets(&self, source: &Path, target: &Path) -> Result {
        for path in fs::read_dir(source)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
        {
            if let Some(name) = path
                .file_name()
                .filter(|_| path.extension().is_some_and(|end| end == "toml"))
            {
                at(&path, fs::copy(&path, target.join(name)))?;
            }
        }
        Ok(())
    }

    pub fn details(&self, commit: &str) -> Release {
        let found = self
            .releases()
            .into_iter()
            .find(|release| release.commit == commit);
        found.unwrap_or_else(|| Release {
            commit: commit.to_owned(),
            ..Release::default()
        })
    }

    /// Keep the version in use whole, so that going back brings all of it.
    fn keep_current(&self) -> Result {
        let current = self.current();
        if current.is_empty() {
            return failed(
                "The version in use is unknown, so it could not be kept. Rebuild it with ./build.sh.",
            );
        }
        let folder = self.kept.join(folder_name(&current));
        at(&folder, fs::create_dir_all(&folder))?;
        let program = folder.join("vi-rtx8.new");
        self.copy(&self.binary, &program)?;
        at(&program, fs::rename(&program, folder.join("vi-rtx8")))?;
        self.replace_folder(&self.deps, &folder.join("deps"), ["deps.new", "deps.old"])?;
        let config = folder.join("config");
        remove_folder(&config)?;
        at(&config, fs::create_dir(&config))?;
        self.copy_presets(&self.config, &config)?;
        let mut release = Info::read(&folder).map_or_else(|| self.details(&current), |info| info.release);
        release.commit = current;
        Info {
            release,
            program: None,
            used: Some(now()),
        }
        .write(&folder)
    }

    /// Make a kept version the one in use. A whole one brings its driver and preset files.
    fn put(&self, folder: &Path, commit: &str, whole: bool) -> Result {
        if whole {
            self.replace_folder(&folder.join("deps"), &self.deps, ["deps.new", "deps.old"])?;
            self.copy_presets(&folder.join("config"), &self.config)?;
        }
        let program = self.binary.with_file_name("vi-rtx8.new");
        self.copy(&folder.join("vi-rtx8"), &program)?;
        at(&program, fs::rename(&program, &self.binary))?;
        replace(&self.revision, "revision.new", &format!("{commit}\n"))
    }

    /// Once begun, it ends with a working version: the new one, or after any failure the old one.
    pub fn swap(&self, change: impl FnOnce() -> Result) -> Result {
        self.control.check()?;
        self.control.swapping.store(true, Ordering::SeqCst);
        let result = change().and_then(|()| self.remember(json!({"unfinished": null})));
        let result = result.or_else(|trouble| {
            self.recover()?;
            self.original().recover()?;
            Err(trouble)
        });
        self.control.swapping.store(false, Ordering::SeqCst);
        result
    }

    /// Finish something even if a signal comes.
    pub fn uninterrupted(&self, work: impl FnOnce() -> Result) -> Result {
        let outer = self.control.swapping.swap(true, Ordering::SeqCst);
        let result = work();
        self.control.swapping.store(outer, Ordering::SeqCst);
        result
    }

    fn exchange(&self, folder: &Path, commit: &str, whole: bool) -> Result {
        let _lock = self.game_lock()?;
        let old = self.current();
        self.back_up_saves()?;
        self.keep_current()?;
        // From here until it is cleared, even a power cut leads back to the old version.
        self.remember(json!({"unfinished": old}))?;
        self.put(folder, commit, whole)
    }

    /// Undo a swap that did not finish.
    fn recover(&self) -> Result {
        let state = self.state();
        let Some(back) = text(&state, "unfinished") else {
            return Ok(());
        };
        self.uninterrupted(|| {
            self.say(&format!("Restoring PengVIn {}", short(back)), None);
            let _lock = self.game_lock()?;
            self.put(&self.kept.join(folder_name(back)), back, true)?;
            self.remember(json!({"unfinished": null}))
        })
    }

    fn game_lock(&self) -> Result<File> {
        let busy = "The game or a task is using this version. Try again after it.";
        self.lock(
            &self.folders.local().join("session.lock"),
            Trouble::Failed(busy.to_owned()),
        )
    }

    pub fn back_up_saves(&self) -> Result {
        let backups = self.folders.backups();
        for (place, name) in [
            (self.folders.private_saves(), "private"),
            (self.folders.pengvin_saves(), "pengvin"),
        ] {
            at(
                &place,
                archive::back_up(&place, &format!("{name}-before-update"), &backups),
            )?;
        }
        Ok(())
    }

    fn install(&self, release: &Release) -> Result {
        let (old, new) = (self.current(), release.commit.as_str());
        let name = short(new);
        let install = || {
            let folder = self.build(release)?;
            self.swap(|| {
                self.say(&format!("Installing PengVIn {name}"), None);
                self.exchange(&folder, new, false)?;
                let why = format!("The graphics driver for PengVIn {name} could not be prepared.");
                let step = Step::new(words![self.folders.root.join("vi"), "setup"], why).broken();
                self.build_driver(&format!("Preparing the graphics driver for PengVIn {name}"), step)?;
                self.check_game(&self.binary, name)
            })
        };
        install().or_else(|trouble| {
            if let Trouble::Broken(text) = &trouble {
                self.remember(json!({"failed": {"commit": new, "text": text, "when": now()}}))?;
            }
            Err(trouble)
        })?;
        self.done("updated", &old, new)?;
        self.prune()
    }

    // Graphics components

    /// How the graphics components are, as PengVIn's setup sees them.
    pub fn components(&self) -> Result<Vec<(Component, State)>> {
        let mut command = words![self.folders.root.join("vi"), "setup", "--plan"];
        for component in Component::ALL {
            command.extend(words!["--step", component.step()]);
        }
        let step = Step::new(command, "The graphics components could not be checked.");
        let plan = self.run(step.capture().quiet())?;
        Ok(components::states(&String::from_utf8_lossy(&plan), &self.deps))
    }

    /// Run a step that may build NVK, with the progress of that build.
    fn build_driver(&self, stage: &str, step: Step) -> Result {
        self.say(stage, None);
        let (log, began) = (self.deps.join("mesa.log"), SystemTime::now());
        let done = AtomicBool::new(false);
        thread::scope(|scope| {
            scope.spawn(|| {
                let mut shown = None;
                while !done.load(Ordering::SeqCst) {
                    let modified = fs::metadata(&log).and_then(|data| data.modified());
                    // Until this build begins, the log is of the one before.
                    if modified.is_ok_and(|modified| modified >= began) {
                        let percent = built(&tail(&log, 16_000));
                        if percent.is_some() && percent != shown {
                            shown = percent;
                            self.say(stage, percent);
                        }
                    }
                    thread::sleep(Duration::from_millis(300));
                }
            });
            let result = self.run(step);
            done.store(true, Ordering::SeqCst);
            result.map(drop)
        })
    }

    fn update_component(&self, component: Component) -> Result {
        drop(self.game_lock()?);
        let title = component.title();
        let vi = self.folders.root.join("vi");
        let command = words![vi, "setup", "--step", component.step()];
        let why = format!("{title} could not be updated. The log has the reason.");
        self.build_driver(&format!("Updating {title}"), Step::new(command, why))
    }

    /// Update the components that are there but no longer fit, as after a kernel update.
    fn update_components(&self) -> Result {
        let components = match self.components() {
            // The update itself is done by now. The components wait for the next one.
            Err(Trouble::Stopped) => return Ok(()),
            Err(Trouble::Failed(text)) => {
                println!("{text}");
                return Ok(());
            }
            components => components?,
        };
        for (component, state) in components {
            if state != State::Old {
                continue;
            }
            match self.update_component(component) {
                // The game does not need the module on NVIDIA's driver.
                Err(Trouble::Failed(text)) if component == Component::Nouveau => println!("{text}"),
                result => result?,
            }
        }
        Ok(())
    }

    /// Change to a kept version. One that is left behind stays out of automatic updates.
    fn revert(&self, commit: &str) -> Result {
        let mut kept = self.earlier().into_iter().map(|info| info.release.commit);
        let Some(to) = kept.find(|kept| commit.is_empty() || kept == commit) else {
            return failed("There is no earlier version to go back to.");
        };
        let old = self.current();
        let forward = self.newer().iter().any(|release| release.commit == to);
        let going = if forward { "Returning" } else { "Going back" };
        self.say(&format!("{going} to PengVIn {}", short(&to)), None);
        self.swap(|| self.exchange(&self.kept.join(folder_name(&to)), &to, true))?;
        self.done(if forward { "updated" } else { "reverted" }, &old, &to)
    }

    fn done(&self, kind: &str, old: &str, new: &str) -> Result {
        // The newest known release, which may be later than the one left behind.
        let newest = || {
            self.available()
                .map_or_else(|| old.to_owned(), |release| release.commit)
        };
        self.remember(json!({
            "event": {"kind": kind, "from": old, "to": new, "when": now()},
            "skipped": (kind == "reverted").then(newest),
            "failed": null,
            "error": null,
        }))
    }

    /// Remove old versions, and builds that a later release overtook before they were used.
    fn prune(&self) -> Result {
        let mut keep = BTreeSet::from([folder_name(&self.current()).to_owned()]);
        let earlier = self.earlier();
        keep.extend(
            earlier
                .iter()
                .take(KEEP)
                .map(|info| folder_name(&info.release.commit).to_owned()),
        );
        for entry in at(&self.kept, fs::read_dir(&self.kept))?.flatten() {
            if !entry.file_name().to_str().is_some_and(|name| keep.contains(name)) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
        Ok(())
    }

    fn command(&self, name: Action, commit: &str) -> Result {
        let busy = Trouble::Busy("Another update is running.".to_owned());
        let _lock = self.lock(&self.home.join("lock"), busy)?;
        let original = self.original();
        self.recover()?;
        if original.folder().is_some() {
            original.recover()?;
        }
        match name {
            Action::OriginalRevert => original.revert(commit),
            Action::Original => {
                self.check()?;
                original.note()?;
                match original.pending().or_else(|| original.behind()) {
                    Some(target) => original.sync(&target),
                    None => {
                        failed("The separate PengVIn already has the version Overpass uses, or a newer one.")
                    }
                }
            }
            Action::Revert => self.revert(commit),
            Action::Component => match Component::from_str(commit, false) {
                Ok(component) => self.update_component(component),
                Err(_) => failed("Name the component: mesa or nouveau."),
            },
            Action::Keep => {
                let _lock = self.game_lock()?;
                self.keep_current()
            }
            Action::Check | Action::Auto | Action::Install => {
                if name != Action::Install || self.available().is_none() {
                    self.check()?;
                }
                original.note()?;
                let release = match name {
                    Action::Auto => self.pending(),
                    // Asked for by name, a release that was left behind or failed counts too.
                    Action::Install => self.available(),
                    _ => return Ok(()),
                };
                if let Some(release) = release {
                    self.install(&release)?;
                }
                // The separate PengVIn follows, once the release has proved itself here.
                let followed = original.pending().map_or(Ok(()), |target| original.sync(&target));
                followed.and(self.update_components())
            }
        }
    }

    /// Do one command and say how it went. Returns the exit code.
    pub fn perform(&self, name: Action, commit: &str) -> u8 {
        let ran = self.node_runs();
        let result = self.command(name, commit);
        if !ran && self.node_runs() {
            self.stop_node();
        }
        match result {
            Ok(()) => {}
            Err(Trouble::Stopped) => {
                println!("{}", Trouble::Stopped);
                return STOPPED;
            }
            Err(trouble) => {
                if !matches!(trouble, Trouble::Busy(_)) && name != Action::Component {
                    let error = json!({"error": {"text": trouble.to_string(), "when": now()}});
                    if let Err(second) = self.remember(error) {
                        eprintln!("{second}");
                    }
                }
                eprintln!("{trouble}");
                return 1;
            }
        }
        println!("In use: PengVIn {}.", short(&self.current()));
        if let Some(release) = self.available() {
            let name = short(&release.commit);
            println!("Available: PengVIn {name}. Install it with ./update install.");
        } else if !self.released() {
            println!("It is not one of PengVIn's releases, so it cannot be updated automatically.");
        } else {
            println!("Up to date.");
        }
        if let Some(commit) = self.original().current() {
            println!("Separate PengVIn: {}.", short(&commit));
        }
        let kept = self.earlier();
        if !kept.is_empty() {
            let kept: Vec<_> = kept.iter().map(|info| short(&info.release.commit)).collect();
            println!("Kept: {}. Change with ./update revert COMMIT.", kept.join(", "));
        }
        0
    }
}

/// How far a build with ninja is, from its log.
fn built(log: &str) -> Option<u64> {
    let found = pattern!(r"(?m)^\[([0-9]+)/([0-9]+)\]")
        .captures_iter(log)
        .last()?;
    let [done, total] = [1, 2].map(|index| found[index].parse::<u64>().unwrap_or_default());
    // The installation counts from the start again.
    (total > 1).then(|| (100 * done / total).min(100))
}

/// A text in a JSON object, unless it is missing or empty.
pub fn text<'a>(state: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    state.get(key)?.as_str().filter(|text| !text.is_empty())
}

/// Whether the user went back from this version, or it failed. It then waits to be asked for.
pub fn left_or_failed(state: &Map<String, Value>, commit: &str) -> bool {
    let failed = state
        .get("failed")
        .and_then(|failed| failed.get("commit"))
        .and_then(Value::as_str);
    text(state, "skipped") == Some(commit) || failed == Some(commit)
}

#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
pub enum Action {
    /// Look for a new release
    Check,
    /// Install the newest release, even one that failed or was left behind
    Install,
    /// Install the newest release unless it failed or was left behind
    Auto,
    /// Go back to the last version, or to COMMIT
    Revert,
    /// Keep a copy of the version in use
    Keep,
    /// Bring the separate PengVIn to the version in use
    Original,
    /// Go back in the separate PengVIn
    OriginalRevert,
    /// Install or update a graphics component, mesa or nouveau
    Component,
}

/// Update the local PengVIn build, or go back to an earlier one.
#[derive(Debug, clap::Parser)]
pub struct Arguments {
    #[arg(value_enum, default_value = "check")]
    command: Action,
    /// The full commit of a kept version, or the name of a component
    #[arg(default_value = "")]
    commit: String,
}

pub fn main(folders: Folders, args: &Arguments) -> u8 {
    let versions = Versions::new(folders);
    let signals =
        signal_hook::iterator::Signals::new([signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT]);
    match signals {
        Ok(mut signals) => {
            let control = Arc::clone(&versions.control);
            thread::spawn(move || signals.forever().for_each(|_| control.stop()));
        }
        Err(error) => {
            // Without this, a signal could cut a swap short.
            eprintln!("Cannot prepare for signals. {error}");
            return 1;
        }
    }
    versions.perform(args.command, &args.commit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history() {
        let [first, second] = ["a", "b"].map(|digit| digit.repeat(40));
        let record =
            |commit: &str| format!("{commit}\t2026-12-28\tRelease\tRelease\n\n- Better.\n- Faster.\n");
        let releases = parse_history(&format!("{first}\n{}\0{}", record(&first), record(&second))).unwrap();
        assert_eq!(
            releases.iter().map(|r| &r.commit).collect::<Vec<_>>(),
            [&first, &second]
        );
        assert_eq!(
            releases[0].changes.as_ref().unwrap(),
            &["Release", "Better.", "Faster."]
        );
        let releases = parse_history(&format!("{first}\n{}", record(&second))).unwrap();
        assert_eq!(
            releases.len(),
            2,
            "The newest commit counts even without a record"
        );
        assert!(parse_history("not a commit\n").is_err());
    }
}
