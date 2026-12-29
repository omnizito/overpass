//! Session sensor log: a CSV row every 2 s while the game runs, and a summary of each minute.

use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use chrono::Utc;

use crate::folders::Folders;

const CPU: &str = "/sys/devices/system/cpu";
const PERIOD: Duration = Duration::from_secs(2);
const KEEP: usize = 30;
/// Throttle and stall columns are cumulative since boot, so differences between rows are what matter.
/// A stall is time in which some program had to wait for memory or for a free CPU.
const CPU_FIELDS: [&str; 10] = [
    "cpu_c",
    "cpu_mhz_mean",
    "cpu_mhz_max",
    "cpu_busy",
    "cpu_throttle_ms",
    "cpu_core_throttle_ms",
    "ram_free_mb",
    "swap_mb",
    "ram_stall_ms",
    "cpu_stall_ms",
];
/// Columns and what nvidia-smi calls them.
/// NVIDIA's cumulative slowdown counters are left out: on driver 620 they also grow at idle.
const GPU_FIELDS: [(&str, &str); 8] = [
    ("gpu_c", "temperature.gpu"),
    ("gpu_mhz", "clocks.gr"),
    ("gpu_mem_mhz", "clocks.mem"),
    ("gpu_w", "power.draw.instant"),
    ("gpu_limit_w", "enforced.power.limit"),
    ("gpu_busy", "utilization.gpu"),
    ("vram_mb", "memory.used"),
    ("gpu_reasons", "clocks_event_reasons.active"),
];
const GPU_THERMAL: u64 = 0x20 | 0x40; // software and hardware thermal slowdown
const GPU_POWER: u64 = 0x04 | 0x80; // power cap and power brake

fn header() -> String {
    let gpu = GPU_FIELDS.iter().map(|(name, _)| *name);
    ["time"]
        .into_iter()
        .chain(CPU_FIELDS)
        .chain(gpu)
        .collect::<Vec<_>>()
        .join(",")
}

fn number(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// A reading of every CPU that has it.
fn each_cpu(file: &str) -> Vec<u64> {
    let cpus = fs::read_dir(CPU).into_iter().flatten().flatten();
    cpus.filter(|entry| {
        let name = entry.file_name();
        let digits = name.to_str().and_then(|name| name.strip_prefix("cpu"));
        digits.is_some_and(|rest| rest.starts_with(|first: char| first.is_ascii_digit()))
    })
    .filter_map(|entry| number(&entry.path().join(file)))
    .collect()
}

fn package_sensor() -> Option<PathBuf> {
    let folders = fs::read_dir("/sys/class/hwmon")
        .ok()?
        .flatten()
        .map(|entry| entry.path());
    let is_cpu = |folder: &PathBuf| {
        fs::read_to_string(folder.join("name")).is_ok_and(|name| name.trim() == "coretemp")
    };
    Some(folders.into_iter().find(is_cpu)?.join("temp1_input"))
}

/// Total and idle time since boot.
fn cpu_times() -> io::Result<(u64, u64)> {
    let text = fs::read_to_string("/proc/stat")?;
    let first = text.lines().next().unwrap_or_default();
    let values: Vec<u64> = first
        .split_whitespace()
        .skip(1)
        .take(8)
        .flat_map(str::parse)
        .collect();
    match values[..] {
        [_, _, _, idle, waiting, ..] => Ok((values.iter().sum(), idle + waiting)),
        _ => Err(io::Error::other("/proc/stat has no CPU times")),
    }
}

/// A line of /proc/meminfo, in MiB.
fn memory(text: &str, name: &str) -> Option<u64> {
    let line = text.lines().find_map(|line| line.strip_prefix(name))?;
    let kib: u64 = line.split_whitespace().next()?.parse().ok()?;
    Some(kib / 1024)
}

/// Milliseconds since boot from the `some` line of a file in /proc/pressure.
fn stalled(text: &str) -> Option<u64> {
    let line = text.lines().find(|line| line.starts_with("some "))?;
    let total: u64 = line.rsplit_once("total=")?.1.trim().parse().ok()?;
    Some(total / 1000)
}

/// The CPU columns, with an empty text for each missing sensor.
fn cpu_row(sensor: Option<&Path>, before: (u64, u64), now: (u64, u64)) -> io::Result<Vec<String>> {
    let (total, idle) = (now.0.saturating_sub(before.0), now.1.saturating_sub(before.1));
    let clocks: Vec<u64> = each_cpu("cpufreq/scaling_cur_freq")
        .into_iter()
        .filter(|&clock| clock > 0)
        .collect();
    let busy =
        |total: u64| (100.0 * total.saturating_sub(idle) as f64 / total as f64).round_ties_even() as u64;
    let system = fs::read_to_string("/proc/meminfo")?;
    let stall = |file| stalled(&fs::read_to_string(Path::new("/proc/pressure").join(file)).ok()?);
    let highest = |file| each_cpu(file).into_iter().max();
    let values = [
        sensor.and_then(number).map(|value| value / 1000),
        clocks
            .iter()
            .sum::<u64>()
            .checked_div(clocks.len() as u64)
            .map(|mean| mean / 1000),
        clocks.iter().max().map(|clock| clock / 1000),
        (total > 0).then(|| busy(total)),
        highest("thermal_throttle/package_throttle_total_time_ms"),
        highest("thermal_throttle/core_throttle_total_time_ms"),
        memory(&system, "MemAvailable:"),
        memory(&system, "SwapTotal:")
            .zip(memory(&system, "SwapFree:"))
            .map(|(total, free)| total.saturating_sub(free)),
        stall("memory"),
        stall("cpu"),
    ];
    Ok(values
        .map(|value| value.map_or_else(String::new, |value| value.to_string()))
        .to_vec())
}

/// The GPU columns from a line of nvidia-smi, if it is one.
fn gpu_row(line: &str) -> Option<Vec<String>> {
    let values: Vec<_> = line.split(',').map(str::trim).collect();
    let known = |value: &&str| {
        if value.starts_with('[') {
            String::new()
        } else {
            value.to_string()
        }
    };
    (values.len() == GPU_FIELDS.len()).then(|| values.iter().map(known).collect())
}

type Latest = Arc<Mutex<Option<(Instant, Vec<String>)>>>;

fn write_samples(
    path: &Path,
    period: Duration,
    stop: &mpsc::Receiver<()>,
    latest: &Latest,
) -> io::Result<()> {
    let sensor = package_sensor();
    let mut before = cpu_times()?;
    let mut file = File::create(path)?;
    // The rows end like those of the earlier Python version.
    write!(file, "{}\r\n", header())?;
    while stop.recv_timeout(period) == Err(RecvTimeoutError::Timeout) {
        let now = cpu_times()?;
        let mut row = vec![Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()];
        row.extend(cpu_row(sensor.as_deref(), before, now)?);
        let gpu = latest.lock().unwrap_or_else(PoisonError::into_inner).clone();
        match gpu {
            Some((time, gpu)) if time.elapsed() < 3 * period => row.extend(gpu),
            _ => row.extend(GPU_FIELDS.map(|_| String::new())),
        }
        write!(file, "{}\r\n", row.join(","))?;
        before = now;
    }
    Ok(())
}

/// A log being written. It ends when this is dropped.
pub struct Recording {
    pub path: PathBuf,
    stop: Option<Sender<()>>,
    writer: Option<JoinHandle<()>>,
    smi: Option<Child>,
}

impl Recording {
    /// Best effort: a sensor problem never stops the game from starting.
    pub fn start(folders: &Folders) -> Option<Self> {
        if folders.var("VI_TELEMETRY") == Some("off") {
            return None;
        }
        Self::begin(&folders.telemetry(), "nvidia-smi", PERIOD)
            .inspect_err(|error| eprintln!("Sensor log unavailable: {error}"))
            .ok()
    }

    fn begin(folder: &Path, smi: &str, period: Duration) -> io::Result<Self> {
        fs::create_dir_all(folder)?;
        let old = logs(folder);
        for path in &old[..old.len().saturating_sub(KEEP - 1)] {
            fs::remove_file(path)?;
        }
        let path = folder.join(Utc::now().format("%Y%m%d-%H%M%S.csv").to_string());
        let latest = Latest::default();
        let fields = GPU_FIELDS.map(|(_, name)| name).join(",");
        let mut smi = Command::new(smi)
            .arg(format!("--query-gpu={fields}"))
            .args([
                "--format=csv,noheader,nounits",
                &format!("--loop={}", PERIOD.as_secs()),
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .inspect_err(|_| eprintln!("nvidia-smi unavailable. Recording CPU sensors only."))
            .ok();
        if let Some(pipe) = smi.as_mut().and_then(|smi| smi.stdout.take()) {
            let latest = Arc::clone(&latest);
            thread::spawn(move || {
                for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                    let row = gpu_row(&line).map(|row| (Instant::now(), row));
                    *latest.lock().unwrap_or_else(PoisonError::into_inner) = row;
                }
            });
        }
        let (stop, stopped) = mpsc::channel();
        let target = path.clone();
        let writer = thread::spawn(move || {
            if let Err(error) = write_samples(&target, period, &stopped, &latest) {
                eprintln!("Sensor log stopped: {error}");
            }
        });
        println!("Sensor log: {}", path.display());
        Ok(Self {
            path,
            stop: Some(stop),
            writer: Some(writer),
            smi,
        })
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        if let Some(smi) = &mut self.smi {
            let _ = smi.kill();
            let _ = smi.wait();
        }
    }
}

/// Oldest first.
pub fn logs(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path());
    let mut paths: Vec<_> = entries
        .filter(|path| path.extension().is_some_and(|end| end == "csv"))
        .collect();
    paths.sort();
    paths
}

/// The rows of a sensor log, by column name.
pub struct Table {
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    pub fn read(path: &Path) -> io::Result<Self> {
        let text = fs::read(path)?;
        let text = String::from_utf8_lossy(&text);
        let mut lines = text
            .lines()
            .map(|line| line.split(',').map(str::to_owned).collect());
        Ok(Self {
            columns: lines.next().unwrap_or_default(),
            rows: lines.collect(),
        })
    }

    pub fn rows(&self) -> impl Iterator<Item = Row<'_>> {
        self.rows.iter().map(|values| Row {
            columns: &self.columns,
            values,
        })
    }
}

#[derive(Clone, Copy)]
pub struct Row<'a> {
    columns: &'a [String],
    values: &'a [String],
}

impl<'a> Row<'a> {
    /// Empty when the row does not have it.
    pub fn text(&self, column: &str) -> &'a str {
        let index = self.columns.iter().position(|name| name == column);
        index
            .and_then(|index| self.values.get(index))
            .map_or("", String::as_str)
    }

    pub fn number(&self, column: &str) -> Option<f64> {
        self.text(column).parse().ok()
    }
}

/// A line for each minute of a sensor log.
pub fn summary(path: &Path) -> io::Result<String> {
    let table = Table::read(path)?;
    let mut minutes: Vec<(&str, Vec<Row>)> = Vec::new();
    for row in table.rows() {
        let minute = row.text("time").get(11..16).unwrap_or_default();
        match minutes.iter_mut().find(|(known, _)| *known == minute) {
            Some((_, rows)) => rows.push(row),
            None => minutes.push((minute, vec![row])),
        }
    }
    let mut lines = vec![
        "UTC    CPU°C  CPU MHz  CPU%  CPU throttle ms  CPU stall ms  RAM free MB  Swap MB  RAM stall ms  GPU°C  GPU MHz  GPU W  GPU thermal %  GPU power-cap %"
            .to_owned(),
    ];
    let mut last = None;
    for (minute, rows) in &minutes {
        let values = |key| rows.iter().filter_map(move |row| row.number(key));
        let peak = |key| values(key).fold(0.0, f64::max);
        let mean = |key| match values(key).count() {
            0 => "-".to_owned(),
            count => format!("{:.0}", values(key).sum::<f64>() / count as f64),
        };
        // How much a cumulative column grew, or a dash for logs without it.
        let growth = |key| {
            let span: Vec<f64> = last
                .iter()
                .chain(rows)
                .filter_map(|row: &Row| row.number(key))
                .collect();
            let grown = span.last().zip(span.first()).map(|(end, start)| end - start);
            grown.map_or_else(|| "-".to_owned(), |grown| format!("{grown:.0}"))
        };
        let least = values("ram_free_mb").reduce(f64::min);
        let least = least.map_or_else(|| "-".to_owned(), |least| format!("{least:.0}"));
        let reasons: Vec<u64> = rows
            .iter()
            .filter_map(|row| u64::from_str_radix(row.text("gpu_reasons").trim_start_matches("0x"), 16).ok())
            .collect();
        let active = |mask| match reasons.len() {
            0 => "-".to_owned(),
            count => {
                let slowed = reasons.iter().filter(|&&reason| reason & mask != 0).count();
                format!("{:.0}", 100.0 * slowed as f64 / count as f64)
            }
        };
        lines.push(format!(
            "{minute}  {:>5.0}  {:>7}  {:>4}  {:>15}  {:>12}  {:>11}  {:>7}  {:>12}  {:>5.0}  {:>7}  {:>5}  {:>13}  {:>15}",
            peak("cpu_c"),
            mean("cpu_mhz_mean"),
            mean("cpu_busy"),
            growth("cpu_throttle_ms"),
            growth("cpu_stall_ms"),
            least,
            mean("swap_mb"),
            growth("ram_stall_ms"),
            peak("gpu_c"),
            mean("gpu_mhz"),
            mean("gpu_w"),
            active(GPU_THERMAL),
            active(GPU_POWER),
        ));
        last = rows.last().copied();
    }
    Ok(lines.join("\n"))
}

/// Print the summary of this log, or of the newest.
pub fn print(folders: &Folders, log: Option<PathBuf>) -> Result<(), String> {
    let path = log
        .or_else(|| logs(&folders.telemetry()).pop())
        .ok_or("No sensor logs yet.")?;
    let text = summary(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    println!("{text}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summarize(rows: &[String]) -> Vec<String> {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("log.csv");
        fs::write(&path, format!("{}\r\n{}\r\n", header(), rows.join("\r\n"))).unwrap();
        let text = summary(&path).unwrap();
        text.lines()
            .last()
            .unwrap()
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn gpu_rows() {
        let line = format!("80, [N/A]{}", ", 1".repeat(GPU_FIELDS.len() - 2));
        assert_eq!(gpu_row(&line).unwrap()[..3], ["80", "", "1"]);
        assert_eq!(gpu_row("driver error"), None);
    }

    #[test]
    fn records_without_nvidia_smi() {
        let folder = tempfile::tempdir().unwrap();
        for index in 0..KEEP + 5 {
            fs::write(folder.path().join(format!("20200101-{index:06}.csv")), "").unwrap();
        }
        let recording =
            Recording::begin(folder.path(), "/missing/nvidia-smi", Duration::from_millis(50)).unwrap();
        let path = recording.path.clone();
        thread::sleep(Duration::from_millis(400));
        drop(recording);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.lines().count() > 2);
        assert!(
            text.lines()
                .all(|line| line.split(',').count() == header().split(',').count())
        );
        assert!(summary(&path).unwrap().contains("CPU throttle"));
        let kept = logs(folder.path());
        assert_eq!((kept.len(), kept.last()), (KEEP, Some(&path)));
    }

    #[test]
    fn growth_counts_across_minutes() {
        let blank = ",".repeat(CPU_FIELDS.len() + GPU_FIELDS.len() - 5);
        let row = |time: &str, throttled: u32| format!("{time},90,1000,2000,50,{throttled}{blank}");
        let last = summarize(&[row("2026-01-01T00:00:58Z", 100), row("2026-01-01T00:01:00Z", 700)]);
        assert_eq!(last[4], "600");
    }

    #[test]
    fn memory_readings() {
        let system = "MemAvailable:   12605440 kB\nSwapTotal:      16146428 kB\n";
        assert_eq!(memory(system, "MemAvailable:"), Some(12310));
        assert_eq!(memory(system, "SwapFree:"), None);
        let pressure = "some avg10=0.00 avg60=0.00 avg300=0.00 total=2345678\nfull avg10=0.00 total=99\n";
        assert_eq!(stalled(pressure), Some(2345));
        assert_eq!(stalled(""), None);
    }

    #[test]
    fn gpu_reasons() {
        let blank = ",".repeat(CPU_FIELDS.len() + GPU_FIELDS.len());
        let row = |reason: &str| format!("2026-01-01T00:00:00Z{blank}{reason}");
        let last = summarize(&[row("0x0000000000000001"), row("0x0000000000000024")]);
        assert_eq!(last[last.len() - 2..], ["50", "50"]);
    }
}
