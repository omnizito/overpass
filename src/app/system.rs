//! Live, read-only readings of this computer.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::logs::pattern;

const QUERY: &str =
    "pci.device_id,name,temperature.gpu,utilization.gpu,power.draw,memory.used,memory.total,driver_version";

/// Used and total MiB.
pub type Use = (f64, f64);

/// None marks a value the driver does not provide.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub name: String,
    pub driver: String,
    pub temperature: Option<f64>,
    pub load: Option<f64>,
    pub power: Option<f64>,
    pub vram: Option<Use>,
}

impl Default for Reading {
    fn default() -> Self {
        Self {
            name: "No NVIDIA GPU".to_owned(),
            driver: String::new(),
            temperature: None,
            load: None,
            power: None,
            vram: None,
        }
    }
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default().trim().to_owned()
}

fn number(path: &Path, scale: f64) -> Option<f64> {
    Some(read(path).parse::<f64>().ok()? / scale)
}

/// The NVIDIA card's folder in /sys, or the one named by VI_GPU.
pub fn card(pick: Option<&str>) -> Option<PathBuf> {
    let mut cards: Vec<_> = fs::read_dir("/sys/class/drm")
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    cards.sort();
    let named = |path: &PathBuf| {
        let digits = path
            .file_name()
            .and_then(|name| name.to_str()?.strip_prefix("card"));
        digits.is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
    };
    let pick = pick.unwrap_or_default().to_lowercase();
    cards
        .into_iter()
        .filter(named)
        .map(|path| path.join("device"))
        .find(|device| {
            let id = read(&device.join("device")).replacen("0x", "10de:", 1);
            read(&device.join("vendor")) == "0x10de" && (pick.is_empty() || pick == id)
        })
}

/// The kernel module that drives the card.
pub fn driver(card: Option<&Path>) -> String {
    let link = card.and_then(|card| fs::canonicalize(card.join("driver")).ok());
    link.and_then(|link| Some(link.file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

pub fn driver_title(driver: &str) -> String {
    match driver {
        "nvidia" => "NVIDIA".to_owned(),
        "nouveau" => "Nouveau".to_owned(),
        other => other.to_owned(),
    }
}

/// Nouveau does not report a product name, so ask lspci.
fn card_name(card: &Path) -> String {
    let address = fs::canonicalize(card).unwrap_or_default();
    let output = Command::new("lspci")
        .arg("-s")
        .arg(address.file_name().unwrap_or_default())
        .output();
    let text = output
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default();
    let name = pattern!(r"(RTX|GTX) [0-9]+(?: Ti)?(?: SUPER)?").find(&text);
    name.map_or_else(|| "NVIDIA GPU".to_owned(), |name| name.as_str().to_owned())
}

fn smi_reading(text: &str, device: &str) -> Option<Reading> {
    let device = device.to_lowercase();
    text.lines().find_map(|line| {
        let parts: Vec<_> = line.split(',').map(str::trim).collect();
        let [id, name, temperature, load, power, used, total, version] = parts[..] else {
            return None;
        };
        if device.is_empty() || !id.to_lowercase().starts_with(&device) {
            return None;
        }
        let number = |text: &str| text.parse::<f64>().ok();
        Some(Reading {
            name: name.replace("NVIDIA GeForce ", "").replace(" Laptop GPU", ""),
            driver: format!("NVIDIA {version}"),
            temperature: number(temperature),
            load: number(load),
            power: number(power),
            vram: number(used).zip(number(total)).filter(|&(_, total)| total > 0.0),
        })
    })
}

/// Read the card. This can take a moment, so it belongs in a thread.
pub fn reading(card: Option<&Path>, smi: &str) -> Reading {
    let Some(card) = card else {
        return Reading::default();
    };
    let driver = driver(Some(card));
    if driver == "nvidia" {
        let query = format!("--query-gpu={QUERY}");
        let output = Command::new(smi)
            .args([query.as_str(), "--format=csv,noheader,nounits"])
            .output();
        let text = output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
        if let Some(found) = smi_reading(&text.unwrap_or_default(), &read(&card.join("device"))) {
            return found;
        }
    }
    let mut found = Reading {
        name: card_name(card),
        driver: driver_title(&driver),
        ..Reading::default()
    };
    if driver == "nouveau" {
        let sensors = fs::read_dir(card.join("hwmon"))
            .into_iter()
            .flatten()
            .flatten()
            .next();
        let sensors = sensors.map_or_else(|| card.to_owned(), |entry| entry.path());
        found.temperature = number(&sensors.join("temp1_input"), 1000.0);
        found.load = number(&card.join("gpu_busy_percent"), 1.0);
        found.power = number(&sensors.join("power1_average"), 1e6);
    }
    found
}

/// System memory.
pub fn memory() -> Option<Use> {
    let system = fs::read_to_string("/proc/meminfo").ok()?;
    let value = |name: &str| -> Option<f64> {
        let line = system.lines().find_map(|line| line.strip_prefix(name))?;
        Some(line.split_whitespace().next()?.parse::<f64>().ok()? / 1024.0)
    };
    let total = value("MemTotal:")?;
    Some((total - value("MemAvailable:")?, total))
}

/// Space on the drive that holds a folder.
pub fn disk(path: &Path) -> Option<Use> {
    let found = rustix::fs::statvfs(path).ok()?;
    let mib = |blocks: u64| blocks as f64 * found.f_frsize as f64 / f64::from(1 << 20);
    Some((mib(found.f_blocks - found.f_bfree), mib(found.f_blocks)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphics_card_reading() {
        let line = "0x28E010DE, NVIDIA GeForce RTX 4060 Laptop GPU, 41, 5, [N/A], 1024, 8188, 620.85.02";
        let found = smi_reading(line, "0x28e0").unwrap();
        assert_eq!(
            (found.name.as_str(), found.temperature, found.power),
            ("RTX 4060", Some(41.0), None)
        );
        assert_eq!(found.vram, Some((1024.0, 8188.0)));
        assert_eq!(smi_reading("NVIDIA-SMI has failed", "0x28e0"), None);
        assert_eq!(reading(None, "nvidia-smi"), Reading::default());
    }

    #[test]
    fn memory_and_disk() {
        for (used, total) in [memory().unwrap(), disk(Path::new("/")).unwrap()] {
            assert!(0.0 < used && used < total);
        }
    }
}
