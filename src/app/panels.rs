//! Logs, the controls guide, release notes, profiles, the driver switch and questions.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use slint::{ComponentHandle, Model, SharedString};

use crate::logs::{bindings, tail};
use crate::options;
use crate::versions::short;

use super::window::{App, Change, Control, Panel};
use super::{Launcher, driver, names, news, system};

/// Bytes of a file to show.
const LIMIT: u64 = 200_000;

/// The files that the text panel shows.
#[derive(Default)]
pub struct Reader {
    pub files: Vec<PathBuf>,
    pub file: usize,
    pub text: String,
    columns: usize,
    /// The line of the text that each shown row belongs to.
    rows: Vec<usize>,
    /// The last line found.
    found: Option<usize>,
}

/// A question that must be answered before anything else.
#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    GoBack { separate: bool, commit: String },
    DeleteProfile(String),
}

/// The family that the system uses for text of equal width.
fn monospaced() -> &'static str {
    static FAMILY: LazyLock<String> = LazyLock::new(|| {
        let output = Command::new("fc-match")
            .args(["--format", "%{family[0]}", "monospace"])
            .output();
        let family = output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
        family
            .ok()
            .filter(|family| !family.is_empty())
            .unwrap_or_else(|| "Noto Sans Mono".to_owned())
    });
    &FAMILY
}

/// Break a line at spaces to fit, or anywhere in a longer word.
fn wrapped(line: &str, columns: usize) -> Vec<String> {
    let letters: Vec<char> = line.replace('\t', "    ").chars().collect();
    let mut rest = &letters[..];
    let mut rows = Vec::new();
    while columns > 0 && rest.len() > columns {
        let space = rest[..=columns]
            .iter()
            .rposition(|letter| *letter == ' ')
            .filter(|&at| at > 0);
        rows.push(rest[..space.unwrap_or(columns)].iter().collect());
        rest = &rest[space.map_or(columns, |at| at + 1)..];
    }
    rows.push(rest.iter().collect());
    rows
}

impl Launcher {
    /// The focus leaves the page, which is hidden while a panel is open.
    pub fn show_panel(&self, panel: Panel) {
        self.ui().set_panel(panel);
        self.window.invoke_rest();
    }

    pub fn close_panel(&self) {
        self.show_panel(Panel::None);
    }

    // Text

    pub fn show_text(&mut self, title: &str, files: impl IntoIterator<Item = PathBuf>) {
        let mut known = Vec::new();
        for path in files {
            if path.is_file() && !known.contains(&path) {
                known.push(path);
            }
        }
        let titles = known
            .iter()
            .map(|path| path.file_name().unwrap_or_default().to_string_lossy());
        self.ui().set_files(names(titles));
        self.ui().set_text_title(title.into());
        self.ui().set_mono(monospaced().into());
        self.reader.files = known;
        self.pick_file(0);
        self.show_panel(Panel::Text);
    }

    pub fn show_logs(&mut self) {
        let logs = self.state.folders.logs();
        let running = self.last_log.clone();
        let others = [
            "launcher.log",
            "check.log",
            "update.log",
            "prepare.log",
            "native-plan.txt",
            "native-bind.txt",
        ];
        let mut files = vec![
            running,
            logs.join(others[0]),
            self.state.folders.runs().join("last.log"),
        ];
        files.extend(others[1..].iter().map(|name| logs.join(name)));
        if files.iter().any(|path| path.is_file()) {
            self.show_text("Logs", files);
        } else {
            self.message("There are no logs yet.", false);
        }
    }

    pub fn pick_file(&mut self, index: usize) {
        self.reader.file = index;
        self.ui().set_file(index as i32);
        self.reload_text();
    }

    pub fn reload_text(&mut self) {
        let Some(path) = self.reader.files.get(self.reader.file) else {
            return;
        };
        let log = path.extension().is_some_and(|kind| kind == "log");
        let text = tail(path, LIMIT);
        self.reader.text = if text.is_empty() {
            "This file is empty.".to_owned()
        } else {
            text
        };
        self.reader.found = None;
        self.fill_text();
        // Logs open at their end.
        self.show_row(if log {
            self.reader.rows.len().saturating_sub(1)
        } else {
            0
        });
    }

    pub fn wrap_text(&mut self, columns: usize) {
        if columns != self.reader.columns {
            let shown = self
                .reader
                .rows
                .get(self.ui().get_line().max(0) as usize)
                .copied();
            self.reader.columns = columns;
            self.fill_text();
            let row = self.reader.rows.iter().rposition(|&line| Some(line) == shown);
            self.show_row(row.unwrap_or_default());
        }
    }

    fn fill_text(&mut self) {
        let mut rows = Vec::new();
        self.reader.rows.clear();
        for (index, line) in self.reader.text.lines().enumerate() {
            let parts = wrapped(line, self.reader.columns);
            self.reader.rows.extend(parts.iter().map(|_| index));
            rows.extend(parts);
        }
        self.ui().set_lines(names(rows));
        self.mark_found();
    }

    fn mark_found(&self) {
        let row = self
            .reader
            .found
            .and_then(|found| self.reader.rows.iter().position(|&line| line == found));
        self.ui().set_found(row.map_or(-1, |row| row as i32));
        if let Some(row) = row {
            self.show_row(row);
        }
    }

    fn show_row(&self, row: usize) {
        self.ui().set_line(row as i32);
        self.ui()
            .set_line_serial(self.ui().get_line_serial().wrapping_add(1));
    }

    /// Mark the next line with this text, and start again after the last one.
    pub fn find_text(&mut self, text: &str) {
        let text = text.to_lowercase();
        if text.is_empty() {
            return;
        }
        let lines = self.reader.text.lines().enumerate();
        let matches: Vec<_> = lines
            .filter(|(_, line)| line.to_lowercase().contains(&text))
            .map(|(index, _)| index)
            .collect();
        let next = matches
            .iter()
            .find(|&&line| self.reader.found.is_none_or(|found| line > found));
        self.reader.found = next.or(matches.first()).copied();
        if self.reader.found.is_none() {
            self.message("The text was not found in this file.", false);
        }
        self.mark_found();
    }

    pub fn copy_text(&self) {
        self.copy(&self.reader.text);
        self.message("The text was copied.", false);
    }

    pub fn open_text_folder(&self) {
        if let Some(folder) = self
            .reader
            .files
            .get(self.reader.file)
            .and_then(|path| path.parent())
        {
            self.open(folder);
        }
    }

    // Keyboard and mouse

    pub fn show_controls(&self) {
        self.filter_controls("");
        self.show_panel(Panel::Controls);
    }

    pub fn filter_controls(&self, search: &str) {
        let search = search.to_lowercase();
        let keys = tail(&self.state.folders.root.join("native/KEYBINDS.txt"), LIMIT);
        let (mut rows, mut section, mut count) = (Vec::new(), String::new(), 0);
        for binding in bindings(&keys) {
            let text = format!("{} {}", binding.input, binding.action).to_lowercase();
            if !search.split_whitespace().all(|word| text.contains(word)) {
                continue;
            }
            if binding.section != section {
                section.clone_from(&binding.section);
                let input = section.as_str().into();
                rows.push(Control {
                    heading: true,
                    input,
                    action: SharedString::new(),
                });
            }
            count += 1;
            rows.push(Control {
                heading: false,
                input: binding.input.into(),
                action: binding.action.into(),
            });
        }
        self.ui().set_controls(super::list(rows));
        let text = if count > 0 {
            format!("{count} controls")
        } else {
            "Nothing matches. Try another word.".into()
        };
        self.ui().set_controls_count(text.into());
    }

    // What changed

    pub fn show_news(&self) {
        let mut rows = Vec::new();
        let mut add = |heading, strong, text: &str| {
            rows.push(Change {
                heading,
                strong,
                text: text.into(),
            })
        };
        for (used, release) in news::news(&self.versions) {
            let date = release.date.as_deref().unwrap_or_default();
            add(true, false, &format!("{}   {date}", short(&release.commit)));
            add(false, true, if used { "In use" } else { "Not installed" });
            let changes = release.changes.unwrap_or_default();
            changes.iter().for_each(|change| add(false, false, change));
            if changes.is_empty() {
                add(false, false, "No notes for this version.");
            }
        }
        if rows.is_empty() {
            let text = "There are no notes yet. Check for updates first.".into();
            rows.push(Change {
                heading: false,
                strong: false,
                text,
            });
        }
        self.ui().set_changes(super::list(rows));
        self.show_panel(Panel::Changes);
    }

    // Graphics profiles

    pub fn show_profiles(&mut self) {
        self.fill_profiles("");
        self.show_panel(Panel::Profiles);
    }

    fn fill_profiles(&mut self, name: &str) {
        let mut known: Vec<String> = self.state.settings.profiles.keys().cloned().collect();
        known.sort_by_key(|name| name.to_lowercase());
        let index = known.iter().position(|known| known == name).unwrap_or(0);
        self.ui().set_profiles(names(&known));
        self.pick_profile(if known.is_empty() { -1 } else { index as i32 });
    }

    /// The name of the marked profile.
    fn profile(&self) -> Option<String> {
        let index = usize::try_from(self.ui().get_profile()).ok()?;
        Some(self.ui().get_profiles().row_data(index)?.into())
    }

    pub fn pick_profile(&self, index: i32) {
        self.ui().set_profile(index);
        let values = self
            .profile()
            .and_then(|name| self.state.settings.profiles.get(&name));
        let text = match values {
            None => "No profiles yet. Save the current settings to make the first one.".to_owned(),
            Some(values) => {
                let now = self.state.snapshot();
                let mut after = self.state.base.clone();
                after.retain(|key, _| now.contains_key(key));
                after.extend(values.clone());
                let changes = options::entries().filter_map(|entry| {
                    let name = |values: &options::Options| {
                        values
                            .get(entry.key)
                            .and_then(|value| entry.label(value))
                            .unwrap_or("Default")
                    };
                    let differs = now.get(entry.key) != after.get(entry.key);
                    differs.then(|| format!("{}: {} → {}", entry.title, name(&now), name(&after)))
                });
                let changes: Vec<_> = changes.collect();
                let preset = self.state.preset.title();
                if changes.is_empty() {
                    "This profile matches the current settings.".to_owned()
                } else {
                    format!(
                        "Using this profile changes the {preset} preset:\n\n{}",
                        changes.join("\n")
                    )
                }
            }
        };
        self.ui().set_profile_changes(text.into());
    }

    pub fn save_profile(&mut self, name: &str) -> bool {
        let name: String = name.trim().chars().take(40).collect();
        let name = name.trim_end();
        let mut known = self.state.settings.profiles.keys();
        if name.is_empty() {
            return false;
        }
        if known.any(|known| known.to_lowercase() == name.to_lowercase()) {
            self.message(&format!("“{name}” already exists. Choose another name."), true);
            return false;
        }
        let values = self.state.snapshot();
        self.state.settings.profiles.insert(name.to_owned(), values);
        self.message(&format!("Saved the profile “{name}”."), false);
        self.store();
        self.fill_profiles(name);
        true
    }

    pub fn use_profile(&mut self) {
        let Some(name) = self.profile() else { return };
        if self.runner.is_some() {
            return;
        }
        if let Some(values) = self.state.settings.profiles.get(&name).cloned() {
            self.state.replace_overrides(values);
            self.message(&format!("Now using the profile “{name}”."), false);
            self.store();
            self.close_panel();
        }
    }

    pub fn ask_delete_profile(&mut self) {
        if let Some(name) = self.profile() {
            let title = format!("Delete “{name}”?");
            self.ask(
                Question::DeleteProfile(name),
                &title,
                "This cannot be undone.",
                "Delete",
            );
        }
    }

    // The driver switch

    pub fn show_driver(&mut self) {
        let current = system::driver(self.state.card.as_deref());
        let pending = driver::pending();
        self.drivers = driver::choices(&current, pending);
        let title = system::driver_title(&current);
        let title = if title.is_empty() {
            "none found".to_owned()
        } else {
            title
        };
        let ui = self.ui();
        ui.set_driver_active(title.into());
        ui.set_driver_pending(pending);
        ui.set_driver_problem("".into());
        let advice = if pending {
            "A driver switch is waiting to be kept or undone."
        } else {
            "After switching to Nouveau, sign back in within three minutes to keep it."
        };
        ui.set_driver_advice(advice.into());
        ui.set_driver_choices(names(self.drivers.iter().map(|(name, _)| *name)));
        self.show_panel(Panel::Driver);
    }

    pub fn switch_driver(&self, index: usize) {
        let Some((_, target)) = self.drivers.get(index) else {
            return;
        };
        let started = if self.runner.is_some() {
            Err("Close the game or wait for the current task to finish.".to_owned())
        } else {
            driver::terminal(&self.state.folders, target).and_then(|mut command| {
                std::fs::create_dir_all(self.state.folders.local()).map_err(|error| error.to_string())?;
                let opened = command
                    .spawn()
                    .map_err(|error| format!("Could not open the terminal. {error}"));
                let mut child = opened?;
                self.courier.work(move || child.wait().ok().and(None));
                Ok(())
            })
        };
        match started {
            Ok(()) => {
                self.message("The driver switch continues in the terminal.", false);
                self.close_panel();
            }
            Err(error) => self.ui().set_driver_problem(error.into()),
        }
    }

    // Questions

    fn ask(&mut self, question: Question, title: &str, text: &str, accept: &str) {
        self.question = Some(question);
        self.window.invoke_rest();
        let ui = self.ui();
        ui.set_question(title.into());
        ui.set_question_text(text.into());
        ui.set_question_accept(accept.into());
    }

    pub fn ask_go_back(&mut self, separate: bool) {
        let info = if separate {
            self.versions.original().back()
        } else {
            news::back(&self.versions)
        };
        let Some(info) = info else { return };
        let commit = info.release.commit;
        let (which, settings, other) = if separate {
            ("the separate PengVIn", "settings", "Overpass")
        } else {
            ("Overpass", "preset files", "The separate PengVIn")
        };
        let title = format!("Go back to PengVIn {} in {which}?", short(&commit));
        let mut text = format!(
            "Its program, graphics driver and {settings} return as they were. Your saves stay as they are, and a \
             backup is made first. {other} does not change.\n\nThe newer version will not install by itself again, \
             and you can return to it in Setup."
        );
        if separate {
            text += "\n\nClose the separate PengVIn before you continue.";
        }
        self.ask(Question::GoBack { separate, commit }, &title, &text, "Go back");
    }

    pub fn answer(&mut self, yes: bool) {
        self.ui().set_question("".into());
        self.window.invoke_rest();
        match self.question.take().filter(|_| yes) {
            Some(Question::GoBack { separate, commit }) => {
                let command = if separate { "original-revert" } else { "revert" };
                self.start_update(&[command, &commit]);
            }
            Some(Question::DeleteProfile(name)) => {
                self.state.settings.profiles.shift_remove(&name);
                self.store();
                self.fill_profiles("");
            }
            None => {}
        }
    }

    pub fn copy(&self, text: &str) {
        self.window.invoke_copy(text.into());
    }

    /// Open a file or folder with the player's own programs.
    pub fn open(&self, path: &Path) {
        let problem = format!("Could not open {}", path.display());
        if !path.exists() {
            self.message(&problem, true);
            return;
        }
        if cfg!(test) {
            return;
        }
        let mut command = Command::new("xdg-open");
        command.arg(path);
        self.courier.work(move || {
            let opened = command.status().is_ok_and(|status| status.success());
            (!opened).then_some(super::running::Event::Told(problem, true))
        });
    }

    pub fn ui(&self) -> App<'_> {
        self.window.global::<App>()
    }
}

#[cfg(test)]
mod tests {
    use super::wrapped;

    #[test]
    fn long_lines_are_wrapped() {
        assert_eq!(wrapped("one two three", 7), ["one two", "three"]);
        assert_eq!(wrapped("abcdefgh", 3), ["abc", "def", "gh"]);
        assert_eq!(wrapped("", 7), [""]);
        assert_eq!(wrapped("any length", 0), ["any length"]);
    }
}
