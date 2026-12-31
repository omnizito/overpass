//! The updater on a small project of its own, with stand-ins for the installer, cargo and ./vi.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::Duration;

use overpass::folders::Folders;
use overpass::versions::Versions;
use tempfile::TempDir;

const INSTALL: &str = r#"#!/bin/bash
cd "$(dirname "$0")"
[ -e ../offline ] && exit 20
[ -e "$RAD_HOME/bin/rad" ] && "$RAD_HOME/bin/rad" node start
git rev-parse releases
git log -z --first-parent --format='%H%x09%cs%x09%s%x09%B' releases --
"#;
/// Radicle, whose node keeps running in the background.
const RAD: &str = r#"#!/bin/bash
echo "$2" >> "$PROJECT/rad.log"
socket=$RAD_HOME/node/control.sock
[ "$2" = stop ] && { kill "$(cat "$RAD_HOME/pid")"; rm "$socket"; exit; }
[ -S "$socket" ] && exit
setsid python3 -c 'import socket, sys, time; s = socket.socket(socket.AF_UNIX); s.bind(sys.argv[1]); s.listen(); time.sleep(60)' "$socket" < /dev/null > /dev/null 2>&1 &
echo $! > "$RAD_HOME/pid"
for i in {1..100}; do [ -S "$socket" ] && break; sleep 0.05; done
"#;
const CARGO: &str = r#"#!/bin/bash
echo "$1" >> "$PROJECT/cargo.log"
[ "$1" = build ] && [ -e "$PROJECT/fail-build" ] && exit 101
[ "$1" = test ] && [ -e "$PROJECT/fail-test" ] && exit 101
[ "$1" = build ] && [ -e "$PROJECT/slow" ] && { touch "$PROJECT/building"; sleep 30; }
printf 'Building [=> ] 1/2: x\r' >&2
mkdir -p "$CARGO_TARGET_DIR/release"
cat program ours > "$CARGO_TARGET_DIR/release/pengvin"
"#;
const VI: &str = r#"#!/bin/bash
cd "$(dirname "$0")"
[ "$2" = --plan ] && { cat plan 2>/dev/null; [ ! -e fail-plan ]; exit; }
echo "$1${VI_CORE:+ new}${2:+ $3}" >> vi.log
[ "$3" = nouveau ] && [ -e fail-nouveau ] && exit 12
[ -e slow-mesa ] && [ "$3" = mesa ] && { printf '[1/9] x\n[40/100] y\n' > .local/deps/mesa.log; sleep 1; }
[ -z "$2" ] || exit 0
[ "$1" = check ] && [ -e fail-check ] && exit 1
[ "$1" = setup ] || exit 0
[ -e stop ] && kill -TERM $PPID
echo "driver of $(head -1 bin/vi-rtx8)" > .local/deps/driver
echo "changed by setup" > .local/config/rtx8.toml
[ -e cut ] && kill -KILL $PPID
[ ! -e fail-setup ]
"#;
/// A separately installed PengVIn, whose own updater takes the newest release.
const SEPARATE: &str = r##"cd "$PROJECT/home/.local/share/PengVIn"
echo "$1" >> "$PROJECT/original.log"
[ "$1" = setup ] && { echo "driver of $(sed -n 2p current/pengvin)" > deps/driver; [ ! -e "$PROJECT/fail-original" ]; exit; }
[ -e "$PROJECT/busy-original" ] && exit 20
commit=$(git -C "$PROJECT/native" rev-parse releases)
to=versions/${commit:0:12}-abc
mkdir -p $to
{ echo '#!/bin/bash'; echo "# $(git -C "$PROJECT/native" show releases:program)"; tail -n +3 current/pengvin; } > $to/pengvin
chmod +x $to/pengvin
echo "unstable $commit" > $to/channel
echo "settings after" > "$PROJECT/home/.config/PengVIn/config.toml"
# Like PengVIn, remove everything but the previous version.
for old in versions/*; do [ $old = $to ] || [ $old = "$(readlink current)" ] || rm -r $old; done
ln -sfT $to current
[ -e "$PROJECT/stop-original" ] && kill -TERM $PPID
exit 0
"##;
const SAVES: &str = "home/.local/share/PengVIn/saves/7952987A/saves/SARC1";

struct Project {
    root: PathBuf,
    versions: Versions,
    first: String,
    _temp: TempDir,
}

/// Another process writes it. A program that this one has open for writing cannot start, and tests that
/// run at the same time start programs that briefly hold every open file.
fn executable(path: &Path, text: &str) {
    let mut command = Command::new("install");
    command
        .args(["-m", "755", "/dev/stdin"])
        .arg(path)
        .stdin(Stdio::piped());
    let mut child = command.spawn().unwrap();
    child.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
    assert!(child.wait().unwrap().success());
}

impl Project {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("a project");
        for folder in ["native", "bin", "tools", ".local/deps", ".local/config"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        fs::create_dir_all(root.join(SAVES).parent().unwrap()).unwrap();
        for (path, text) in [("native/install.sh", INSTALL), ("tools/cargo", CARGO), ("vi", VI)] {
            executable(&root.join(path), text);
        }
        executable(&root.join("tools/strip"), "#!/bin/sh\ncp \"$2\" \"$4\"\n");
        let folders = Folders {
            home: root.join("home"),
            system: root.to_owned(),
            root: root.clone(),
            vars: HashMap::new(),
        };
        let mut project = Self {
            root,
            versions: Versions::new(folders),
            first: String::new(),
            _temp: temp,
        };
        project.write(SAVES, "progress");
        project.git(&["init", "-q", "-b", "ours"]);
        project.first = project.release("one", None);
        project.git(&["checkout", "-q", &project.first]);
        // This project's changes: a new file that git does not know yet.
        project.write("native/ours", "our change\n");
        project.write("bin/vi-rtx8", "one\nour change\n");
        project.write("bin/vi-rtx8.revision", &format!("{}\n", project.first));
        project.write(".local/deps/driver", "driver of one\n");
        project.write(".local/config/rtx8.toml", "settings of one\n");
        project
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.root.join(path), text).unwrap();
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap_or_default()
    }

    fn remove(&self, path: &str) {
        fs::remove_file(self.root.join(path)).unwrap();
    }

    fn command(&self, program: impl AsRef<Path>) -> Command {
        let mut command = Command::new(program.as_ref());
        let path = std::env::var("PATH").unwrap();
        command
            .env("HOME", self.root.join("home"))
            .env("PATH", format!("{}:{path}", self.root.join("tools").display()))
            .env("PROJECT", &self.root)
            .env("RAD_HOME", self.root.join("none"))
            .env("OVERPASS_ROOT", &self.root);
        for who in ["AUTHOR", "COMMITTER"] {
            command
                .env(format!("GIT_{who}_NAME"), "test")
                .env(format!("GIT_{who}_EMAIL"), "t@example.com");
        }
        command
    }

    fn git(&self, args: &[&str]) -> String {
        let output = self
            .command("git")
            .arg("-C")
            .arg(self.root.join("native"))
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    /// Add a release to its own branch, as PengVIn would.
    fn release(&self, name: &str, theirs: Option<&str>) -> String {
        let ours = self.root.join("native/ours");
        let kept = fs::read_to_string(&ours).ok();
        let here = self
            .root
            .join("native/program")
            .exists()
            .then(|| self.git(&["rev-parse", "HEAD"]));
        if kept.is_some() {
            fs::remove_file(&ours).unwrap();
        }
        if here.is_some() {
            self.git(&["checkout", "-q", "releases"]);
        }
        self.write("native/program", &format!("{name}\n"));
        self.git(&["add", "program", "install.sh"]);
        if let Some(text) = theirs {
            self.write("native/ours", text);
            self.git(&["add", "ours"]);
        }
        self.git(&[
            "commit",
            "-q",
            "-m",
            &format!("Release {name}\n\n- Better {name}."),
        ]);
        let commit = self.git(&["rev-parse", "HEAD"]);
        match here {
            Some(here) => self.git(&["checkout", "-q", &here]),
            None => self.git(&["branch", "-f", "releases"]),
        };
        if let Some(text) = kept {
            fs::write(&ours, text).unwrap();
        }
        commit
    }

    fn updater(&self, args: &[&str]) -> Command {
        let mut command = self.command(env!("CARGO_BIN_EXE_overpass"));
        command
            .arg("update")
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn update(&self, args: &[&str], code: i32) -> String {
        finished(self.updater(args).output().unwrap(), code)
    }

    fn state(&self, key: &str) -> serde_json::Value {
        self.versions.state().remove(key).unwrap_or_default()
    }

    /// Program, driver and settings, which must always belong together.
    fn in_use(&self) -> (String, String) {
        assert!(self.state("unfinished").is_null());
        let name = self.read("bin/vi-rtx8").lines().next().unwrap().to_owned();
        assert_eq!(self.read(".local/deps/driver"), format!("driver of {name}\n"));
        (name, self.versions.current())
    }

    fn calls(&self, name: &str) -> Vec<String> {
        self.read(name).lines().map(str::to_owned).collect()
    }

    fn earlier(&self) -> Vec<String> {
        self.versions
            .earlier()
            .into_iter()
            .map(|info| info.release.commit)
            .collect()
    }

    fn data(&self) -> PathBuf {
        self.root.join("home/.local/share/PengVIn")
    }

    fn separate(&self, commit: &str, name: &str) {
        let (data, version) = (self.data(), format!("versions/{}-abc", &commit[..12]));
        for path in [
            data.join(&version),
            data.join("deps"),
            self.root.join("home/.config/PengVIn"),
        ] {
            fs::create_dir_all(path).unwrap();
        }
        executable(
            &data.join(&version).join("pengvin"),
            &format!("#!/bin/bash\n# {name}\n{SEPARATE}"),
        );
        fs::write(
            data.join(&version).join("channel"),
            format!("unstable {commit}\n"),
        )
        .unwrap();
        fs::write(data.join("deps/driver"), format!("driver of # {name}\n")).unwrap();
        self.write("home/.config/PengVIn/config.toml", "settings before");
        symlink(version, data.join("current")).unwrap();
    }

    /// The separate version, whose program and driver must also belong together.
    fn installed(&self) -> (String, String) {
        let program = fs::read_to_string(self.data().join("current/pengvin")).unwrap();
        let name = program.lines().nth(1).unwrap();
        let driver = fs::read_to_string(self.data().join("deps/driver")).unwrap();
        assert_eq!(driver, format!("driver of {name}\n"));
        assert!(!self.versions.original().state().contains_key("unfinished"));
        (
            name.trim_start_matches("# ").to_owned(),
            self.versions.original().current().unwrap(),
        )
    }

    /// A program of the separate version that stays open until the result is dropped.
    fn open(&self, name: &str) -> Open {
        let shell = fs::canonicalize(self.data().join("current"))
            .unwrap()
            .join("shell");
        if !shell.exists() {
            let copied = Command::new("cp").arg("/bin/bash").arg(&shell).status();
            assert!(copied.unwrap().success());
        }
        self.write(name, "read -r line");
        let mut command = Command::new(shell);
        command.arg(name).current_dir(&self.root).stdin(Stdio::piped());
        Open(command.spawn().unwrap())
    }
}

struct Open(Child);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

fn finished(output: Output, code: i32) -> String {
    let text = String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned();
    assert_eq!(output.status.code(), Some(code), "{text}");
    text
}

fn is(name: &str, commit: &str) -> (String, String) {
    (name.to_owned(), commit.to_owned())
}

#[test]
fn the_separate_version_follows() {
    let project = Project::new();
    project.separate(&project.first, "one");
    let second = project.release("two", None);
    project.update(&["auto"], 0);
    assert_eq!(project.in_use(), is("two", &second));
    assert_eq!(project.installed(), is("two", &second));
    assert_eq!(project.calls("original.log"), ["update", "setup"]);
    project.update(&["original-revert"], 0);
    assert_eq!(project.installed(), is("one", &project.first));
    assert_eq!(
        project.read("home/.config/PengVIn/config.toml"),
        "settings before"
    );
    assert_eq!(project.in_use(), is("two", &second), "Each goes back by itself");
    project.update(&["auto"], 0);
    assert_eq!(project.installed(), is("one", &project.first));
    let third = project.release("three", None);
    project.update(&["auto"], 0);
    assert_eq!(project.installed(), is("three", &third));
    project.update(&["original-revert"], 0);
    assert_eq!(project.installed(), is("one", &project.first));
    project.update(&["original"], 0);
    assert_eq!(project.installed(), is("three", &third));
}

#[test]
fn the_separate_version_catches_up() {
    let project = Project::new();
    let second = project.release("two", None);
    project.update(&["auto"], 0);
    project.separate(&project.first, "one");
    project.update(&["auto"], 0);
    assert_eq!(project.installed(), is("two", &second));
}

#[test]
fn a_release_that_fails_here_never_reaches_the_other() {
    let project = Project::new();
    project.separate(&project.first, "one");
    project.release("two", None);
    project.write("fail-test", "");
    project.update(&["auto"], 1);
    project.update(&["auto"], 0);
    project.update(&["original"], 1);
    assert_eq!(project.installed(), is("one", &project.first));
    assert!(project.calls("original.log").is_empty());
}

#[test]
fn failed_driver_restores_the_separate_version() {
    let project = Project::new();
    project.separate(&project.first, "one");
    let second = project.release("two", None);
    project.write("fail-original", "");
    project.update(&["auto"], 1);
    assert_eq!(project.in_use(), is("two", &second));
    assert_eq!(project.installed(), is("one", &project.first));
    let calls = project.calls("original.log");
    project.update(&["auto"], 0);
    assert_eq!(
        project.calls("original.log"),
        calls,
        "It tried a broken release again by itself"
    );
    project.remove("fail-original");
    project.update(&["original"], 0);
    assert_eq!(project.installed(), is("two", &second));
}

#[test]
fn lost_connection_is_tried_again() {
    let project = Project::new();
    project.separate(&project.first, "one");
    let second = project.release("two", None);
    project.write("busy-original", "");
    project.update(&["auto"], 1);
    project.remove("busy-original");
    project.update(&["auto"], 0);
    assert_eq!(project.installed(), is("two", &second));
}

#[test]
fn stopping_before_the_separate_driver_is_ready() {
    let project = Project::new();
    project.separate(&project.first, "one");
    let second = project.release("two", None);
    project.write("stop-original", "");
    project.update(&["auto"], 130);
    project.remove("stop-original");
    project.update(&["auto"], 0);
    assert_eq!(project.installed(), is("two", &second));
    assert_eq!(project.calls("original.log"), ["update", "setup"]);
    project.update(&["original-revert"], 0);
    assert_eq!(project.installed(), is("one", &project.first));
}

#[test]
fn the_separate_version_is_left_alone_while_open() {
    let project = Project::new();
    project.separate(&project.first, "one");
    let second = project.release("two", None);
    let open = [project.open("gui"), project.open("run")];
    assert!(project.versions.original().playing());
    project.update(&["auto"], 1);
    assert_eq!(project.installed(), is("one", &project.first));
    drop(open);
    project.update(&["auto"], 0);
    let _open = project.open("gui");
    assert!(!project.versions.original().playing());
    assert!(
        project
            .update(&["original-revert"], 1)
            .contains("Close the separate PengVIn first")
    );
    assert_eq!(project.installed(), is("two", &second));
}

#[test]
fn updating_the_separate_version_in_its_own_window() {
    let project = Project::new();
    project.separate(&project.first, "one");
    project.update(&["auto"], 0);
    let second = project.release("two", None);
    for command in ["update", "setup"] {
        let program = project.data().join("current/pengvin");
        assert!(project.command(program).arg(command).status().unwrap().success());
    }
    project.update(&["auto"], 0);
    assert_eq!(project.installed(), is("two", &second));
    project.update(&["original-revert"], 0);
    assert_eq!(project.installed(), is("one", &project.first));
}

#[test]
fn nothing_new() {
    let project = Project::new();
    assert!(project.update(&["auto"], 0).contains("Up to date."));
    assert_eq!(project.in_use(), is("one", &project.first));
    assert!(project.calls("cargo.log").is_empty());
}

#[test]
fn check_only_announces() {
    let project = Project::new();
    let second = project.release("two", None);
    // It is also what happens without a command.
    let text = project.update(&[], 0);
    assert!(
        text.contains(&format!("Available: PengVIn {}", &second[..8])),
        "{text}"
    );
    let changes = project.versions.available().unwrap().changes.unwrap();
    assert!(changes.contains(&"Better two.".to_owned()));
    assert_eq!(project.in_use(), is("one", &project.first));
}

#[test]
fn updates_old_components_by_itself() {
    let project = Project::new();
    let plan = "mesa     would build it\nnouveau  would fetch the source of linux-7.4\n";
    project.write("plan", plan);
    // Nothing is there yet, and an update does not add it.
    project.update(&["auto"], 0);
    assert!(project.calls("vi.log").is_empty());
    for folder in [".local/deps/nvk-inst/lib", ".local/deps/nouveau/7.4.0"] {
        fs::create_dir_all(project.root.join(folder)).unwrap();
    }
    project.write(".local/deps/nvk-inst/lib/libvulkan_nouveau.so", "");
    project.write(".local/deps/nouveau/7.4.0/patches", "");
    project.update(&["check"], 0);
    assert!(project.calls("vi.log").is_empty(), "a check changes nothing");
    let text = project.update(&["auto"], 0);
    assert!(text.contains(r#"{"stage":"Updating Patched NVK""#), "{text}");
    assert_eq!(project.calls("vi.log"), ["setup mesa", "setup nouveau"]);
    // Not knowing is no reason to call the update a failure.
    project.write("fail-plan", "");
    project.update(&["auto"], 0);
    project.remove("fail-plan");
    // The game does not need the module, so its trouble is not one of the update.
    project.write("fail-nouveau", "");
    project.update(&["auto"], 0);
    project.update(&["component", "nouveau"], 1);
    assert!(project.versions.state().get("error").is_none());
    project.write("plan", "mesa     current in here\nnouveau  current\n");
    project.remove("vi.log");
    project.update(&["auto"], 0);
    assert!(project.calls("vi.log").is_empty());
    project.write("slow-mesa", "");
    let text = project.update(&["component", "mesa"], 0);
    assert!(
        text.contains(r#"{"stage":"Updating Patched NVK","percent":40}"#),
        "{text}"
    );
    assert_eq!(project.calls("vi.log"), ["setup mesa"]);
    project.update(&["component", "other"], 1);
}

#[test]
fn stops_only_the_radicle_it_started() {
    let project = Project::new();
    for folder in ["none/bin", "none/node"] {
        fs::create_dir_all(project.root.join(folder)).unwrap();
    }
    executable(&project.root.join("none/bin/rad"), RAD);
    project.update(&["check"], 0);
    assert_eq!(project.calls("rad.log"), ["start", "stop"]);
    // One that was already running stays.
    let _node = UnixListener::bind(project.root.join("none/node/control.sock")).unwrap();
    project.update(&["check"], 0);
    assert_eq!(project.calls("rad.log"), ["start", "stop", "start"]);
}

#[test]
fn update_and_back_and_forward() {
    let project = Project::new();
    let second = project.release("two", None);
    let text = project.update(&["auto"], 0);
    let building = format!(
        r#"::overpass {{"stage":"Building PengVIn {}","percent":40}}"#,
        &second[..8]
    );
    assert!(text.contains(&building), "{text}");
    assert_eq!(project.in_use(), is("two", &second));
    assert_eq!(project.read("bin/vi-rtx8"), "two\nour change\n");
    assert_eq!(project.calls("vi.log"), ["check new", "setup", "check new"]);
    assert_eq!(project.state("event")["kind"], "updated");
    assert_eq!(project.git(&["rev-parse", "HEAD"]), project.first);
    assert_eq!(
        fs::read_dir(project.root.join(".local/backups")).unwrap().count(),
        1
    );

    project.update(&["revert"], 0);
    assert_eq!(project.in_use(), is("one", &project.first));
    assert_eq!(project.read(".local/config/rtx8.toml"), "settings of one\n");
    assert_eq!(project.read(SAVES), "progress");
    assert_eq!(project.state("event")["kind"], "reverted");
    assert_eq!(project.state("skipped"), second.as_str());
    project.update(&["auto"], 0);
    assert_eq!(project.in_use(), is("one", &project.first));

    project.update(&["revert", &second], 0);
    assert_eq!(project.in_use(), is("two", &second));
    assert_eq!(project.state("event")["kind"], "updated");
    assert!(project.state("skipped").is_null());
    assert!(project.versions.newer().is_empty());
}

#[test]
fn a_newer_release_ends_the_skip() {
    let project = Project::new();
    let second = project.release("two", None);
    project.update(&["auto"], 0);
    project.update(&["revert"], 0);
    let third = project.release("three", None);
    project.update(&["auto"], 0);
    assert_eq!(project.in_use(), is("three", &third));
    assert_eq!(project.earlier(), [project.first.clone(), second]);
}

#[test]
fn a_skipped_version_can_be_asked_for() {
    let project = Project::new();
    let second = project.release("two", None);
    project.update(&["auto"], 0);
    project.update(&["revert"], 0);
    let builds = project.calls("cargo.log");
    project.update(&["install"], 0);
    assert_eq!(project.in_use(), is("two", &second));
    assert_eq!(project.calls("cargo.log"), builds);
}

#[test]
fn failures_before_the_swap() {
    let project = Project::new();
    let second = project.release("two", None);
    for step in ["fail-build", "fail-test", "fail-check"] {
        project.write(step, "");
        project.update(&["install"], 1);
        assert_eq!(project.in_use(), is("one", &project.first), "{step}");
        assert_eq!(project.state("failed")["commit"], second.as_str());
        let builds = project.calls("cargo.log");
        project.update(&["auto"], 0);
        assert_eq!(
            project.calls("cargo.log"),
            builds,
            "It tried a broken release again by itself"
        );
        project.remove(step);
    }
    project.update(&["install"], 0);
    assert_eq!(project.in_use(), is("two", &second));
    assert!(project.state("failed").is_null());
}

#[test]
fn conflicting_changes() {
    let project = Project::new();
    project.release("two", Some("their file\n"));
    assert!(project.update(&["auto"], 1).contains("conflicts with"));
    assert_eq!(project.in_use(), is("one", &project.first));
}

#[test]
fn failed_setup_restores_everything() {
    let project = Project::new();
    project.release("two", None);
    project.write("fail-setup", "");
    project.update(&["auto"], 1);
    assert_eq!(project.in_use(), is("one", &project.first));
    assert_eq!(project.read(".local/config/rtx8.toml"), "settings of one\n");
}

#[test]
fn power_cut_during_the_swap() {
    let project = Project::new();
    project.release("two", None);
    project.write("cut", "");
    assert_eq!(project.updater(&["auto"]).output().unwrap().status.code(), None);
    assert_eq!(project.state("unfinished"), project.first.as_str());
    assert!(project.read("bin/vi-rtx8").starts_with("two"));
    project.write("offline", "");
    project.update(&["check"], 1);
    assert_eq!(project.in_use(), is("one", &project.first));
    assert_eq!(project.read(".local/config/rtx8.toml"), "settings of one\n");
}

#[test]
fn stopping_never_cuts_a_swap() {
    let project = Project::new();
    let second = project.release("two", None);
    project.write("stop", "");
    project.update(&["auto"], 0);
    assert_eq!(project.in_use(), is("two", &second));
}

#[test]
fn stopping_a_build() {
    let project = Project::new();
    project.release("two", None);
    project.write("slow", "");
    let updater = project.updater(&["auto"]).spawn().unwrap();
    while !project.root.join("building").exists() {
        thread::sleep(Duration::from_millis(20));
    }
    let id = rustix::process::Pid::from_child(&updater);
    rustix::process::kill_process(id, rustix::process::Signal::TERM).unwrap();
    assert!(finished(updater.wait_with_output().unwrap(), 130).contains("Stopped."));
    assert_eq!(project.in_use(), is("one", &project.first));
    assert!(project.state("failed").is_null());
}

#[test]
fn a_running_game_delays_the_update() {
    let project = Project::new();
    let second = project.release("two", None);
    let game = File::create(project.root.join(".local/session.lock")).unwrap();
    game.lock().unwrap();
    project.update(&["auto"], 1);
    assert_eq!(project.in_use(), is("one", &project.first));
    drop(game);
    assert!(project.state("failed").is_null());
    project.update(&["auto"], 0);
    assert_eq!(project.in_use(), is("two", &second));
}

#[test]
fn two_updaters() {
    let project = Project::new();
    project.update(&["check"], 0);
    let before = project.versions.state();
    let other = File::create(project.root.join(".local/updates/lock")).unwrap();
    other.lock().unwrap();
    assert!(
        project
            .update(&["check"], 1)
            .contains("Another update is running")
    );
    assert_eq!(project.versions.state(), before);
}

#[test]
fn old_versions_are_removed() {
    let project = Project::new();
    let released = ["two", "three", "four"].map(|name| {
        let commit = project.release(name, None);
        project.update(&["auto"], 0);
        commit
    });
    assert_eq!(project.earlier(), [released[1].clone(), released[0].clone()]);
    assert_eq!(
        fs::read_dir(project.root.join(".local/updates/versions"))
            .unwrap()
            .count(),
        3
    );
}

#[test]
fn a_build_that_is_not_a_release() {
    let project = Project::new();
    project.write("bin/vi-rtx8.revision", &"a".repeat(40));
    assert!(
        project
            .update(&["auto"], 0)
            .contains("not one of PengVIn's releases")
    );
    assert!(project.calls("cargo.log").is_empty());
}

#[test]
fn offline() {
    let project = Project::new();
    project.write("offline", "");
    project.update(&["auto"], 1);
    assert!(
        project.state("error")["text"]
            .as_str()
            .unwrap()
            .contains("connection")
    );
}

#[test]
fn nothing_to_go_back_to() {
    assert!(
        Project::new()
            .update(&["revert"], 1)
            .contains("no earlier version")
    );
}
