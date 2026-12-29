//! A copy of the newest save for PengVIn's benchmark, which only reads the first manual slot.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const SLOT: &str = "SARC0000";
const BLOBS: [&str; 2] = ["Save Game Data", "Save Game Header"];

/// PengVIn names a save's folder after the save and the FNV-1a hash of its name.
fn folder_name(slot: &str) -> String {
    let hash = slot.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    });
    format!("{slot}~{hash:016x}")
}

/// The slot and content names, each after its length.
fn manifest(slot: &str) -> Vec<u8> {
    let names = [slot, slot].into_iter().chain(BLOBS);
    names
        .flat_map(|name| {
            let length = u32::try_from(name.len()).unwrap_or_default().to_le_bytes();
            length.into_iter().chain(name.bytes()).collect::<Vec<_>>()
        })
        .collect()
}

fn folders(path: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let entries = fs::read_dir(path).into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).filter(|path| path.is_dir())
}

/// The folder of the newest whole version of a story save, below the folder of a player.
fn newest(player: &Path) -> Option<PathBuf> {
    let written = |version: &PathBuf| -> Option<SystemTime> {
        let slot = version.parent()?.file_name()?.to_str()?.split('~').next()?;
        // Another content than expected is not a story save.
        let known = fs::read(version.join("manifest")).ok()? == manifest(slot);
        (known && version.join("1").is_file())
            .then(|| fs::metadata(version.join("0")).ok()?.modified().ok())?
    };
    folders(player)
        .filter(|slot| {
            slot.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with("SARC"))
        })
        .flat_map(|slot| folders(&slot))
        .filter_map(|version| Some((written(&version)?, version)))
        .max()
        .map(|(_, version)| version)
}

/// Copy the newest save in `title`, the folder of the game's saves, into the slot that the
/// benchmark reads, below `copy`. The saves themselves are only read, and only the first time:
/// every benchmark starts from the same copy, so that they compare.
pub fn prepare(title: &Path, copy: &Path) -> io::Result<()> {
    if copy.exists() {
        return Ok(());
    }
    let found = folders(&title.join("saves"))
        .flat_map(|user| folders(&user))
        .find_map(|player| Some((newest(&player)?, player)));
    let (save, player) =
        found.ok_or_else(|| io::Error::other("The benchmark needs a saved game. Play and save first."))?;
    let place = player.strip_prefix(title).map_err(io::Error::other)?;
    // Complete or not there at all.
    let partial = copy.with_extension("new");
    if partial.exists() {
        fs::remove_dir_all(&partial)?;
    }
    let target = partial.join(place).join(folder_name(SLOT)).join("v1");
    fs::create_dir_all(&target)?;
    for blob in ["0", "1"] {
        fs::copy(save.join(blob), target.join(blob))?;
    }
    fs::write(target.join("manifest"), manifest(SLOT))?;
    fs::rename(partial, copy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_the_newest_save_into_the_first_slot() {
        assert_eq!(folder_name("SARC0002"), "SARC0002~f3a9b2e1a0576930");
        let folder = tempfile::tempdir().unwrap();
        let (title, copy) = (folder.path().join("7952987A"), folder.path().join("copy"));
        assert!(prepare(&title, &copy).is_err());
        let player = title.join("saves/0009000000000001/player");
        let save = |slot: &str, version: &str, data: &str, age: u64| {
            let place = player.join(folder_name(slot)).join(version);
            fs::create_dir_all(&place).unwrap();
            fs::write(place.join("0"), data).unwrap();
            fs::write(place.join("1"), "header").unwrap();
            fs::write(place.join("manifest"), manifest(slot)).unwrap();
            let time = SystemTime::now() - std::time::Duration::from_secs(age);
            fs::File::options()
                .write(true)
                .open(place.join("0"))
                .unwrap()
                .set_modified(time)
                .unwrap();
            place
        };
        save("SARC0002", "v9", "manual", 50);
        save("SARC0015", "v10", "newest", 10);
        save("SARC0015", "v9", "older", 20);
        save("Player", "v3", "not a story", 0);
        fs::remove_file(save("SARC0003", "v1", "incomplete", 0).join("1")).unwrap();
        prepare(&title, &copy).unwrap();
        save("SARC0002", "v10", "later", 0);
        prepare(&title, &copy).unwrap();
        let slot = copy.join("saves/0009000000000001/player").join(folder_name(SLOT));
        assert_eq!(fs::read_to_string(slot.join("v1/0")).unwrap(), "newest");
        assert_eq!(
            fs::read(slot.join("v1/manifest")).unwrap()[4..12],
            *SLOT.as_bytes()
        );
        assert!(player.join(folder_name("SARC0015")).join("v9/0").exists());
    }
}
