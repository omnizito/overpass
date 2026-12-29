//! PengVIn's CPU priority service, which also keeps the game's memory out of swap.
//! It only serves the programs on a list that belongs to the administrator.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const PROGRAM: &str = "usr/local/libexec/pengvin-priority";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Priority {
    /// The service comes with the separate PengVIn.
    Missing,
    Off,
    On,
}

/// The service of a user, below the folder of the system.
pub struct Service {
    system: PathBuf,
    user: u32,
}

impl Service {
    pub fn new(system: &Path) -> Self {
        Self {
            system: system.to_owned(),
            user: rustix::process::getuid().as_raw(),
        }
    }

    /// Whether it would serve this program.
    pub fn state(&self, program: &Path) -> Priority {
        if !self.system.join(PROGRAM).is_file() {
            return Priority::Missing;
        }
        let list = self.system.join(format!("etc/pengvin-priority/{}", self.user));
        let list = fs::read_to_string(list).unwrap_or_default();
        let program = fs::canonicalize(program).ok();
        let listed = program.is_some() && list.lines().any(|line| fs::canonicalize(line).ok() == program);
        let socket = format!("run/pengvin-priority/{}.sock", self.user);
        if listed && self.system.join(socket).exists() {
            Priority::On
        } else {
            Priority::Off
        }
    }

    /// Add this program to the list. The desktop asks for the password.
    pub fn turn_on(&self, program: &Path) -> Command {
        let program = fs::canonicalize(program).unwrap_or_else(|_| program.to_owned());
        let mut command = Command::new("pkexec");
        command
            .arg(self.system.join(PROGRAM))
            .args(["install", &self.user.to_string()])
            .arg(program)
            .stdin(Stdio::null());
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_only_listed_programs() {
        let folder = tempfile::tempdir().unwrap();
        let write = |name: &str, text: &str| {
            let path = folder.path().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, text).unwrap();
            path
        };
        let service = Service::new(folder.path());
        let game = write("bin/vi-rtx8", "");
        assert_eq!(service.state(&game), Priority::Missing);
        write(PROGRAM, "");
        assert_eq!(service.state(&game), Priority::Off);
        write(&format!("run/pengvin-priority/{}.sock", service.user), "");
        let list = format!("etc/pengvin-priority/{}", service.user);
        write(&list, "/another/pengvin\n/missing\n");
        assert_eq!(service.state(&game), Priority::Off);
        assert_eq!(service.state(Path::new("/missing")), Priority::Off);
        write(&list, &format!("/another/pengvin\n{}\n", game.display()));
        assert_eq!(service.state(&game), Priority::On);
        let command = service.turn_on(&game);
        let last = command.get_args().last().unwrap().to_owned();
        assert_eq!(Path::new(&last), fs::canonicalize(&game).unwrap());
    }
}
