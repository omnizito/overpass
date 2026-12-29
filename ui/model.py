"""Settings and log parsing shared by the app and the CLI. No Qt imports here."""

import json
import os
import re
import tempfile
import tomllib
from pathlib import Path

from .graphics import EXTRA_DEFAULTS, EXTRA_OPTIONS, SWITCH

APP = "Overpass"
APP_ID = "overpass"
ROOT = Path(__file__).resolve().parents[1]
LOCAL = ROOT / ".local"
LOGS = LOCAL / "logs"
RUNS = LOCAL / "state/PengVIn/runs"
PRIVATE_SAVES = LOCAL / "share/PengVIn/saves/7952987A"
PENGVIN_SAVES = Path.home() / ".local/share/PengVIn/saves/7952987A"
DEFAULT_GAME = Path(os.environ.get("VI_GAME", Path.home() / "gta/GTA6.v1.0.2.1")).resolve()
PREFS = LOCAL / "config/launcher.json"
PRESETS = ("rtx8", "lean")
PRESET_NAMES = ("Balanced", "Lean")
LEAN = {
    "display.output": "1600x900",
    "display.texture_detail": "half",
    "display.upscaler_quality": "performance",
    "graphics.lod_scale": "0.7",
}
RES = {
    "1280x720": "1280 × 720",
    "1600x900": "1600 × 900",
    "1920x1080": "1920 × 1080",
    "2560x1440": "2560 × 1440",
}
SCALE = {v: f"{round(float(v) * 100)}%" for v in ("0.5", "0.6", "0.65", "0.7", "0.8", "0.9", "1.0")}
OPTIONS = {
    "display.output": ("Resolution", RES),
    "display.upscaler_quality": (
        "Upscaling quality",
        {
            "native": "Native AA",
            "quality": "Quality",
            "balanced": "Balanced",
            "performance": "Performance",
            "ultra_performance": "Ultra performance",
        },
    ),
    "display.frame_generation": (
        "Frame generation",
        {"off": "Off", "lite": "DLSS Lite", "full": "DLSS Full", "fsr": "FSR"},
    ),
    "display.frame_generation_frames": ("Frame multiplier", {"2": "2×", "3": "3×", "4": "4×"}),
    "display.frame_generation_guard": ("Pause FG at low FPS", SWITCH),
    "display.vsync": ("Vertical sync", SWITCH),
    "display.frame_latency": ("Frame latency", {"1": "1 frame", "2": "2 frames"}),
    "display.frame_interval": (
        "Frame limit",
        {
            "0.0": "Uncapped",
            "33.333333": "30 FPS",
            "25.0": "40 FPS",
            "22.222222": "45 FPS",
            "16.666667": "60 FPS",
            "13.333333": "75 FPS",
            "11.111111": "90 FPS",
            "8.333333": "120 FPS",
        },
    ),
    "display.ray_tracing": ("Ray tracing", {"off": "Minimal", "on": "Full", "custom": "Custom"}),
    "display.texture_detail": ("World textures", {"full": "Full", "half": "Half", "quarter": "Quarter"}),
    "adaptive": ("Adaptive textures", SWITCH),
    "graphics.lod_scale": ("Draw distance", SCALE),
    "graphics.grass_lod": ("Grass detail", SCALE),
    "graphics.motion_blur": ("Motion blur", SWITCH),
    "display.depth_of_field": ("Depth of field", SWITCH),
    "display.fog_smoothing": ("Fog smoothing", {"off": "Off", "filter": "Filter", "full": "Full"}),
    "display.perf_hud": (
        "Performance HUD",
        {
            "off": "Off",
            "mini": "Mini",
            "fps": "FPS",
            "frame": "Frame timing",
            "full": "Full",
            "ultra": "Ultra",
        },
    ),
    **EXTRA_OPTIONS,
}


def valid(options):
    """Keep only the options and values this build supports."""
    if not isinstance(options, dict):
        return {}
    return {
        k: v for k, v in options.items() if k in OPTIONS and isinstance(v, str) and v in OPTIONS[k][1]
    }


def checked_options(pairs):
    result = {}
    for pair in pairs:
        key, sep, value = pair.partition("=")
        if not sep or key not in OPTIONS or value not in OPTIONS[key][1]:
            raise ValueError(f"Unsupported graphics option {pair}")
        result[key] = value
    return result


def migrated(data):
    """Read files written before the app had a single runtime."""
    data = dict(data)
    data.setdefault("preset", data.get("mode0"))
    data.setdefault("profiles", data.get("library0"))
    data.setdefault("overrides", {name: data.get(f"profile0{i}") for i, name in enumerate(PRESETS)})
    return data


def settings(path=PREFS):
    try:
        data = json.loads(path.read_text())
    except (OSError, ValueError):
        return {}
    if not isinstance(data, dict):
        return {}
    data = migrated(data)
    result = {
        k: v
        for k, v in data.items()
        if k in ("boost", "minimize", "remember", "shared_saves", "updates") and type(v) is bool
    }
    if isinstance(data.get("game"), str) and data["game"].startswith("/"):
        result["game"] = data["game"]
    if type(data["preset"]) is int and data["preset"] in (0, 1):
        result["preset"] = data["preset"]
    if isinstance(data["overrides"], dict):
        overrides = {name: valid(data["overrides"].get(name)) for name in PRESETS}
        if overrides := {name: options for name, options in overrides.items() if options}:
            result["overrides"] = overrides
    if isinstance(data["profiles"], dict):
        profiles = {
            name: options
            for name, options in data["profiles"].items()
            if name.strip() and len(name) <= 40 and options and valid(options) == options
        }
        if profiles:
            result["profiles"] = profiles
    return result


def save(data, path=PREFS):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, mode="w", delete=False) as f:
        json.dump(data, f, indent=2)
    os.replace(f.name, path)


def baseline(preset):
    path = LOCAL / f"config/{PRESETS[preset]}.toml"
    if not path.exists():
        path = ROOT / "profiles/rtx8.toml"
    config = tomllib.loads(path.read_text())
    values = {
        **EXTRA_DEFAULTS,
        "adaptive": "true",
        "display.vsync": "false",
        "display.frame_generation_frames": "2",
        "display.frame_generation_guard": "false",
        "display.frame_latency": "1",
        "display.fog_smoothing": "filter",
    }
    for section in ("display", "graphics", "run"):
        for key, value in config.get(section, {}).items():
            values[section + "." + key] = str(value).lower()
    if preset:
        values.update(LEAN)
    return values


def tail(path, limit=50000):
    try:
        with path.open("rb") as f:
            f.seek(max(0, f.seek(0, 2) - limit))
            return re.sub(r"\x1b\[[\d;]*[a-zA-Z]", "", f.read().decode(errors="replace"))
    except OSError:
        return ""


def generated_frames(path):
    match = re.search(
        r"Frame generation: generated frames accepted for presentation generated=(\d+)\b",
        tail(path, 131072),
    )
    return int(match[1]) if match else None


def dlss_fg_fault(text):
    return any(
        "frame generation list" in line and "DLSS kernel" in line
        for line in text.splitlines()
    )


def failure_reason(text, code):
    if "The graphics card did not recover. Restart the computer." in text:
        return "The GPU did not recover. Save your work and restart the computer before playing."
    if "VK_ERROR_DEVICE_LOST" in text:
        if dlss_fg_fault(text):
            return "GPU stalled in a DLSS frame generation kernel. See Sessions for details."
        if "the card was in frame generation list" in text:
            return "GPU stalled during frame generation. Try DLSS Lite or a lower multiplier in Graphics."
        if "Xid 109" in text:
            return "GPU timeout (Xid 109). Try the Lean preset."
        return "Vulkan lost the GPU connection. Check the session log."
    lines = text.strip().splitlines()
    return lines[-1] if lines else f"Process exited with code {code}."


def launch_status(text):
    if "first frame presented" in text:
        return "Playing", None
    if "title window created" in text or re.search(r"^shaders: failed \d+:", text, re.MULTILINE):
        return "Loading game", None
    progress = re.findall(r"^shaders: \d+/\d+ \((\d+)%\)", text, re.MULTILINE)
    if progress:
        return "Preparing shaders", int(progress[-1])
    if "shaders:" in text:
        return "Preparing shaders", None
    return None, None


def shader_stats(text):
    progress = re.findall(r"shaders: (\d+)/(\d+) \(\d+%\).*?(\d+) failed", text)
    coverage = re.findall(r"first uses known (\d+), precompiled (\d+)", text)
    if coverage:
        total, done = coverage[-1]
        failed = re.findall(r"shaders: failed (\d+):", text)
        suffix = f", {failed[-1]} failed overall" if failed else ""
        return 100, f"{int(done):,} / {int(total):,} recorded pipelines prepared{suffix}"
    if progress:
        done, total, failed = map(int, progress[-1])
        return int(100 * done / max(total, 1)), f"{done:,} / {total:,} jobs, {failed} failed"
    if "nothing to build" in text:
        return 100, "Cache up to date"
    return 0, "No preparation report yet"


def bindings(text):
    """Parse the bundled keyboard and mouse reference."""
    rows = []
    section = ""
    for entry in text.splitlines():
        if entry.isupper() and not entry.startswith(" "):
            section = entry.capitalize()
        elif section and entry.startswith("  "):
            pair = re.split(r"\s{2,}", entry.strip(), maxsplit=1)
            if len(pair) == 2:
                rows.append((section, *pair))
            elif rows and entry.strip():
                s, k, action = rows[-1]
                rows[-1] = (s, k, action + " " + entry.strip())
    return rows
