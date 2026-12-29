//! Graphics controls supported by the bundled PengVIn build.

use std::sync::LazyLock;

use indexmap::IndexMap;
use serde_json::Value;

/// Option keys and their values, in the order they were chosen.
pub type Options = IndexMap<String, String>;

pub struct Section {
    pub name: &'static str,
    pub icon: &'static str,
    pub entries: Vec<Entry>,
}

pub struct Entry {
    pub key: &'static str,
    pub title: &'static str,
    pub help: &'static str,
    /// Allowed values and their labels.
    pub choices: Vec<(String, String)>,
    /// What the engine uses when the preset file does not set it. Empty when only the game knows.
    pub default: Option<&'static str>,
}

impl Entry {
    pub fn label(&self, value: &str) -> Option<&str> {
        self.choices
            .iter()
            .find(|(known, _)| known == value)
            .map(|(_, label)| label.as_str())
    }
}

type Pairs = [(&'static str, &'static str)];

const SWITCH: &Pairs = &[("true", "On"), ("false", "Off")];
const QUALITY: &Pairs = &[("low", "Low"), ("medium", "Medium"), ("high", "High")];

fn entry(
    key: &'static str,
    title: &'static str,
    help: &'static str,
    choices: Vec<(String, String)>,
    default: Option<&'static str>,
) -> Entry {
    Entry {
        key,
        title,
        help,
        choices,
        default,
    }
}

fn list(pairs: &Pairs) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(value, label)| (value.to_string(), label.to_string()))
        .collect()
}

fn levels(start: u32, stop: u32, suffix: &str) -> Vec<(String, String)> {
    (start..=stop)
        .map(|value| (value.to_string(), format!("{value}{suffix}")))
        .collect()
}

/// Fractions keep a decimal point, as in PengVIn's TOML.
fn fraction(percent: u32) -> (String, String) {
    (format!("{:?}", f64::from(percent) / 100.0), format!("{percent}%"))
}

fn percentages(start: u32, stop: u32, step: usize) -> Vec<(String, String)> {
    (start..=stop).step_by(step).map(fraction).collect()
}

fn scale() -> Vec<(String, String)> {
    [50, 60, 65, 70, 80, 90, 100].map(fraction).to_vec()
}

fn nits(values: &[u32]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|value| (format!("{value}.0"), format!("{value} nits")))
        .collect()
}

pub static SECTIONS: LazyLock<Vec<Section>> = LazyLock::new(|| {
    vec![
        Section {
            name: "Display",
            icon: "screen",
            entries: vec![
                entry(
                    "display.output",
                    "Resolution",
                    "Output resolution for the game window.",
                    list(&[
                        ("1280x720", "1280 × 720"),
                        ("1600x900", "1600 × 900"),
                        ("1920x1080", "1920 × 1080"),
                        ("2560x1440", "2560 × 1440"),
                    ]),
                    None,
                ),
                entry(
                    "display.fullscreen",
                    "Fullscreen",
                    "Show the game fullscreen.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.aspect_ratio",
                    "Aspect ratio",
                    "Choose the shape of the rendered view.",
                    list(&[
                        ("auto", "Match monitor"),
                        ("16:9", "16:9"),
                        ("16:10", "16:10"),
                        ("21:9", "21:9"),
                        ("32:9", "32:9"),
                        ("4:3", "4:3"),
                        ("3:2", "3:2"),
                    ]),
                    Some("auto"),
                ),
                entry(
                    "display.window_system",
                    "Window system",
                    "Choose Wayland or X11 explicitly when diagnosing window or HDR issues.",
                    list(&[("auto", "Auto"), ("wayland", "Wayland"), ("x11", "X11")]),
                    Some("auto"),
                ),
                entry(
                    "display.vsync",
                    "Vertical sync",
                    "Synchronize presentation with the display refresh.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.frame_interval",
                    "Frame limit",
                    "Limits game-rendered frames before Frame Generation.",
                    list(&[
                        ("0.0", "Uncapped"),
                        ("33.333333", "30 FPS"),
                        ("25.0", "40 FPS"),
                        ("22.222222", "45 FPS"),
                        ("16.666667", "60 FPS"),
                        ("13.333333", "75 FPS"),
                        ("11.111111", "90 FPS"),
                        ("8.333333", "120 FPS"),
                    ]),
                    None,
                ),
                entry(
                    "display.menu_frame_rate",
                    "Menu frame limit",
                    "Cap frame rate while the menu is open.",
                    list(&[("off", "Uncapped"), ("30", "30 FPS"), ("60", "60 FPS")]),
                    Some("off"),
                ),
                entry(
                    "display.frame_start",
                    "Low latency",
                    "Choose when the next frame begins. Reflex requires driver support.",
                    list(&[
                        ("off", "Off"),
                        ("present_timed", "Present timed"),
                        ("gpu_timed", "GPU timed"),
                        ("gpu_wait", "GPU wait"),
                        ("reflex", "NVIDIA Reflex"),
                    ]),
                    Some("present_timed"),
                ),
                entry(
                    "display.frame_latency",
                    "Frame latency",
                    "Frames the runtime can queue before waiting for the GPU.",
                    list(&[("1", "1 frame"), ("2", "2 frames")]),
                    Some("1"),
                ),
                entry(
                    "display.hdr",
                    "HDR output",
                    "Requires an HDR-capable display and an active HDR desktop mode.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.hdr_peak",
                    "HDR peak brightness",
                    "Override the peak luminance reported by the display.",
                    nits(&[400, 600, 800, 1000, 1200, 1500, 2000]),
                    Some(""),
                ),
                entry(
                    "display.hdr_ui_white",
                    "HDR UI brightness",
                    "White level for menus and the HUD.",
                    nits(&[80, 120, 160, 200, 250, 300, 400]),
                    Some(""),
                ),
                entry(
                    "display.gamma",
                    "Gamma",
                    "Override the game's brightness calibration.",
                    levels(0, 30, ""),
                    Some(""),
                ),
            ],
        },
        Section {
            name: "Upscaling",
            icon: "native",
            entries: vec![
                entry(
                    "display.upscaler",
                    "Upscaler",
                    "Select the resolution scaling method. External upscalers need their corresponding components.",
                    list(&[
                        ("dlss", "NVIDIA DLSS"),
                        ("fsr4", "AMD FSR 4"),
                        ("fsr3", "AMD FSR 3.1"),
                        ("title", "Built-in TAAU"),
                        ("off", "Native"),
                    ]),
                    Some("title"),
                ),
                entry(
                    "display.upscaler_quality",
                    "Upscaling quality",
                    "Sets the internal resolution used by the selected upscaler.",
                    list(&[
                        ("native", "Native AA"),
                        ("quality", "Quality"),
                        ("balanced", "Balanced"),
                        ("performance", "Performance"),
                        ("ultra_performance", "Ultra performance"),
                    ]),
                    None,
                ),
                entry(
                    "display.dlss_preset",
                    "DLSS model preset",
                    "Choose the NVIDIA reconstruction model.",
                    list(&[
                        ("m", "Preset M"),
                        ("k", "Preset K"),
                        ("l", "Preset L"),
                        ("j", "Preset J"),
                        ("f", "Preset F"),
                        ("e", "Preset E"),
                    ]),
                    Some("m"),
                ),
                entry(
                    "display.anti_aliasing",
                    "Native anti-aliasing",
                    "Choose the game's anti-aliasing when upscaling is off.",
                    list(&[("off", "Off"), ("taa", "TAA"), ("taa2", "TAA 2")]),
                    Some(""),
                ),
                entry(
                    "display.render_scale",
                    "Render scale override",
                    "Force a specific internal render resolution fraction.",
                    percentages(50, 100, 5),
                    Some(""),
                ),
                entry(
                    "display.fsr4_model",
                    "FSR 4 model",
                    "Choose the FSR 4 model when supported by the driver.",
                    list(&[
                        ("auto", "Auto"),
                        ("fp8", "FP8"),
                        ("int8", "INT8"),
                        ("int8_rdna2", "INT8 (RDNA 2)"),
                        ("lite", "Lite"),
                    ]),
                    Some("auto"),
                ),
                entry(
                    "display.fsr_sharpness",
                    "FSR sharpening",
                    "Applies to FSR upscaling.",
                    percentages(0, 100, 10),
                    Some("0.2"),
                ),
            ],
        },
        Section {
            name: "Frame Generation",
            icon: "perf",
            entries: vec![
                entry(
                    "display.frame_generation",
                    "Frame generation",
                    "DLSS Lite skips the refinement stage from DLSS Full. FSR uses a separate interpolation method.",
                    list(&[
                        ("off", "Off"),
                        ("lite", "DLSS Lite"),
                        ("full", "DLSS Full"),
                        ("fsr", "FSR"),
                    ]),
                    None,
                ),
                entry(
                    "display.frame_generation_frames",
                    "Frame multiplier",
                    "Total output frames per real frame, subject to GPU and mode support.",
                    list(&[("2", "2×"), ("3", "3×"), ("4", "4×")]),
                    Some("2"),
                ),
                entry(
                    "display.frame_generation_guard",
                    "Pause FG at low FPS",
                    "Pauses interpolation when the base frame rate drops for several seconds.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.frame_catch_up",
                    "Even frame pacing",
                    "Spaces generated frames more evenly in compatible modes.",
                    list(SWITCH),
                    Some("true"),
                ),
                entry(
                    "display.fsr_motion",
                    "FSR motion artifact reduction",
                    "Reduce trails around lights and fast edges in SDR FSR 2×.",
                    list(&[("off", "Off"), ("standard", "Standard"), ("adaptive", "Adaptive")]),
                    Some("off"),
                ),
                entry(
                    "display.fsr_paced",
                    "Paced FSR 2×",
                    "Uses PengVIn frame pacing for FSR 2×.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.fsr_graphics_present",
                    "FSR compatibility mode",
                    "Uses the graphics queue for compatible paced FSR presentation.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.mfg_lean",
                    "FSR generated frame lean",
                    "Higher values reduce ghosting in FSR 3× and above.",
                    list(&[
                        ("1", "1"),
                        ("2", "2"),
                        ("3", "3"),
                        ("4", "4"),
                        ("6", "6"),
                        ("12", "12"),
                    ]),
                    Some("2"),
                ),
                entry(
                    "display.mfg_decisive",
                    "FSR frame decisiveness",
                    "Controls how strongly generated frames follow the current scene in FSR 3× and above.",
                    list(&[("1", "1"), ("2", "2"), ("3", "3")]),
                    Some("1"),
                ),
            ],
        },
        Section {
            name: "World & Textures",
            icon: "stack",
            entries: vec![
                entry(
                    "display.texture_detail",
                    "World textures",
                    "Half and Quarter reduce the largest texture levels and lower VRAM usage.",
                    list(&[("full", "Full"), ("half", "Half"), ("quarter", "Quarter")]),
                    None,
                ),
                entry(
                    "adaptive",
                    "Adaptive textures",
                    "Reduces texture detail when available VRAM drops.",
                    list(SWITCH),
                    Some("true"),
                ),
                entry(
                    "graphics.lod_scale",
                    "Draw distance",
                    "Distance at which the world renders higher-detail objects.",
                    scale(),
                    None,
                ),
                entry(
                    "graphics.grass_lod",
                    "Grass detail",
                    "Detail distance for grass and similar vegetation.",
                    scale(),
                    None,
                ),
                entry(
                    "display.tree_lod_distance",
                    "Tree detail distance",
                    "Higher levels retain detailed tree models farther away.",
                    levels(1, 10, ""),
                    Some("1"),
                ),
                entry(
                    "display.small_objects",
                    "Small objects",
                    "Reduce smaller props to lighten dense scenes.",
                    list(&[("default", "Default"), ("fewer", "Fewer"), ("fewest", "Fewest")]),
                    Some("default"),
                ),
                entry(
                    "graphics.max_tex_upgrades_per_frame",
                    "Texture upgrades per frame",
                    "Higher values sharpen textures faster and can increase streaming spikes.",
                    levels(1, 8, ""),
                    Some(""),
                ),
                entry(
                    "display.clean_detail_changes",
                    "Smooth detail transitions",
                    "Adjusts how objects fade between levels of detail.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.smoother_hair",
                    "Smoother hair",
                    "Applies the runtime's hair smoothing option.",
                    list(SWITCH),
                    Some("false"),
                ),
            ],
        },
        Section {
            name: "Lighting & RT",
            icon: "bolt",
            entries: vec![
                entry(
                    "display.ray_tracing",
                    "Ray tracing",
                    "Minimal reduces GPU load. Custom enables individual ray-tracing controls.",
                    list(&[("off", "Minimal"), ("on", "Full"), ("custom", "Custom")]),
                    None,
                ),
                entry(
                    "display.ray_traced_reflections",
                    "Ray-traced reflections",
                    "Enable ray-traced reflections in Custom mode.",
                    list(SWITCH),
                    Some("true"),
                ),
                entry(
                    "display.ray_traced_lighting",
                    "Ray-traced lighting",
                    "Enable ray-traced lighting in Custom mode.",
                    list(SWITCH),
                    Some("true"),
                ),
                entry(
                    "display.ray_traced_shadows",
                    "Ray-traced shadows",
                    "Enable ray-traced shadows in Custom mode.",
                    list(SWITCH),
                    Some("true"),
                ),
                entry(
                    "display.ray_reconstruction",
                    "DLSS Ray Reconstruction",
                    "Changes how traced lighting is denoised. Requires DLSS and supporting components.",
                    list(&[
                        ("off", "Off"),
                        ("a", "Preset A"),
                        ("b", "Preset B"),
                        ("c", "Preset C"),
                        ("d", "Preset D"),
                        ("e", "Preset E"),
                        ("f", "Preset F"),
                    ]),
                    Some("off"),
                ),
                entry(
                    "graphics.shadow_soft_shadows",
                    "Soft shadow quality",
                    "Detail of blurred shadow edges.",
                    list(QUALITY),
                    Some(""),
                ),
                entry(
                    "display.sharp_sun_shadows",
                    "Sharper sun shadows",
                    "Increase definition in direct sunlight shadows.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.water_filter",
                    "Water reflection filter",
                    "Filters reflection noise on water.",
                    list(SWITCH),
                    Some("true"),
                ),
                entry(
                    "display.stronger_water_reflections",
                    "Stronger water reflections",
                    "Increase the visibility of reflections on water.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.full_reflections",
                    "Full-resolution reflections",
                    "Higher reflection resolution can increase GPU and memory use.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.window_glass",
                    "Window reflections",
                    "Apply the runtime's glass reflections.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.window_glass_strength",
                    "Glass reflection strength",
                    "Opacity of the added glass reflections.",
                    percentages(0, 100, 5),
                    Some("0.5"),
                ),
                entry(
                    "display.window_glass_distance",
                    "Glass reflection distance",
                    "Distance at which the added glass reflections are used.",
                    levels(0, 50, " m"),
                    Some("6.0"),
                ),
            ],
        },
        Section {
            name: "Picture & Effects",
            icon: "graphics",
            entries: vec![
                entry(
                    "graphics.motion_blur",
                    "Motion blur",
                    "Blur movement between frames.",
                    list(SWITCH),
                    None,
                ),
                entry(
                    "graphics.motion_blur_scale",
                    "Motion blur strength",
                    "Strength of motion blur when enabled.",
                    percentages(0, 150, 10),
                    Some(""),
                ),
                entry(
                    "display.depth_of_field",
                    "Depth of field",
                    "Blur objects outside the camera's focus.",
                    list(SWITCH),
                    None,
                ),
                entry(
                    "display.vignette",
                    "Vignette",
                    "Darken the edges of the screen.",
                    list(SWITCH),
                    Some("true"),
                ),
                entry(
                    "display.heat_haze",
                    "Heat haze",
                    "Apply distortion from hot air.",
                    list(SWITCH),
                    Some("true"),
                ),
                entry(
                    "display.fog_smoothing",
                    "Fog smoothing",
                    "Filter smooths the existing fog. Full uses a heavier pass.",
                    list(&[("off", "Off"), ("filter", "Filter"), ("full", "Full")]),
                    Some("filter"),
                ),
                entry(
                    "graphics.volumetrics_raymarch_quality",
                    "Volumetric detail",
                    "Detail of fog, haze and cloud lighting.",
                    list(QUALITY),
                    Some(""),
                ),
                entry(
                    "display.detailed_clouds",
                    "Detailed clouds",
                    "Enable the runtime's higher-detail cloud rendering.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.clearer_rain",
                    "Clearer rain",
                    "Reduce how much rain obscures the scene.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.softer_highlights",
                    "Softer highlights",
                    "Soften bright areas of the image.",
                    list(SWITCH),
                    Some("false"),
                ),
                entry(
                    "display.colour_filter",
                    "Colour filter",
                    "Toggle the title's colour treatment.",
                    list(SWITCH),
                    Some("false"),
                ),
            ],
        },
        Section {
            name: "Camera & HUD",
            icon: "home",
            entries: vec![
                entry(
                    "display.fov_third_person_foot",
                    "Third-person FOV on foot",
                    "Override the walking camera angle.",
                    levels(60, 130, "°"),
                    Some(""),
                ),
                entry(
                    "display.fov_third_person_vehicle",
                    "Third-person FOV in vehicles",
                    "Override the driving camera angle.",
                    levels(60, 130, "°"),
                    Some(""),
                ),
                entry(
                    "display.fov_first_person_foot",
                    "First-person FOV on foot",
                    "Override the first-person walking camera angle.",
                    levels(60, 130, "°"),
                    Some(""),
                ),
                entry(
                    "display.fov_first_person_vehicle",
                    "First-person FOV in vehicles",
                    "Override the first-person driving camera angle.",
                    levels(60, 130, "°"),
                    Some(""),
                ),
                entry(
                    "display.hud_scale",
                    "HUD and minimap size",
                    "Scale the game's interface.",
                    percentages(80, 150, 5),
                    Some("1.0"),
                ),
                entry(
                    "display.hud_placement",
                    "HUD placement",
                    "Move the HUD toward the centre or edges.",
                    list(&[("edges", "Screen edges"), ("centered", "Centred")]),
                    Some("edges"),
                ),
                entry(
                    "display.minimap_zoom",
                    "Minimap zoom",
                    "Adjust the minimap's zoom level.",
                    levels(1, 10, ""),
                    Some("5"),
                ),
                entry(
                    "display.cutscenes",
                    "Cutscene framing",
                    "Adjust framing for wide displays.",
                    list(&[
                        ("full_width", "Full width"),
                        ("original", "Original"),
                        ("fill", "Fill screen"),
                    ]),
                    Some("full_width"),
                ),
                entry(
                    "display.perf_hud",
                    "Performance HUD",
                    "Show FPS, frame timing or detailed runtime metrics.",
                    list(&[
                        ("off", "Off"),
                        ("mini", "Mini"),
                        ("fps", "FPS"),
                        ("frame", "Frame timing"),
                        ("full", "Full"),
                        ("ultra", "Ultra"),
                    ]),
                    None,
                ),
            ],
        },
        Section {
            name: "Shaders",
            icon: "tools",
            entries: vec![
                entry(
                    "run.precompile",
                    "Shader precompilation",
                    "Smart fills gaps at launch. All may take several minutes.",
                    list(&[
                        ("smart", "Smart"),
                        ("first", "Previously used"),
                        ("all", "All"),
                        ("off", "Off"),
                    ]),
                    Some("all"),
                ),
                entry(
                    "run.warm_objects",
                    "Warm shader objects",
                    "Preload object data to reduce lookups during play.",
                    list(SWITCH),
                    Some("true"),
                ),
                entry(
                    "display.fast_shaders",
                    "Fast shaders",
                    "Controls shader optimizations supported by the selected GPU.",
                    list(&[("auto", "Auto"), ("true", "On"), ("false", "Off")]),
                    Some("auto"),
                ),
            ],
        },
    ]
});

/// The settings of a section under their headings.
pub fn groups(section: &'static Section) -> Vec<(&'static str, Vec<&'static Entry>)> {
    if !section.name.starts_with("World") {
        return vec![(section.name, section.entries.iter().collect())];
    }
    let groups: [(_, &[&str]); 3] = [
        (
            "Texture streaming",
            &[
                "display.texture_detail",
                "adaptive",
                "graphics.max_tex_upgrades_per_frame",
            ],
        ),
        (
            "World detail & vegetation",
            &[
                "graphics.lod_scale",
                "graphics.grass_lod",
                "display.tree_lod_distance",
                "display.small_objects",
            ],
        ),
        (
            "Transitions & hair",
            &["display.clean_detail_changes", "display.smoother_hair"],
        ),
    ];
    groups
        .into_iter()
        .map(|(title, keys)| (title, keys.iter().filter_map(|key| find(key)).collect()))
        .collect()
}

pub fn entries() -> impl Iterator<Item = &'static Entry> {
    SECTIONS.iter().flat_map(|section| &section.entries)
}

pub fn find(key: &str) -> Option<&'static Entry> {
    static BY_KEY: LazyLock<IndexMap<&str, &Entry>> =
        LazyLock::new(|| entries().map(|entry| (entry.key, entry)).collect());
    BY_KEY.get(key).copied()
}

fn supported(key: &str, value: &str) -> bool {
    find(key).is_some_and(|entry| entry.label(value).is_some())
}

/// Keep only the options and values this build supports.
pub fn valid(options: &Value) -> Options {
    let pairs = options.as_object().into_iter().flatten();
    pairs
        .filter_map(|(key, value)| Some((key, value.as_str()?)))
        .filter(|(key, value)| supported(key, value))
        .map(|(key, value)| (key.clone(), value.to_owned()))
        .collect()
}

/// Read `KEY=VALUE` pairs, refusing any that this build does not support.
pub fn checked<S: AsRef<str>>(pairs: &[S]) -> Result<Options, String> {
    let read = |pair: &S| {
        let pair = pair.as_ref();
        match pair.split_once('=') {
            Some((key, value)) if supported(key, value) => Ok((key.to_owned(), value.to_owned())),
            _ => Err(format!("Unsupported graphics option {pair}")),
        }
    };
    pairs.iter().map(read).collect()
}

/// Explain inactive settings without dropping their saved values.
pub fn availability(key: &str, values: &Options) -> Option<&'static str> {
    let is = |key: &str, value: &str| values.get(key).is_some_and(|found| found == value);
    let upscaler = |value| is("display.upscaler", value);
    let fsr = is("display.frame_generation", "fsr");
    let fsr2 = fsr && is("display.frame_generation_frames", "2");
    let (inactive, reason) = match key {
        "display.hdr_peak" | "display.hdr_ui_white" => (!is("display.hdr", "true"), "Enable HDR output."),
        "display.dlss_preset" => (!upscaler("dlss"), "Select NVIDIA DLSS."),
        "display.anti_aliasing" => (!upscaler("off"), "Select Native upscaling."),
        "display.upscaler_quality" => (upscaler("off"), "Select an upscaler."),
        "display.fsr4_model" => (!upscaler("fsr4"), "Select FSR 4 upscaling."),
        "display.fsr_sharpness" => (!upscaler("fsr3") && !upscaler("fsr4"), "Select FSR upscaling."),
        "display.frame_generation_frames" | "display.frame_generation_guard" | "display.frame_catch_up" => {
            (is("display.frame_generation", "off"), "Enable Frame Generation.")
        }
        "display.fsr_motion" => (
            !fsr2 || is("display.hdr", "true"),
            "Requires FSR 2× with HDR off.",
        ),
        "display.fsr_paced" => (!fsr2, "Select FSR 2× Frame Generation."),
        "display.fsr_graphics_present" => (
            !fsr || fsr2 && !is("display.fsr_paced", "true"),
            "Enable Paced FSR 2× or select FSR 3× or higher.",
        ),
        "display.mfg_lean" | "display.mfg_decisive" => (!fsr || fsr2, "Select FSR 3× or higher."),
        "display.ray_traced_reflections" | "display.ray_traced_lighting" | "display.ray_traced_shadows" => {
            (!is("display.ray_tracing", "custom"), "Select Custom ray tracing.")
        }
        "display.ray_reconstruction" => (
            !upscaler("dlss") || is("display.ray_tracing", "off"),
            "Requires DLSS and ray tracing.",
        ),
        "display.window_glass_strength" | "display.window_glass_distance" => {
            (!is("display.window_glass", "true"), "Enable Window reflections.")
        }
        "graphics.motion_blur_scale" => (!is("graphics.motion_blur", "true"), "Enable Motion blur."),
        _ => return None,
    };
    inactive.then_some(reason)
}

/// Why these settings cannot start the game together.
pub fn conflict(values: &Options) -> Option<&'static str> {
    let any = |key: &str, options: [&str; 2]| values.get(key).is_some_and(|v| options.contains(&v.as_str()));
    (any("display.frame_generation", ["lite", "full"]) && any("display.upscaler", ["off", "title"]))
        .then_some("Select DLSS or FSR upscaling for DLSS Frame Generation, or switch Frame Generation off.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_options() {
        for pair in ["paths.game=/tmp", "display.output=1x1", "adaptive=10", "adaptive"] {
            assert!(checked(&[pair]).is_err(), "{pair}");
        }
        assert_eq!(checked(&["adaptive=true"]).unwrap()["adaptive"], "true");
    }
}
