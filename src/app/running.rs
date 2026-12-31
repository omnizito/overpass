//! `./vi` and `./update` as separate processes, and work in other threads.

use std::fs::{self, File};
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use rustix::process::{Pid, PidfdFlags, Signal};
use serde_json::Value;

use crate::logs::{launch_status, shader_stats, tail};
use crate::versions::{MARK, STOPPED};

use super::sessions::Samples;
use super::system::Reading;
use crate::components::{Component, State};

use super::window::{self, MainWindow};

/// What other threads send to the window.
pub enum Event {
    /// The game or a task has ended.
    Ran(ExitStatus),
    /// The update command has ended.
    Updated(ExitStatus),
    Read(Reading),
    Sampled(Box<Samples>),
    /// The player chose a game folder.
    Chosen(PathBuf),
    /// A message for the status line, and whether it is a problem.
    Told(String, bool),
    /// The check of a backup: its path and what it found.
    Verified(PathBuf, Result<usize, &'static str>),
    /// How the graphics components are.
    Inspected(Vec<(Component, State)>),
    /// The answer of the CPU priority service, or None when the password was not given.
    Prioritized(Result<(), Option<String>>),
}

/// Sends events to the window and wakes it.
#[derive(Clone)]
pub struct Courier {
    events: mpsc::Sender<Event>,
    window: slint::Weak<MainWindow>,
}

impl Courier {
    pub fn new(window: slint::Weak<MainWindow>) -> (Self, mpsc::Receiver<Event>) {
        let (events, inbox) = mpsc::channel();
        (Self { events, window }, inbox)
    }

    pub fn send(&self, event: Event) {
        use slint::ComponentHandle;
        // Both fail only when the window is gone.
        let _ = self.events.send(event);
        let _ = self
            .window
            .upgrade_in_event_loop(|window| window.global::<window::App>().invoke_wake());
    }

    /// Do something slow in another thread.
    pub fn work(&self, job: impl FnOnce() -> Option<Event> + Send + 'static) {
        let courier = self.clone();
        thread::spawn(move || {
            if let Some(event) = job() {
                courier.send(event);
            }
        });
    }
}

/// A running program that writes into a log. A file, not a pipe: it must survive the end of this app.
struct Process(OwnedFd);

impl Process {
    fn start(
        command: &mut Command,
        log: &Path,
        courier: &Courier,
        ended: fn(ExitStatus) -> Event,
    ) -> io::Result<Self> {
        let output = File::options().append(true).open(log)?;
        let mut child = command
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(output)
            .spawn()?;
        let handle = rustix::process::pidfd_open(Pid::from_child(&child), PidfdFlags::empty());
        courier.work(move || child.wait().ok().map(ended));
        Ok(Self(handle?))
    }

    fn stop(&self) {
        // It fails when the program has just ended by itself.
        let _ = rustix::process::pidfd_send_signal(&self.0, Signal::TERM);
    }
}

/// Empty a log now, so the first look at it never finds the previous run.
fn fresh(log: &Path) -> Result<(), String> {
    let made = fs::create_dir_all(log.parent().unwrap_or(log)).and_then(|()| fs::write(log, ""));
    made.map_err(|error| format!("Cannot write to the log folder. {error}"))
}

/// What `./vi` can do from here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Task {
    Play,
    Check,
    Shaders { first_uses: bool },
}

pub const PREPARED: &str = "prepare.log";

impl Task {
    pub fn command(self) -> &'static str {
        match self {
            Self::Play => "play",
            Self::Check => "check",
            Self::Shaders { .. } => "shaders",
        }
    }

    pub fn log(self) -> &'static str {
        match self {
            Self::Play => "launcher.log",
            Self::Check => "check.log",
            Self::Shaders { .. } => "prepare-active.log",
        }
    }

    pub fn done(self) -> &'static str {
        match self {
            Self::Play => "Game closed.",
            Self::Check => "The build is ready. Driver, settings and game files passed.",
            Self::Shaders { .. } => "Shaders are ready.",
        }
    }
}

/// The game or a task while it runs.
pub struct Runner {
    pub task: Task,
    pub phase: String,
    pub percent: Option<u32>,
    pub log: PathBuf,
    began: Instant,
}

impl Runner {
    pub fn new(task: Task, logs: &Path) -> Self {
        let phase = match task {
            Task::Play => "Starting game",
            Task::Check => "Checking build",
            Task::Shaders { .. } => "Preparing shaders",
        };
        Self {
            task,
            phase: phase.to_owned(),
            percent: None,
            log: logs.join(task.log()),
            began: Instant::now(),
        }
    }

    pub fn start(&self, command: &mut Command, courier: &Courier) -> Result<(), String> {
        fresh(&self.log)?;
        let started = Process::start(command, &self.log, courier, Event::Ran);
        started.map_err(|error| format!("Cannot start ./vi. {error}."))?;
        Ok(())
    }

    /// Read how it is going.
    pub fn poll(&mut self) {
        match self.task {
            Task::Play => {
                if let Some((phase, percent)) = launch_status(&tail(&self.log, 131_072)) {
                    phase.clone_into(&mut self.phase);
                    self.percent = percent;
                }
            }
            Task::Shaders { .. } => {
                self.percent = Some(shader_stats(&tail(&self.log, 16_000)).0).filter(|&percent| percent > 0);
            }
            Task::Check => {}
        }
    }

    pub fn playing(&self) -> bool {
        self.phase == "Playing"
    }

    /// The phase, with a percentage when it is known.
    pub fn progress(&self) -> String {
        let done = self
            .percent
            .map(|percent| format!(" {percent}%"))
            .unwrap_or_default();
        format!("{}{done}", self.phase)
    }

    pub fn elapsed(&self) -> String {
        let seconds = self.began.elapsed().as_secs();
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

/// What to do once an update has stopped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum After {
    Launch(Task),
    Close,
}

/// One update command at a time. The game and other tasks always go first.
#[derive(Default)]
pub struct Updates {
    pub command: Vec<String>,
    pub stage: String,
    pub percent: Option<u64>,
    pub stopping: bool,
    /// A command to run again after the game or task.
    pub waiting: Vec<String>,
    pub after: Option<After>,
    /// The last changes of version when the command began.
    pub before: [Value; 2],
    pub log: PathBuf,
    process: Option<Process>,
}

impl Updates {
    pub fn new(log: PathBuf) -> Self {
        Self {
            log,
            ..Self::default()
        }
    }

    pub fn active(&self) -> bool {
        !self.command.is_empty()
    }

    /// Run `./update`. The caller makes sure that nothing else is running.
    pub fn start(&mut self, root: &Path, command: Vec<String>, courier: &Courier) -> Result<(), String> {
        "Starting".clone_into(&mut self.stage);
        (self.percent, self.stopping) = (None, false);
        self.waiting.clear();
        fresh(&self.log)?;
        let mut program = Command::new(root.join("update"));
        program.args(&command).current_dir(root);
        let process = Process::start(&mut program, &self.log, courier, Event::Updated);
        self.process = Some(process.map_err(|error| format!("Cannot start ./update. {error}."))?);
        self.command = command;
        Ok(())
    }

    /// Stop a build at once, or let a swap finish.
    pub fn stop(&mut self, then: Option<After>) {
        self.after = then;
        self.stopping = true;
        if let Some(process) = &self.process {
            process.stop();
        }
    }

    /// Stop for the game or a task, and carry on after it.
    pub fn make_way(&mut self, then: Option<After>) {
        if !self.stopping {
            self.waiting.clone_from(&self.command);
        }
        self.stop(then);
    }

    /// Read how it is going. True when something changed.
    pub fn poll(&mut self) -> bool {
        let text = tail(&self.log, 16_000);
        let marks = text.lines().rev().filter_map(|line| line.strip_prefix(MARK));
        let Some(mark) = marks
            .filter_map(|mark| serde_json::from_str::<Value>(mark).ok())
            .next()
        else {
            return false;
        };
        let (stage, percent) = (
            mark["stage"].as_str().unwrap_or_default(),
            mark["percent"].as_u64(),
        );
        let changed = stage != self.stage || percent != self.percent;
        stage.clone_into(&mut self.stage);
        self.percent = percent;
        changed
    }

    /// The command has ended. Returns why it failed, or None.
    pub fn finish(&mut self, status: ExitStatus) -> Option<String> {
        self.process = None;
        if status.success() || status.code() == Some(i32::from(STOPPED)) {
            return None;
        }
        let text = tail(&self.log, 16_000);
        let last = text.trim().lines().last().filter(|line| !line.starts_with(MARK));
        Some(last.unwrap_or("The update stopped unexpectedly.").to_owned())
    }
}
