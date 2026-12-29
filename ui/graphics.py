"""Graphics controls supported by the bundled PengVIn build."""

SWITCH = {"true": "On", "false": "Off"}

WORLD_GROUPS = (
    ("Texture streaming", (
        "display.texture_detail", "adaptive", "graphics.max_tex_upgrades_per_frame",
    )),
    ("World detail & vegetation", (
        "graphics.lod_scale", "graphics.grass_lod", "display.tree_lod_distance", "display.small_objects",
    )),
    ("Transitions & hair", (
        "display.clean_detail_changes", "display.smoother_hair",
    )),
)


def levels(start, stop, suffix=""):
    return {str(value): f"{value}{suffix}" for value in range(start, stop + 1)}


def percentages(start, stop, step):
    return {str(value / 100): f"{value}%" for value in range(start, stop + 1, step)}


QUALITY = {"low": "Low", "medium": "Medium", "high": "High"}
DLSS_PRESETS = {key.lower(): f"Preset {key}" for key in "MKLJFE"}
FRAME_START = {
    "off": "Off",
    "present_timed": "Present timed",
    "gpu_timed": "GPU timed",
    "gpu_wait": "GPU wait",
    "reflex": "NVIDIA Reflex",
}
LIMITS = {"off": "Uncapped", "30": "30 FPS", "60": "60 FPS"}
RATIOS = {
    "auto": "Match monitor",
    **{value: value for value in ("16:9", "16:10", "21:9", "32:9", "4:3", "3:2")},
}

# Each entry has a key, a title, help, optional allowed values, and the engine default.
# Existing controls keep the value map and defaults in ui.model.
SECTIONS = (
    (
        "Display",
        "screen",
        (
            ("display.output", "", "Output resolution for the game window."),
            ("display.fullscreen", "Fullscreen", "Show the game fullscreen.", SWITCH, "false"),
            (
                "display.aspect_ratio",
                "Aspect ratio",
                "Choose the shape of the rendered view.",
                RATIOS,
                "auto",
            ),
            (
                "display.window_system",
                "Window system",
                "Choose Wayland or X11 explicitly when diagnosing window or HDR issues.",
                {"auto": "Auto", "wayland": "Wayland", "x11": "X11"},
                "auto",
            ),
            ("display.vsync", "", "Synchronize presentation with the display refresh."),
            ("display.frame_interval", "", "Limits game-rendered frames before Frame Generation."),
            (
                "display.menu_frame_rate",
                "Menu frame limit",
                "Cap frame rate while the menu is open.",
                LIMITS,
                "off",
            ),
            (
                "display.frame_start",
                "Low latency",
                "Choose when the next frame begins. Reflex requires driver support.",
                FRAME_START,
                "present_timed",
            ),
            ("display.frame_latency", "", "Frames the runtime can queue before waiting for the GPU."),
            (
                "display.hdr",
                "HDR output",
                "Requires an HDR-capable display and an active HDR desktop mode.",
                SWITCH,
                "false",
            ),
            (
                "display.hdr_peak",
                "HDR peak brightness",
                "Override the peak luminance reported by the display.",
                {str(float(v)): f"{v} nits" for v in (400, 600, 800, 1000, 1200, 1500, 2000)},
                "",
            ),
            (
                "display.hdr_ui_white",
                "HDR UI brightness",
                "White level for menus and the HUD.",
                {str(float(v)): f"{v} nits" for v in (80, 120, 160, 200, 250, 300, 400)},
                "",
            ),
            ("display.gamma", "Gamma", "Override the game's brightness calibration.", levels(0, 30), ""),
        ),
    ),
    (
        "Upscaling",
        "native",
        (
            (
                "display.upscaler",
                "Upscaler",
                "Select the resolution scaling method. External upscalers need their corresponding components.",
                {
                    "dlss": "NVIDIA DLSS",
                    "fsr4": "AMD FSR 4",
                    "fsr3": "AMD FSR 3.1",
                    "title": "Built-in TAAU",
                    "off": "Native",
                },
                "title",
            ),
            ("display.upscaler_quality", "", "Sets the internal resolution used by the selected upscaler."),
            (
                "display.dlss_preset",
                "DLSS model preset",
                "Choose the NVIDIA reconstruction model.",
                DLSS_PRESETS,
                "m",
            ),
            (
                "display.anti_aliasing",
                "Native anti-aliasing",
                "Choose the game's anti-aliasing when upscaling is off.",
                {"off": "Off", "taa": "TAA", "taa2": "TAA 2"},
                "",
            ),
            (
                "display.render_scale",
                "Render scale override",
                "Force a specific internal render resolution fraction.",
                percentages(50, 100, 5),
                "",
            ),
            (
                "display.fsr4_model",
                "FSR 4 model",
                "Choose the FSR 4 model when supported by the driver.",
                {
                    "auto": "Auto",
                    "fp8": "FP8",
                    "int8": "INT8",
                    "int8_rdna2": "INT8 (RDNA 2)",
                    "lite": "Lite",
                },
                "auto",
            ),
            (
                "display.fsr_sharpness",
                "FSR sharpening",
                "Applies to FSR upscaling.",
                percentages(0, 100, 10),
                "0.2",
            ),
        ),
    ),
    (
        "Frame Generation",
        "perf",
        (
            (
                "display.frame_generation",
                "",
                "DLSS Lite skips the refinement stage from DLSS Full. FSR uses a separate interpolation method.",
            ),
            (
                "display.frame_generation_frames",
                "",
                "Total output frames per real frame, subject to GPU and mode support.",
            ),
            (
                "display.frame_generation_guard",
                "",
                "Pauses interpolation when the base frame rate drops for several seconds.",
            ),
            (
                "display.frame_catch_up",
                "Even frame pacing",
                "Spaces generated frames more evenly in compatible modes.",
                SWITCH,
                "true",
            ),
            (
                "display.fsr_motion",
                "FSR motion artifact reduction",
                "Reduce trails around lights and fast edges in SDR FSR 2×.",
                {"off": "Off", "standard": "Standard", "adaptive": "Adaptive"},
                "off",
            ),
            ("display.fsr_paced", "Paced FSR 2×", "Uses PengVIn frame pacing for FSR 2×.", SWITCH, "false"),
            (
                "display.fsr_graphics_present",
                "FSR compatibility mode",
                "Uses the graphics queue for compatible paced FSR presentation.",
                SWITCH,
                "false",
            ),
            (
                "display.mfg_lean",
                "FSR generated frame lean",
                "Higher values reduce ghosting in FSR 3× and above.",
                {str(value): str(value) for value in (1, 2, 3, 4, 6, 12)},
                "2",
            ),
            (
                "display.mfg_decisive",
                "FSR frame decisiveness",
                "Controls how strongly generated frames follow the current scene in FSR 3× and above.",
                levels(1, 3),
                "1",
            ),
        ),
    ),
    (
        "World & Textures",
        "stack",
        (
            (
                "display.texture_detail",
                "",
                "Half and Quarter reduce the largest texture levels and lower VRAM usage.",
            ),
            ("adaptive", "", "Reduces texture detail when available VRAM drops."),
            ("graphics.lod_scale", "", "Distance at which the world renders higher-detail objects."),
            ("graphics.grass_lod", "", "Detail distance for grass and similar vegetation."),
            (
                "display.tree_lod_distance",
                "Tree detail distance",
                "Higher levels retain detailed tree models farther away.",
                levels(1, 10),
                "1",
            ),
            (
                "display.small_objects",
                "Small objects",
                "Reduce smaller props to lighten dense scenes.",
                {"default": "Default", "fewer": "Fewer", "fewest": "Fewest"},
                "default",
            ),
            (
                "graphics.max_tex_upgrades_per_frame",
                "Texture upgrades per frame",
                "Higher values sharpen textures faster and can increase streaming spikes.",
                levels(1, 8),
                "",
            ),
            (
                "display.clean_detail_changes",
                "Smooth detail transitions",
                "Adjusts how objects fade between levels of detail.",
                SWITCH,
                "false",
            ),
            (
                "display.smoother_hair",
                "Smoother hair",
                "Applies the runtime's hair smoothing option.",
                SWITCH,
                "false",
            ),
        ),
    ),
    (
        "Lighting & RT",
        "bolt",
        (
            (
                "display.ray_tracing",
                "",
                "Minimal reduces GPU load. Custom enables individual ray-tracing controls.",
            ),
            (
                "display.ray_traced_reflections",
                "Ray-traced reflections",
                "Enable ray-traced reflections in Custom mode.",
                SWITCH,
                "true",
            ),
            (
                "display.ray_traced_lighting",
                "Ray-traced lighting",
                "Enable ray-traced lighting in Custom mode.",
                SWITCH,
                "true",
            ),
            (
                "display.ray_traced_shadows",
                "Ray-traced shadows",
                "Enable ray-traced shadows in Custom mode.",
                SWITCH,
                "true",
            ),
            (
                "display.ray_reconstruction",
                "DLSS Ray Reconstruction",
                "Changes how traced lighting is denoised. Requires DLSS and supporting components.",
                {"off": "Off", **{key: f"Preset {key.upper()}" for key in "abcdef"}},
                "off",
            ),
            (
                "graphics.shadow_soft_shadows",
                "Soft shadow quality",
                "Detail of blurred shadow edges.",
                QUALITY,
                "",
            ),
            (
                "display.sharp_sun_shadows",
                "Sharper sun shadows",
                "Increase definition in direct sunlight shadows.",
                SWITCH,
                "false",
            ),
            (
                "display.water_filter",
                "Water reflection filter",
                "Filters reflection noise on water.",
                SWITCH,
                "true",
            ),
            (
                "display.stronger_water_reflections",
                "Stronger water reflections",
                "Increase the visibility of reflections on water.",
                SWITCH,
                "false",
            ),
            (
                "display.full_reflections",
                "Full-resolution reflections",
                "Higher reflection resolution can increase GPU and memory use.",
                SWITCH,
                "false",
            ),
            (
                "display.window_glass",
                "Window reflections",
                "Apply the runtime's glass reflections.",
                SWITCH,
                "false",
            ),
            (
                "display.window_glass_strength",
                "Glass reflection strength",
                "Opacity of the added glass reflections.",
                percentages(0, 100, 5),
                "0.5",
            ),
            (
                "display.window_glass_distance",
                "Glass reflection distance",
                "Distance at which the added glass reflections are used.",
                levels(0, 50, " m"),
                "6.0",
            ),
        ),
    ),
    (
        "Picture & Effects",
        "graphics",
        (
            ("graphics.motion_blur", "", "Blur movement between frames."),
            (
                "graphics.motion_blur_scale",
                "Motion blur strength",
                "Strength of motion blur when enabled.",
                percentages(0, 150, 10),
                "",
            ),
            ("display.depth_of_field", "", "Blur objects outside the camera's focus."),
            ("display.vignette", "Vignette", "Darken the edges of the screen.", SWITCH, "true"),
            ("display.heat_haze", "Heat haze", "Apply distortion from hot air.", SWITCH, "true"),
            ("display.fog_smoothing", "", "Filter smooths the existing fog. Full uses a heavier pass."),
            (
                "graphics.volumetrics_raymarch_quality",
                "Volumetric detail",
                "Detail of fog, haze and cloud lighting.",
                QUALITY,
                "",
            ),
            (
                "display.detailed_clouds",
                "Detailed clouds",
                "Enable the runtime's higher-detail cloud rendering.",
                SWITCH,
                "false",
            ),
            (
                "display.clearer_rain",
                "Clearer rain",
                "Reduce how much rain obscures the scene.",
                SWITCH,
                "false",
            ),
            (
                "display.softer_highlights",
                "Softer highlights",
                "Soften bright areas of the image.",
                SWITCH,
                "false",
            ),
            (
                "display.colour_filter",
                "Colour filter",
                "Toggle the title's colour treatment.",
                SWITCH,
                "false",
            ),
        ),
    ),
    (
        "Camera & HUD",
        "home",
        (
            (
                "display.fov_third_person_foot",
                "Third-person FOV on foot",
                "Override the walking camera angle.",
                levels(60, 130, "°"),
                "",
            ),
            (
                "display.fov_third_person_vehicle",
                "Third-person FOV in vehicles",
                "Override the driving camera angle.",
                levels(60, 130, "°"),
                "",
            ),
            (
                "display.fov_first_person_foot",
                "First-person FOV on foot",
                "Override the first-person walking camera angle.",
                levels(60, 130, "°"),
                "",
            ),
            (
                "display.fov_first_person_vehicle",
                "First-person FOV in vehicles",
                "Override the first-person driving camera angle.",
                levels(60, 130, "°"),
                "",
            ),
            (
                "display.hud_scale",
                "HUD and minimap size",
                "Scale the game's interface.",
                percentages(80, 150, 5),
                "1.0",
            ),
            (
                "display.hud_placement",
                "HUD placement",
                "Move the HUD toward the centre or edges.",
                {"edges": "Screen edges", "centered": "Centred"},
                "edges",
            ),
            (
                "display.minimap_zoom",
                "Minimap zoom",
                "Adjust the minimap's zoom level.",
                levels(1, 10),
                "5",
            ),
            (
                "display.cutscenes",
                "Cutscene framing",
                "Adjust framing for wide displays.",
                {"full_width": "Full width", "original": "Original", "fill": "Fill screen"},
                "full_width",
            ),
            ("display.perf_hud", "", "Show FPS, frame timing or detailed runtime metrics."),
        ),
    ),
    (
        "Shaders",
        "tools",
        (
            (
                "run.precompile",
                "Shader precompilation",
                "Smart fills gaps at launch. All may take several minutes.",
                {"smart": "Smart", "first": "Previously used", "all": "All", "off": "Off"},
                "all",
            ),
            (
                "run.warm_objects",
                "Warm shader objects",
                "Preload object data to reduce lookups during play.",
                SWITCH,
                "true",
            ),
            (
                "display.fast_shaders",
                "Fast shaders",
                "Controls shader optimizations supported by the selected GPU.",
                {"auto": "Auto", **SWITCH},
                "auto",
            ),
        ),
    ),
)

EXTRA_OPTIONS = {
    entry[0]: (entry[1], entry[3]) for _, _, entries in SECTIONS for entry in entries if len(entry) == 5
}
EXTRA_DEFAULTS = {entry[0]: entry[4] for _, _, entries in SECTIONS for entry in entries if len(entry) == 5}


def availability(key, values):
    """Explain inactive settings without dropping their saved values."""
    fg = values.get("display.frame_generation")
    upscaler = values.get("display.upscaler")
    is_fsr2 = fg == "fsr" and values.get("display.frame_generation_frames") == "2"
    fsr_paced = is_fsr2 and values.get("display.fsr_paced") == "true"
    ray_mode = values.get("display.ray_tracing")
    if key in ("display.hdr_peak", "display.hdr_ui_white") and values.get("display.hdr") != "true":
        return "Enable HDR output."
    if key == "display.dlss_preset" and upscaler != "dlss":
        return "Select NVIDIA DLSS."
    if key == "display.anti_aliasing" and upscaler != "off":
        return "Select Native upscaling."
    if key == "display.upscaler_quality" and upscaler == "off":
        return "Select an upscaler."
    if key == "display.fsr4_model" and upscaler != "fsr4":
        return "Select FSR 4 upscaling."
    if key == "display.fsr_sharpness" and upscaler not in ("fsr3", "fsr4"):
        return "Select FSR upscaling."
    if (
        key
        in ("display.frame_generation_frames", "display.frame_generation_guard", "display.frame_catch_up")
        and fg == "off"
    ):
        return "Enable Frame Generation."
    if key == "display.fsr_motion" and (not is_fsr2 or values.get("display.hdr") == "true"):
        return "Requires FSR 2× with HDR off."
    if key == "display.fsr_paced" and not is_fsr2:
        return "Select FSR 2× Frame Generation."
    if key == "display.fsr_graphics_present" and not (fsr_paced or fg == "fsr" and not is_fsr2):
        return "Enable Paced FSR 2× or select FSR 3× or higher."
    if key in ("display.mfg_lean", "display.mfg_decisive") and (fg != "fsr" or is_fsr2):
        return "Select FSR 3× or higher."
    if key.startswith("display.ray_traced_") and ray_mode != "custom":
        return "Select Custom ray tracing."
    if key == "display.ray_reconstruction" and (upscaler != "dlss" or ray_mode == "off"):
        return "Requires DLSS and ray tracing."
    if (
        key in ("display.window_glass_strength", "display.window_glass_distance")
        and values.get("display.window_glass") != "true"
    ):
        return "Enable Window reflections."
    if key == "graphics.motion_blur_scale" and values.get("graphics.motion_blur") != "true":
        return "Enable Motion blur."
    return ""


def graphics_conflict(values):
    if values.get("display.frame_generation") in ("lite", "full") and values.get("display.upscaler") in (
        "off",
        "title",
    ):
        return "Select DLSS or FSR upscaling for DLSS Frame Generation, or switch Frame Generation off."
    return ""
