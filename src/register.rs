//! The last step of `setup.sh`: remember the game folder and add the app to the menu.

use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use crate::folders::Folders;
use crate::settings::Settings;

/// A program for the Exec line of a desktop file.
fn quoted(path: &Path) -> String {
    let mut text = String::new();
    for letter in path.to_string_lossy().chars() {
        if matches!(letter, '\\' | '"' | '`' | '$') {
            text.push('\\');
        }
        text.push(letter);
    }
    // A desktop file unescapes the line once more, and % starts a field code.
    format!("\"{}\"", text.replace('\\', "\\\\").replace('%', "%%"))
}

pub fn run(folders: &Folders, game: &Path) -> io::Result<()> {
    let game = fs::canonicalize(game)?;
    let preferences = folders.preferences();
    let mut settings = Settings::read(&preferences);
    let usual = folders.home.join("gta/GTA6.v1.0.2.1");
    settings.game = (game != usual).then(|| game.to_string_lossy().into_owned());
    settings.save(&preferences)?;

    let root = &folders.root;
    let entry = root.join("Overpass.desktop");
    fs::write(
        &entry,
        format!(
            "[Desktop Entry]\nType=Application\nName=Overpass\n\
             Comment=Play Grand Theft Auto VI on Linux\nExec={}\nPath={}\nIcon={}\nTerminal=false\n\
             Categories=Game;\nKeywords=GTA;Grand Theft Auto;VI;PengVIn;\nStartupWMClass=overpass\n",
            quoted(&root.join("overpass")),
            root.display(),
            root.join("ui/icon.svg").display(),
        ),
    )?;
    let data = folders
        .var("XDG_DATA_HOME")
        .filter(|data| !data.is_empty())
        .map(PathBuf::from);
    let menu = data
        .unwrap_or_else(|| folders.home.join(".local/share"))
        .join("applications");
    fs::create_dir_all(&menu)?;
    let link = menu.join("overpass.desktop");
    match fs::remove_file(&link) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => symlink(entry, link),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn menu_entry() {
        let folder = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(folder.path()).unwrap().join("a $b 100%");
        let game = root.join("game");
        fs::create_dir_all(&game).unwrap();
        let folders = Folders {
            home: root.join("home"),
            system: root.to_owned(),
            root: root.clone(),
            vars: HashMap::new(),
        };
        for _ in 0..2 {
            run(&folders, &game).unwrap();
        }
        let text = fs::read_to_string(root.join("home/.local/share/applications/overpass.desktop")).unwrap();
        assert!(text.contains(r"/a \\$b 100%%/overpass"), "{text}");
        assert_eq!(
            Settings::read(&folders.preferences()).game.unwrap(),
            game.to_string_lossy()
        );
        let usual = root.join("home/gta/GTA6.v1.0.2.1");
        fs::create_dir_all(&usual).unwrap();
        run(&folders, &usual).unwrap();
        assert_eq!(Settings::read(&folders.preferences()).game, None);
    }
}
