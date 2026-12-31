//! The game's command line: play, check, shaders, setup and benchmark.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use clap::{Parser, ValueEnum};
use indexmap::IndexMap;
use rustix::thread::{CpuSet, sched_getaffinity, sched_setaffinity};

use crate::benchmark;
use crate::components::Component;
use crate::folders::Folders;
use crate::logs::pattern;
use crate::options::{self, Options};
use crate::settings::{Preset, Settings};
use crate::telemetry::Recording;

pub const EXE: &str = "game_scarlett_master.exe";
const ICD: &str = "nvk-inst/share/vulkan/icd.d/nouveau_icd.x86_64.json";
/// The settings that `check` prints from PengVIn's plan.
const PLAN: [&str; 15] = [
    "paths.saves",
    "title.console",
    "display.output",
    "display.upscaler",
    "display.upscaler_quality",
    "display.texture_detail",
    "display.frame_generation",
    "display.frame_generation_frames",
    "display.frame_generation_guard",
    "display.frame_interval",
    "display.frame_latency",
    "display.fog_smoothing",
    "driver.gpu",
    "driver.vulkan",
    "memory",
];

/// Why a command stopped, and the code to exit with.
#[derive(Debug)]
pub struct Stop {
    pub message: String,
    pub code: u8,
}

impl From<String> for Stop {
    fn from(message: String) -> Self {
        Self { message, code: 1 }
    }
}

impl From<&str> for Stop {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

impl From<io::Error> for Stop {
    fn from(error: io::Error) -> Self {
        error.to_string().into()
    }
}

type Outcome<T = ()> = Result<T, Stop>;

fn require(condition: bool, message: impl Into<Stop>) -> Outcome {
    if condition { Ok(()) } else { Err(message.into()) }
}

#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
pub enum Action {
    Play,
    Check,
    Shaders,
    Setup,
    Benchmark,
}

#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
pub enum Saves {
    Private,
    Pengvin,
}

/// Start the game with this local build, or prepare and check it. The Overpass app runs this.
#[derive(Debug, Parser)]
pub struct Arguments {
    #[arg(value_enum, default_value = "play")]
    command: Action,
    #[arg(long, value_enum, default_value = "rtx8")]
    preset: Preset,
    /// Disable adaptive native texture detail
    #[arg(long)]
    fixed: bool,
    /// Graphics override, more than one is fine
    #[arg(long = "option", value_name = "KEY=VALUE")]
    options: Vec<String>,
    /// Native save location, defaults to the launcher choice
    #[arg(long, value_enum)]
    saves: Option<Saves>,
    /// Prepare only recorded pipelines, with shaders
    #[arg(long)]
    first_uses: bool,
    /// Set up only this component, more than one is fine
    #[arg(long = "step", value_enum, value_name = "COMPONENT")]
    steps: Vec<Component>,
    /// Say what setup would do, and change nothing
    #[arg(long)]
    plan: bool,
}

fn check_files(base: &Path, names: &[&str]) -> Outcome {
    for name in names {
        let file = base.join(name);
        let usable = fs::metadata(&file).is_ok_and(|found| found.is_file() && found.len() > 0);
        require(usable, format!("Missing or empty file {}", file.display()))?;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
struct Gpu {
    /// As PengVIn takes it, `10de:28e0`.
    device: String,
    /// The kernel module in use.
    driver: String,
}

fn gpu(drm: &Path, pick: Option<&str>) -> Outcome<Gpu> {
    let hex = |path: PathBuf| {
        let text = fs::read_to_string(path).ok()?;
        u32::from_str_radix(text.trim().trim_start_matches("0x"), 16).ok()
    };
    let mut devices = Vec::new();
    for entry in fs::read_dir(drm).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let digits = name
            .to_str()
            .and_then(|name| name.strip_prefix("card"))
            .unwrap_or_default();
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            continue;
        }
        let device = entry.path().join("device");
        if hex(device.join("vendor")) != Some(0x10de) {
            continue;
        }
        let Some(id) = hex(device.join("device")) else {
            continue;
        };
        let driver = fs::canonicalize(device.join("driver")).unwrap_or_default();
        let driver = driver
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        devices.push(Gpu {
            device: format!("10de:{id:04x}"),
            driver,
        });
    }
    if let Some(pick) = pick.filter(|pick| !pick.is_empty()) {
        devices.retain(|found| found.device == pick.to_lowercase());
    }
    require(!devices.is_empty(), "No active NVIDIA DRM device found.")?;
    if devices.len() > 1 {
        let mut found: Vec<_> = devices
            .iter()
            .map(|gpu| format!("{} ({})", gpu.device, gpu.driver))
            .collect();
        found.sort();
        return Err(format!("Select a GPU using VI_GPU=10de:xxxx. Found {}", found.join(", ")).into());
    }
    Ok(devices.remove(0))
}

/// NVK needs a version of the module whose interface it knows.
fn supported_module(version: &str) -> bool {
    let first = version.lines().next().unwrap_or_default();
    version.contains("Open Kernel Module") && pattern!(r"\b62[01]\.[0-9]+").is_match(first)
}

/// Count the bound images, all of which must have every import.
fn check_binding(binding: &str) -> Outcome<usize> {
    let images: IndexMap<_, _> = pattern!(r"(?m)^bound\s+([^:\n]+): [^\n]*?, ([0-9]+) missing")
        .captures_iter(binding)
        .map(|found| {
            (
                found.get(1).map_or("", |name| name.as_str()),
                found[2].bytes().all(|digit| digit == b'0'),
            )
        })
        .collect();
    let complete = images.contains_key(EXE) && images.len() >= 8 && images.values().all(|&whole| whole);
    require(complete, "Binding incomplete. See .local/logs/native-bind.txt.")?;
    Ok(images.len())
}

/// Keep simultaneous offline pipeline creation within this laptop's RAM.
fn shader_cpus(allowed: &BTreeSet<usize>, memory: u64, topology: &Path) -> BTreeSet<usize> {
    if memory > 20 << 30 || allowed.len() <= 6 {
        return allowed.clone();
    }
    let mut cores = IndexMap::new();
    for &cpu in allowed {
        let siblings = topology.join(format!("cpu{cpu}/topology/thread_siblings_list"));
        let siblings = fs::read_to_string(siblings).unwrap_or_else(|_| cpu.to_string());
        cores.entry(siblings.trim().to_owned()).or_insert(cpu);
    }
    cores.into_values().take(6).collect()
}

/// Limits this thread, and what it starts, to some CPUs until dropped.
struct Limit(CpuSet);

impl Limit {
    fn new(cpus: &BTreeSet<usize>, before: CpuSet) -> io::Result<Self> {
        let mut set = CpuSet::new();
        cpus.iter().for_each(|&cpu| set.set(cpu));
        sched_setaffinity(None, &set)?;
        Ok(Self(before))
    }
}

impl Drop for Limit {
    fn drop(&mut self) {
        let _ = sched_setaffinity(None, &self.0);
    }
}

fn plugged_in() -> bool {
    let is = |path: PathBuf, value: &str| fs::read_to_string(path).is_ok_and(|text| text.trim() == value);
    let supplies = fs::read_dir("/sys/class/power_supply")
        .into_iter()
        .flatten()
        .flatten();
    supplies
        .map(|entry| entry.path())
        .any(|path| is(path.join("type"), "Mains") && is(path.join("online"), "1"))
}

/// A performance profile that lasts as long as this connection, even after a crash.
fn performance(folders: &Folders) -> Option<zbus::blocking::Connection> {
    if folders.var("VI_POWER") == Some("off") || !plugged_in() {
        return None;
    }
    let service = "org.freedesktop.UPower.PowerProfiles";
    let hold = || {
        let bus = zbus::blocking::Connection::system()?;
        let request = ("performance", "VI game session", "vi-rtx8");
        bus.call_method(
            Some(service),
            "/org/freedesktop/UPower/PowerProfiles",
            Some(service),
            "HoldProfile",
            &request,
        )?;
        zbus::Result::Ok(bus)
    };
    match hold() {
        Ok(bus) => {
            println!("Performance profile requested for this session.");
            Some(bus)
        }
        Err(_) => {
            println!("Performance profile unavailable. Keeping current power settings.");
            None
        }
    }
}

/// Runs programs with the environment that keeps the game's files in `.local`.
struct Programs {
    env: Vec<(OsString, OsString)>,
    local: PathBuf,
}

impl Programs {
    fn command(&self, program: &OsStr, args: &[OsString]) -> Command {
        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .envs(self.env.iter().map(|(key, value)| (key, value)));
        command
    }

    fn done(&self, status: ExitStatus) -> Outcome {
        use std::os::unix::process::ExitStatusExt;
        if status.success() {
            return Ok(());
        }
        // A signal gives a negative status and exits as in a shell.
        let signal = status.signal().unwrap_or_default();
        let shown = status.code().unwrap_or(-signal);
        let message = format!(
            "Runtime exited with status {shown}. Logs are under {}.",
            self.local.display()
        );
        Err(Stop {
            message,
            code: u8::try_from(status.code().unwrap_or(128 + signal)).unwrap_or(1),
        })
    }

    fn run(&self, program: &Path, args: &[OsString]) -> Outcome {
        let status = self.command(program.as_os_str(), args).status();
        self.done(status.map_err(|error| cannot_run(program, &error))?)
    }

    fn output(&self, mut command: Command) -> Outcome<String> {
        let output = command.stderr(Stdio::inherit()).output();
        let output = output.map_err(|error| cannot_run(Path::new(command.get_program()), &error))?;
        self.done(output.status)?;
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

fn cannot_run(program: &Path, error: &io::Error) -> Stop {
    format!("Cannot run {}. {error}", program.display()).into()
}

/// One command and everything it needs.
struct Session<'a> {
    folders: &'a Folders,
    core: PathBuf,
    game: PathBuf,
    gpu: Gpu,
    programs: Programs,
    flags: Vec<OsString>,
}

impl<'a> Session<'a> {
    /// Prepare the folders, the environment and PengVIn's own arguments.
    fn new(
        folders: &'a Folders,
        args: &Arguments,
        options: &Options,
        saves: Saves,
        gpu: Gpu,
    ) -> Outcome<Self> {
        let (local, deps, game) = (folders.local(), folders.deps(), folders.game());
        let mut env = folders.vars.clone();
        for (key, folder) in [
            ("DATA", "share"),
            ("CONFIG", "config"),
            ("STATE", "state"),
            ("CACHE", "xdgcache"),
        ] {
            let path = local.join(folder);
            fs::create_dir_all(&path)?;
            env.insert(format!("XDG_{key}_HOME").into(), path.into());
        }
        let privacy = local.join("config/PengVIn/iroh");
        if !privacy.exists() {
            fs::create_dir_all(local.join("config/PengVIn"))?;
            fs::write(privacy, "blocked\n")?;
        }
        let fixed = args.fixed || options.get("adaptive").is_some_and(|value| value == "false");
        env.insert("VI_ADAPTIVE_MIPS".into(), if fixed { "0" } else { "1" }.into());
        let config = local.join(format!("config/{}.toml", args.preset.name()));
        if !config.exists() {
            fs::copy(folders.root.join("profiles/rtx8.toml"), &config)?;
        }
        let save_dir = match saves {
            Saves::Private => folders.private_saves(),
            Saves::Pengvin => folders.pengvin_saves(),
        };
        let usable = saves == Saves::Private || save_dir.join("saves").is_dir();
        require(usable, "PengVIn saves missing. Select the private copy in Saves.")?;
        let save_dir = if args.command == Action::Benchmark {
            let copy = local
                .join("benchmark-saves")
                .join(save_dir.file_name().unwrap_or_default());
            benchmark::prepare(&save_dir, &copy)?;
            copy
        } else {
            save_dir
        };
        let mut flags: Vec<OsString> = vec![
            "--config".into(),
            config.into(),
            "--game".into(),
            game.clone().into(),
        ];
        let mut set = |key: &str, value: &OsStr| {
            let mut pair = OsString::from(format!("{key}="));
            pair.push(value);
            flags.extend(["--set".into(), pair]);
        };
        set("paths.deps", deps.as_os_str());
        set("paths.saves", save_dir.parent().unwrap_or(&save_dir).as_os_str());
        set("driver.gpu", gpu.device.as_ref());
        set("driver.vulkan", "nvk".as_ref());
        let mut overrides = args.preset.changes();
        overrides.extend(options.clone());
        for (key, value) in overrides.iter().filter(|(key, _)| *key != "adaptive") {
            set(key, value.as_ref());
        }
        let programs = Programs {
            env: env.into_iter().collect(),
            local,
        };
        Ok(Self {
            folders,
            core: folders.core(),
            game,
            gpu,
            programs,
            flags,
        })
    }

    fn arguments(&self, before: &[&str], after: &[&str]) -> Vec<OsString> {
        let before = before.iter().map(OsString::from);
        before
            .chain(self.flags.iter().cloned())
            .chain(after.iter().map(OsString::from))
            .collect()
    }

    fn check(&self) -> Outcome {
        let mut query = self
            .programs
            .command("vulkaninfo".as_ref(), &["--summary".into()]);
        query
            .env("VK_DRIVER_FILES", self.folders.deps().join(ICD))
            .env("NVK_EXPERIMENTAL", "dlss,late_binds");
        let info = self.programs.output(query)?;
        let id = format!(r"(?i)deviceID\s*=\s*0x{}\b", &self.gpu.device[5..]);
        let found = regex::Regex::new(&id).is_ok_and(|id| id.is_match(&info));
        require(
            info.contains("DRIVER_ID_MESA_NVK") && found,
            "The installed NVK did not enumerate the requested NVIDIA GPU.",
        )?;
        if let Some(name) = info.lines().find(|line| line.contains("deviceName")) {
            println!("{}", name.trim());
        }
        let logs = self.folders.logs();
        let core = self.core.as_os_str();
        let plan = self
            .programs
            .command(core, &self.arguments(&["run"], &["--dry-run"]));
        let plan = self.programs.output(plan)?;
        fs::write(logs.join("native-plan.txt"), &plan)?;
        for line in plan.lines() {
            let words: Vec<_> = line.split_whitespace().collect();
            if words.len() > 1 && PLAN.contains(&words[0]) {
                println!("{}", words.join(" "));
            }
        }
        let binding = self.programs.command(core, &self.arguments(&["bind"], &[]));
        let binding = self.programs.output(binding)?;
        fs::write(logs.join("native-bind.txt"), &binding)?;
        println!(
            "Bound {} images without missing imports.",
            check_binding(&binding)?
        );
        Ok(())
    }

    /// Setup does not take the game's folder.
    fn setup(&self, steps: &[Component], plan: bool) -> Outcome {
        let mut after: Vec<_> = steps.iter().map(|component| component.step()).collect();
        if plan {
            after.push("--dry-run");
        }
        let mut args = self.arguments(&["setup"], &after);
        args.retain(|arg| arg != "--game" && arg != self.game.as_os_str());
        self.programs.run(&self.core, &args)
    }

    fn shaders(&self, first_uses: bool) -> Outcome {
        let before = sched_getaffinity(None).map_err(io::Error::from)?;
        let allowed: BTreeSet<_> = (0..CpuSet::MAX_CPU).filter(|&cpu| before.is_set(cpu)).collect();
        let system = rustix::system::sysinfo();
        #[allow(clippy::useless_conversion)] // The type differs between platforms.
        let memory = u64::from(system.totalram) * u64::from(system.mem_unit);
        let selected = shader_cpus(&allowed, memory, Path::new("/sys/devices/system/cpu"));
        let limit = if selected == allowed {
            None
        } else {
            Some(Limit::new(&selected, before)?)
        };
        if limit.is_some() {
            println!("Offline shader build using {} CPU(s).", selected.len());
        }
        let after: &[&str] = if first_uses {
            &["compile", "--first-uses"]
        } else {
            &["compile"]
        };
        self.programs
            .run(&self.core, &self.arguments(&["shaders"], after))
    }

    /// PengVIn's route through the city, with a copy of the save. The report is kept with the logs.
    fn benchmark(&self) -> Outcome {
        println!("The benchmark can freeze or restart the PC, like the game. Save other work first.");
        let folder = self.folders.logs().join("benchmarks");
        fs::create_dir_all(&folder)?;
        let report = folder.join(chrono::Utc::now().format("%Y%m%d-%H%M%S.json").to_string());
        let _profile = performance(self.folders);
        let _recording = Recording::start(self.folders);
        let mut arguments = self.arguments(&["benchmark"], &["--allow-fg", "--export"]);
        arguments.push(report.clone().into());
        self.programs.run(&self.core, &arguments)?;
        println!("Benchmark report: {}", report.display());
        Ok(())
    }

    fn play(&self) -> Outcome {
        println!("PengVIn NVIDIA preview can freeze or restart the PC. Save other work before playing.");
        // Ctrl+C also reaches the game. Wait for it to close, or stop on a second one.
        let interrupted = Arc::new(AtomicBool::new(false));
        signal_hook::flag::register_conditional_shutdown(2, 130, Arc::clone(&interrupted))?;
        signal_hook::flag::register(2, interrupted)?;
        let _profile = performance(self.folders);
        let _recording = Recording::start(self.folders);
        self.programs.run(&self.core, &self.arguments(&["run"], &[]))
    }
}

/// What the kernel module and the files must be like before PengVIn starts.
fn check_build(folders: &Folders, action: Action, gpu: &Gpu) -> Outcome {
    require(
        folders.core().is_file(),
        "Build the native runtime with ./build.sh first.",
    )?;
    match gpu.driver.as_str() {
        "nouveau" => {}
        "nvidia" => {
            let version = fs::read_to_string("/proc/driver/nvidia/version")?;
            require(
                supported_module(&version),
                "This NVK build requires NVIDIA open 620 or 621, or Nouveau. No driver changes made.",
            )?;
        }
        _ => return Err("NVK needs Nouveau or NVIDIA open 620 or 621.".into()),
    }
    if action == Action::Setup {
        return Ok(()); // Setup is what brings these files.
    }
    check_files(
        &folders.deps(),
        &[
            ICD,
            "nvk-inst/lib/libvulkan_nouveau.so",
            "dlss/libnvidia-ngx-dlss.so",
        ],
    )
}

pub fn run(folders: &Folders, args: &Arguments) -> Outcome {
    let usage = |message: String| Stop { message, code: 2 };
    if args.first_uses && args.command != Action::Shaders {
        return Err(usage("--first-uses requires the shaders command".to_owned()));
    }
    let options = options::checked(&args.options).map_err(usage)?;
    let shared = || Settings::read(&folders.preferences()).shared_saves == Some(true);
    let saves = args
        .saves
        .unwrap_or_else(|| if shared() { Saves::Pengvin } else { Saves::Private });
    require(
        cfg!(all(target_os = "linux", target_arch = "x86_64")),
        "Needs x86-64 Linux.",
    )?;
    let features = fs::read_to_string("/proc/cpuinfo")?;
    require(
        features.split_whitespace().any(|word| word == "avx2"),
        "Needs AVX2.",
    )?;
    let archives = [
        "shaders.rpf",
        "levels.rpf",
        "data.rpf",
        "audio.rpf",
        "common.rpf",
        "MicrosoftGame.Config",
    ];
    check_files(&folders.game(), &[EXE])?;
    check_files(&folders.game(), &archives)?;
    let gpu = gpu(Path::new("/sys/class/drm"), folders.var("VI_GPU"))?;
    let action = args.command.to_possible_value();
    let action = action.as_ref().map_or("", |value| value.get_name());
    println!(
        "VI   {}   {}   {action}   {}",
        gpu.device,
        gpu.driver,
        args.preset.name()
    );
    fs::create_dir_all(folders.logs())?;
    let lock = File::options()
        .append(true)
        .create(true)
        .open(folders.local().join("session.lock"))?;
    // A plan changes nothing, so it neither waits for the game nor keeps it from starting.
    if !(args.command == Action::Setup && args.plan) {
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err("Another instance is active in this folder.".into());
            }
            Err(TryLockError::Error(error)) => return Err(error.into()),
        }
    }
    check_build(folders, args.command, &gpu)?;
    let session = Session::new(folders, args, &options, saves, gpu)?;
    match args.command {
        Action::Play => session.play(),
        Action::Check => session.check(),
        Action::Shaders => session.shaders(args.first_uses),
        Action::Setup => session.setup(&args.steps, args.plan),
        Action::Benchmark => session.benchmark(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn driver_branches() {
        for branch in [620, 621] {
            assert!(supported_module(&format!(
                "NVRM version: NVIDIA Open Kernel Module {branch}.10"
            )));
        }
        for version in [
            "Open Kernel Module 622.1",
            "NVIDIA Kernel Module 621.2",
            "Open Kernel Module 1620.1",
            "",
        ] {
            assert!(!supported_module(version), "{version}");
        }
    }

    #[test]
    fn full_binding_required() {
        let names = (0..7)
            .map(|index| format!("lib{index}.dll"))
            .chain([EXE.to_owned()]);
        let lines: Vec<_> = names
            .map(|name| format!("bound  {name}: 1 hle/title, 4 win32, 0 missing"))
            .collect();
        let complete = lines.join("\n");
        assert_eq!(check_binding(&complete).unwrap(), 8);
        for bad in [
            complete.replace(EXE, "other.exe"),
            lines[1..].join("\n"),
            complete.replacen("0 missing", "2 missing", 1),
            String::new(),
        ] {
            assert!(
                check_binding(&bad)
                    .unwrap_err()
                    .message
                    .contains("Binding incomplete")
            );
        }
    }

    #[test]
    fn offline_shader_cores() {
        let folder = tempfile::tempdir().unwrap();
        for cpu in 0..12 {
            let topology = folder.path().join(format!("cpu{cpu}/topology"));
            fs::create_dir_all(&topology).unwrap();
            let first = cpu / 2 * 2;
            fs::write(
                topology.join("thread_siblings_list"),
                format!("{first}-{}\n", first + 1),
            )
            .unwrap();
        }
        let allowed: BTreeSet<_> = (0..12).collect();
        let few = BTreeSet::from([2, 4]);
        let cores: BTreeSet<_> = (0..12).step_by(2).collect();
        assert_eq!(shader_cpus(&allowed, 16 << 30, folder.path()), cores);
        assert_eq!(shader_cpus(&allowed, 32 << 30, folder.path()), allowed);
        assert_eq!(shader_cpus(&few, 16 << 30, folder.path()), few);
    }

    #[test]
    fn affinity_restored() {
        let before = sched_getaffinity(None).unwrap();
        let first = (0..CpuSet::MAX_CPU).find(|&cpu| before.is_set(cpu)).unwrap();
        let limit = Limit::new(&BTreeSet::from([first]), before).unwrap();
        assert_eq!(sched_getaffinity(None).unwrap().count(), 1);
        drop(limit);
        assert!(sched_getaffinity(None).unwrap() == before);
    }

    #[test]
    fn missing_game_rejected() {
        let folder = tempfile::tempdir().unwrap();
        let stop = check_files(folder.path(), &[EXE]).unwrap_err();
        assert!(stop.message.contains("Missing or empty"));
    }

    #[test]
    fn gpu_selection() {
        let folder = tempfile::tempdir().unwrap();
        let add = |name: &str, vendor: &str, device: &str| {
            let path = folder.path().join(name).join("device");
            fs::create_dir_all(path.join("driver")).unwrap();
            fs::write(path.join("vendor"), vendor).unwrap();
            fs::write(path.join("device"), device).unwrap();
        };
        add("card0", "0x8086\n", "0xa7a0\n");
        assert!(
            gpu(folder.path(), None)
                .unwrap_err()
                .message
                .contains("No active NVIDIA")
        );
        add("card1", "0x10de\n", "0x28e0\n");
        add("card1-eDP-1", "0x10de\n", "0x28e0\n");
        assert_eq!(gpu(folder.path(), None).unwrap().device, "10de:28e0");
        assert!(gpu(folder.path(), Some("1002:FFFF")).is_err());
        add("card2", "0x10de\n", "0x2684\n");
        assert!(gpu(folder.path(), None).unwrap_err().message.contains("VI_GPU"));
        assert_eq!(gpu(folder.path(), Some("10DE:2684")).unwrap().device, "10de:2684");
    }
}
