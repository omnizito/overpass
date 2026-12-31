//! The desktop app: its window, and what happens around a launch.

pub mod chart;
mod driver;
pub mod news;
mod pages;
mod panels;
mod priority;
pub mod running;
pub mod sessions;
pub mod state;
pub mod system;
#[cfg(test)]
mod tests;
pub mod text;

use std::cell::{RefCell, RefMut};
use std::collections::HashMap;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::{Command, ExitStatus};
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use slint::{CloseRequestResponse, ComponentHandle, ModelRc, SharedString, VecModel};

use crate::components::{self, Component};
use crate::folders::Folders;
use crate::logs::{failure_reason, tail};
use crate::settings::Preset;
use crate::versions::Versions;

use chart::Chart;
use panels::{Question, Reader};
use running::{After, Courier, Event, PREPARED, Runner, Task, Updates};
use sessions::{History, Samples};
use state::{Page, State};
use system::Reading;
use window::{MainWindow, Plot};

/// Generated from ui/app.slint.
pub mod window {
    #![allow(clippy::all, clippy::pedantic)]
    slint::include_modules!();
}

const RISK: &str = "PengVIn can freeze the PC on NVIDIA cards. Save other work before you play.";
const PAGES: [Page; 5] = [
    Page::Play,
    Page::Graphics,
    Page::Sessions,
    Page::Saves,
    Page::Setup,
];
const TICK: Duration = Duration::from_millis(500);
const GUARD: Duration = Duration::from_secs(3);
const READING: Duration = Duration::from_millis(3500);
/// How often to look for updates.
const ROUTINE: Duration = Duration::from_hours(4);

fn list<T: Clone + 'static>(rows: impl IntoIterator<Item = T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from_iter(rows))
}

fn names<S: AsRef<str>>(rows: impl IntoIterator<Item = S>) -> ModelRc<SharedString> {
    list(rows.into_iter().map(|row| SharedString::from(row.as_ref())))
}

/// When something was last done.
struct Pace {
    guard: Instant,
    reading: Option<Instant>,
    routine: Option<Instant>,
}

pub struct Launcher {
    pub window: MainWindow,
    pub state: State,
    pub versions: Versions,
    pub updates: Updates,
    pub runner: Option<Runner>,
    pub history: History,
    pub reading: Reading,
    /// Log of the last game or task.
    pub last_log: PathBuf,
    courier: Courier,
    inbox: Receiver<Event>,
    pace: Pace,
    /// A reading is on its way.
    measuring: bool,
    minimized: bool,
    pages: pages::Pages,
    /// The lines of both charts. The window asks for them while it draws.
    charts: Rc<RefCell<[Chart; 2]>>,
    reader: Reader,
    question: Option<Question>,
    drivers: Vec<(&'static str, &'static str)>,
    /// How the graphics components were when last looked at.
    components: Vec<(Component, components::State)>,
}

impl Launcher {
    pub fn new(folders: Folders, card: Option<PathBuf>) -> Result<Rc<RefCell<Self>>, slint::PlatformError> {
        let window = MainWindow::new()?;
        let (courier, inbox) = Courier::new(window.as_weak());
        let updates = Updates::new(folders.logs().join("update.log"));
        let mut app = Self {
            last_log: folders.logs().join(Task::Play.log()),
            versions: Versions::new(folders.clone()),
            state: State::new(folders, card),
            updates,
            runner: None,
            history: History::default(),
            reading: Reading::default(),
            courier,
            inbox,
            pace: Pace {
                guard: Instant::now(),
                reading: None,
                routine: None,
            },
            measuring: false,
            minimized: false,
            pages: pages::Pages::default(),
            charts: Rc::default(),
            reader: Reader::default(),
            question: None,
            drivers: Vec::new(),
            components: Vec::new(),
            window,
        };
        app.prepare_pages();
        app.refresh();
        app.show_reading();
        app.reload_history();
        app.message(RISK, false);
        let app = Rc::new(RefCell::new(app));
        connect(&app);
        Ok(app)
    }

    pub fn message(&self, text: &str, problem: bool) {
        self.ui().set_status(text.into());
        self.ui().set_status_problem(problem);
    }

    /// Save the choices and show them everywhere.
    pub fn store(&mut self) {
        if let Err(error) = self.state.store() {
            self.message(&error, true);
        }
        self.refresh();
    }

    pub fn page(&self) -> Page {
        let pages = [
            Page::Play,
            Page::Graphics,
            Page::Sessions,
            Page::Saves,
            Page::Setup,
        ];
        pages[(self.ui().get_page().max(0) as usize).min(pages.len() - 1)]
    }

    pub fn goto(&mut self, page: Page) {
        self.turn_to(page);
        self.window.invoke_rest();
    }

    fn turn_to(&mut self, page: Page) {
        self.ui().set_panel(window::Panel::None);
        self.ui().set_page(page as i32);
        self.shown();
    }

    /// Bring the open page up to date.
    fn shown(&mut self) {
        match self.page() {
            Page::Saves => self.show_saves(),
            Page::Setup => {
                self.refresh();
                self.show_reading();
                self.show_priority();
                self.inspect();
            }
            _ => {}
        }
    }

    pub fn reload(&mut self) {
        if self.runner.is_none() {
            self.state.refresh_card();
            self.state.load();
            self.refresh();
        }
        self.reload_history();
        self.measure();
        self.shown();
    }

    // The game and other tasks

    /// Start the game or a task. A running update makes way for it.
    pub fn launch(&mut self, task: Task) {
        if self.runner.is_some() {
        } else if self.updates.active() {
            self.updates.make_way(Some(After::Launch(task)));
            self.show_version();
        } else {
            self.run(task);
        }
    }

    fn run(&mut self, task: Task) {
        let root = &self.state.folders.root;
        let mut command = Command::new(root.join("vi"));
        let first_uses = task == Task::Shaders { first_uses: true };
        command.args(self.state.arguments(task.command(), first_uses));
        command.current_dir(root).env("VI_GAME", &self.state.game);
        if self.state.settings.boost == Some(false) {
            command.env("VI_POWER", "off");
        }
        let runner = Runner::new(task, &self.state.folders.logs());
        self.last_log.clone_from(&runner.log);
        let started = runner.start(&mut command, &self.courier);
        self.runner = Some(runner);
        if let Err(reason) = started {
            self.ended(Some(reason));
            return;
        }
        self.refresh();
        self.show_progress();
    }

    fn poll_task(&mut self) {
        let Some(runner) = self.runner.as_mut().filter(|runner| !runner.playing()) else {
            return;
        };
        runner.poll();
        self.show_progress();
        if self.runner.as_ref().is_some_and(Runner::playing) {
            self.message("The game is running.", false);
            if self.state.settings.minimize != Some(false) {
                self.minimize();
            }
        }
    }

    fn ran(&mut self, status: ExitStatus) {
        let Some(runner) = &self.runner else { return };
        let mut reason = None;
        if !status.success() {
            let code = status.code().or(status.signal()).unwrap_or(1);
            reason = Some(failure_reason(&tail(&runner.log, 131_072), code));
        } else if let Task::Shaders { .. } = runner.task {
            let finished = self.state.folders.logs().join(PREPARED);
            match std::fs::rename(&runner.log, &finished) {
                Ok(()) => self.last_log = finished,
                Err(error) => reason = Some(error.to_string()),
            }
        }
        self.ended(reason);
    }

    fn ended(&mut self, reason: Option<String>) {
        let Some(runner) = self.runner.take() else { return };
        // The in-game menu may have changed the preset file.
        self.state.load();
        self.refresh();
        self.restore_window();
        if runner.task == Task::Play {
            self.reload_history();
            if reason.is_some() {
                self.goto(Page::Sessions);
            }
        }
        match reason {
            Some(reason) => self.message(&format!("{reason} Open Logs for details."), true),
            None => self.message(runner.task.done(), false),
        }
        self.resume_update();
    }

    fn minimize(&mut self) {
        self.minimized = true;
        self.window.window().set_minimized(true);
    }

    fn restore_window(&mut self) {
        if std::mem::take(&mut self.minimized) {
            let window = self.window.window();
            window.set_minimized(false);
            // Wayland has no way back from a minimized window, but a new one appears normally.
            if self.state.folders.var("WAYLAND_DISPLAY").is_some() {
                let size = window.size();
                let _ = self.window.hide();
                window.set_size(size);
                let _ = self.window.show();
            }
        }
    }

    // Updates

    /// Look for updates, and install them when that is allowed.
    pub fn routine(&mut self) {
        self.pace.routine = Some(Instant::now());
        self.start_update(&[if self.state.settings.updates == Some(false) {
            "check"
        } else {
            "auto"
        }]);
    }

    /// Turning it on starts at once. Turning it off stops an update that began by itself.
    pub fn set_automatic(&mut self, on: bool) {
        self.state.settings.updates = Some(on);
        self.store();
        if on {
            self.routine();
            return;
        }
        if self.updates.waiting == ["auto"] {
            self.updates.waiting.clear();
        }
        if self.updates.command == ["auto"] {
            self.updates.stop(None);
        }
        self.show_version();
    }

    pub fn start_update(&mut self, command: &[&str]) {
        if self.updates.active() {
            return;
        }
        let command = command.iter().map(|&part| part.to_owned()).collect();
        if self.runner.is_some() || self.versions.original().playing() {
            self.updates.waiting = command;
        } else {
            self.updates.before = news::events(&self.versions);
            if let Err(error) = self
                .updates
                .start(&self.state.folders.root, command, &self.courier)
            {
                self.message(&error, true);
            }
        }
        self.show_version();
    }

    fn cancel_update(&mut self) {
        self.updates.waiting.clear();
        self.updates.stop(None);
        self.show_version();
    }

    fn resume_update(&mut self) {
        let command = self.updates.waiting.clone();
        if !command.is_empty() {
            self.start_update(&command.iter().map(String::as_str).collect::<Vec<_>>());
        }
    }

    /// A build also makes way for a game started from the separate PengVIn.
    pub fn watch(&mut self) {
        let (active, waiting) = (self.updates.active(), !self.updates.waiting.is_empty());
        if (active && self.updates.stopping) || !(active || waiting) {
            return;
        }
        let playing = self.versions.original().playing();
        if active && playing {
            self.updates.make_way(None);
            self.show_version();
        } else if !active && !playing && self.runner.is_none() {
            self.resume_update();
        }
    }

    fn updated(&mut self, status: ExitStatus) {
        let problem = self.updates.finish(status);
        // An unattended check without a connection is not worth an alarm. The version line shows it.
        let quiet = matches!(
            self.updates.command.first().map(String::as_str),
            Some("check" | "auto")
        );
        let failed = problem.is_some();
        let component = self
            .updates
            .command
            .first()
            .is_some_and(|name| name == "component");
        let text = match problem {
            Some(problem) => problem,
            None if status.success() && component => {
                self.updates.waiting.clear();
                "The graphics component is ready.".to_owned()
            }
            None if status.success() => {
                self.updates.waiting.clear();
                news::changed(&self.updates.before, &news::events(&self.versions))
            }
            None if self.updates.waiting.is_empty() => "The update was stopped.".to_owned(),
            None => "The update is paused.".to_owned(),
        };
        self.updates.command.clear();
        self.updates.stopping = false;
        if self.runner.is_none() && !text.is_empty() {
            self.message(&text, failed && !quiet);
        }
        // The update may have changed the preset files.
        self.state.load();
        self.refresh();
        self.inspect();
        match self.updates.after.take() {
            Some(After::Launch(task)) => self.run(task),
            Some(After::Close) => self.quit(),
            None => {}
        }
    }

    // The window

    fn close_requested(&mut self) -> CloseRequestResponse {
        if self.runner.is_some() {
            self.minimize();
            return CloseRequestResponse::KeepWindowShown;
        }
        if self.updates.active() {
            self.message("Closing after the update stops.", false);
            self.updates.waiting.clear();
            self.updates.stop(Some(After::Close));
            self.show_version();
            return CloseRequestResponse::KeepWindowShown;
        }
        self.quit();
        CloseRequestResponse::HideWindow
    }

    fn quit(&self) {
        let _ = self.window.hide();
        // It fails only when there is no event loop, as in the tests.
        let _ = slint::quit_event_loop();
    }

    /// Everything that happens by the clock.
    fn tick(&mut self) {
        self.poll_task();
        if self.updates.active() && self.updates.poll() {
            self.show_version();
        }
        if self.pace.guard.elapsed() >= GUARD {
            self.pace.guard = Instant::now();
            self.watch();
        }
        let due = self.pace.reading.is_none_or(|last| last.elapsed() >= READING);
        if due && !self.minimized && !self.window.window().is_minimized() {
            self.measure();
        }
        if self.pace.routine.is_none_or(|last| last.elapsed() >= ROUTINE) {
            self.routine();
        }
    }

    /// Read the graphics card in another thread.
    fn measure(&mut self) {
        if !std::mem::replace(&mut self.measuring, true) {
            self.pace.reading = Some(Instant::now());
            let card = self.state.card.clone();
            let smi = self
                .state
                .folders
                .var("VI_NVIDIA_SMI")
                .unwrap_or("nvidia-smi")
                .to_owned();
            self.courier
                .work(move || Some(Event::Read(system::reading(card.as_deref(), &smi))));
        }
    }

    /// Take in what other threads have finished.
    pub fn receive(&mut self) {
        while let Ok(event) = self.inbox.try_recv() {
            match event {
                Event::Ran(status) => self.ran(status),
                Event::Updated(status) => self.updated(status),
                Event::Read(reading) => {
                    self.measuring = false;
                    self.reading = reading;
                    self.show_reading();
                }
                Event::Sampled(samples) => self.sampled(*samples),
                Event::Chosen(folder) => self.set_game(folder),
                Event::Told(text, problem) => self.message(&text, problem),
                Event::Verified(path, result) => self.verified(&path, result),
                Event::Inspected(components) => self.inspected(components),
                Event::Prioritized(result) => self.prioritized(result),
            }
        }
    }

    fn sampled(&mut self, samples: Samples) {
        self.history.keep(samples);
        self.show_samples();
    }

    pub fn set_game(&mut self, folder: PathBuf) {
        match self.state.set_game(&folder) {
            Ok(()) => self.store(),
            Err(error) => self.message(&error, true),
        }
    }

    pub fn pick_preset(&mut self, index: usize) {
        if let Some(&preset) = Preset::ALL.get(index) {
            self.state.select_preset(preset);
            self.store();
        }
    }
}

/// Connect what the window asks for.
fn connect(app: &Rc<RefCell<Launcher>>) {
    let launcher = app.borrow();
    let ui = launcher.ui();
    macro_rules! on {
        ($($name:ident($($arg:ident),*) => $body:expr;)*) => {$(
            let weak = Rc::downgrade(app);
            ui.$name(move |$($arg),*| {
                let Some(app) = weak.upgrade() else { return Default::default() };
                let body: fn(RefMut<Launcher>, $(on!(@any $arg)),*) -> _ = $body;
                body(app.borrow_mut(), $($arg),*)
            });
        )*};
        (@any $arg:ident) => { _ };
    }
    on! {
        on_goto(index) => |mut app, index| app.goto(PAGES[index as usize]);
        on_turn_to(index) => |mut app, index| app.turn_to(PAGES[index as usize]);
        on_open_logs() => |mut app| app.show_logs();
        on_open_controls() => |app| app.show_controls();
        on_close_panel() => |app| app.close_panel();
        on_reload() => |mut app| app.reload();
        on_find() => |mut app| {
            app.goto(Page::Graphics);
            app.window.invoke_find();
        };
        on_wake() => |mut app| app.receive();

        on_pick_preset(index) => |mut app, index| app.pick_preset(index as usize);
        on_start() => |mut app| app.launch(Task::Play);
        on_fix_problem() => |mut app| {
            if let Some((_, page)) = app.state.blocked() {
                app.goto(page);
            }
        };
        on_update() => |mut app| app.start_update(&["install"]);
        on_show_news() => |app| app.show_news();
        on_go_back() => |mut app| app.ask_go_back(false);

        on_pick_section(index) => |app, index| app.pick_section(index);
        on_filter() => |app| app.filter(false);
        on_choose(key, index) => |mut app, key: SharedString, index| app.choose(&key, index as usize);
        on_toggle(key, on) => |mut app, key: SharedString, on| {
            app.state.choose(&key, Some(if on { "true" } else { "false" }));
            app.store();
        };
        on_restore(key) => |mut app, key: SharedString| {
            app.state.choose(&key, None);
            app.store();
        };
        on_restore_all() => |mut app| {
            app.state.replace_overrides(Default::default());
            app.store();
        };
        on_open_profiles() => |mut app| app.show_profiles();

        on_pick_session(index) => |mut app, index| app.pick_session(index as usize);
        on_pick_view(index) => |app, index| {
            app.ui().set_view(index);
            app.draw_session();
        };
        on_pick_other(index) => |mut app, index| app.pick_other(index as usize);
        on_open_session_log() => |mut app| app.open_session_log();
        on_copy_summary() => |app| app.copy_summary();

        on_pick_place(index) => |mut app, index| {
            app.state.settings.shared_saves = Some(index == 1);
            app.store();
            app.show_saves();
        };
        on_open_place(index) => |app, index| {
            let folders = &app.state.folders;
            app.open(&if index == 0 { folders.private_saves() } else { folders.pengvin_saves() });
        };
        on_open_backups() => |app| app.open(&app.state.folders.backups());
        on_back_up() => |mut app| app.back_up();
        on_verify(index) => |app, index| app.verify(index as usize);

        on_check_now() => |mut app| app.start_update(&["check"]);
        on_set_automatic(on) => |mut app, on| app.set_automatic(on);
        on_update_separate() => |mut app| app.start_update(&["original"]);
        on_go_back_separate() => |mut app| app.ask_go_back(true);
        on_check_build() => |mut app| app.launch(Task::Check);
        on_prepare(first_uses) => |mut app, first_uses| app.launch(Task::Shaders { first_uses });
        on_update_part(step) => |mut app, step: slint::SharedString| app.start_update(&["component", step.as_str()]);
        on_stop_update() => |mut app| app.cancel_update();
        on_prioritize() => |app| app.prioritize();
        on_open_driver() => |mut app| app.show_driver();
        on_set_minimize(on) => |mut app, on| {
            app.state.settings.minimize = Some(on);
            app.store();
        };
        on_set_boost(on) => |mut app, on| {
            app.state.settings.boost = Some(on);
            app.store();
        };
        on_set_remember(on) => |mut app, on| {
            app.state.settings.remember = Some(on);
            app.store();
        };
        on_open_game() => |app| app.open(&app.state.game);
        on_choose_game() => |app| app.choose_game();
        on_default_game() => |mut app| {
            let usual = app.state.folders.game();
            app.set_game(usual);
        };
        on_open_guide() => |mut app| app.read("Guide", "docs/GUIDE.md");
        on_open_results() => |mut app| app.read("Test results", "docs/TESTING.md");
        on_open_folder() => |app| app.open(&app.state.folders.root);

        on_pick_file(index) => |mut app, index| app.pick_file(index as usize);
        on_find_text(text) => |mut app, text: SharedString| app.find_text(&text);
        on_reload_text() => |mut app| app.reload_text();
        on_open_text_folder() => |app| app.open_text_folder();
        on_copy_text() => |app| app.copy_text();
        on_wrap_text(columns) => |mut app, columns: i32| app.wrap_text(columns.max(0) as usize);
        on_filter_controls(search) => |app, search: SharedString| app.filter_controls(&search);
        on_pick_profile(index) => |app, index| app.pick_profile(index);
        on_save_profile(name) => |mut app, name: SharedString| app.save_profile(&name);
        on_use_profile() => |mut app| app.use_profile();
        on_delete_profile() => |mut app| app.ask_delete_profile();
        on_switch_driver(index) => |app, index| app.switch_driver(index as usize);
        on_answer(yes) => |mut app, yes| app.answer(yes);
    }
    let plot = launcher.window.global::<Plot>();
    let charts = Rc::clone(&launcher.charts);
    plot.on_path(move |id, _, line, fill, width, height| {
        charts.borrow()[id as usize]
            .path(line as usize, fill, width, height)
            .into()
    });
    let charts = Rc::clone(&launcher.charts);
    plot.on_reading(move |id, _, place| {
        let found = charts.borrow()[id as usize].reading(place);
        found.map_or_else(Default::default, |(text, spots)| {
            let spots = spots.iter().map(|spot| window::Spot {
                x: spot.x,
                y: spot.y,
                accent: spot.accent,
            });
            window::Reading {
                text: text.into(),
                spots: list(spots),
            }
        })
    });
    let weak = Rc::downgrade(app);
    launcher.window.window().on_close_requested(move || {
        weak.upgrade().map_or(CloseRequestResponse::HideWindow, |app| {
            app.borrow_mut().close_requested()
        })
    });
}

/// Open the window and stay until it closes.
pub fn main(folders: Folders) -> Result<(), slint::PlatformError> {
    // The window is drawn by the processor, so it takes no video memory from the game.
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()?;
    slint::set_xdg_app_id("overpass")?;
    let card = system::card(folders.var("VI_GPU"));
    let app = Launcher::new(folders, card)?;
    app.borrow().window.show()?;
    let clock = slint::Timer::default();
    let weak = Rc::downgrade(&app);
    clock.start(slint::TimerMode::Repeated, TICK, move || {
        if let Some(app) = weak.upgrade() {
            app.borrow_mut().tick();
        }
    });
    slint::run_event_loop_until_quit()
}

/// The names of the choices of each option.
type Choices = HashMap<&'static str, ModelRc<SharedString>>;
