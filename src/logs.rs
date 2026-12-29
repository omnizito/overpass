//! What the game's text output means.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// A pattern compiled on first use.
macro_rules! pattern {
    ($text:expr) => {{
        static PATTERN: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($text).unwrap());
        &*PATTERN
    }};
}
pub(crate) use pattern;

/// The end of a file without colour codes, or nothing when it cannot be read.
pub fn tail(path: &Path, limit: u64) -> String {
    let read = || -> io::Result<Vec<u8>> {
        let mut file = File::open(path)?;
        let size = file.seek(SeekFrom::End(0))?;
        file.seek(SeekFrom::Start(size.saturating_sub(limit)))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = read().unwrap_or_default();
    pattern!(r"\x1b\[[0-9;]*[a-zA-Z]")
        .replace_all(&String::from_utf8_lossy(&bytes), "")
        .into_owned()
}

pub fn generated_frames(path: &Path) -> Option<u64> {
    let text = tail(path, 131_072);
    pattern!(r"Frame generation: generated frames accepted for presentation generated=([0-9]+)\b")
        .captures(&text)?[1]
        .parse()
        .ok()
}

/// Whether the card hung inside one of DLSS's own frame generation programs.
pub fn dlss_fg_fault(text: &str) -> bool {
    text.lines()
        .any(|line| line.contains("frame generation list") && line.contains("DLSS kernel"))
}

/// Why the game or a command stopped, for people.
pub fn failure_reason(text: &str, code: i32) -> String {
    let known = if text.contains("The graphics card did not recover. Restart the computer.") {
        "The GPU did not recover. Save your work and restart the computer before playing."
    } else if text.contains("VK_ERROR_DEVICE_LOST") {
        if dlss_fg_fault(text) {
            "GPU stalled in a DLSS frame generation kernel. See Sessions for details."
        } else if text.contains("the card was in frame generation list") {
            "GPU stalled during frame generation. Try DLSS Lite or a lower multiplier in Graphics."
        } else if text.contains("Xid 109") {
            "GPU timeout (Xid 109). Try the Lean preset."
        } else {
            "Vulkan lost the GPU connection. Check the session log."
        }
    } else {
        let last = text.trim().lines().last();
        return last.map_or_else(|| format!("Process exited with code {code}."), str::to_owned);
    };
    known.to_owned()
}

/// What the game is doing while it starts, and a percentage when it gives one.
pub fn launch_status(text: &str) -> Option<(&'static str, Option<u32>)> {
    if text.contains("first frame presented") {
        return Some(("Playing", None));
    }
    if text.contains("title window created") || pattern!(r"(?m)^shaders: failed [0-9]+:").is_match(text) {
        return Some(("Loading game", None));
    }
    let progress = pattern!(r"(?m)^shaders: [0-9]+/[0-9]+ \(([0-9]+)%\)")
        .captures_iter(text)
        .last();
    let percent = progress.and_then(|found| found[1].parse().ok());
    (percent.is_some() || text.contains("shaders:")).then_some(("Preparing shaders", percent))
}

/// How far shader preparation got, as a percentage and in words.
pub fn shader_stats(text: &str) -> (u32, String) {
    let number = |found: &str| found.parse::<u64>().unwrap_or_default();
    if let Some(found) = pattern!(r"first uses known ([0-9]+), precompiled ([0-9]+)")
        .captures_iter(text)
        .last()
    {
        let failed = pattern!(r"shaders: failed ([0-9]+):").captures_iter(text).last();
        let failed = failed
            .map(|found| format!(", {} failed overall", &found[1]))
            .unwrap_or_default();
        let (total, done) = (grouped(number(&found[1])), grouped(number(&found[2])));
        return (
            100,
            format!("{done} / {total} recorded pipelines prepared{failed}"),
        );
    }
    let progress = pattern!(r"shaders: ([0-9]+)/([0-9]+) \([0-9]+%\).*?([0-9]+) failed");
    if let Some(found) = progress.captures_iter(text).last() {
        let [done, total, failed] = [1, 2, 3].map(|index| number(&found[index]));
        let percent = (100 * done / total.max(1)) as u32;
        return (
            percent,
            format!("{} / {} jobs, {failed} failed", grouped(done), grouped(total)),
        );
    }
    if text.contains("nothing to build") {
        return (100, "Cache up to date".to_owned());
    }
    (0, "No preparation report yet".to_owned())
}

/// 12345 as 12,345.
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    pub section: String,
    pub input: String,
    pub action: String,
}

/// Parse the bundled keyboard and mouse reference.
pub fn bindings(text: &str) -> Vec<Binding> {
    let mut rows: Vec<Binding> = Vec::new();
    let mut section = String::new();
    for entry in text.lines() {
        let heading = entry.chars().any(char::is_uppercase) && !entry.chars().any(char::is_lowercase);
        if heading && !entry.starts_with(' ') {
            section = entry[..1].to_owned() + &entry[1..].to_lowercase();
        } else if !section.is_empty() && entry.starts_with("  ") {
            let entry = entry.trim();
            if let Some(gap) = pattern!(r"\s{2,}").find(entry) {
                let (input, action) = (entry[..gap.start()].to_owned(), entry[gap.end()..].to_owned());
                rows.push(Binding {
                    section: section.clone(),
                    input,
                    action,
                });
            } else if let Some(last) = rows.last_mut().filter(|_| !entry.is_empty()) {
                last.action += " ";
                last.action += entry;
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_reasons() {
        let log = "device fault: the card was in frame generation list 42\nVK_ERROR_DEVICE_LOST\nexit 1";
        assert!(failure_reason(log, 1).contains("frame generation"));
        let kernel =
            "device fault: card in frame generation list 42 past start DLSS kernel Kernel_DL1Net_Output";
        assert!(failure_reason(&format!("{kernel}\n{log}"), 1).contains("DLSS frame generation kernel"));
        let restart = format!("{log}\nThe graphics card did not recover. Restart the computer.");
        assert!(failure_reason(&restart, 1).contains("restart the computer"));
        assert!(failure_reason("VK_ERROR_DEVICE_LOST\nXid 109", 1).contains("Xid 109"));
        assert_eq!(failure_reason("Missing game files", 1), "Missing game files");
        assert_eq!(failure_reason(" \n", 3), "Process exited with code 3.");
    }

    #[test]
    fn launch_progress() {
        assert_eq!(launch_status("starting"), None);
        assert_eq!(
            launch_status("shaders: reading"),
            Some(("Preparing shaders", None))
        );
        let building = "shaders: 1/10 (10%), x\nshaders: 4/10 (40%), x";
        assert_eq!(launch_status(building), Some(("Preparing shaders", Some(40))));
        let built = format!("{building}\nshaders: failed 3: translation 3");
        assert_eq!(launch_status(&built), Some(("Loading game", None)));
        assert_eq!(
            launch_status(&(built + "\nfirst frame presented")),
            Some(("Playing", None))
        );
    }

    #[test]
    fn shader_progress() {
        let (percent, text) = shader_stats("shaders: 10/120 (8%), 3 compiled, 7 cached, 0 failed, 5s");
        assert_eq!((percent, text.as_str()), (8, "10 / 120 jobs, 0 failed"));
        let done = "shaders: first uses known 8711, precompiled 8711\nshaders: failed 148: translation 148";
        let expected = "8,711 / 8,711 recorded pipelines prepared, 148 failed overall";
        assert_eq!(shader_stats(done), (100, expected.to_owned()));
        assert_eq!(
            ["7", "1234567"].map(|n| grouped(n.parse().unwrap())),
            ["7", "1,234,567"]
        );
    }

    #[test]
    fn key_bindings() {
        let row = |input: &str, action: &str| Binding {
            section: "Keys".into(),
            input: input.into(),
            action: action.into(),
        };
        let text = "KEYS\n  Left click        Attack\n  Right click       Aim\n                    and hold";
        assert_eq!(
            bindings(text),
            [row("Left click", "Attack"), row("Right click", "Aim and hold")]
        );
    }

    #[test]
    fn tail_drops_colours_and_the_beginning() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("log");
        std::fs::write(&path, "beginning \x1b[1;32mgreen\x1b[0m").unwrap();
        assert_eq!(tail(&path, 16), "green");
        assert_eq!(tail(&folder.path().join("missing"), 16), "");
    }
}
