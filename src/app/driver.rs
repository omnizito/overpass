//! PengVIn's driver switch, in a terminal for confirmation and sudo.

use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::folders::Folders;

fn runs(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|found| found.is_file() && found.permissions().mode() & 0o111 != 0)
}

fn which(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH")?;
    env::split_paths(&path)
        .map(|folder| folder.join(name))
        .find(|path| runs(path))
}

/// The terminal that asks for confirmation, with everything it runs.
pub fn terminal(folders: &Folders, target: &str) -> Result<Command, String> {
    let runtime = folders.root.join("bin/vi-rtx8");
    if !runs(&runtime) {
        return Err("The native executable is missing. Build it with ./build.sh.".to_owned());
    }
    let flock = which("flock").ok_or("Driver switching needs flock from util-linux.")?;
    let terminals: [(&str, &[&str]); 4] = [
        ("konsole", &["--separate", "--hold", "-e"]),
        ("kitty", &["--hold"]),
        ("alacritty", &["--hold", "-e"]),
        ("xterm", &["-hold", "-e"]),
    ];
    let found = terminals
        .into_iter()
        .find_map(|(name, args)| Some((which(name)?, args)));
    let (program, args) =
        found.ok_or("Install Konsole, Kitty, Alacritty or xterm to confirm the switch in a terminal.")?;
    let mut command = Command::new(program);
    command.args(args).arg(flock).args(["--nonblock", "--verbose"]);
    command
        .arg(folders.local().join("session.lock"))
        .arg(runtime)
        .args(["driver", target]);
    if target == "nouveau" {
        let deps = format!("paths.deps={}", folders.deps().display());
        command.args(["--patched", "--set", &deps]);
    }
    command.current_dir(&folders.root);
    Ok(command)
}

/// A switch to Nouveau waits to be kept or undone.
pub fn pending() -> bool {
    let mut command = Command::new("systemctl");
    let status = command
        .args(["is-active", "--quiet", "pengvin-driver.service"])
        .status();
    status.is_ok_and(|status| status.success())
}

/// What the player can do now: the button and what it asks of PengVIn.
pub fn choices(driver: &str, pending: bool) -> Vec<(&'static str, &'static str)> {
    match driver {
        _ if pending => vec![("Keep Nouveau", "keep"), ("Undo the switch", "nvidia")],
        "nvidia" => vec![("Switch to Nouveau", "nouveau")],
        "nouveau" => vec![("Switch to NVIDIA", "nvidia")],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn switching_needs_the_program() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_owned();
        let folders = Folders {
            home: root.join("home"),
            system: root.to_owned(),
            root,
            vars: HashMap::new(),
        };
        assert!(terminal(&folders, "nvidia").unwrap_err().contains("missing"));
        assert_eq!(choices("nvidia", false), [("Switch to Nouveau", "nouveau")]);
        assert_eq!(choices("nouveau", true).len(), 2);
        assert!(choices("", false).is_empty());
    }
}
