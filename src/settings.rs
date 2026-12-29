//! The app's own settings file and the two presets.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::folders::Folders;
use crate::options::{self, Options};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum Preset {
    #[default]
    Rtx8,
    Lean,
}

impl Preset {
    pub const ALL: [Self; 2] = [Self::Rtx8, Self::Lean];

    /// The name of its file.
    pub fn name(self) -> &'static str {
        ["rtx8", "lean"][self as usize]
    }

    pub fn title(self) -> &'static str {
        ["Balanced", "Lean"][self as usize]
    }

    /// What it changes in the preset file.
    pub fn changes(self) -> Options {
        let changes: &[(&str, &str)] = match self {
            Self::Rtx8 => &[],
            Self::Lean => &[
                ("display.output", "1600x900"),
                ("display.texture_detail", "half"),
                ("display.upscaler_quality", "performance"),
                ("graphics.lod_scale", "0.7"),
            ],
        };
        changes
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    }

    /// Every value it starts the game with. The in-game menu writes to the same file.
    pub fn values(self, folders: &Folders) -> Result<Options, String> {
        let mut path = folders.local().join(format!("config/{}.toml", self.name()));
        if !path.exists() {
            path = folders.root.join("profiles/rtx8.toml");
        }
        let text = fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let config: toml::Table = text
            .parse()
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let mut values: Options = options::entries()
            .filter_map(|entry| Some((entry.key.to_owned(), entry.default?.to_owned())))
            .collect();
        for name in ["display", "graphics", "run"] {
            let Some(section) = config.get(name) else { continue };
            let section = section
                .as_table()
                .ok_or_else(|| format!("[{name}] is not a section"))?;
            for (key, value) in section {
                values.insert(format!("{name}.{key}"), plain(value));
            }
        }
        values.extend(self.changes());
        Ok(values)
    }
}

/// A TOML value as `--option` takes it.
fn plain(value: &toml::Value) -> String {
    match value {
        toml::Value::String(text) => text.to_lowercase(),
        toml::Value::Float(number) => format!("{number:?}"),
        other => other.to_string().to_lowercase(),
    }
}

/// `launcher.json`. Anything missing or unusable is None or empty.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boost: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimize: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remember: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updates: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_saves: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<usize>,
    /// By preset name.
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub overrides: IndexMap<String, Options>,
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub profiles: IndexMap<String, Options>,
}

impl Settings {
    pub fn read(path: &Path) -> Self {
        let data = fs::read(path)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok());
        let Some(Value::Object(mut data)) = data else {
            return Self::default();
        };
        migrate(&mut data);
        let switch = |key| data.get(key).and_then(Value::as_bool);
        let named = |key| data.get(key).and_then(Value::as_object).into_iter().flatten();
        Self {
            boost: switch("boost"),
            minimize: switch("minimize"),
            remember: switch("remember"),
            updates: switch("updates"),
            shared_saves: switch("shared_saves"),
            game: data
                .get("game")
                .and_then(Value::as_str)
                .filter(|p| p.starts_with('/'))
                .map(str::to_owned),
            preset: data
                .get("preset")
                .and_then(Value::as_u64)
                .and_then(|index| usize::try_from(index).ok())
                .filter(|&index| index < Preset::ALL.len()),
            overrides: Preset::ALL
                .iter()
                .filter_map(|preset| {
                    let options = options::valid(data.get("overrides")?.get(preset.name())?);
                    (!options.is_empty()).then(|| (preset.name().to_owned(), options))
                })
                .collect(),
            profiles: named("profiles")
                .filter(|(name, _)| !name.trim().is_empty() && name.chars().count() <= 40)
                .map(|(name, value)| (name.clone(), options::valid(value), value))
                .filter(|(_, options, value)| {
                    !options.is_empty() && value.as_object().is_some_and(|all| all.len() == options.len())
                })
                .map(|(name, options, _)| (name, options))
                .collect(),
        }
    }

    /// Replace the file whole, so that a crash never leaves half of it.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let folder = path
            .parent()
            .ok_or_else(|| io::Error::other("The settings file has no folder."))?;
        fs::create_dir_all(folder)?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        file.persist(path)?;
        Ok(())
    }
}

/// Read files written before the app had a single runtime.
fn migrate(data: &mut Map<String, Value>) {
    for (new, old) in [("preset", "mode0"), ("profiles", "library0")] {
        if !data.contains_key(new) {
            let value = data.get(old).cloned().unwrap_or_default();
            data.insert(new.into(), value);
        }
    }
    if !data.contains_key("overrides") {
        let old = |index| data.get(&format!("profile0{index}")).cloned().unwrap_or_default();
        let overrides = Preset::ALL
            .iter()
            .enumerate()
            .map(|(i, preset)| (preset.name().to_owned(), old(i)));
        let overrides = Value::Object(overrides.collect());
        data.insert("overrides".into(), overrides);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(text: &str) -> Settings {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("launcher.json");
        fs::write(&path, text).unwrap();
        Settings::read(&path)
    }

    fn lite() -> Value {
        json!({"display.frame_generation": "lite", "display.frame_generation_frames": "2"})
    }

    #[test]
    fn unusable_settings_are_ignored() {
        assert_eq!(read("{bad"), Settings::default());
        assert_eq!(read("[]"), Settings::default());
        let data = json!({
            "preset": 30,
            "boost": 1,
            "game": "relative",
            "overrides": {"rtx8": {"display.output": "bad", "adaptive": "true", "driver.gpu": "x"}},
            "profiles": {"bad": {"display.output": "invalid"}, "other": {"x": 4}, " ": lite(), "empty": {}},
        });
        let expected = json!({"overrides": {"rtx8": {"adaptive": "true"}}});
        assert_eq!(serde_json::to_value(read(&data.to_string())).unwrap(), expected);
    }

    #[test]
    fn settings_of_the_old_launcher() {
        let old = json!({
            "runtime": 0, "mode0": 1, "shared_saves": true, "library0": {"Mine": lite()}, "profile00": lite(),
        });
        let expected = json!({
            "preset": 1, "shared_saves": true, "profiles": {"Mine": lite()}, "overrides": {"rtx8": lite()},
        });
        for data in [&old, &expected] {
            assert_eq!(serde_json::to_value(read(&data.to_string())).unwrap(), expected);
        }
    }

    #[test]
    fn saved_settings_read_back() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("config/launcher.json");
        let mut settings = Settings {
            boost: Some(false),
            preset: Some(1),
            ..Settings::default()
        };
        settings
            .profiles
            .insert("DLSS Lite 2×".into(), options::valid(&lite()));
        settings.save(&path).unwrap();
        settings.save(&path).unwrap();
        assert_eq!(Settings::read(&path), settings);
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }
}
