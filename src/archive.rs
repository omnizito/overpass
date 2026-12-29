//! Save folder inventory and ZIP backups.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Datelike, Local, Timelike};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const FOLDERS: [&str; 2] = ["saves", "storage"];

/// Sorted by time first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stored {
    pub modified: SystemTime,
    pub path: PathBuf,
    pub size: u64,
}

impl Stored {
    /// Links and anything unreadable are left out.
    fn new(path: PathBuf) -> Option<Self> {
        let found = fs::symlink_metadata(&path).ok().filter(fs::Metadata::is_file)?;
        Some(Self {
            modified: found.modified().ok()?,
            path,
            size: found.len(),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inventory {
    /// Newest first.
    pub files: Vec<Stored>,
    /// The game's save entries.
    pub slots: BTreeSet<String>,
}

fn entries(folder: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}

pub fn inventory(source: &Path) -> Inventory {
    let mut found = Inventory::default();
    for name in FOLDERS {
        let root = source.join(name);
        let mut folders = vec![root.clone()];
        while let Some(folder) = folders.pop() {
            if !fs::symlink_metadata(&folder).is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            for path in entries(&folder) {
                let Some(file) = Stored::new(path.clone()) else {
                    folders.push(path);
                    continue;
                };
                let parts = path
                    .strip_prefix(&root)
                    .into_iter()
                    .flatten()
                    .filter_map(|part| part.to_str());
                let slots = parts.filter(|part| part.starts_with("SARC"));
                found
                    .slots
                    .extend(slots.filter_map(|part| part.split('~').next()).map(str::to_owned));
                found.files.push(file);
            }
        }
    }
    found.files.sort_by(|a, b| b.cmp(a));
    found
}

fn write(target: &Path, source: &Path, files: &[Stored]) -> io::Result<()> {
    let mut archive = ZipWriter::new(File::create_new(target)?);
    for file in files {
        let time = DateTime::<Local>::from(file.modified);
        let time = zip::DateTime::from_date_and_time(
            u16::try_from(time.year()).unwrap_or_default(),
            time.month() as u8,
            time.day() as u8,
            time.hour() as u8,
            time.minute() as u8,
            time.second() as u8,
        );
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .last_modified_time(time.unwrap_or_default())
            .large_file(file.size > u64::from(u32::MAX));
        let name = file.path.strip_prefix(source).map_err(io::Error::other)?;
        archive.start_file_from_path(name, options)?;
        io::copy(&mut File::open(&file.path)?, &mut archive)?;
    }
    archive.finish()?.sync_all()
}

/// Archive a save folder. Returns None when there is nothing to archive.
pub fn back_up(source: &Path, prefix: &str, folder: &Path) -> io::Result<Option<PathBuf>> {
    let files = inventory(source).files;
    if files.is_empty() {
        return Ok(None);
    }
    fs::create_dir_all(folder)?;
    let target = folder.join(format!(
        "{prefix}-{}.zip",
        Local::now().format("%Y%m%d-%H%M%S-%6f")
    ));
    match write(&target, source, &files) {
        Ok(()) => Ok(Some(target)),
        Err(error) => {
            if error.kind() != io::ErrorKind::AlreadyExists {
                let _ = fs::remove_file(&target);
            }
            Err(error)
        }
    }
}

/// Newest first.
pub fn backups(folder: &Path) -> Vec<Stored> {
    let archives = entries(folder).filter(|path| path.extension().is_some_and(|end| end == "zip"));
    let mut found: Vec<_> = archives.filter_map(Stored::new).collect();
    found.sort_by(|a, b| b.cmp(a));
    found
}

/// How many files the archive holds, or what is wrong with it. Reads all of them.
pub fn verify(path: &Path) -> Result<usize, &'static str> {
    let unreadable = "Cannot be read";
    let mut archive = ZipArchive::new(File::open(path).map_err(|_| unreadable)?).map_err(|_| unreadable)?;
    let mut count = 0;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(|_| unreadable)?;
        io::copy(&mut file, &mut io::sink()).map_err(|_| "Empty or damaged")?;
        count += usize::from(!file.is_dir());
    }
    if count == 0 {
        Err("Empty or damaged")
    } else {
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives() {
        let folder = tempfile::tempdir().unwrap();
        let (root, made) = (folder.path(), folder.path().join("backups"));
        let slot = root.join("saves/SARC0015~example/slot");
        fs::create_dir_all(slot.parent().unwrap()).unwrap();
        fs::write(&slot, "some save data ".repeat(50)).unwrap();
        std::os::unix::fs::symlink(&slot, slot.with_file_name("link")).unwrap();
        fs::write(root.join("other"), "ignored").unwrap();
        let found = inventory(root);
        assert_eq!(
            (found.files.len(), found.slots),
            (1, BTreeSet::from(["SARC0015".to_owned()]))
        );
        let target = back_up(root, "test", &made).unwrap().unwrap();
        let mut archive = ZipArchive::new(File::open(&target).unwrap()).unwrap();
        assert_eq!(
            archive.by_index(0).unwrap().name().unwrap(),
            "saves/SARC0015~example/slot"
        );
        let restored = io::read_to_string(archive.by_index(0).unwrap()).unwrap();
        assert_eq!(restored, fs::read_to_string(&slot).unwrap());
        assert_eq!(verify(&target), Ok(1));
        assert_eq!(
            backups(&made).iter().map(|found| &found.path).collect::<Vec<_>>(),
            [&target]
        );
        let mut bytes = fs::read(&target).unwrap();
        bytes[60] ^= 0xff;
        fs::write(&target, bytes).unwrap();
        assert!(verify(&target).is_err());
        fs::write(&target, "invalid").unwrap();
        assert_eq!(verify(&target), Err("Cannot be read"));
        assert_eq!(back_up(&root.join("missing"), "test", &made).unwrap(), None);
    }
}
