"""The choices for the next launch, and whether that launch can start."""

from pathlib import Path

from PySide6.QtCore import QObject, Signal

from .graphics import graphics_conflict
from .model import (
    DEFAULT_GAME,
    PENGVIN_SAVES,
    PREFS,
    PRESETS,
    PRIVATE_SAVES,
    ROOT,
    baseline,
    save,
    settings,
    valid,
)
from .system import card

EXE = "game_scarlett_master.exe"


class State(QObject):
    changed = Signal()
    failed = Signal(str)

    def __init__(self, path=PREFS, parent=None):
        super().__init__(parent)
        self.path = path
        self.prefs = settings(path)
        self.preset = self.prefs.get("preset", 0) if self.on("remember") else 0
        self.load()

    def load(self):
        """Read the preset again. The in-game menu writes to the same file."""
        self.game = Path(self.prefs.get("game", DEFAULT_GAME))
        self.device = card()
        try:
            self.base = baseline(self.preset)
        except (OSError, ValueError, AttributeError):
            self.base = {}
        self.changed.emit()

    def store(self):
        try:
            save(self.prefs, self.path)
        except OSError as exc:
            self.failed.emit(f"Could not save preferences. {exc}")
        self.changed.emit()

    def on(self, key):
        return self.prefs.get(key, True)

    def set(self, key, value):
        self.prefs[key] = value
        self.store()

    @property
    def shared(self):
        return self.prefs.get("shared_saves", False)

    @property
    def save_dir(self):
        return PENGVIN_SAVES if self.shared else PRIVATE_SAVES

    @property
    def overrides(self):
        return self.prefs.get("overrides", {}).get(PRESETS[self.preset], {})

    @property
    def values(self):
        return self.base | self.overrides

    def select_preset(self, index):
        self.preset = self.prefs["preset"] = index
        try:
            self.base = baseline(index)
        except (OSError, ValueError, AttributeError):
            self.base = {}
        self.store()

    def replace_overrides(self, options):
        """Values equal to the preset are not overrides."""
        kept = {k: v for k, v in options.items() if self.base.get(k) != v}
        self.prefs.setdefault("overrides", {})[PRESETS[self.preset]] = kept
        self.store()

    def choose(self, key, value):
        """Set one option. None restores the preset's value."""
        options = dict(self.overrides)
        options.pop(key, None)
        if value is not None:
            options[key] = value
        self.replace_overrides(options)

    def snapshot(self):
        return valid(self.values)

    def set_game(self, path):
        if not (path / EXE).is_file():
            self.failed.emit(f"Choose the folder that contains {EXE}.")
            return
        if path == DEFAULT_GAME:
            self.prefs.pop("game", None)
        else:
            self.prefs["game"] = str(path)
        self.game = path
        self.store()

    @property
    def blocked(self):
        """Why the game cannot start and the page that fixes it, or None."""
        if not (self.game / EXE).is_file():
            return "Game files are missing. Choose the game folder.", "Setup"
        if not self.base:
            return f"The preset file .local/config/{PRESETS[self.preset]}.toml has invalid settings.", "Setup"
        if conflict := graphics_conflict(self.values):
            return conflict, "Graphics"
        if self.shared and not (self.save_dir / "saves").is_dir():
            return "The shared PengVIn saves are missing. Choose the private copy.", "Saves"
        if not self.device:
            return "No NVIDIA GPU detected. Check the driver.", "Setup"
        if not (ROOT / "bin/vi-rtx8").is_file():
            return "The game runtime is missing. Rebuild it with ./build.sh.", "Setup"
        return None
