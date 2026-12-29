"""Setup: preparation, driver, preferences and live readings of the PC."""

import platform
from pathlib import Path

from PySide6.QtWidgets import QFileDialog, QProgressBar, QWidget

from ..dialogs import ControlsDialog, TextDialog
from ..driver_switch import DriverDialog
from ..model import DEFAULT_GAME, LOGS, ROOT, shader_stats, tail
from ..runner import PREPARED
from ..system import disk, memory
from .layout import spread
from ..theme import PROBLEM
from ..versions import short
from ..widgets import Elided, Select, Switch, box, button, described, label, row, rule, scrolled

PREFERENCES = (
    ("minimize", "Minimize while playing", "The window comes back when the game closes."),
    ("boost", "Performance mode when plugged in", "Asks for the performance power profile only while you play."),
    ("remember", "Remember the preset", "Start with the preset you used last instead of Balanced."),
)


def bar():
    widget = QProgressBar()
    widget.setTextVisible(False)
    widget.setFixedHeight(4)
    widget.setRange(0, 100)
    return widget


class Gauge(QWidget):
    def __init__(self, name):
        super().__init__()
        layout = box(self, 5)
        self.value = label("—")
        self.bar = bar()
        layout.addLayout(row(label(name, "strong"), None, self.value))
        layout.addWidget(self.bar)

    def show_use(self, use):
        used = use[0] / 1024 if use else 0
        self.value.setText(f"{used:.{0 if used >= 100 else 1}f} of {use[1] / 1024:.0f} GB" if use else "—")
        self.bar.setValue(round(100 * use[0] / use[1]) if use and use[1] else 0)


class SetupPage(QWidget):
    def __init__(self, app):
        super().__init__()
        self.app = app
        side, main = spread(self)
        side.setContentsMargins(14, 4, 0, 16)
        content = QWidget()
        self.page = box(content, 14, (28, 4, 24, 24))
        main.addWidget(scrolled(content))
        self.computer(side)
        self.locked = []
        self.pengvin()
        self.section("Game runtime")
        self.preparation()
        self.preferences()
        self.files()
        self.page.addStretch()
        app.state.changed.connect(self.refresh)
        app.updates.changed.connect(self.show_version)
        app.monitor.changed.connect(self.show_reading)
        app.runner.progressed.connect(lambda *_: self.show_shaders())
        self.show_reading(app.monitor.reading)
        self.refresh()

    def section(self, title):
        heading = label(title, "h2")
        heading.setContentsMargins(0, 12, 0, 0)
        self.page.addWidget(heading)

    def lock(self, *widgets):
        """These wait while the game or a task is running."""
        self.locked += widgets
        return widgets

    def add(self, title, note, *controls):
        self.page.addLayout(described(title, note, *controls))

    def computer(self, layout):
        self.gpu = label("", "h2")
        self.driver = label("", wrap=True)
        head = box(gap=1)
        head.addWidget(self.gpu)
        head.addWidget(self.driver)
        layout.addLayout(head)
        self.gauges = [Gauge(name) for name in ("GPU memory", "System memory", "Game drive")]
        for gauge in self.gauges:
            layout.addWidget(gauge)
        self.readings = []
        lines = box(gap=6)
        for name in ("Temperature", "GPU load", "Power"):
            value = label("—", "strong")
            self.readings.append(value)
            lines.addLayout(row(label(name), None, value))
        layout.addLayout(lines)
        layout.addWidget(label(f"Linux {platform.release()}", wrap=True))
        layout.addStretch()

    def pengvin(self):
        """The version in use, its updates, and the way back."""
        app = self.app
        self.page.addWidget(label("PengVIn version", "h2"))
        self.version = label("", "strong")
        self.news = label("", wrap=True)
        text = box(gap=2)
        text.addWidget(self.version)
        text.addWidget(self.news)
        self.changes = button("What changed", app.show_changes)
        self.check_now = button("Check now", lambda: app.updates.start("check"))
        self.update_now = button("Update now", lambda: app.updates.start("install"))
        line = box(gap=12, row=True)
        line.addLayout(text, 1)
        for control in (self.changes, self.check_now, self.update_now):
            line.addWidget(control)
        self.page.addLayout(line)
        self.update_bar = bar()
        self.page.addWidget(self.update_bar)
        self.page.addWidget(rule())
        self.automatic = Switch("Update automatically")
        self.automatic.clicked.connect(app.updates.automatic)
        self.add(
            "Update automatically",
            "Builds and tests new versions in the background. If they pass, Overpass changes to them, and then "
            "the separate PengVIn. When off, new versions are only announced.",
            self.automatic,
        )
        self.page.addWidget(rule())
        self.back = button("Go back", app.go_back)
        self.back_note = label("", wrap=True)
        text = box(gap=2)
        text.addWidget(label("Earlier version", "strong"))
        text.addWidget(self.back_note)
        line = box(gap=12, row=True)
        line.addLayout(text, 1)
        line.addWidget(self.back)
        self.page.addLayout(line)
        self.page.addWidget(rule())
        self.other = label("", "strong")
        self.other_news = label("", wrap=True)
        text = box(gap=2)
        text.addWidget(self.other)
        text.addWidget(self.other_news)
        self.other_back = button("Go back", lambda: app.go_back(True))
        self.other_update = button("Update now", lambda: app.updates.start("original"))
        line = box(gap=12, row=True)
        line.addLayout(text, 1)
        line.addWidget(self.other_back)
        line.addWidget(self.other_update)
        self.page.addLayout(line)

    def show_version(self):
        updates = self.app.updates
        name, text, problem = updates.describe()
        self.version.setText(name)
        self.news.setText(text)
        self.news.setStyleSheet(f"color:{PROBLEM}" if problem else "")
        idle = not updates.active and not self.app.runner.active
        self.changes.setEnabled(bool(updates.news()))
        self.check_now.setEnabled(idle)
        self.update_now.setEnabled(idle)
        self.update_now.setVisible(bool(updates.versions.available()))
        self.update_bar.setVisible(updates.active)
        self.update_bar.setRange(0, 0 if updates.percent is None else 100)
        self.update_bar.setValue(updates.percent or 0)
        self.automatic.setChecked(self.app.state.on("updates"))
        original = updates.versions.original
        name, text, problem = updates.describe_original()
        self.other.setText(name)
        self.other_news.setText(text)
        self.other_news.setStyleSheet(f"color:{PROBLEM}" if problem else "")
        self.other_update.setVisible(bool(original.pending() or original.behind()))
        self.other_update.setEnabled(idle)
        self.other_back.setVisible(bool(original.back()))
        self.other_back.setEnabled(idle)
        back = updates.back()
        self.back.setEnabled(idle and bool(back))
        self.back_note.setText(
            f"PengVIn {short(back['commit'])} is kept whole. Going back leaves your saves as they are."
            if back
            else "The version in use is kept when an update replaces it. There is none to go back to yet."
        )

    def preparation(self):
        (check,) = self.lock(button("Check", lambda: self.app.launch("check")))
        self.add("Check the build", "Tests the driver, settings and game files without starting the game.", check)
        self.page.addWidget(rule())
        self.scope = Select("Shaders to prepare", 150)
        self.scope.addItem("Used in play", True)
        self.scope.addItem("All shaders", False)
        prepare = button("Prepare", lambda: self.app.launch("shaders", self.scope.currentData()))
        self.lock(self.scope, prepare)
        self.add(
            "Prepare shaders",
            "Reduces stutter. Repeat after a driver or game update. All shaders can take a long time.",
            self.scope,
            prepare,
        )
        self.shader_note = label("", wrap=True)
        self.shader_bar = bar()
        self.page.addWidget(self.shader_bar)
        self.page.addWidget(self.shader_note)
        self.page.addWidget(rule())
        (switch,) = self.lock(button("Switch…", lambda: DriverDialog(self.app).show_modal()))
        self.add("GPU driver", "Change between NVIDIA and Nouveau. The game runs on both.", switch)

    def preferences(self):
        self.section("Preferences")
        self.switches = {}
        for index, (key, title, note) in enumerate(PREFERENCES):
            if index:
                self.page.addWidget(rule())
            control = Switch(title)
            control.clicked.connect(lambda on, k=key: self.app.state.set(k, on))
            self.switches[key] = control
            self.add(title, note, control)

    def files(self):
        self.section("Files and help")
        self.path = Elided()
        text = box(gap=2)
        text.addWidget(label("Game folder", "strong"))
        text.addWidget(self.path)
        line = box(gap=12, row=True)
        line.addLayout(text, 1)
        line.addWidget(button("Open", lambda: self.app.open(self.app.state.game)))
        change, self.default = self.lock(
            button("Change…", self.browse), button("Default", lambda: self.app.state.set_game(DEFAULT_GAME))
        )
        line.addWidget(change)
        line.addWidget(self.default)
        self.page.addLayout(line)
        self.page.addWidget(rule())
        self.page.addLayout(
            row(
                button("Guide", lambda: self.read("Guide", "docs/GUIDE.md")),
                button("Test results", lambda: self.read("Test results", "docs/TESTING.md")),
                button("Controls", lambda: ControlsDialog(self.app).show_modal()),
                button("App folder", lambda: self.app.open(ROOT)),
                None,
            )
        )
        self.page.addWidget(
            label("Ctrl+1 to Ctrl+5 change page, F5 refreshes and Ctrl+L opens the logs.", wrap=True)
        )

    def read(self, title, name):
        TextDialog(self.app, title, [ROOT / name]).show_modal()

    def browse(self):
        folder = QFileDialog.getExistingDirectory(self, "Choose the game folder", str(self.app.state.game))
        if folder:
            self.app.state.set_game(Path(folder))

    def shown(self):
        self.refresh()
        self.show_reading(self.app.monitor.reading)

    def refresh(self):
        state, active = self.app.state, self.app.runner.active
        self.path.setText(str(state.game))
        for widget in self.locked:
            widget.setEnabled(not active)
        self.default.setVisible(state.game != DEFAULT_GAME)
        for key, control in self.switches.items():
            control.setChecked(state.on(key))
        self.show_shaders()
        self.show_version()

    def show_shaders(self):
        runner = self.app.runner
        running = runner.active and runner.command == "shaders"
        percent, note = shader_stats(tail(runner.log if running else LOGS / PREPARED, 16000))
        self.shader_bar.setVisible(running)
        self.shader_bar.setValue(percent)
        self.shader_note.setText(("" if running else "Last time: ") + note[:1].lower() + note[1:] + ".")

    def show_reading(self, reading):
        self.gpu.setText(reading.name)
        self.driver.setText(f"{reading.driver} driver" if reading.driver else "No driver")
        values = ((reading.temperature, " °C"), (reading.load, "%"), (reading.power, " W"))
        for widget, (value, unit) in zip(self.readings, values):
            widget.setText("—" if value is None else f"{value:.0f}{unit}")
        if self.isVisible():
            for gauge, use in zip(self.gauges, (reading.vram, memory(), disk(self.app.state.game))):
                gauge.show_use(use)
