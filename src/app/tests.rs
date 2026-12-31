//! The window with its own folders, made-up sessions and stand-ins for ./vi and ./update.

use std::cell::{Ref, RefCell, RefMut};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::thread;
use std::time::{Duration, Instant};

use i_slint_backend_testing::{
    AccessibleRole, ElementHandle, ElementQuery, TestingBackend, TestingBackendOptions,
};
use serde_json::{Value, json};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, LogicalSize, Model, SharedString};

use crate::components::{Component, State};
use crate::folders::Folders;
use crate::settings::{Preset, Settings};
use crate::versions::Release;

use super::Launcher;
use super::running::Task;
use super::sessions::{Samples, compared};
use super::state::Page;
use super::system::Reading;
use super::window::{App, MainWindow, Panel, Setting};

struct Desk {
    folder: tempfile::TempDir,
    app: Rc<RefCell<Launcher>>,
    window: MainWindow,
}

fn folders(root: &Path) -> Folders {
    Folders {
        root: root.to_owned(),
        home: root.join("home"),
        system: root.to_owned(),
        vars: HashMap::new(),
    }
}

fn open(folders: Folders) -> (Rc<RefCell<Launcher>>, MainWindow) {
    let app = Launcher::new(folders, Some("/example".into())).unwrap();
    let window = app.borrow().window.clone_strong();
    window.show().unwrap();
    window.window().set_size(LogicalSize::new(1220.0, 780.0));
    (app, window)
}

fn platform() {
    let options = TestingBackendOptions {
        mock_time: true,
        threading: false,
        renderer_name: Some("software".into()),
    };
    slint::platform::set_platform(Box::new(TestingBackend::new(options))).unwrap();
}

impl Desk {
    fn new() -> Self {
        platform();
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        fs::create_dir_all(root.join("profiles")).unwrap();
        fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/profiles/rtx8.toml"),
            root.join("profiles/rtx8.toml"),
        )
        .unwrap();
        record(root, "20261228-100000-1", &[20, 40]);
        record(root, "20261228-110000-2", &[30, 60]);
        let (app, window) = open(folders(root));
        let desk = Self { folder, app, window };
        desk.settle();
        desk
    }

    fn root(&self) -> &Path {
        self.folder.path()
    }

    fn app(&self) -> Ref<'_, Launcher> {
        self.app.borrow()
    }

    fn edit(&self) -> RefMut<'_, Launcher> {
        self.app.borrow_mut()
    }

    fn ui(&self) -> App<'_> {
        self.window.global::<App>()
    }

    fn wait_until(&self, done: impl Fn(&Self) -> bool) {
        let limit = Instant::now() + Duration::from_secs(8);
        while !done(self) {
            assert!(Instant::now() < limit, "nothing happened");
            thread::sleep(Duration::from_millis(10));
            self.edit().receive();
        }
    }

    fn settle(&self) {
        self.wait_until(|desk| !desk.app().history.reading());
    }

    /// Controls on screen with this label.
    fn labelled(&self, label: &str) -> Vec<ElementHandle> {
        let found = ElementHandle::find_by_accessible_label(&self.window, label);
        found
            .filter(|element| element.accessible_role() != Some(AccessibleRole::Text))
            .filter(|element| element.computed_opacity() > 0.0 && element.size().width > 0.0)
            .collect()
    }

    fn find(&self, label: &str) -> ElementHandle {
        self.labelled(label)
            .into_iter()
            .next()
            .unwrap_or_else(|| panic!("no “{label}” on screen"))
    }

    /// Click with the pointer, after scrolling to it if needed.
    fn click(&self, label: &str) {
        self.click_one(label, 0);
    }

    fn click_one(&self, label: &str, index: usize) {
        let window = self.window.window();
        let size = window.size().to_logical(window.scale_factor());
        for turn in 0..80 {
            if let Some(element) = self.labelled(label).get(index) {
                let (place, area) = (element.absolute_position(), element.size());
                let position = LogicalPosition::new(place.x + area.width / 2.0, place.y + area.height / 2.0);
                let (top, bottom) = (place.y, place.y + area.height);
                // Tabs are above the scrolled part and the status line is below it.
                if bottom < 64.0 || top > size.height - 42.0 || (top > 64.0 && bottom < size.height - 42.0) {
                    let button = PointerEventButton::Left;
                    window.dispatch_event(WindowEvent::PointerMoved { position });
                    window.dispatch_event(WindowEvent::PointerPressed { position, button });
                    window.dispatch_event(WindowEvent::PointerReleased { position, button });
                    return;
                }
            }
            let position = LogicalPosition::new(size.width * 0.6, size.height * 0.6);
            let delta_y = if turn < 40 { -60.0 } else { 60.0 };
            window.dispatch_event(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.0,
                delta_y,
            });
        }
        panic!("no “{label}” to click");
    }

    fn enabled(&self, label: &str) -> bool {
        self.find(label).accessible_enabled().unwrap()
    }

    fn press(&self, key: impl Into<SharedString>) {
        let text = key.into();
        self.window
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        self.window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text });
    }

    fn control(&self, key: &str) {
        let control = SharedString::from(Key::Control);
        self.window.window().dispatch_event(WindowEvent::KeyPressed {
            text: control.clone(),
        });
        self.press(key);
        self.window
            .window()
            .dispatch_event(WindowEvent::KeyReleased { text: control });
    }

    fn quick(&self, key: &str) -> Setting {
        self.ui().get_quick().iter().find(|row| row.key == key).unwrap()
    }

    fn option(&self, key: &str) -> Setting {
        self.ui().get_options().iter().find(|row| row.key == key).unwrap()
    }

    fn shown_options(&self) -> Vec<String> {
        let rows = self.ui().get_options();
        rows.iter()
            .filter(|row| !row.key.is_empty())
            .map(|row| row.key.to_string())
            .collect()
    }

    /// Choose a value the way the lists do.
    fn choose(&self, key: &str, label: &str) {
        let place = crate::options::find(key)
            .unwrap()
            .choices
            .iter()
            .position(|(_, known)| known == label);
        self.ui().invoke_choose(key.into(), place.unwrap() as i32);
    }

    fn set(&self, key: &str, value: &str) {
        self.edit().state.choose(key, Some(value));
        self.edit().store();
    }

    fn overrides(&self) -> Value {
        json!(self.app().state.overrides())
    }

    fn saved(&self) -> Settings {
        Settings::read(&self.app().state.folders.preferences())
    }

    fn status(&self) -> String {
        self.ui().get_status().into()
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.root().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn script(&self, name: &str, text: &str) {
        // Another process writes it: a program that this one has open for writing cannot start.
        let mut command = Command::new("install");
        command
            .args(["-D", "-m", "755", "/dev/stdin"])
            .arg(self.root().join(name))
            .stdin(Stdio::piped());
        let mut child = command.spawn().unwrap();
        child.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
        assert!(child.wait().unwrap().success());
    }

    /// A stand-in game and ./vi that print how they were called.
    fn ready_to_play(&self) {
        self.script(
            "vi",
            r#"#!/bin/sh
echo "$@"
echo "power=$VI_POWER game=$VI_GAME"
[ "$1" = shaders ] && echo "shaders: 30/30 (100%), 30 compiled, 0 cached, 0 failed, 2s"
[ -e fail ] && echo "VK_ERROR_DEVICE_LOST Xid 109" && exit 1
exit 0
"#,
        );
        self.write("game_scarlett_master.exe", "");
        self.write("bin/vi-rtx8", "");
        let root = self.root().to_owned();
        self.edit().set_game(root);
    }

    /// A stand-in for ./update, and what it left behind.
    fn updater(&self, script: &str, more: Value) {
        self.write("bin/vi-rtx8.revision", &"a".repeat(40));
        let mut state = json!({
            "releases": [
                {"commit": "b".repeat(40), "changes": ["Better."]},
                {"commit": "a".repeat(40), "changes": ["Good."]},
            ],
            "checked": "2026-12-29T03:00:00+00:00",
        });
        state
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        self.write(".local/updates/state.json", &state.to_string());
        self.script(
            "update",
            &format!("#!/bin/bash\necho \"$@\" >> calls\n{script}\n"),
        );
        self.app().show_version();
    }

    fn calls(&self) -> Vec<String> {
        let text = fs::read_to_string(self.root().join("calls")).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    fn updated(&self) {
        self.wait_until(|desk| !desk.app().updates.active());
    }

    fn news(&self) -> String {
        self.ui().get_version().text.into()
    }

    /// Draw the window, and keep the picture when OVERPASS_PICTURES names a folder.
    fn picture(&self, name: &str) {
        i_slint_backend_testing::mock_elapsed_time(Duration::from_millis(500));
        let pixels = self.window.window().take_snapshot().unwrap();
        let Some(folder) = std::env::var_os("OVERPASS_PICTURES") else {
            return;
        };
        let file = File::create(Path::new(&folder).join(format!("{name}.png"))).unwrap();
        let mut picture = png::Encoder::new(BufWriter::new(file), pixels.width(), pixels.height());
        picture.set_color(png::ColorType::Rgba);
        picture
            .write_header()
            .unwrap()
            .write_image_data(pixels.as_bytes())
            .unwrap();
    }
}

/// Ten seconds at each rate, in the format of the game's log.
fn record(root: &Path, name: &str, rates: &[u32]) {
    let (mut frame, mut draws, mut lines) = (1, 5000, Vec::new());
    for (index, rate) in std::iter::once(&0).chain(rates).enumerate() {
        frame += 10 * rate;
        draws += 50_000 * rate;
        lines.push(format!(
            "2026-12-28T10:00:{:02}Z d3d12x PresentX frame={frame} x presented=true draws={draws}",
            index * 10
        ));
    }
    let runs = folders(root).runs();
    fs::create_dir_all(&runs).unwrap();
    fs::write(runs.join(format!("{name}.log")), lines.join("\n")).unwrap();
}

const TITLES: [&str; 5] = ["Play", "Graphics", "Sessions", "Saves", "Setup"];

#[test]
fn pages_fit_in_the_smallest_window() {
    let desk = Desk::new();
    desk.ready_to_play();
    for (width, height) in [(1220.0, 780.0), (920.0, 620.0)] {
        desk.window.window().set_size(LogicalSize::new(width, height));
        for (index, name) in TITLES.iter().enumerate() {
            desk.click(name);
            assert_eq!(desk.ui().get_page(), index as i32);
            desk.picture(&format!("{}-{width}", name.to_lowercase()));
            for element in ElementQuery::from_root(&desk.window)
                .match_descendants()
                .find_all()
            {
                let (place, size) = (element.absolute_position(), element.size());
                let label = element.accessible_label().unwrap_or_default();
                let visible = element.computed_opacity() > 0.0 && size.width > 0.0;
                if visible && !label.is_empty() {
                    let right = place.x + size.width;
                    assert!(
                        place.x >= -1.0 && right <= width + 1.0,
                        "{name}: “{label}” ends at {right}"
                    );
                }
            }
        }
    }
}

#[test]
fn play_shows_the_last_session() {
    let desk = Desk::new();
    let ui = desk.ui();
    assert_eq!(ui.get_score(), "45");
    let chart = ui.get_play_chart();
    assert_eq!(
        chart.lines.iter().map(|line| line.name).collect::<Vec<_>>(),
        ["Base"]
    );
    desk.click("See session");
    assert_eq!(desk.app().page(), Page::Sessions);
    desk.click("Play");
    desk.click("Progress saved Nothing yet");
    assert_eq!(desk.app().page(), Page::Saves);
    fs::remove_dir_all(desk.app().state.folders.runs()).unwrap();
    desk.press(Key::F5);
    assert_eq!(
        (ui.get_score().as_str(), ui.get_play_chart().lines.row_count()),
        ("", 0)
    );
    assert!(!ui.get_has_session());
}

#[test]
fn presets_keep_their_own_overrides() {
    let desk = Desk::new();
    desk.set("display.output", "1280x720");
    assert_eq!(desk.quick("display.output").text, "1280 × 720");
    desk.click("Lean");
    assert_eq!(desk.quick("display.output").text, "1600 × 900");
    let (again, _window) = open(folders(desk.root()));
    assert_eq!(again.borrow().state.preset, Preset::Lean);
    desk.click("Balanced");
    assert_eq!(desk.quick("display.output").text, "1280 × 720");
    desk.click("Graphics");
    desk.click("Restore all");
    assert!(desk.saved().overrides.is_empty());
    desk.edit().state.settings.remember = Some(false);
    desk.edit().pick_preset(1);
    let (again, _window) = open(folders(desk.root()));
    assert_eq!(again.borrow().state.preset, Preset::Rtx8);
}

#[test]
fn play_changes_the_next_launch() {
    let desk = Desk::new();
    desk.choose("display.output", "1280 × 720");
    assert_eq!(
        json!(desk.saved().overrides["rtx8"]),
        json!({"display.output": "1280x720"})
    );
    let shown = desk.quick("display.output");
    assert!(shown.modified && shown.text == "1280 × 720");
    assert_eq!(desk.find("Resolution").accessible_value().unwrap(), "1280 × 720");
    desk.set("display.upscaler", "off");
    assert!(!desk.quick("display.upscaler_quality").enabled);
    assert!(!desk.enabled("Upscaling quality"));
}

#[test]
fn lists_work_from_the_keyboard() {
    let desk = Desk::new();
    let before = desk.quick("display.output").index;
    // Tab from the start of the window to the first list.
    for _ in 0..30 {
        desk.press(Key::Tab);
        desk.press(Key::DownArrow);
        if !desk.labelled("1280 × 720").is_empty() {
            break;
        }
    }
    let marked = desk.labelled("1280 × 720");
    assert_eq!(marked.len(), 1, "the list of resolutions is open");
    desk.press(Key::DownArrow);
    desk.press(Key::Return);
    assert!(desk.labelled("1280 × 720").is_empty(), "the list is closed");
    assert_eq!(desk.quick("display.output").index, before + 1);
    desk.press(Key::Return);
    desk.press(Key::Escape);
    assert_eq!(desk.quick("display.output").index, before + 1);
}

#[test]
fn graphics_controls() {
    let desk = Desk::new();
    desk.click("Graphics");
    desk.choose("display.output", "1280 × 720");
    desk.click("Vertical sync");
    assert_eq!(
        desk.overrides(),
        json!({"display.output": "1280x720", "display.vsync": "true"})
    );
    assert!(desk.option("display.vsync").modified);
    let restore = desk.option("display.output").restore;
    desk.click(&restore);
    assert_eq!(desk.overrides(), json!({"display.vsync": "true"}));
    assert!(desk.labelled(&restore).is_empty());
    desk.click("Vertical sync");
    assert_eq!(desk.overrides(), json!({}));
}

#[test]
fn graphics_search_and_dependencies() {
    let desk = Desk::new();
    let ui = desk.ui();
    desk.control("f");
    assert_eq!(desk.app().page(), Page::Graphics);
    "fsr motion".chars().for_each(|letter| desk.press(letter));
    assert_eq!(desk.shown_options(), ["display.fsr_motion"]);
    desk.set("display.frame_generation", "lite");
    let motion = desk.option("display.fsr_motion");
    assert!(
        !motion.enabled && motion.help.contains("Requires FSR 2×"),
        "{}",
        motion.help
    );
    desk.set("display.frame_generation", "fsr");
    desk.set("display.frame_generation_frames", "2");
    assert!(desk.option("display.fsr_motion").enabled);
    desk.find("Search settings (Ctrl+F)")
        .set_accessible_value("nothing like this");
    assert_eq!(ui.get_nothing(), "No setting matches your search.");
    desk.find("Search settings (Ctrl+F)").set_accessible_value("");
    desk.click("Changed only");
    let mut shown = desk.shown_options();
    let mut changed: Vec<String> = desk.app().state.overrides().keys().cloned().collect();
    shown.sort();
    changed.sort();
    assert_eq!(shown, changed);
    ui.invoke_pick_section(1);
    assert!(!ui.get_changed_only());
    assert!(desk.shown_options().contains(&"display.upscaler".to_owned()));
    let every: usize = (0..ui.get_sections().row_count() as i32)
        .map(|index| {
            ui.invoke_pick_section(index);
            desk.shown_options().len()
        })
        .sum();
    assert_eq!(
        every,
        crate::options::entries().count(),
        "every option has a place"
    );
}

#[test]
fn profiles() {
    let desk = Desk::new();
    let ui = desk.ui();
    desk.set("display.output", "1280x720");
    desk.click("Graphics");
    desk.click("Profiles…");
    desk.picture("profiles");
    desk.find("Name for the current settings")
        .set_accessible_value("Small");
    desk.click("Save current settings");
    assert_eq!(desk.saved().profiles["Small"]["display.output"], "1280x720");
    assert!(!ui.invoke_save_profile("small".into()));
    assert!(desk.status().contains("already exists"));
    assert_eq!(ui.get_profiles().row_count(), 1);
    desk.set("display.output", "1600x900");
    ui.invoke_pick_profile(0);
    assert!(ui.get_profile_changes().contains("1600 × 900 → 1280 × 720"));
    desk.click("Use this profile");
    assert_eq!(desk.quick("display.output").text, "1280 × 720");
    assert_eq!(ui.get_panel(), Panel::None);
    desk.click("Profiles…");
    desk.click("Delete");
    desk.click("Cancel");
    assert_eq!(desk.saved().profiles.len(), 1);
    desk.click("Delete");
    ui.invoke_answer(true);
    assert!(!desk.enabled("Use this profile"));
    assert!(desk.saved().profiles.is_empty());
}

#[test]
fn blocked_launches() {
    let desk = Desk::new();
    let ui = desk.ui();
    desk.ready_to_play();
    assert_eq!(desk.app().state.blocked(), None);
    fs::remove_file(desk.root().join("bin/vi-rtx8")).unwrap();
    assert!(
        desk.app()
            .state
            .blocked()
            .unwrap()
            .0
            .contains("runtime is missing")
    );
    desk.set("display.frame_generation", "lite");
    desk.set("display.upscaler", "off");
    assert!(!ui.get_start_enabled());
    desk.click("Open Graphics");
    assert_eq!(desk.app().page(), Page::Graphics);
    desk.edit().state.replace_overrides(Default::default());
    desk.edit().state.game = desk.root().join("elsewhere");
    desk.edit().refresh();
    assert!(ui.get_blocked().contains("Game files are missing"));
    assert_eq!(ui.get_headline(), "Can’t start yet.");
    desk.click("Play");
    desk.picture("blocked");
    desk.click("Open Setup");
    assert_eq!(desk.app().page(), Page::Setup);
    let root = desk.root().to_owned();
    desk.edit().set_game(root);
    desk.edit().state.settings.shared_saves = Some(true);
    assert_eq!(desk.app().state.blocked().unwrap().1, Page::Saves);
    desk.edit().set_game("/nowhere".into());
    assert!(desk.status().contains("Choose the folder that contains"));
}

#[test]
fn running_each_command() {
    let desk = Desk::new();
    let ui = desk.ui();
    desk.ready_to_play();
    desk.click("Setup");
    desk.click("Performance mode when plugged in");
    desk.set("display.output", "1280x720");
    for (page, button, command) in [
        ("Play", "Play", "play"),
        ("Setup", "Check", "check"),
        ("Setup", "Prepare", "shaders"),
    ] {
        desk.click(page);
        // On Play, the tab comes before the button.
        desk.click_one(button, desk.labelled(button).len() - 1);
        assert_eq!(desk.app().runner.as_ref().unwrap().task.command(), command);
        assert!(!ui.get_start_enabled() && ui.get_active());
        desk.click("Graphics");
        assert!(ui.get_options().iter().all(|row| !row.enabled) && !desk.enabled("Profiles…"));
        desk.click("Saves");
        assert!(!desk.enabled("Back up now"));
        desk.wait_until(|desk| desk.app().runner.is_none());
        assert!(ui.get_start_enabled(), "{}", desk.status());
        let out = fs::read_to_string(&desk.app().last_log).unwrap();
        assert!(out.starts_with(&format!("{command} --preset rtx8")), "{out}");
        assert_eq!(out.contains("--first-uses"), command == "shaders");
        assert!(
            out.contains("--saves private --option display.output=1280x720"),
            "{out}"
        );
        assert!(
            out.contains(&format!("power=off game={}", desk.root().display())),
            "{out}"
        );
    }
    assert!(desk.app().last_log.ends_with("prepare.log"));
    assert_eq!(desk.status(), "Shaders are ready.");
}

#[test]
fn a_missing_program_is_reported() {
    let desk = Desk::new();
    desk.ready_to_play();
    fs::remove_file(desk.root().join("vi")).unwrap();
    desk.edit().launch(Task::Check);
    assert!(desk.status().contains("Cannot start ./vi"));
    assert!(desk.app().runner.is_none());
}

#[test]
fn version_line() {
    let desk = Desk::new();
    let ui = desk.ui();
    desk.ready_to_play();
    desk.updater("exit 0", json!({}));
    assert_eq!(ui.get_version().name, "PengVIn aaaaaaaa");
    assert!(desk.news().contains("bbbbbbbb is available"));
    assert!(ui.get_can_update() && !ui.get_can_go_back());
    desk.updater(
        "exit 0",
        json!({"failed": {"commit": "b".repeat(40), "text": "It did not build."}}),
    );
    assert!(desk.news().contains("failed") && ui.get_version().problem);
    desk.updater("exit 0", json!({"skipped": "b".repeat(40)}));
    assert!(desk.news().contains("will not install by itself"));
    let kept = ".local/updates/versions/bbbbbbbbbbbb";
    fs::create_dir_all(desk.root().join(kept).join("deps")).unwrap();
    desk.write(&format!("{kept}/vi-rtx8"), "");
    let info = |digit: &str| json!({"commit": digit.repeat(40), "used": "2026"}).to_string();
    desk.write(&format!("{kept}/version.json"), &info("b"));
    desk.app().show_version();
    assert!(!ui.get_can_go_back(), "a newer version is not one to go back to");
    desk.write(&format!("{kept}/version.json"), &info("c"));
    desk.app().show_version();
    assert!(ui.get_can_go_back() && ui.get_back_note().contains("cccccccc"));
    let news = super::news::news(&desk.app().versions);
    let places: Vec<_> = news
        .iter()
        .map(|(used, Release { commit, .. })| (*used, &commit[..1]))
        .collect();
    assert_eq!(places, [(false, "b"), (true, "a")]);
    desk.click("What changed");
    let changes: Vec<_> = ui
        .get_changes()
        .iter()
        .map(|change| change.text.to_string())
        .collect();
    assert_eq!(changes[1..3], ["Not installed", "Better."]);
    desk.picture("changes");
    desk.press(Key::Escape);
    assert_eq!(ui.get_panel(), Panel::None);
}

#[test]
fn going_back_asks_first() {
    let desk = Desk::new();
    let ui = desk.ui();
    desk.ready_to_play();
    desk.updater("exit 0", json!({}));
    let kept = ".local/updates/versions/cccccccccccc";
    fs::create_dir_all(desk.root().join(kept).join("deps")).unwrap();
    desk.write(&format!("{kept}/vi-rtx8"), "");
    let info = json!({"commit": "c".repeat(40), "used": "2026"}).to_string();
    desk.write(&format!("{kept}/version.json"), &info);
    desk.app().show_version();
    desk.click("Go back");
    assert_eq!(ui.get_question(), "Go back to PengVIn cccccccc in Overpass?");
    desk.picture("question");
    desk.press(Key::Escape);
    assert_eq!((ui.get_question().as_str(), desk.calls().len()), ("", 0));
    desk.click("Go back");
    desk.click_one("Go back", desk.labelled("Go back").len() - 1);
    desk.updated();
    assert_eq!(desk.calls(), [format!("revert {}", "c".repeat(40))]);
}

/// Copy a shell so that it looks like the separate PengVIn running a game.
fn separate_game(desk: &Desk) -> std::process::Child {
    let version = desk
        .root()
        .join("home/.local/share/PengVIn/versions/dddddddddddd");
    fs::create_dir_all(&version).unwrap();
    let copied = Command::new("cp")
        .arg("/bin/bash")
        .arg(version.join("shell"))
        .status();
    assert!(copied.unwrap().success());
    desk.write("run", "read -r line");
    let mut command = Command::new(version.join("shell"));
    command.arg("run").current_dir(desk.root()).stdin(Stdio::piped());
    command.spawn().unwrap()
}

#[test]
fn a_game_in_the_separate_pengvin_goes_first() {
    let desk = Desk::new();
    desk.ready_to_play();
    desk.updater(
        "trap 'exit 130' TERM\n[ -e built ] && exit 0\ntouch built\nsleep 9 & wait",
        json!({}),
    );
    desk.edit().routine();
    desk.wait_until(|desk| desk.root().join("built").exists());
    let mut game = separate_game(&desk);
    desk.wait_until(|desk| desk.app().versions.original().playing());
    desk.edit().watch();
    desk.updated();
    desk.edit().watch();
    assert!(!desk.app().updates.active());
    assert!(desk.news().contains("continues after the game"));
    game.kill().unwrap();
    game.wait().unwrap();
    desk.edit().watch();
    desk.updated();
    assert_eq!(desk.calls(), ["auto", "auto"]);
}

#[test]
fn automatic_updates() {
    let desk = Desk::new();
    desk.ready_to_play();
    desk.updater("exit 0", json!({}));
    desk.edit().routine();
    desk.updated();
    desk.click("Setup");
    desk.click("Update automatically");
    assert_eq!(desk.saved().updates, Some(false));
    desk.edit().routine();
    desk.updated();
    desk.click("Update automatically");
    desk.updated();
    assert_eq!(desk.calls(), ["auto", "check", "auto"]);
    desk.updater("echo It did not build. >&2; exit 1", json!({}));
    desk.click("Update now");
    desk.updated();
    assert_eq!(desk.status(), "It did not build.");
}

#[test]
fn the_game_goes_before_a_build() {
    let desk = Desk::new();
    let ui = desk.ui();
    desk.ready_to_play();
    let mark = r#"echo '::overpass {"stage": "Building", "percent": 40}'"#;
    let script = format!("trap 'exit 130' TERM\n[ -e built ] && exit 0\ntouch built\n{mark}\nsleep 9 & wait");
    desk.updater(&script, json!({}));
    desk.edit().routine();
    desk.wait_until(|desk| {
        desk.edit().tick();
        desk.news().contains("Building 40%")
    });
    desk.click_one("Play", desk.labelled("Play").len() - 1);
    assert!(desk.app().updates.stopping);
    assert_eq!(
        (ui.get_start_text().as_str(), ui.get_start_enabled()),
        ("Pausing update", false)
    );
    desk.wait_until(|desk| desk.calls() == ["auto", "auto"] && !desk.app().updates.active());
    assert!(
        fs::read_to_string(&desk.app().last_log)
            .unwrap()
            .starts_with("play ")
    );
    assert_eq!(
        (ui.get_start_text().as_str(), ui.get_start_enabled()),
        ("Play", true)
    );
}

#[test]
fn closing_waits_for_the_update() {
    let desk = Desk::new();
    desk.ready_to_play();
    desk.updater(
        "trap 'sleep .3; touch finished; exit 0' TERM\necho ready\nsleep 9 & wait",
        json!({}),
    );
    desk.edit().routine();
    desk.wait_until(|desk| {
        fs::read_to_string(&desk.app().updates.log)
            .unwrap()
            .contains("ready")
    });
    desk.window.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(desk.window.window().is_visible());
    desk.wait_until(|desk| !desk.window.window().is_visible());
    assert!(desk.root().join("finished").exists());
}

#[test]
fn failed_game_opens_its_session() {
    let desk = Desk::new();
    desk.ready_to_play();
    desk.write("fail", "");
    desk.ui().invoke_pick_session(1);
    desk.edit().launch(Task::Play);
    record(desk.root(), "20261228-120000-3", &[25]);
    desk.wait_until(|desk| desk.app().runner.is_none());
    desk.settle();
    assert_eq!((desk.app().page(), desk.ui().get_session()), (Page::Sessions, 0));
    assert!(desk.ui().get_session_title().starts_with("28 Dec"));
    assert!(desk.status().contains("Xid 109") && desk.ui().get_status_problem());
}

#[test]
fn launch_progress() {
    let desk = Desk::new();
    let ui = desk.ui();
    desk.ready_to_play();
    desk.script("vi", "#!/bin/sh\nread line < end\n");
    let end = desk.root().join("end");
    assert!(Command::new("mkfifo").arg(&end).status().unwrap().success());
    desk.edit().state.settings.minimize = Some(false);
    desk.edit().launch(Task::Play);
    assert_eq!(ui.get_headline(), "Getting ready.");
    let log = desk.app().last_log.clone();
    for (text, shown) in [
        ("shaders: 10/20 (50%), 0 failed\n", "Preparing shaders 50%"),
        ("shaders: failed 0: translation 0\n", "Loading game"),
        (
            "INFO pengvin_gpu::d3d12x::backend: first frame presented\n",
            "Playing",
        ),
    ] {
        fs::write(&log, text).unwrap();
        desk.edit().poll_task();
        assert_eq!(ui.get_start_text(), shown);
        if shown.ends_with("50%") {
            desk.picture("starting");
        }
    }
    assert_eq!(
        (ui.get_headline().as_str(), ui.get_meter_shown()),
        ("Playing now.", false)
    );
    desk.window.window().dispatch_event(WindowEvent::CloseRequested);
    assert!(desk.app().minimized && desk.window.window().is_visible());
    fs::write(end, "\n").unwrap();
    desk.wait_until(|desk| desk.app().runner.is_none());
    assert_eq!(
        (desk.app().minimized, desk.status().as_str()),
        (false, "Game closed.")
    );
}

#[test]
fn sessions() {
    let desk = Desk::new();
    let ui = desk.ui();
    let figure = |index| ui.get_figures().row_data(index).unwrap().value;
    desk.click("Sessions");
    assert_eq!(ui.get_sessions().row_count(), 2);
    assert_eq!((figure(0).as_str(), figure(1).as_str()), ("45.0", "30.0"));
    ui.invoke_pick_other(2);
    desk.settle();
    assert_eq!(ui.get_difference(), "Median +15.0 FPS, lowest +10.0 FPS");
    ui.invoke_pick_other(1);
    assert!(ui.get_difference().contains("same session"));
    ui.invoke_pick_session(1);
    desk.settle();
    assert_eq!(figure(0), "30.0");
    desk.press(Key::F5);
    desk.settle();
    assert_eq!(ui.get_session(), 1);
    desk.click("Temperature");
    assert_eq!(ui.get_session_chart().lines.row_count(), 0);
    desk.click("Copy summary");
    assert!(desk.app().summary().contains("Median base FPS: 30.0"));
    // The copied text can be pasted.
    desk.control("f");
    desk.control("v");
    assert!(
        ui.get_search().contains("Median base FPS: 30.0"),
        "{}",
        ui.get_search()
    );
    let empty = Samples::default();
    assert!(compared(&empty, &empty).contains("no frame samples"));
    fs::remove_dir_all(desk.app().state.folders.runs()).unwrap();
    desk.press(Key::F5);
    desk.click("Sessions");
    assert_eq!(ui.get_session_title(), "No sessions yet");
    assert!(!desk.enabled("Open log"));
}

#[test]
fn saves() {
    let desk = Desk::new();
    let shared = desk.app().state.folders.pengvin_saves();
    fs::create_dir_all(shared.join("saves")).unwrap();
    fs::write(shared.join("saves/slot"), "progress").unwrap();
    desk.click("Saves");
    desk.click("Shared with PengVIn");
    assert_eq!(desk.saved().shared_saves, Some(true));
    assert_eq!(desk.app().state.save_dir(), shared);
    desk.click("Back up now");
    let kept = crate::archive::backups(&desk.app().state.folders.backups());
    assert_eq!(kept.len(), 1);
    let name = kept[0].path.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("pengvin-") && desk.status().contains(&name));
    desk.click("Verify");
    desk.wait_until(|desk| desk.status().contains("verified"));
    assert!(
        desk.ui()
            .get_backups()
            .row_data(0)
            .unwrap()
            .note
            .ends_with("1 files verified.")
    );
    desk.picture("backups");
    desk.click("Private copy");
    assert_eq!(desk.saved().shared_saves, Some(false));
}

#[test]
fn readings() {
    let desk = Desk::new();
    let ui = desk.ui();
    let reading = Reading {
        name: "RTX 4060".into(),
        driver: "NVIDIA 620.85.02".into(),
        temperature: Some(41.0),
        load: Some(5.0),
        power: Some(10.0),
        vram: Some((1024.0, 8192.0)),
    };
    desk.click("Setup");
    desk.edit().reading = reading.clone();
    desk.app().show_reading();
    assert_eq!(ui.get_reading(), "VRAM 1.0 of 8 GB   GPU 41 °C");
    assert_eq!(ui.get_gauges().row_data(0).unwrap().text, "1.0 of 8 GB");
    desk.edit().reading = Reading {
        temperature: None,
        vram: None,
        ..reading
    };
    desk.app().show_reading();
    assert_eq!(ui.get_reading(), "");
    assert_eq!(ui.get_readings().row_data(0).unwrap().value, "—");
}

#[test]
fn graphics_components() {
    let desk = Desk::new();
    let ui = desk.ui();
    desk.ready_to_play();
    desk.click("Setup");
    assert_eq!(ui.get_parts().row_count(), 0);
    desk.edit().inspected(vec![
        (Component::Nvk, State::Current),
        (Component::Nouveau, State::Old),
    ]);
    let part = |index| ui.get_parts().row_data(index).unwrap();
    assert!(part(0).note.starts_with("Up to date.") && part(0).action.is_empty());
    assert!(part(1).note.starts_with("Update required."));
    desk.script(
        "update",
        "#!/bin/sh\necho \"$@\" > asked\necho '::overpass {\"stage\":\"Updating Nouveau module\",\"percent\":81}'\nexec sleep 20\n",
    );
    desk.click("Update");
    desk.wait_until(|desk| {
        desk.edit().updates.poll();
        desk.app().updates.percent == Some(81)
    });
    desk.edit().show_version();
    assert_eq!(
        fs::read_to_string(desk.root().join("asked")).unwrap(),
        "component nouveau\n"
    );
    assert!(part(1).busy && !part(0).busy);
    assert_eq!(part(1).note, "Updating… 81%");
    desk.picture("components");
    desk.click("Cancel");
    desk.wait_until(|desk| !desk.app().updates.active());
    assert!(!part(1).busy);
    desk.edit()
        .inspected(vec![(Component::Nouveau, State::Unsupported)]);
    assert!(part(0).note.contains("does not support") && part(0).action.is_empty());
}

#[test]
fn cpu_priority() {
    let desk = Desk::new();
    let ui = desk.ui();
    desk.click("Setup");
    assert!(!ui.get_can_prioritize());
    assert!(ui.get_priority_note().contains("separate PengVIn"));
    // The service is there, but does not know this program.
    desk.write("usr/local/libexec/pengvin-priority", "");
    desk.press(Key::F5);
    assert!(ui.get_priority_note().contains("password"));
    desk.click("Turn on");
    assert!(!ui.get_can_prioritize(), "one request at a time");
    desk.edit().prioritized(Err(None));
    assert!(ui.get_can_prioritize());
    desk.edit().prioritized(Err(Some("Not allowed.".to_owned())));
    assert_eq!(desk.status(), "CPU priority was not turned on. Not allowed.");
}

#[test]
fn text_and_controls_panels() {
    let desk = Desk::new();
    let ui = desk.ui();
    desk.control("l");
    assert_eq!(desk.status(), "There are no logs yet.");
    let long = "word ".repeat(80);
    let log = desk.write("a.log", &format!("first\nneedle {long}\nlast"));
    let missing = desk.root().join("missing.log");
    desk.edit().show_text("Logs", [log, missing]);
    desk.picture("text");
    assert_eq!(ui.get_files().row_count(), 1);
    assert!(ui.get_lines().row_count() > 3, "long lines are wrapped");
    assert_eq!(ui.get_line(), ui.get_lines().row_count() as i32 - 1);
    ui.invoke_find_text("Needle".into());
    assert_eq!((ui.get_found(), ui.get_line()), (1, 1));
    ui.invoke_find_text("absent".into());
    assert_eq!(ui.get_found(), -1);
    desk.click("Close");
    desk.write(
        "native/KEYBINDS.txt",
        "KEYS\n  Left click        Attack\n  Right click       Aim",
    );
    desk.click("Controls");
    assert_eq!(ui.get_controls_count(), "2 controls");
    desk.picture("controls");
    desk.find("Search by key or action")
        .set_accessible_value("no such key");
    assert!(ui.get_controls_count().contains("Nothing matches"));
}

#[test]
fn switches_work_from_the_keyboard() {
    let desk = Desk::new();
    // The five tabs come first. Try one control after another.
    for place in 6..40 {
        desk.control("5");
        (0..place).for_each(|_| desk.press(Key::Tab));
        desk.press(" ");
        desk.press(Key::Escape);
        if desk.saved().minimize.is_some() {
            break;
        }
    }
    assert_eq!(desk.saved().minimize, Some(false));
    let switch = desk
        .labelled("Minimize while playing")
        .pop()
        .expect("the page scrolls to the focus");
    assert!(switch.absolute_position().y < 740.0);
}

/// Not a test: the pictures of the README, from the sessions and settings of this PC.
/// `OVERPASS_PICTURES=docs/images cargo test --lib screenshots -- --ignored`
#[test]
#[ignore = "needs this PC's sessions"]
fn screenshots() {
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Platform, WindowAdapter};

    // The testing backend cannot draw at another scale.
    struct Screen(Rc<MinimalSoftwareWindow>);
    impl Platform for Screen {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(Rc::<MinimalSoftwareWindow>::clone(&self.0))
        }
    }
    let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(Screen(Rc::clone(&screen)))).unwrap();
    let folders = Folders {
        root: env!("CARGO_MANIFEST_DIR").into(),
        home: std::env::home_dir().unwrap(),
        system: "/".into(),
        vars: std::env::vars_os().collect(),
    };
    let app = Launcher::new(folders, super::system::card(None)).unwrap();
    let window = app.borrow().window.clone_strong();
    window.show().unwrap();
    let scale_factor = 1.5;
    screen.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor });
    screen.set_size(slint::PhysicalSize::new(1830, 1170));
    let folder = tempfile::tempdir().unwrap();
    let desk = Desk { folder, app, window };
    desk.edit().reload();
    let output = PathBuf::from(std::env::var_os("OVERPASS_PICTURES").expect("a folder for the pictures"));
    for (index, name) in TITLES.iter().enumerate().filter(|(_, name)| **name != "Saves") {
        desk.edit().turn_to(super::PAGES[index]);
        desk.wait_until(|desk| !desk.app().measuring && !desk.app().history.reading());
        slint::platform::update_timers_and_animations();
        let mut pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(1830, 1170);
        screen.draw_if_needed(|renderer| {
            renderer.render(pixels.make_mut_slice(), 1830);
        });
        let file = File::create(output.join(format!("{}.png", name.to_lowercase()))).unwrap();
        let mut picture = png::Encoder::new(BufWriter::new(file), 1830, 1170);
        picture.set_color(png::ColorType::Rgb);
        let mut picture = picture.write_header().unwrap();
        picture.write_image_data(pixels.as_bytes()).unwrap();
    }
}
