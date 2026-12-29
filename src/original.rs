//! The separately installed PengVIn: it follows Overpass, and has its own way back.
//!
//! Its own updater does the work, after the same release has passed in Overpass. Beforehand the
//! whole version is kept: program, graphics driver and settings. Going back needs no building.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::logs::{pattern, tail};
use crate::versions::{
    Info, KEEP, Result, Step, Trouble, Versions, at, failed, folder_name, is_commit, left_or_failed, now,
    remove_folder, short, text, words,
};

const PLAYING: [&str; 4] = ["run", "benchmark", "measure", "experiments"];

/// How PengVIn names the folder of a version.
fn is_program(name: &str) -> bool {
    pattern!(r"^[a-f0-9]{12}-[a-f0-9]+$").is_match(name)
}

pub struct Original<'a> {
    versions: &'a Versions,
    data: PathBuf,
    config: PathBuf,
    kept: PathBuf,
}

impl<'a> Original<'a> {
    pub fn new(versions: &'a Versions) -> Self {
        let home = &versions.folders.home;
        Self {
            versions,
            data: home.join(".local/share/PengVIn"),
            config: home.join(".config/PengVIn/config.toml"),
            kept: versions.home.join("original"),
        }
    }

    // What is known

    /// The folder of the installed version, or None without an installation.
    pub fn folder(&self) -> Option<PathBuf> {
        let folder = fs::canonicalize(self.data.join("current")).ok()?;
        let inside = folder.parent() == Some(&fs::canonicalize(self.data.join("versions")).ok()?);
        let named = folder.file_name()?.to_str().is_some_and(is_program);
        (inside && named && folder.join("pengvin").is_file()).then_some(folder)
    }

    /// The installed commit, or the start of it when the rest is unknown.
    pub fn current(&self) -> Option<String> {
        let folder = self.folder()?;
        let start = folder_name(folder.file_name()?.to_str()?);
        let channel = tail(&folder.join("channel"), 128);
        let full = channel.split_whitespace().last().unwrap_or_default();
        if is_commit(full) && full.starts_with(start) {
            return Some(full.to_owned());
        }
        let mut known = self.versions.releases().into_iter().map(|release| release.commit);
        Some(
            known
                .find(|commit| commit.starts_with(start))
                .unwrap_or_else(|| start.to_owned()),
        )
    }

    pub fn state(&self) -> Map<String, Value> {
        self.versions
            .state()
            .get("original")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    }

    /// Change some values, and remove those that are null.
    fn remember(&self, values: Value) -> Result {
        let mut state = self.state();
        state.extend(values.as_object().cloned().unwrap_or_default());
        state.retain(|_, value| !value.is_null());
        self.versions.remember(json!({"original": state}))
    }

    /// The command of each running program of this installation.
    fn processes(&self) -> Vec<String> {
        let Ok(versions) = fs::canonicalize(self.data.join("versions")) else {
            return Vec::new();
        };
        let processes = fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path());
        let ours = processes.filter(|process| {
            fs::read_link(process.join("exe")).is_ok_and(|program| program.starts_with(&versions))
        });
        ours.filter_map(|process| fs::read(process.join("cmdline")).ok())
            .map(|line| {
                let command = line.split(|&byte| byte == 0).nth(1).unwrap_or_default();
                String::from_utf8_lossy(command).into_owned()
            })
            .collect()
    }

    pub fn playing(&self) -> bool {
        self.processes()
            .iter()
            .any(|command| PLAYING.contains(&command.as_str()))
    }

    /// Kept versions other than the installed one, the most recently used first.
    fn earlier(&self) -> Vec<Info> {
        let current = self.current().unwrap_or_default();
        let found = Info::used(&self.kept).into_iter().filter(|(folder, info)| {
            let whole = folder.join("program/pengvin").is_file();
            info.release.commit != current && info.program.as_deref().is_some_and(is_program) && whole
        });
        found.map(|(_, info)| info).collect()
    }

    /// The version that going back would bring. Versions after the installed one do not count.
    pub fn back(&self) -> Option<Info> {
        let (current, releases) = (self.current(), self.versions.releases());
        let installed = releases
            .iter()
            .position(|release| Some(&release.commit) == current.as_ref());
        let newer = &releases[..installed.unwrap_or(0)];
        let is_newer = |info: &Info| newer.iter().any(|release| release.commit == info.release.commit);
        self.earlier().into_iter().find(|info| !is_newer(info))
    }

    /// The version Overpass uses, when it follows the installed one.
    ///
    /// PengVIn's updater always takes the newest release. While Overpass has not accepted that
    /// one, there is nothing safe to install.
    pub fn behind(&self) -> Option<String> {
        if self.versions.available().is_some() {
            return None;
        }
        let (target, current) = (self.versions.current(), self.current()?);
        let releases = self.versions.releases();
        let position = |commit: &str| releases.iter().position(|release| release.commit == commit);
        let ours = position(&target)?;
        // An installed version older than the known history also comes before it.
        position(&current)
            .is_none_or(|theirs| ours < theirs)
            .then_some(target)
    }

    /// What an automatic update would install.
    pub fn pending(&self) -> Option<String> {
        let state = self.state();
        let current = self.current();
        if current.is_some() && text(&state, "preparing") == current.as_deref() {
            return current; // Installed, but stopped before its driver was ready.
        }
        self.behind().filter(|target| !left_or_failed(&state, target))
    }

    // Keeping and restoring

    /// Keep the installed version whole.
    fn keep(&self) -> Result {
        let (Some(source), Some(commit)) = (self.folder(), self.current()) else {
            return failed("The separate PengVIn is not installed.");
        };
        let fresh = self.kept.join("new");
        remove_folder(&fresh)?;
        at(&fresh, fs::create_dir_all(&fresh))?;
        self.versions.copy(&source, &fresh.join("program"))?;
        if self.data.join("deps").is_dir() {
            self.versions.copy(&self.data.join("deps"), &fresh.join("deps"))?;
        }
        if self.config.is_file() {
            at(&self.config, fs::copy(&self.config, fresh.join("config.toml")))?;
        }
        let program = source.file_name().map(|name| name.to_string_lossy().into_owned());
        Info {
            release: self.versions.details(&commit),
            program,
            used: Some(now()),
        }
        .write(&fresh)?;
        let target = self.kept.join(folder_name(&commit));
        remove_folder(&target)?;
        at(&target, fs::rename(&fresh, &target))?;
        for info in self.earlier().iter().skip(KEEP) {
            let _ = fs::remove_dir_all(self.kept.join(folder_name(&info.release.commit)));
        }
        Ok(())
    }

    /// Keep a version that arrived through PengVIn's own window, so that it has a way back too.
    pub fn note(&self) -> Result {
        let Some(current) = self.current() else {
            return Ok(());
        };
        if self.playing() || text(&self.state(), "preparing").is_some() {
            return Ok(());
        }
        if self
            .kept
            .join(folder_name(&current))
            .join("version.json")
            .is_file()
        {
            return Ok(());
        }
        match self.update_lock() {
            Ok(_lock) => self.keep(),
            Err(Trouble::Busy(_)) => Ok(()),
            Err(trouble) => Err(trouble),
        }
    }

    /// Make a kept version the installed one, with its driver and settings.
    fn put(&self, commit: &str) -> Result {
        let kept = self.kept.join(folder_name(commit));
        let name = Info::read(&kept)
            .and_then(|info| info.program)
            .filter(|name| is_program(name));
        let Some(name) = name.filter(|_| kept.join("program/pengvin").is_file()) else {
            return failed("The kept version of the separate PengVIn is incomplete.");
        };
        let program = self.data.join("versions").join(&name);
        if !program.join("pengvin").is_file() {
            let fresh = self.data.join("versions/.overpass");
            remove_folder(&fresh)?;
            self.versions.copy(&kept.join("program"), &fresh)?;
            remove_folder(&program)?;
            at(&program, fs::rename(&fresh, &program))?;
        }
        if kept.join("deps").is_dir() {
            let deps = self.data.join("deps");
            self.versions
                .replace_folder(&kept.join("deps"), &deps, [".deps.new", ".deps.old"])?;
        }
        if kept.join("config.toml").is_file() {
            let temp = self.config.with_file_name("config.toml.overpass");
            at(&temp, fs::copy(kept.join("config.toml"), &temp))?;
            at(&self.config, fs::rename(&temp, &self.config))?;
        }
        let link = self.data.join(".current.overpass");
        match fs::remove_file(&link) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return at(&link, Err(error)),
            _ => at(&link, symlink(Path::new("versions").join(&name), &link))?,
        }
        at(&link, fs::rename(&link, self.data.join("current")))
    }

    /// Undo a change that did not finish.
    pub fn recover(&self) -> Result {
        let state = self.state();
        let Some(back) = text(&state, "unfinished") else {
            return Ok(());
        };
        self.versions.uninterrupted(|| {
            self.versions
                .say(&format!("Restoring the separate PengVIn {}", short(back)), None);
            self.wait_for_game()?;
            let lock = self.update_lock()?;
            self.put(back)?;
            drop(lock);
            self.remember(json!({"unfinished": null, "preparing": null}))
        })
    }

    /// PengVIn's own lock for its updates.
    fn update_lock(&self) -> Result<File> {
        let busy = "The separate PengVIn is updating itself. Try again later.";
        self.versions
            .lock(&self.data.join("update.lock"), Trouble::Busy(busy.to_owned()))
    }

    fn wait_for_game(&self) -> Result {
        if self.playing() {
            return failed("The separate PengVIn is running the game. Try again after it.");
        }
        Ok(())
    }

    // Changing versions

    /// Bring the installed PengVIn to the version that already works in Overpass.
    pub fn sync(&self, target: &str) -> Result {
        self.wait_for_game()?;
        let came = self.change(target).or_else(|trouble| {
            if let Trouble::Broken(text) = &trouble {
                let failed = json!({"commit": target, "text": text, "when": now()});
                self.remember(json!({"failed": failed, "preparing": null}))?;
            }
            Err(trouble)
        })?;
        self.done("updated", came.as_deref(), target)
    }

    /// Install a version and prepare its driver. Returns the version before it.
    fn change(&self, target: &str) -> Result<Option<String>> {
        let (versions, name) = (self.versions, short(target));
        let old = self.current().unwrap_or_default();
        if old != target {
            versions.say(&format!("Keeping the separate PengVIn {}", short(&old)), None);
            let lock = self.update_lock()?;
            versions.back_up_saves()?;
            self.keep()?;
            drop(lock);
            self.remember(json!({"preparing": target, "came": old}))?;
            self.update(name)?;
            if self.current().as_deref() != Some(target) {
                let text =
                    format!("The separate PengVIn did not change to {name}. Check its update channel.");
                return Err(Trouble::Broken(text));
            }
        }
        let came = text(&self.state(), "came").map(str::to_owned);
        versions.swap(|| {
            self.wait_for_game()?;
            // From here until it is cleared, even a power cut leads back to the old version.
            self.remember(json!({"unfinished": came}))?;
            versions.say(
                &format!("Preparing the graphics driver for the separate PengVIn {name}"),
                None,
            );
            let why = format!("The graphics driver for the separate PengVIn {name} could not be prepared.");
            versions.run(Step::new(words![self.data.join("current/pengvin"), "setup"], why).broken())?;
            self.remember(json!({"unfinished": null}))
        })?;
        Ok(came)
    }

    /// Run PengVIn's own updater. It builds first, and changes versions in a single step.
    fn update(&self, name: &str) -> Result {
        let stage = format!("Building the separate PengVIn {name}");
        self.versions.say(&stage, Some(0));
        let program = self.data.join("current/pengvin");
        let command = words!["nice", "-n", "19", "ionice", "-c", "3", program, "update"];
        let step = Step::new(
            command,
            format!("The separate PengVIn could not be updated to {name}."),
        )
        .env("CARGO_BUILD_JOBS", Versions::jobs())
        .span(&stage, 0, 100)
        .broken()
        .passing(&[14, 20]); // Another update is running, or no connection.
        self.versions.run(step)?;
        Ok(())
    }

    pub fn revert(&self, commit: &str) -> Result {
        let info = if commit.is_empty() {
            self.back()
        } else {
            self.earlier()
                .into_iter()
                .find(|info| info.release.commit == commit)
        };
        let Some(to) = info.map(|info| info.release.commit) else {
            return failed("The separate PengVIn has no earlier version to go back to.");
        };
        if !self.processes().is_empty() {
            return failed("Close the separate PengVIn first, then go back.");
        }
        let (versions, old) = (self.versions, self.current().unwrap_or_default());
        versions.say(
            &format!("Going back to {} in the separate PengVIn", short(&to)),
            None,
        );
        versions.swap(|| {
            let lock = self.update_lock()?;
            versions.back_up_saves()?;
            self.keep()?;
            self.remember(json!({"unfinished": old}))?;
            self.put(&to)?;
            drop(lock);
            self.remember(json!({"unfinished": null}))
        })?;
        self.done("reverted", Some(&old), &to)
    }

    fn done(&self, kind: &str, old: Option<&str>, new: &str) -> Result {
        // Automatic updates wait until Overpass has something newer than this.
        let left = || self.behind().or_else(|| old.map(str::to_owned));
        self.remember(json!({
            "event": {"kind": kind, "from": old, "to": new, "when": now()},
            "skipped": if kind == "reverted" { left() } else { None },
            "failed": null,
            "preparing": null,
            "came": null,
        }))
    }
}
