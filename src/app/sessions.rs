//! Recorded game sessions: run reports, frame samples and the matching sensor log.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

use chrono::{DateTime, Local, NaiveDateTime, Utc};
use serde_json::Value;

use crate::logs::{dlss_fg_fault, generated_frames, tail};
use crate::options;
use crate::report::{Summary, median};
use crate::telemetry::{self, Table};

use super::text::{capitalized, clock, date, moment};

/// Columns of the sensor log that the charts show.
pub const SENSORS: [&str; 4] = ["cpu_c", "gpu_c", "cpu_mhz_mean", "gpu_mhz"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub path: PathBuf,
    pub start: Option<DateTime<Local>>,
    pub end: Option<DateTime<Local>>,
    pub outcome: String,
    pub failed: bool,
    /// NVIDIA's error numbers.
    pub codes: BTreeSet<u64>,
    pub config: String,
    pub commit: String,
}

fn named_start(path: &Path, length: usize) -> Option<DateTime<Utc>> {
    let name = path.file_stem()?.to_str()?.get(..length)?;
    Some(
        NaiveDateTime::parse_from_str(name, "%Y%m%d-%H%M%S")
            .ok()?
            .and_utc(),
    )
}

/// The display settings of a run in one line.
fn configuration(display: &Value) -> String {
    let name = |key: &str| {
        let value = match &display[key] {
            Value::String(text) => text.to_lowercase(),
            Value::Null => String::new(),
            other => other.to_string(),
        };
        let label = options::find(&format!("display.{key}")).and_then(|entry| entry.label(&value));
        label.map(str::to_owned).unwrap_or(value)
    };
    let mut upscaler = name("upscaler").replace("NVIDIA ", "").replace("AMD ", "");
    if !upscaler.is_empty() {
        upscaler = format!("{upscaler} {}", name("upscaler_quality"));
    }
    let generation = match name("frame_generation").as_str() {
        "" => String::new(),
        "Off" => "frame generation off".to_owned(),
        mode => format!("frame generation {mode} {}", name("frame_generation_frames")),
    };
    let parts = [name("output"), upscaler, generation];
    parts
        .iter()
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

impl Session {
    pub fn read(path: PathBuf) -> Self {
        // Runs that never wrote a report still have their UTC start in the name.
        let start = named_start(&path, 15).map(|start| start.with_timezone(&Local));
        let mut found = Self {
            start,
            outcome: "No report".to_owned(),
            ..Self::default()
        };
        let report = tail(&path.with_extension("json"), 2_000_000);
        found.path = path;
        let Ok(report @ Value::Object(_)) = serde_json::from_str(&report) else {
            return found;
        };
        let text = |key: &str| report[key].as_str().unwrap_or_default();
        found.start = moment(text("started")).or(found.start);
        found.end = moment(text("ended"));
        let codes = report["xids"].as_array().into_iter().flatten();
        found.codes = codes.filter_map(|code| code["number"].as_u64()).collect();
        let outcome = Some(text("outcome"))
            .filter(|text| !text.is_empty())
            .unwrap_or("unknown");
        found.failed = !found.codes.is_empty() || !["exited", "unknown"].contains(&outcome);
        found.outcome = match outcome {
            "exited" => "Closed normally".to_owned(),
            "device_lost" => "GPU connection lost".to_owned(),
            other => capitalized(&other.replace('_', " ")),
        };
        if !found.codes.is_empty() {
            let codes: Vec<_> = found.codes.iter().map(u64::to_string).collect();
            found.outcome += &format!(" (Xid {})", codes.join(", "));
        }
        text("commit").clone_into(&mut found.commit);
        found.config = configuration(&report["settings"]["display"]);
        found
    }

    pub fn seconds(&self) -> Option<f64> {
        Some((self.end? - self.start?).num_milliseconds() as f64 / 1000.0)
    }

    pub fn when(&self) -> String {
        let name = || {
            self.path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        self.start.map_or_else(name, |start| date(&start, ", "))
    }

    /// Its length, and what went wrong.
    pub fn note(&self) -> (String, bool) {
        let problem = match self.codes.first() {
            Some(code) => format!("Xid {code}"),
            None if self.failed => self.outcome.clone(),
            None => String::new(),
        };
        let parts = [self.seconds().map(clock).unwrap_or_default(), problem.clone()];
        let parts: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        let note = if parts.is_empty() {
            "No report".to_owned()
        } else {
            parts.join(", ")
        };
        (note, !problem.is_empty())
    }
}

/// Newest first. Run names start with their UTC date and time.
pub fn sessions(folder: &Path) -> Vec<Session> {
    let entries = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path());
    let mut paths: Vec<_> = entries
        .filter(|path| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("20")
                && name.get(8..9) == Some("-")
                && name.ends_with(".log")
                && !name.ends_with(".kernel.log")
        })
        .collect();
    paths.sort_by(|a, b| b.cmp(a));
    paths.into_iter().map(Session::read).collect()
}

/// (epoch seconds, value) pairs.
pub type Points = Vec<(f64, f64)>;

/// What the logs of a session say. Reading them takes a moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Samples {
    pub path: PathBuf,
    pub stamp: Option<SystemTime>,
    pub summary: Summary,
    pub generated: Option<u64>,
    pub dlss_fault: bool,
    pub sensors: HashMap<&'static str, Points>,
    /// The log could not be read.
    pub error: bool,
}

fn stamp(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

impl Samples {
    fn read(path: &Path, telemetry: &Path) -> Self {
        let mut found = Self {
            path: path.to_owned(),
            stamp: stamp(path),
            ..Self::default()
        };
        match Summary::read(path) {
            Ok(summary) => found.summary = summary,
            Err(_) => found.error = true,
        }
        found.generated = generated_frames(path);
        found.dlss_fault = dlss_fg_fault(&tail(path, 131_072));
        let log = found.summary.start.and_then(|start| sensor_log(start, telemetry));
        found.sensors = log.map(|log| read_sensors(&log)).unwrap_or_default();
        found
    }

    pub fn base(&self) -> Vec<f64> {
        self.summary.base.iter().map(|&(_, fps)| fps).collect()
    }

    pub fn shown(&self) -> Vec<f64> {
        self.summary.shown.iter().map(|&(_, fps)| fps).collect()
    }
}

fn lowest(values: &[f64]) -> Option<f64> {
    values.iter().copied().reduce(f64::min)
}

/// The figures of a session, in the order of `FIGURES`.
pub fn figures(samples: Option<&Samples>) -> [String; 4] {
    let rate = |value: Option<f64>| value.map(|value| format!("{value:.1}"));
    let Some(samples) = samples else {
        return [const { String::new() }; 4].map(|_| "—".to_owned());
    };
    let (base, shown) = (samples.base(), samples.shown());
    [
        rate(median(base.iter().copied())),
        rate(lowest(&base)),
        rate(median(shown)),
        samples
            .summary
            .headroom
            .iter()
            .min()
            .map(|free| format!("{free} MB")),
    ]
    .map(|figure| figure.unwrap_or_else(|| "—".to_owned()))
}

pub const FIGURES: [&str; 4] = [
    "Median base FPS",
    "Lowest base FPS",
    "Median shown FPS",
    "Lowest free VRAM",
];

/// Differences in base frame rate, this session minus the other.
pub fn compared(this: &Samples, other: &Samples) -> String {
    let (a, b) = (this.base(), other.base());
    let difference = |of: fn(&[f64]) -> Option<f64>| Some(of(&a)? - of(&b)?);
    match (
        difference(|rates| median(rates.iter().copied())),
        difference(lowest),
    ) {
        (Some(middle), Some(low)) => format!("Median {middle:+.1} FPS, lowest {low:+.1} FPS"),
        _ => "One of these sessions has no frame samples.".to_owned(),
    }
}

/// Find the sensor log that covers a session. It starts moments before the game does.
fn sensor_log(start: f64, folder: &Path) -> Option<PathBuf> {
    let logs = telemetry::logs(folder).into_iter().rev();
    let mut begun = logs
        .filter(|path| named_start(path, 15).is_some_and(|began| began.timestamp() as f64 <= start + 5.0));
    begun
        .next()
        .filter(|path| last_time(path).is_some_and(|last| last >= start))
}

fn last_time(path: &Path) -> Option<f64> {
    let text = tail(path, 4096);
    Some(moment(text.trim().lines().last()?.split(',').next()?)?.timestamp() as f64)
}

fn read_sensors(path: &Path) -> HashMap<&'static str, Points> {
    let mut found: HashMap<_, Points> = HashMap::new();
    let Ok(table) = Table::read(path) else {
        return found;
    };
    for row in table.rows() {
        let Some(time) = moment(row.text("time")) else {
            continue;
        };
        for column in SENSORS {
            if let Some(value) = row.number(column) {
                found
                    .entry(column)
                    .or_default()
                    .push((time.timestamp() as f64, value));
            }
        }
    }
    found
}

/// The session list, with samples read in the background and kept.
#[derive(Default)]
pub struct History {
    pub items: Vec<Session>,
    cache: HashMap<PathBuf, Rc<Samples>>,
    pending: HashSet<PathBuf>,
}

impl History {
    pub fn latest(&self) -> Option<&Session> {
        self.items.first()
    }

    /// The samples if they are current.
    pub fn known(&self, path: &Path) -> Option<Rc<Samples>> {
        let known = self.cache.get(path)?;
        (known.error || known.stamp == stamp(path)).then(|| Rc::clone(known))
    }

    /// The work that brings these samples, unless they are known or on the way.
    pub fn request(
        &mut self,
        path: &Path,
        telemetry: PathBuf,
    ) -> Option<impl FnOnce() -> Samples + Send + 'static> {
        if self.known(path).is_some() || !self.pending.insert(path.to_owned()) {
            return None;
        }
        let path = path.to_owned();
        Some(move || Samples::read(&path, &telemetry))
    }

    /// Whether samples are on their way.
    pub fn reading(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn keep(&mut self, samples: Samples) {
        self.pending.remove(&samples.path);
        self.cache.insert(samples.path.clone(), Rc::new(samples));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn session_report() {
        let folder = tempfile::tempdir().unwrap();
        let log = folder.path().join("20261228-200840-77124.log");
        fs::write(&log, "").unwrap();
        let found = Session::read(log.clone());
        assert_eq!(
            (found.outcome.as_str(), found.start.is_some()),
            ("No report", true)
        );
        assert_eq!(found.note(), ("No report".to_owned(), false));
        let report = json!({
            "started": "2026-12-28T20:08:40+0000",
            "ended": "2026-12-28T21:01:04+0000",
            "outcome": "device_lost",
            "xids": [{"number": 109}],
            "settings": {"display": {"output": "1920x1080", "frame_generation": "fsr", "frame_generation_frames": 2}},
        });
        fs::write(log.with_extension("json"), report.to_string()).unwrap();
        fs::write(log.with_extension("kernel.log"), "").unwrap();
        let found = sessions(folder.path());
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].failed, found[0].seconds()), (true, Some(3144.0)));
        assert_eq!(found[0].outcome, "GPU connection lost (Xid 109)");
        assert_eq!(found[0].config, "1920 × 1080, frame generation FSR 2×");
        assert_eq!(found[0].note(), ("52 min, Xid 109".to_owned(), true));
    }

    #[test]
    fn sensor_log_of_a_session() {
        let folder = tempfile::tempdir().unwrap();
        let header = "time,cpu_c,gpu_c,cpu_mhz_mean,gpu_mhz\n";
        let write = |name: &str, row: &str| {
            let path = folder.path().join(name);
            fs::write(&path, format!("{header}{row}\n")).unwrap();
            path
        };
        let early = write("20261229-000000.csv", "2026-12-29T00:10:00Z,70,60,3000,2000");
        let late = write("20261229-020000.csv", "2026-12-29T02:30:00Z,90,,1800,2535");
        let at = |time: &str| moment(&format!("2026-12-29T{time}+0000")).unwrap().timestamp() as f64;
        assert_eq!(sensor_log(at("00:00:01"), folder.path()), Some(early));
        assert_eq!(sensor_log(at("02:00:03"), folder.path()), Some(late.clone()));
        assert_eq!(sensor_log(at("01:00:00"), folder.path()), None);
        let sensors = read_sensors(&late);
        assert_eq!(sensors["cpu_c"], [(at("02:30:00"), 90.0)]);
        assert!(!sensors.contains_key("gpu_c"));
    }
}
