//! The choices for the next launch, and whether that launch can start.

use std::path::{Path, PathBuf};

use crate::folders::Folders;
use crate::game::EXE;
use crate::options::{self, Options};
use crate::settings::{Preset, Settings};

use super::system;

/// The pages, in the order of the tabs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Play,
    Graphics,
    Sessions,
    Saves,
    Setup,
}

impl Page {
    pub fn title(self) -> &'static str {
        ["Play", "Graphics", "Sessions", "Saves", "Setup"][self as usize]
    }
}

pub struct State {
    pub folders: Folders,
    pub settings: Settings,
    pub preset: Preset,
    /// The preset's own values. Empty when its file cannot be used.
    pub base: Options,
    pub game: PathBuf,
    /// The NVIDIA card's folder in /sys.
    pub card: Option<PathBuf>,
}

impl State {
    pub fn new(folders: Folders, card: Option<PathBuf>) -> Self {
        let settings = Settings::read(&folders.preferences());
        let remembered = settings.preset.filter(|_| settings.remember != Some(false));
        let preset = Preset::ALL[remembered.unwrap_or_default()];
        let mut state = Self {
            folders,
            settings,
            preset,
            base: Options::new(),
            game: PathBuf::new(),
            card,
        };
        state.load();
        state
    }

    /// Read the preset again. The in-game menu writes to the same file.
    pub fn load(&mut self) {
        self.game = self
            .settings
            .game
            .as_ref()
            .map_or_else(|| self.folders.game(), PathBuf::from);
        self.base = self.preset.values(&self.folders).unwrap_or_default();
    }

    /// Write the settings file. The error is for the status line.
    pub fn store(&self) -> Result<(), String> {
        let saved = self.settings.save(&self.folders.preferences());
        saved.map_err(|error| format!("Could not save preferences. {error}"))
    }

    pub fn shared(&self) -> bool {
        self.settings.shared_saves == Some(true)
    }

    pub fn save_dir(&self) -> PathBuf {
        if self.shared() {
            self.folders.pengvin_saves()
        } else {
            self.folders.private_saves()
        }
    }

    pub fn overrides(&self) -> Options {
        self.settings
            .overrides
            .get(self.preset.name())
            .cloned()
            .unwrap_or_default()
    }

    /// Every value that the next launch uses.
    pub fn values(&self) -> Options {
        let mut values = self.base.clone();
        values.extend(self.overrides());
        values
    }

    pub fn select_preset(&mut self, preset: Preset) {
        self.preset = preset;
        self.settings.preset = Some(preset as usize);
        self.load();
    }

    /// Values equal to the preset are not overrides.
    pub fn replace_overrides(&mut self, mut options: Options) {
        options.retain(|key, value| self.base.get(key) != Some(value));
        let name = self.preset.name();
        if options.is_empty() {
            self.settings.overrides.shift_remove(name);
        } else {
            self.settings.overrides.insert(name.to_owned(), options);
        }
    }

    /// Set one option. None restores the preset's value.
    pub fn choose(&mut self, key: &str, value: Option<&str>) {
        let mut options = self.overrides();
        options.shift_remove(key);
        if let Some(value) = value {
            options.insert(key.to_owned(), value.to_owned());
        }
        self.replace_overrides(options);
    }

    /// The values that a profile keeps.
    pub fn snapshot(&self) -> Options {
        let mut values = self.values();
        values.retain(|key, value| options::find(key).is_some_and(|entry| entry.label(value).is_some()));
        values
    }

    pub fn set_game(&mut self, path: &Path) -> Result<(), String> {
        if !path.join(EXE).is_file() {
            return Err(format!("Choose the folder that contains {EXE}."));
        }
        let usual = path == self.folders.game();
        self.settings.game = (!usual).then(|| path.to_string_lossy().into_owned());
        path.clone_into(&mut self.game);
        Ok(())
    }

    /// Why the game cannot start and the page that fixes it.
    pub fn blocked(&self) -> Option<(String, Page)> {
        let reason = |text: &str, page| Some((text.to_owned(), page));
        if !self.game.join(EXE).is_file() {
            return reason("Game files are missing. Choose the game folder.", Page::Setup);
        }
        if self.base.is_empty() {
            let file = format!(".local/config/{}.toml", self.preset.name());
            return Some((
                format!("The preset file {file} has invalid settings."),
                Page::Setup,
            ));
        }
        if let Some(conflict) = options::conflict(&self.values()) {
            return reason(conflict, Page::Graphics);
        }
        if self.shared() && !self.save_dir().join("saves").is_dir() {
            return reason(
                "The shared PengVIn saves are missing. Choose the private copy.",
                Page::Saves,
            );
        }
        if self.card.is_none() {
            return reason("No NVIDIA GPU detected. Check the driver.", Page::Setup);
        }
        if !self.folders.root.join("bin/vi-rtx8").is_file() {
            return reason(
                "The game runtime is missing. Rebuild it with ./build.sh.",
                Page::Setup,
            );
        }
        None
    }

    /// What `./vi` takes to do a command with these choices.
    pub fn arguments(&self, command: &str, first_uses: bool) -> Vec<String> {
        let mut args = vec![command.to_owned(), "--preset".into(), self.preset.name().into()];
        if first_uses {
            args.push("--first-uses".into());
        }
        args.extend([
            "--saves".into(),
            if self.shared() { "pengvin" } else { "private" }.into(),
        ]);
        for (key, value) in self.overrides() {
            args.extend(["--option".into(), format!("{key}={value}")]);
        }
        args
    }

    pub fn refresh_card(&mut self) {
        self.card = system::card(self.folders.var("VI_GPU"));
    }
}
