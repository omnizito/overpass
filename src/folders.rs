//! Where everything is. Tests make their own, so nothing here is global.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::{env, fs, io};

const SAVES: &str = "share/PengVIn/saves/7952987A";

#[derive(Clone, Debug)]
pub struct Folders {
    pub root: PathBuf,
    pub home: PathBuf,
    /// The root of the system.
    pub system: PathBuf,
    /// The environment that the game and other programs start with.
    pub vars: HashMap<OsString, OsString>,
}

impl Folders {
    /// The project folder is the one that holds `bin/overpass`, unless OVERPASS_ROOT names another.
    pub fn current() -> io::Result<Self> {
        let vars: HashMap<_, _> = env::vars_os().collect();
        let root = match vars.get(OsStr::new("OVERPASS_ROOT")) {
            Some(root) => fs::canonicalize(root)?,
            None => {
                let program = fs::canonicalize(env::current_exe()?)?;
                let root = program.ancestors().nth(2);
                root.ok_or_else(|| io::Error::other("Overpass is outside its folder."))?
                    .to_owned()
            }
        };
        let home = env::home_dir().ok_or_else(|| io::Error::other("No home folder."))?;
        let system = "/".into();
        Ok(Self {
            root,
            home,
            system,
            vars,
        })
    }

    pub fn var(&self, name: &str) -> Option<&str> {
        self.vars.get(OsStr::new(name))?.to_str()
    }

    fn chosen(&self, name: &str, default: PathBuf) -> PathBuf {
        resolved(&self.vars.get(OsStr::new(name)).map_or(default, PathBuf::from))
    }

    pub fn local(&self) -> PathBuf {
        self.root.join(".local")
    }

    pub fn logs(&self) -> PathBuf {
        self.local().join("logs")
    }

    pub fn backups(&self) -> PathBuf {
        self.local().join("backups")
    }

    pub fn telemetry(&self) -> PathBuf {
        self.logs().join("telemetry")
    }

    pub fn runs(&self) -> PathBuf {
        self.local().join("state/PengVIn/runs")
    }

    pub fn preferences(&self) -> PathBuf {
        self.local().join("config/launcher.json")
    }

    pub fn private_saves(&self) -> PathBuf {
        self.local().join(SAVES)
    }

    pub fn pengvin_saves(&self) -> PathBuf {
        self.home.join(".local").join(SAVES)
    }

    pub fn game(&self) -> PathBuf {
        self.chosen("VI_GAME", self.home.join("gta/GTA6.v1.0.2.1"))
    }

    pub fn core(&self) -> PathBuf {
        self.chosen("VI_CORE", self.root.join("bin/vi-rtx8"))
    }

    pub fn deps(&self) -> PathBuf {
        self.chosen("VI_DEPS", self.local().join("deps"))
    }
}

/// Follow links when the path exists.
fn resolved(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_owned())
}
