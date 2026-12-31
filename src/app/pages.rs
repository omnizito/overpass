//! What the pages show.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use chrono::{DateTime, Local};
use slint::{ComponentHandle, Model, SharedString, VecModel};

use crate::archive;
use crate::components::{Component, State};
use crate::logs::{grouped, shader_stats, tail};
use crate::options::{self, Entry, SECTIONS};
use crate::report::median;
use crate::settings::Preset;
use crate::versions::{Versions, short};

use super::chart::{Chart, Series};
use super::news::{self, Doing, Line};
use super::priority::{Priority, Service};
use super::running::{After, Event, PREPARED, Task};
use super::sessions::{self, FIGURES, Samples, compared, figures};
use super::state::Page;
use super::system::{self, Use};
use super::text::{clock, date};
use super::window::{self, Backup, Figure, Gauge, Part, Place, Setting, Tick, Version};
use super::{Choices, Launcher, list, names};

const QUICK: [(&str, &str); 5] = [
    ("display.output", "Resolution"),
    ("display.upscaler_quality", "Upscaling quality"),
    ("display.frame_generation", "Frame generation"),
    ("display.ray_tracing", "Ray tracing"),
    ("display.texture_detail", "Textures"),
];
const PLACES: [&str; 2] = ["Private copy", "Shared with PengVIn"];
const LOCKED: &str = "Settings are locked while the game or a task is running.";

/// Lists that keep their rows, so that scrolling and focus survive a change.
#[derive(Default)]
pub struct Pages {
    choices: Choices,
    quick: Rc<VecModel<Setting>>,
    options: Rc<VecModel<Setting>>,
    sections: Rc<VecModel<SharedString>>,
    figures: Rc<VecModel<Figure>>,
    gauges: Rc<VecModel<Gauge>>,
    parts: Rc<VecModel<Part>>,
    readings: Rc<VecModel<Figure>>,
    places: Rc<VecModel<Place>>,
    backups: Rc<VecModel<Backup>>,
    archives: Vec<PathBuf>,
    /// The session on show, the newest one when it was chosen, and the one to compare with.
    session: Option<PathBuf>,
    newest: Option<PathBuf>,
    other: Option<PathBuf>,
}

/// Bring a list up to date and leave equal rows alone.
fn update<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    while model.row_count() > rows.len() {
        model.remove(model.row_count() - 1);
    }
    for (index, row) in rows.into_iter().enumerate() {
        match model.row_data(index) {
            None => model.push(row),
            Some(old) if old != row => model.set_row_data(index, row),
            Some(_) => {}
        }
    }
}

fn version(line: Line) -> Version {
    Version {
        name: line.name.into(),
        text: line.text.into(),
        problem: line.problem,
    }
}

fn is_switch(entry: &Entry) -> bool {
    matches!(&entry.choices[..], [(on, _), (off, _)] if on == "true" && off == "false")
}

fn when(stamp: std::time::SystemTime) -> String {
    date(&DateTime::<Local>::from(stamp), " at ")
}

fn size(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / f64::from(1 << 20))
}

fn gauge(name: &str, measured: Option<Use>) -> Gauge {
    let Some((used, total)) = measured.filter(|&(_, total)| total > 0.0) else {
        return Gauge {
            name: name.into(),
            text: "—".into(),
            value: 0.0,
        };
    };
    let gb = used / 1024.0;
    let digits = usize::from(gb < 100.0);
    let text = format!("{gb:.digits$} of {:.0} GB", total / 1024.0);
    Gauge {
        name: name.into(),
        text: text.into(),
        value: (used / total) as f32,
    }
}

impl Launcher {
    pub(super) fn prepare_pages(&mut self) {
        let pages = &mut self.pages;
        for entry in options::entries().filter(|entry| !is_switch(entry)) {
            pages
                .choices
                .insert(entry.key, names(entry.choices.iter().map(|(_, label)| label)));
        }
        let ui = self.window.global::<window::App>();
        ui.set_presets(names(Preset::ALL.map(Preset::title)));
        ui.set_quick(Rc::clone(&pages.quick).into());
        ui.set_options(Rc::clone(&pages.options).into());
        ui.set_sections(Rc::clone(&pages.sections).into());
        ui.set_figures(Rc::clone(&pages.figures).into());
        ui.set_parts(Rc::clone(&pages.parts).into());
        ui.set_gauges(Rc::clone(&pages.gauges).into());
        ui.set_readings(Rc::clone(&pages.readings).into());
        ui.set_places(Rc::clone(&pages.places).into());
        ui.set_backups(Rc::clone(&pages.backups).into());
        let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
        ui.set_system(format!("Linux {}", release.trim()).into());
    }

    /// Show the choices for the next launch, and what is running, on every page.
    pub fn refresh(&mut self) {
        let ui = self.ui();
        ui.set_active(self.runner.is_some());
        ui.set_preset(self.state.preset as i32);
        let quick = QUICK.iter().filter_map(|&(key, name)| {
            Some(Setting {
                title: name.into(),
                ..self.setting(options::find(key)?)
            })
        });
        update(&self.pages.quick, quick.collect());
        self.show_start();
        let saved = archive::inventory(&self.state.save_dir()).files;
        let saved = saved
            .first()
            .map_or_else(|| "Nothing yet".to_owned(), |file| when(file.modified));
        ui.set_saved(saved.into());
        self.show_graphics();
        self.filter(true);
        ui.set_place(i32::from(self.state.shared()));
        let settings = &self.state.settings;
        ui.set_minimize(settings.minimize != Some(false));
        ui.set_boost(settings.boost != Some(false));
        ui.set_remember(settings.remember != Some(false));
        ui.set_automatic(settings.updates != Some(false));
        ui.set_game(self.state.game.to_string_lossy().as_ref().into());
        ui.set_game_chosen(self.state.game != self.state.folders.game());
        self.show_shaders();
        self.show_version();
    }

    // Play

    /// The launch button, the headline and what is in the way.
    fn show_start(&self) {
        let ui = self.ui();
        let playing = self.runner.as_ref().filter(|runner| runner.task == Task::Play);
        let blocked = if self.runner.is_some() {
            None
        } else {
            self.state.blocked()
        };
        let headline = match &self.runner {
            Some(runner) if runner.playing() => "Playing now.",
            Some(_) if playing.is_some() => "Getting ready.",
            Some(_) => "Busy with a task.",
            None if blocked.is_some() => "Can’t start yet.",
            None => "Ready to play.",
        };
        ui.set_headline(headline.into());
        ui.set_headline_problem(blocked.is_some());
        let pausing = self.runner.is_none() && matches!(self.updates.after, Some(After::Launch(_)));
        let start = match playing {
            Some(runner) => runner.progress(),
            None if pausing => "Pausing update".to_owned(),
            None => "Play".to_owned(),
        };
        ui.set_start_text(start.into());
        let percent = playing.and_then(|runner| runner.percent);
        ui.set_start_value(percent.map_or(-1.0, |percent| percent as f32 / 100.0));
        ui.set_start_enabled(self.runner.is_none() && blocked.is_none() && !pausing);
        let (reason, page) = blocked.unwrap_or((String::new(), Page::Setup));
        ui.set_blocked(reason.into());
        ui.set_fix(format!("Open {}", page.title()).into());
    }

    /// How the game or task is going.
    pub(super) fn show_progress(&self) {
        let Some(runner) = &self.runner else { return };
        let ui = self.ui();
        ui.set_meter_shown(!runner.playing());
        ui.set_meter(runner.percent.map_or(-1.0, |percent| percent as f32 / 100.0));
        self.message(&format!("{}, {}", runner.progress(), runner.elapsed()), false);
        self.show_start();
        self.show_shaders();
    }

    pub fn show_version(&self) {
        let ui = self.ui();
        let (updates, versions) = (&self.updates, &self.versions);
        let doing = Doing {
            active: updates.active(),
            stopping: updates.stopping,
            waiting: !updates.waiting.is_empty(),
            stage: &updates.stage,
            percent: updates.percent,
        };
        let idle = !updates.active() && self.runner.is_none();
        ui.set_version(version(news::describe(versions, doing)));
        ui.set_can_update(idle && versions.available().is_some());
        ui.set_has_news(!updates.active() && !news::news(versions).is_empty());
        let back = news::back(versions);
        ui.set_can_go_back(idle && back.is_some());
        let note = match back {
            Some(back) => {
                let commit = short(&back.release.commit);
                format!("PengVIn {commit} is kept whole. Going back leaves your saves as they are.")
            }
            None => "The version in use is kept when an update replaces it. There is none to go back to yet."
                .to_owned(),
        };
        ui.set_back_note(note.into());
        ui.set_update_active(updates.active());
        ui.set_update_value(updates.percent.map_or(-1.0, |percent| percent as f32 / 100.0));
        let original = versions.original();
        ui.set_separate(version(news::describe_original(versions)));
        ui.set_separate_can_update(original.pending().is_some() || original.behind().is_some());
        ui.set_separate_can_go_back(original.back().is_some());
        self.show_parts();
        self.show_start();
    }

    fn show_latest(&mut self) {
        let latest = self.history.latest().cloned();
        let samples = latest.as_ref().and_then(|latest| self.samples(&latest.path));
        let ui = self.ui();
        ui.set_has_session(latest.is_some());
        let Some(latest) = latest else {
            ui.set_score("".into());
            ui.set_length("".into());
            self.draw(
                0,
                Chart::new(
                    "",
                    "Your frame rate appears here after you play.",
                    Vec::new(),
                    None,
                ),
            );
            return;
        };
        let Some(samples) = samples else {
            ui.set_score("".into());
            ui.set_length("".into());
            self.draw(0, Chart::new("", "Reading session…", Vec::new(), None));
            return;
        };
        let score = median(samples.base()).map(|score| format!("{score:.0}"));
        ui.set_score(score.unwrap_or_default().into());
        let length = latest.start.map(|start| date(&start, ", ")).into_iter();
        let length: Vec<_> = length.chain(latest.seconds().map(clock)).collect();
        ui.set_length(length.join(", ").into());
        ui.set_length_problem(latest.failed);
        self.draw(
            0,
            rates(&samples, "This session was too short to measure its frame rate."),
        );
    }

    // Graphics

    /// An option as the window shows it.
    fn setting(&self, entry: &'static Entry) -> Setting {
        let (values, overrides) = (self.state.values(), self.state.overrides());
        let value = values.get(entry.key).map(String::as_str).unwrap_or_default();
        let named = |value: &str| match entry.label(value) {
            Some(label) => label.to_owned(),
            // A value set in the game or the preset file that this app does not offer.
            None if value.is_empty() => "Game default".to_owned(),
            None => value.to_owned(),
        };
        let needs = options::availability(entry.key, &values);
        let before = self
            .state
            .base
            .get(entry.key)
            .map(String::as_str)
            .unwrap_or_default();
        let index = entry.choices.iter().position(|(known, _)| known == value);
        Setting {
            key: entry.key.into(),
            heading: SharedString::new(),
            title: entry.title.into(),
            help: [entry.help, needs.unwrap_or_default()].join(" ").trim().into(),
            switch: is_switch(entry),
            on: value == "true",
            choices: self.pages.choices.get(entry.key).cloned().unwrap_or_default(),
            index: index.map_or(-1, |index| index as i32),
            text: named(value).into(),
            modified: overrides.contains_key(entry.key),
            enabled: needs.is_none() && self.runner.is_none(),
            restore: format!("Restore {} to {}", entry.title, named(before)).into(),
        }
    }

    pub fn choose(&mut self, key: &str, index: usize) {
        if let Some((value, _)) = options::find(key).and_then(|entry| entry.choices.get(index)) {
            self.state.choose(key, Some(value));
            self.store();
        }
    }

    fn show_graphics(&self) {
        let ui = self.ui();
        let overrides = self.state.overrides();
        let titles = SECTIONS.iter().map(|section| {
            let changed = section
                .entries
                .iter()
                .filter(|entry| overrides.contains_key(entry.key))
                .count();
            let count = if changed > 0 {
                format!("  ({changed})")
            } else {
                String::new()
            };
            format!("{}{count}", section.name).into()
        });
        update(&self.pages.sections, titles.collect());
        ui.set_can_restore(!overrides.is_empty() && self.runner.is_none());
        let conflict = options::conflict(&self.state.values());
        let preset = self.state.preset.title();
        let advice = match conflict {
            Some(conflict) => conflict.to_owned(),
            None if self.runner.is_some() => LOCKED.to_owned(),
            None => format!("Changes apply the next time you play. Pink marks what differs from {preset}."),
        };
        ui.set_advice(advice.into());
        ui.set_advice_problem(conflict.is_some());
    }

    pub fn pick_section(&self, index: i32) {
        let ui = self.ui();
        ui.set_search("".into());
        ui.set_changed_only(false);
        ui.set_section(index);
        self.filter(false);
    }

    /// Show the section, or everything that matches the search.
    pub fn filter(&self, keep_position: bool) {
        let ui = self.ui();
        let search = ui.get_search().to_lowercase();
        let changed = ui.get_changed_only();
        let everywhere = changed || !search.trim().is_empty();
        let overrides = self.state.overrides();
        let mut rows = Vec::new();
        for (index, section) in SECTIONS.iter().enumerate() {
            if !everywhere && index as i32 != ui.get_section() {
                continue;
            }
            for (title, entries) in options::groups(section) {
                let matches = |entry: &&&'static Entry| {
                    let text = [section.name, title, entry.title, entry.key, entry.help]
                        .join(" ")
                        .to_lowercase();
                    search.split_whitespace().all(|word| text.contains(word))
                        && (!changed || overrides.contains_key(entry.key))
                };
                let found: Vec<_> = entries
                    .iter()
                    .filter(matches)
                    .map(|entry| self.setting(entry))
                    .collect();
                if !found.is_empty() {
                    rows.push(Setting {
                        heading: title.into(),
                        ..Setting::default()
                    });
                    rows.extend(found);
                }
            }
        }
        let nothing = match rows.is_empty() {
            false => "",
            true if search.trim().is_empty() => "Nothing differs from the preset.",
            true => "No setting matches your search.",
        };
        ui.set_nothing(nothing.into());
        update(&self.pages.options, rows);
        if !keep_position {
            ui.set_top(ui.get_top().wrapping_add(1));
        }
    }

    // Sessions

    /// Samples that are known. Otherwise they are read and arrive later.
    fn samples(&mut self, path: &Path) -> Option<Rc<Samples>> {
        if let Some(job) = self.history.request(path, self.state.folders.telemetry()) {
            self.courier.work(move || Some(Event::Sampled(Box::new(job()))));
        }
        self.history.known(path)
    }

    /// Show the current list and keep the selection, unless a newer session has arrived.
    pub fn reload_history(&mut self) {
        self.history.items = sessions::sessions(&self.state.folders.runs());
        let newest = self.history.latest().map(|session| session.path.clone());
        let paths: Vec<_> = self
            .history
            .items
            .iter()
            .map(|session| session.path.clone())
            .collect();
        if self.pages.newest != newest
            || !self
                .pages
                .session
                .as_ref()
                .is_some_and(|path| paths.contains(path))
        {
            self.pages.session.clone_from(&newest);
        }
        self.pages.newest = newest;
        self.pages.other = self.pages.other.take().filter(|other| paths.contains(other));
        let rows = self.history.items.iter().map(|session| {
            let (note, problem) = session.note();
            window::Session {
                title: session.when().into(),
                note: note.into(),
                problem,
            }
        });
        let ui = self.ui();
        ui.set_sessions(list(rows));
        let titles = self.history.items.iter().map(sessions::Session::when);
        ui.set_others(names(
            std::iter::once("Choose a session".to_owned()).chain(titles),
        ));
        let other = paths
            .iter()
            .position(|path| Some(path) == self.pages.other.as_ref());
        ui.set_other(other.map_or(0, |other| other as i32 + 1));
        self.show_session();
        self.show_latest();
    }

    pub fn pick_session(&mut self, index: usize) {
        self.pages.session = self.history.items.get(index).map(|session| session.path.clone());
        self.show_session();
    }

    pub fn pick_other(&mut self, index: usize) {
        let other = index
            .checked_sub(1)
            .and_then(|index| self.history.items.get(index));
        self.pages.other = other.map(|session| session.path.clone());
        self.ui().set_other(index as i32);
        self.compare();
    }

    /// The marked session and its place in the list.
    fn session(&self) -> Option<(usize, &sessions::Session)> {
        let path = self.pages.session.as_ref()?;
        self.history
            .items
            .iter()
            .enumerate()
            .find(|(_, session)| session.path == *path)
    }

    fn show_session(&mut self) {
        let ui = self.ui();
        ui.set_session(self.session().map_or(-1, |(index, _)| index as i32));
        if let Some((_, session)) = self.session() {
            let length = session.seconds().map(|seconds| format!(", {}", clock(seconds)));
            ui.set_session_title((session.when() + &length.unwrap_or_default()).into());
            ui.set_session_outcome(format!("{}.", session.outcome).into());
            ui.set_session_failed(session.failed);
            let build = if session.commit.is_empty() {
                None
            } else {
                Some(format!("Build {}.", session.commit))
            };
            let config = if session.config.is_empty() {
                None
            } else {
                Some(format!("{}.", session.config))
            };
            ui.set_session_config(
                [build, config]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .into(),
            );
        } else {
            ui.set_session_title("No sessions yet".into());
            ui.set_session_outcome("Play the game once to record its frame rate, VRAM and sensors.".into());
            ui.set_session_failed(false);
            ui.set_session_config("".into());
        }
        self.show_measured();
    }

    /// New samples have arrived.
    pub(super) fn show_samples(&mut self) {
        self.show_measured();
        self.show_latest();
    }

    fn show_measured(&mut self) {
        let path = self.pages.session.clone();
        let samples = path.and_then(|path| self.samples(&path));
        let values = figures(samples.as_deref());
        let rows = FIGURES.iter().zip(values);
        let rows = rows.map(|(&name, value)| Figure {
            name: name.into(),
            value: value.into(),
        });
        update(&self.pages.figures, rows.collect());
        let failed = self
            .session()
            .is_some_and(|(_, session)| !session.codes.is_empty());
        let mut notes = Vec::new();
        match samples {
            Some(samples) if samples.error => notes.push("The session log could not be read.".to_owned()),
            Some(samples) => {
                if samples.dlss_fault {
                    notes.push("The GPU stalled in a DLSS frame generation kernel.".to_owned());
                } else if failed {
                    notes.push("The end of the log lists the last GPU commands.".to_owned());
                }
                notes.push("Base FPS leaves out generated frames, menus and loading.".to_owned());
                if let Some(count) = samples.generated {
                    notes.push(format!("{} generated frames.", grouped(count)));
                }
                let count = samples.summary.texture_changes;
                notes.push(format!(
                    "Texture detail changed {count} time{}.",
                    if count == 1 { "" } else { "s" }
                ));
            }
            None => {}
        }
        self.ui().set_session_more(notes.join(" ").into());
        self.draw_session();
        self.compare();
    }

    pub fn draw_session(&self) {
        let samples = self
            .pages
            .session
            .as_ref()
            .and_then(|path| self.history.known(path));
        let Some(samples) = samples else {
            let text = if self.pages.session.is_some() {
                "Reading session…"
            } else {
                ""
            };
            self.draw(1, Chart::new("", text, Vec::new(), None));
            return;
        };
        let sensors = |unit, [first, second]: [(&'static str, &str); 2]| {
            let series = |(name, column): (&'static str, &str), accent| Series {
                name,
                accent,
                solid: false,
                points: samples.sensors.get(column).cloned().unwrap_or_default(),
            };
            let empty = "No sensor readings for this session. New sessions record them.";
            Chart::new(
                unit,
                empty,
                vec![series(first, false), series(second, true)],
                span(&samples),
            )
        };
        let chart = match self.ui().get_view() {
            1 => sensors(" °C", [("CPU", "cpu_c"), ("GPU", "gpu_c")]),
            2 => sensors(" MHz", [("CPU", "cpu_mhz_mean"), ("GPU", "gpu_mhz")]),
            _ => rates(
                &samples,
                "This session has no frame samples. Short sessions often have none.",
            ),
        };
        self.draw(1, chart);
    }

    fn compare(&mut self) {
        let text = match (self.pages.session.clone(), self.pages.other.clone()) {
            (Some(this), Some(other)) if this == other => "This is the same session.".to_owned(),
            (Some(this), Some(other)) => match (self.samples(&this), self.samples(&other)) {
                (Some(this), Some(other)) => compared(&this, &other),
                _ => "Reading session…".to_owned(),
            },
            _ => String::new(),
        };
        self.ui().set_difference(text.into());
    }

    /// Show a chart: 0 on Play, 1 in Sessions.
    fn draw(&self, id: usize, chart: Chart) {
        let ui = self.ui();
        let old = if id == 0 {
            ui.get_play_chart()
        } else {
            ui.get_session_chart()
        };
        let shown = window::Chart {
            id: id as i32,
            revision: old.revision.wrapping_add(1),
            empty: chart.empty.into(),
            length: chart.length().into(),
            ticks: list(chart.ticks().into_iter().map(|(value, height)| Tick {
                label: value.to_string().into(),
                height,
            })),
            lines: list(chart.series.iter().map(|series| window::Line {
                name: series.name.into(),
                accent: series.accent,
                solid: series.solid,
            })),
        };
        self.charts.borrow_mut()[id] = chart;
        if id == 0 {
            ui.set_play_chart(shown)
        } else {
            ui.set_session_chart(shown)
        }
    }

    pub fn open_session_log(&mut self) {
        if let Some(path) = self.pages.session.clone() {
            let kernel = path.with_extension("kernel.log");
            self.show_text("Session log", [path, kernel]);
        }
    }

    /// The session on show in words.
    pub fn summary(&self) -> String {
        let ui = self.ui();
        let mut lines = vec![
            ui.get_session_title(),
            ui.get_session_outcome(),
            ui.get_session_config(),
        ];
        lines.extend(
            self.pages
                .figures
                .iter()
                .map(|row| format!("{}: {}", row.name, row.value).into()),
        );
        lines.push(ui.get_session_more());
        lines.push(format!("{}, {}", self.reading.name, self.reading.driver).into());
        lines.retain(|line| !line.is_empty());
        lines.join("\n")
    }

    pub fn copy_summary(&self) {
        self.copy(&self.summary());
        self.message("Session summary copied.", false);
    }

    // Saves

    pub(super) fn show_saves(&mut self) {
        let folders = &self.state.folders;
        let paths = [folders.private_saves(), folders.pengvin_saves()];
        let used = self.state.save_dir();
        let places = PLACES.iter().zip(paths).map(|(&name, path)| {
            let found = archive::inventory(&path);
            let note = match found.files.first() {
                Some(newest) => {
                    let total = found.files.iter().map(|file| file.size).sum();
                    let slots = found.slots.len();
                    let ending = if slots == 1 { "y" } else { "ies" };
                    format!(
                        "{} files, {}. Last saved {}. {slots} save entr{ending}.",
                        found.files.len(),
                        size(total),
                        when(newest.modified)
                    )
                }
                None => "No save files here yet.".to_owned(),
            };
            let title = if path == used {
                format!("{name} (in use)")
            } else {
                name.to_owned()
            };
            Place {
                title: title.into(),
                note: note.into(),
            }
        });
        update(&self.pages.places, places.collect());
        let kept = archive::backups(&folders.backups());
        let rows = kept.iter().map(|kept| Backup {
            name: kept
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .as_ref()
                .into(),
            note: format!("{}, {}", when(kept.modified), size(kept.size)).into(),
        });
        update(&self.pages.backups, rows.collect());
        self.pages.archives = kept.into_iter().map(|kept| kept.path).collect();
    }

    pub fn back_up(&mut self) {
        if self.runner.is_some() {
            return;
        }
        let prefix = if self.state.shared() { "pengvin" } else { "private" };
        match archive::back_up(&self.state.save_dir(), prefix, &self.state.folders.backups()) {
            Ok(Some(made)) => {
                self.show_saves();
                let name = made.file_name().unwrap_or_default().to_string_lossy();
                self.message(&format!("Backup saved as {name}."), false);
            }
            Ok(None) => self.message("There are no save files to back up yet.", true),
            Err(error) => self.message(&format!("The backup failed. {error}"), true),
        }
    }

    pub fn verify(&self, index: usize) {
        if let Some(path) = self.pages.archives.get(index).cloned() {
            self.courier.work(move || {
                let result = archive::verify(&path);
                Some(Event::Verified(path, result))
            });
        }
    }

    pub(super) fn verified(&self, path: &Path, result: Result<usize, &'static str>) {
        let good = result.is_ok();
        let text = match result {
            Ok(count) => format!("{count} files verified"),
            Err(problem) => problem.to_owned(),
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        self.message(&format!("{name}: {text}."), !good);
        let index = self.pages.archives.iter().position(|known| known == path);
        if let Some((index, mut row)) =
            index.and_then(|index| Some((index, self.pages.backups.row_data(index)?)))
        {
            let note = row.note.split(" MB").next().unwrap_or_default();
            row.note = format!("{note} MB. {text}.").into();
            self.pages.backups.set_row_data(index, row);
        }
    }

    // Setup

    fn show_shaders(&self) {
        let running = self
            .runner
            .as_ref()
            .filter(|runner| matches!(runner.task, Task::Shaders { .. }));
        let log = running.map_or_else(
            || self.state.folders.logs().join(PREPARED),
            |runner| runner.log.clone(),
        );
        let (percent, note) = shader_stats(&tail(&log, 16_000));
        let ui = self.ui();
        ui.set_preparing(running.is_some());
        ui.set_prepared(percent as f32 / 100.0);
        let mut letters = note.chars();
        let first = letters.next().into_iter().flat_map(char::to_lowercase);
        let note: String = first.chain(letters).collect();
        ui.set_shader_note(format!("{}{note}.", if running.is_some() { "" } else { "Last time: " }).into());
    }

    pub fn show_reading(&self) {
        let (ui, reading) = (self.ui(), &self.reading);
        let mut parts = Vec::new();
        if let Some((used, total)) = reading.vram {
            parts.push(format!("VRAM {:.1} of {:.0} GB", used / 1024.0, total / 1024.0));
        }
        parts.extend(reading.temperature.map(|heat| format!("GPU {heat:.0} °C")));
        ui.set_reading(parts.join("   ").into());
        ui.set_gpu(reading.name.as_str().into());
        let driver = &reading.driver;
        ui.set_driver(if driver.is_empty() {
            "No driver".into()
        } else {
            format!("{driver} driver").into()
        });
        let rows = [
            ("Temperature", reading.temperature, " °C"),
            ("GPU load", reading.load, "%"),
            ("Power", reading.power, " W"),
        ];
        let rows = rows.map(|(name, value, unit)| Figure {
            name: name.into(),
            value: value.map_or_else(|| "—".into(), |value| format!("{value:.0}{unit}").into()),
        });
        update(&self.pages.readings, rows.to_vec());
        if self.page() == Page::Setup {
            let gauges = [
                gauge("GPU memory", reading.vram),
                gauge("System memory", system::memory()),
                gauge("Game drive", system::disk(&self.state.game)),
            ];
            update(&self.pages.gauges, gauges.to_vec());
        }
    }

    // Graphics components

    /// Ask PengVIn's setup how they are. It waits while something may be changing them.
    pub fn inspect(&self) {
        if cfg!(test) || self.page() != Page::Setup || self.runner.is_some() || self.updates.active() {
            return;
        }
        let versions = Versions::new(self.state.folders.clone());
        self.courier
            .work(move || versions.components().ok().map(Event::Inspected));
    }

    pub(super) fn inspected(&mut self, components: Vec<(Component, State)>) {
        self.components = components;
        self.show_parts();
    }

    fn show_parts(&self) {
        let updates = &self.updates;
        let rows = self.components.iter().map(|&(component, state)| {
            let busy = updates.active() && updates.stage.ends_with(component.title());
            let note = match state {
                _ if busy && updates.stopping => "Stopping…".to_owned(),
                _ if busy => updates.percent.map_or_else(
                    || "Updating…".to_owned(),
                    |percent| format!("Updating… {percent}%"),
                ),
                State::Unsupported => "PengVIn does not support this Linux kernel yet.".to_owned(),
                _ => {
                    let state_now = match state {
                        State::Current => "Up to date.",
                        State::Old => "Update required.",
                        _ => "Not installed.",
                    };
                    let what = match component {
                        Component::Nvk => "The graphics driver the game uses.",
                        Component::Nouveau => "Only needed after switching the GPU driver to Nouveau.",
                    };
                    format!("{state_now} {what}")
                }
            };
            Part {
                step: component.step().into(),
                name: component.title().into(),
                note: note.into(),
                action: match state {
                    State::Old => "Update",
                    State::Missing => "Install",
                    _ => "",
                }
                .into(),
                busy,
                stopping: updates.stopping,
                value: updates.percent.map_or(-1.0, |percent| percent as f32 / 100.0),
            }
        });
        update(&self.pages.parts, rows.collect());
    }

    // CPU priority

    fn priority_service(&self) -> Service {
        Service::new(&self.state.folders.system)
    }

    pub fn show_priority(&self) {
        let state = self.priority_service().state(&self.state.folders.core());
        let note = match state {
            Priority::On => "On. The game goes before other programs, and its memory stays out of swap.",
            Priority::Off => {
                "Puts the game before other programs and keeps its memory out of swap. PengVIn's service does this, \
                 and adding Overpass to it asks for your password."
            }
            Priority::Missing => "Comes with the separate PengVIn. Turn it on there first.",
        };
        self.ui().set_priority_note(note.into());
        self.ui().set_can_prioritize(state == Priority::Off);
    }

    pub(super) fn prioritize(&self) {
        self.ui().set_can_prioritize(false);
        let mut command = self.priority_service().turn_on(&self.state.folders.core());
        if cfg!(test) {
            return;
        }
        self.courier.work(move || {
            Some(Event::Prioritized(match command.output() {
                Ok(output) if output.status.success() => Ok(()),
                // The password dialog was closed.
                Ok(output) if output.status.code() == Some(126) => Err(None),
                Ok(output) => {
                    let text = String::from_utf8_lossy(&output.stderr);
                    let line = text.trim().lines().last().unwrap_or("It gave no reason.");
                    Err(Some(line.to_owned()))
                }
                Err(error) => Err(Some(error.to_string())),
            }))
        });
    }

    pub(super) fn prioritized(&self, result: Result<(), Option<String>>) {
        match result {
            Ok(()) => self.message("CPU priority is on from the next launch.", false),
            Err(Some(problem)) => self.message(&format!("CPU priority was not turned on. {problem}"), true),
            Err(None) => {}
        }
        self.show_priority();
    }

    pub(super) fn read(&mut self, title: &str, name: &str) {
        let path = self.state.folders.root.join(name);
        self.show_text(title, [path]);
    }

    pub(super) fn choose_game(&self) {
        if cfg!(test) {
            return;
        }
        let game = self.state.game.clone();
        self.courier.work(move || {
            let dialog = rfd::FileDialog::new()
                .set_title("Choose the game folder")
                .set_directory(game);
            dialog.pick_folder().map(Event::Chosen)
        });
    }
}

fn span(samples: &Samples) -> Option<(f64, f64)> {
    samples.summary.start.zip(samples.summary.end)
}

fn rates(samples: &Samples, empty: &'static str) -> Chart {
    let series = |name, accent, points: &sessions::Points| Series {
        name,
        accent,
        solid: accent,
        points: points.clone(),
    };
    let run = &samples.summary;
    let series = vec![
        series("Shown", false, &run.shown),
        series("Base", true, &run.base),
    ];
    Chart::new(" FPS", empty, series, span(samples))
}
