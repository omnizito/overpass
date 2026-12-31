//! The two graphics components that PengVIn builds on this PC.

use std::fs;
use std::path::Path;

use clap::ValueEnum;

#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
pub enum Component {
    /// The Vulkan driver the game uses
    #[value(name = "mesa")]
    Nvk,
    /// The kernel module for playing without NVIDIA's own driver
    Nouveau,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Current,
    /// Made for another version of PengVIn, the kernel or a system library.
    Old,
    Missing,
    /// PengVIn does not support the running kernel.
    Unsupported,
}

impl Component {
    pub const ALL: [Self; 2] = [Self::Nvk, Self::Nouveau];

    /// What PengVIn's setup calls it.
    pub fn step(self) -> &'static str {
        match self {
            Self::Nvk => "mesa",
            Self::Nouveau => "nouveau",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Nvk => "Patched NVK",
            Self::Nouveau => "Nouveau module",
        }
    }

    /// Whether some version of it is there.
    fn installed(self, deps: &Path) -> bool {
        match self {
            Self::Nvk => deps.join("nvk-inst/lib/libvulkan_nouveau.so").is_file(),
            Self::Nouveau => fs::read_dir(deps.join("nouveau"))
                .into_iter()
                .flatten()
                .flatten()
                .any(|kernel| kernel.path().join("patches").is_file()),
        }
    }
}

/// Read what PengVIn's setup says it would do.
pub fn states(plan: &str, deps: &Path) -> Vec<(Component, State)> {
    let state = |component: Component| {
        let mut lines = plan
            .lines()
            .filter_map(|line| line.split_once(char::is_whitespace));
        let (_, text) = lines.find(|(step, _)| *step == component.step())?;
        let state = match text.trim() {
            text if text.starts_with("current") => State::Current,
            text if text.starts_with("cannot") => State::Unsupported,
            _ if component.installed(deps) => State::Old,
            _ => State::Missing,
        };
        Some((component, state))
    };
    Component::ALL.into_iter().filter_map(state).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_plan() {
        let deps = tempfile::tempdir().unwrap();
        let states = |plan: &str| states(plan, deps.path());
        let plan = "NVK      The card runs it.\nmesa     current in /deps\nnouveau  would fetch the source of linux-7.4";
        assert_eq!(
            states(plan),
            [
                (Component::Nvk, State::Current),
                (Component::Nouveau, State::Missing)
            ]
        );
        // One for an earlier kernel counts as an old one.
        let kernel = deps.path().join("nouveau/7.3.0");
        fs::create_dir_all(&kernel).unwrap();
        fs::write(kernel.join("patches"), "").unwrap();
        assert_eq!(states(plan)[1].1, State::Old);
        let plan = "mesa  would build it\nnouveau  cannot build for Linux 6.1";
        let found = [State::Missing, State::Unsupported];
        assert_eq!(
            states(plan).iter().map(|(_, state)| *state).collect::<Vec<_>>(),
            found
        );
        assert!(states("").is_empty());
    }
}
