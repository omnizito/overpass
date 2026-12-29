//! Real game frames in the run logs, without low-draw menus.

use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};

use chrono::DateTime;

use crate::folders::Folders;
use crate::logs::pattern;

const MIN_DRAWS: i64 = 1000;

/// Samples are (epoch seconds, value) pairs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub base: Vec<(f64, f64)>,
    pub shown: Vec<(f64, f64)>,
    /// Free video memory in MiB.
    pub headroom: Vec<u32>,
    pub texture_changes: usize,
}

struct Frame {
    time: f64,
    number: i64,
    draws: i64,
}

fn stamp(line: &str) -> Option<f64> {
    let time = DateTime::parse_from_rfc3339(line.split_whitespace().next()?).ok()?;
    Some(time.timestamp_micros() as f64 / 1e6)
}

impl Summary {
    pub fn read(path: &Path) -> io::Result<Self> {
        let mut reader = BufReader::new(File::open(path)?);
        let mut lines = Lines::default();
        let mut bytes = Vec::new();
        while reader.read_until(b'\n', &mut bytes)? > 0 {
            // Progress messages replace themselves with a carriage return.
            String::from_utf8_lossy(&bytes)
                .split('\r')
                .for_each(|line| lines.add(line));
            bytes.clear();
        }
        Ok(lines.summary)
    }
}

/// Reads a log line by line.
#[derive(Default)]
struct Lines {
    summary: Summary,
    last: Option<Frame>,
    shown: Option<f64>,
}

impl Lines {
    fn add(&mut self, line: &str) {
        let now = stamp(line);
        if now.is_some() {
            self.summary.start = self.summary.start.or(now);
            self.summary.end = now;
        }
        if let Some(found) = pattern!(r"card memory order: .*? free_mb=([0-9]+)\b").captures(line) {
            self.summary.headroom.extend(found[1].parse::<u32>());
        } else if line.contains("RTX8 texture limit changed") {
            self.summary.texture_changes += 1;
        } else if let Some(now) = now {
            self.add_frames(now, line);
        }
    }

    fn add_frames(&mut self, now: f64, line: &str) {
        if let Some(found) = pattern!(r"last 5 s of paced presents.*? presents=([0-9]+)").captures(line) {
            let gap = self.shown.map_or(0.0, |before| now - before);
            // Longer gaps are menus or loading, where the counters pause.
            if gap > 3.0 && gap < 8.0 {
                let presents: f64 = found[1].parse().unwrap_or_default();
                self.summary.shown.push((now, presents / gap));
            }
            self.shown = Some(now);
        } else if let Some(found) =
            pattern!(r"d3d12x PresentX frame=([0-9]+) .*?presented=true draws=([0-9]+)").captures(line)
        {
            let (Ok(number), Ok(draws)) = (found[1].parse(), found[2].parse()) else {
                return;
            };
            if let Some(last) = &self.last {
                let (time, count) = (now - last.time, number - last.number);
                if time > 0.0 && count > 0 && draws - last.draws >= MIN_DRAWS * count {
                    self.summary.base.push((now, count as f64 / time));
                }
            }
            self.last = Some(Frame {
                time: now,
                number,
                draws,
            });
        }
    }
}

pub fn median(values: impl IntoIterator<Item = f64>) -> Option<f64> {
    let mut values: Vec<f64> = values.into_iter().collect();
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    match values.len() {
        0 => None,
        count if count.is_multiple_of(2) => Some((values[middle - 1] + values[middle]) / 2.0),
        _ => Some(values[middle]),
    }
}

fn describe(run: &Summary) -> String {
    let mut lines = Vec::new();
    let rates = || run.base.iter().map(|&(_, fps)| fps);
    match median(rates()) {
        Some(middle) => lines.push(format!(
            "  {} high-draw windows, median {middle:.1} FPS, range {:.1}–{:.1}",
            run.base.len(),
            rates().fold(f64::INFINITY, f64::min),
            rates().fold(0.0, f64::max),
        )),
        None => lines.push("  No qualifying frame windows yet.".to_owned()),
    }
    if let Some(middle) = median(run.shown.iter().map(|&(_, fps)| fps)) {
        lines.push(format!("  Shown with frame generation, median {middle:.1} FPS"));
    }
    if let (Some(middle), Some(lowest)) = (
        median(run.headroom.iter().map(|&free| f64::from(free))),
        run.headroom.iter().min(),
    ) {
        let low = run.headroom.iter().filter(|&&free| free < 512).count();
        lines.push(format!(
            "  VRAM headroom, median {middle:.0} MiB, minimum {lowest} MiB, {low}/{} samples below 512 MiB",
            run.headroom.len(),
        ));
    }
    lines.push(format!("  {} texture limit changes", run.texture_changes));
    lines.join("\n")
}

/// Print the summaries of these logs, or of the last run.
pub fn print(folders: &Folders, mut logs: Vec<PathBuf>) -> Result<(), String> {
    if logs.is_empty() {
        logs.extend(Some(folders.runs().join("last.log")).filter(|path| path.is_file()));
    }
    if logs.is_empty() {
        return Err("No runs recorded yet.".to_owned());
    }
    for path in logs {
        let run = Summary::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        println!(
            "{}\n{}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            describe(&run)
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summarize<S: AsRef<str>>(lines: &[S]) -> Summary {
        let mut reader = Lines::default();
        lines.iter().for_each(|line| reader.add(line.as_ref()));
        reader.summary
    }

    fn present(second: u32, frame: u32, draws: u32) -> String {
        format!(
            "2026-12-28T00:00:{second:02}Z d3d12x PresentX frame={frame} planes=2 presented=true draws={draws}"
        )
    }

    fn paced(second: u32, count: u32) -> String {
        format!("2026-12-28T00:00:{second:02}Z last 5 s of paced presents: x presents={count}")
    }

    fn values(samples: &[(f64, f64)]) -> Vec<f64> {
        samples.iter().map(|&(_, value)| value).collect()
    }

    #[test]
    fn headroom_skips_unrelated_free_memory() {
        let run = summarize(&[
            "host: free_mb=1288",
            "card memory order: waiting free_mb=343 headroom_mb=127",
            "card memory order: waiting free_mb=0 headroom_mb=127",
            "RTX8 texture limit changed",
        ]);
        assert_eq!((run.headroom, run.texture_changes), (vec![343, 0], 1));
    }

    #[test]
    fn base_skips_menus_and_counter_resets() {
        let run = summarize(&[
            present(1, 500, 30000),
            present(21, 1000, 900000),
            present(31, 1600, 900100),
            present(32, 1, 1),
        ]);
        let start = run.start.unwrap();
        assert_eq!(values(&run.base), [25.0]);
        assert_eq!((run.base[0].0 - start, run.end.unwrap() - start), (20.0, 31.0));
    }

    #[test]
    fn shown_skips_long_gaps() {
        assert_eq!(
            values(&summarize(&[paced(0, 300), paced(5, 325), paced(30, 100)]).shown),
            [65.0]
        );
    }

    #[test]
    fn no_samples() {
        assert_eq!(summarize(&["truncated log", ""]), Summary::default());
    }

    #[test]
    fn medians() {
        assert_eq!(median([]), None);
        assert_eq!(median([3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(median([4.0, 1.0, 2.0, 3.0]), Some(2.5));
    }
}
