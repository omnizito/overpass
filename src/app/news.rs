//! The state of PengVIn's versions in words.

use serde_json::{Map, Value};

use crate::versions::{Info, Release, Versions, short, text};

use super::text::{date, moment};

/// A version, its state in a sentence, and whether that is a problem.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub name: String,
    pub text: String,
    pub problem: bool,
}

impl Line {
    fn new(name: &str, text: impl Into<String>, problem: bool) -> Self {
        Self {
            name: name.to_owned(),
            text: text.into(),
            problem,
        }
    }
}

/// What the update command is doing, for `describe`.
#[derive(Clone, Copy, Default)]
pub struct Doing<'a> {
    pub active: bool,
    pub stopping: bool,
    pub waiting: bool,
    pub stage: &'a str,
    pub percent: Option<u64>,
}

fn when(state: &Map<String, Value>, key: &str) -> String {
    text(state, key)
        .and_then(moment)
        .map(|time| date(&time, " at "))
        .unwrap_or_default()
}

fn object(state: &Map<String, Value>, key: &str) -> Map<String, Value> {
    state
        .get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// The version that Go back would bring.
pub fn back(versions: &Versions) -> Option<Info> {
    let newer = versions.newer();
    let is_newer = |info: &Info| newer.iter().any(|release| release.commit == info.release.commit);
    versions.earlier().into_iter().find(|info| !is_newer(info))
}

/// What is available, then what the last update brought. True marks what is in use.
pub fn news(versions: &Versions) -> Vec<(bool, Release)> {
    let (event, current) = (object(&versions.state(), "event"), versions.current());
    let mut releases = versions.releases();
    let count = versions.newer().len();
    let position = |commit: &str| releases.iter().position(|release| release.commit == commit);
    let before = text(&event, "from").and_then(position);
    let updated = text(&event, "kind") == Some("updated") && text(&event, "to") == Some(&current);
    let end = match before {
        _ if !versions.released() => count,
        Some(before) if updated => before.max(count),
        _ => (count + 1).min(releases.len()),
    };
    releases.truncate(end);
    releases
        .into_iter()
        .enumerate()
        .map(|(index, release)| (index >= count, release))
        .collect()
}

const INTERRUPTED: &str = "An update was interrupted. Check for updates to restore the previous version.";

/// The version in use.
pub fn describe(versions: &Versions, doing: Doing) -> Line {
    let (state, current) = (versions.state(), versions.current());
    let name = format!("PengVIn {}", short(&current));
    let line = |text: String, problem| Line::new(name.trim(), text, problem);
    if doing.active {
        let done = doing
            .percent
            .map(|percent| format!(" {percent}%"))
            .unwrap_or_default();
        let stage = format!("{}{done}", doing.stage);
        return line(
            if doing.stopping {
                "Stopping the update…".to_owned()
            } else {
                stage
            },
            false,
        );
    }
    if text(&state, "unfinished").is_some() {
        return line(INTERRUPTED.to_owned(), true);
    }
    if doing.waiting {
        return line("The update continues after the game or task.".to_owned(), false);
    }
    let available = versions.available();
    if let Some(release) = &available
        && text(&object(&state, "failed"), "commit") == Some(&release.commit)
    {
        let new = short(&release.commit);
        return line(
            format!("The update to {new} failed. You are still on the version that works."),
            true,
        );
    }
    if let Some(error) = text(&object(&state, "error"), "text") {
        return line(error.to_owned(), true);
    }
    if let Some(release) = &available {
        let new = short(&release.commit);
        let left = text(&state, "skipped") == Some(&release.commit);
        let left =
            left.then(|| format!("You went back from a newer version. {new} will not install by itself."));
        return line(
            left.unwrap_or_else(|| format!("Version {new} is available.")),
            false,
        );
    }
    if text(&state, "checked").is_none() {
        return line("Not checked for updates yet.".to_owned(), false);
    }
    if !versions.released() {
        let text = "This is not one of PengVIn’s releases, so it cannot update automatically.";
        return line(text.to_owned(), false);
    }
    let event = object(&state, "event");
    if text(&event, "kind") == Some("updated") && text(&event, "to") == Some(&current) {
        return line(
            format!("Updated on {}. This is the newest version.", when(&event, "when")),
            false,
        );
    }
    line(
        format!("Up to date. Checked on {}.", when(&state, "checked")),
        false,
    )
}

/// The same for the separately installed PengVIn.
pub fn describe_original(versions: &Versions) -> Line {
    let original = versions.original();
    let state = original.state();
    let Some(current) = original.current() else {
        return Line::new("Separate PengVIn", "It is not installed.", false);
    };
    let name = format!("Separate PengVIn {}", short(&current));
    let line = |text: String, problem| Line::new(&name, text, problem);
    if text(&state, "unfinished").is_some() {
        return line(INTERRUPTED.to_owned(), true);
    }
    if text(&state, "preparing") == Some(&current) {
        let text = "Its graphics driver is not ready yet. Update now finishes that.";
        return line(text.to_owned(), true);
    }
    if let Some(target) = original.behind() {
        let (new, failed) = (short(&target), object(&state, "failed"));
        if text(&failed, "commit") == Some(&target) {
            let reason = text(&failed, "text").unwrap_or_default();
            return line(format!("{reason} It keeps the version that works."), true);
        }
        if text(&state, "skipped") == Some(&target) {
            return line(
                format!("You went back in this one. {new} will not install by itself."),
                false,
            );
        }
        return line(
            format!("Will change to {new}, which already works in Overpass."),
            false,
        );
    }
    let text = if current == versions.current() {
        "The same version as Overpass."
    } else if versions.available().is_some() {
        "Follows once Overpass has the newest version."
    } else {
        "Newer than the version in Overpass."
    };
    line(text.to_owned(), false)
}

/// What changed between two records of the last updates, or an empty text.
pub fn changed(before: &[Value; 2], after: &[Value; 2]) -> String {
    let part = |index: usize, updated: &str, reverted: &str, end: &str| {
        let event = after[index]
            .as_object()
            .filter(|_| before[index] != after[index])?;
        let verb = if text(event, "kind") == Some("updated") {
            updated
        } else {
            reverted
        };
        Some(format!("{verb} {}.{end}", short(text(event, "to")?)))
    };
    let ours = part(0, "Updated to PengVIn", "Went back to PengVIn", "");
    let (updated, reverted) = (
        "The separate PengVIn was updated to",
        "The separate PengVIn went back to",
    );
    let other = part(1, updated, reverted, " Reopen it if it is open.");
    [ours, other].into_iter().flatten().collect::<Vec<_>>().join(" ")
}

/// The last change of version here and in the separate PengVIn.
pub fn events(versions: &Versions) -> [Value; 2] {
    [versions.state(), versions.original().state()].map(|mut state| state.remove("event").unwrap_or_default())
}
