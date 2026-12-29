"""The main window: navigation, status line and what happens around a launch."""

import sys

from PySide6.QtCore import Qt, QThreadPool, QUrl
from PySide6.QtGui import QDesktopServices, QIcon, QKeySequence, QShortcut
from PySide6.QtWidgets import QApplication, QButtonGroup, QMessageBox, QProgressBar, QStackedWidget, QWidget

from .dialogs import LOG_FILES, ChangesDialog, ControlsDialog, TextDialog
from .model import APP, APP_ID, PREFS, ROOT
from .pages.graphics import GraphicsPage
from .pages.play import PlayPage
from .pages.saves import SavesPage
from .pages.sessions import SessionsPage
from .pages.setup import SetupPage
from .runner import Runner
from .sessions import History
from .state import State
from .system import Monitor
from .theme import PROBLEM, STYLE, load_fonts
from .updates import Updates
from .versions import short
from .widgets import Elided, box, button, frame, label

PAGES = {
    "Play": PlayPage,
    "Graphics": GraphicsPage,
    "Sessions": SessionsPage,
    "Saves": SavesPage,
    "Setup": SetupPage,
}
RISK = "PengVIn can freeze the PC on NVIDIA cards. Save other work before you play."
DONE = {
    "play": "Game closed.",
    "check": "The build is ready. Driver, settings and game files passed.",
    "shaders": "Shaders are ready.",
}


class Window(QWidget):
    def __init__(self, preferences=PREFS):
        super().__init__()
        self.setObjectName("root")
        self.setWindowTitle(APP)
        self.setWindowIcon(QIcon(str(ROOT / "ui/icon.svg")))
        self.setStyleSheet(STYLE)
        self.state = State(preferences, self)
        self.runner = Runner(self.state, self)
        self.updates = Updates(self.state, self.runner, parent=self)
        self.history = History(self)
        self.monitor = Monitor(self)
        root = box(self, 0)
        self.stack = QStackedWidget()
        root.addWidget(self.navigation())
        root.addWidget(self.stack, 1)
        root.addWidget(self.status_line())
        self.pages = {}
        for name, page in PAGES.items():
            self.pages[name] = page(self)
            self.stack.addWidget(self.pages[name])
        self.state.failed.connect(lambda text: self.message(text, True))
        self.runner.started.connect(self.started)
        self.runner.progressed.connect(self.progressed)
        self.runner.playing.connect(self.playing)
        self.runner.ended.connect(self.ended)
        self.monitor.changed.connect(self.show_reading)
        self.updates.finished.connect(self.updated)
        for index, name in enumerate(PAGES, 1):
            QShortcut(QKeySequence(f"Ctrl+{index}"), self, activated=lambda n=name: self.goto(n))
        QShortcut(QKeySequence("F5"), self, activated=self.reload)
        QShortcut(QKeySequence("Ctrl+L"), self, activated=self.logs)
        QShortcut(QKeySequence("Ctrl+F"), self, activated=self.find)
        self.setMinimumSize(920, 620)
        screen = QApplication.primaryScreen().availableGeometry()
        self.resize(min(1220, screen.width() - 48), min(780, screen.height() - 68))
        self.goto("Play")
        # Start without a focus ring. Tab still reaches everything.
        self.setFocusPolicy(Qt.ClickFocus)
        self.setFocus()
        self.message(RISK)
        self.history.reload()

    def navigation(self):
        bar, layout = frame("bar", 4, (20, 0, 12, 0), True)
        bar.setFixedHeight(64)
        self.tabs = QButtonGroup(self)
        self.names = list(PAGES)
        for index, title in enumerate(self.names):
            tab = button(title, name="tab")
            tab.setCheckable(True)
            tab.setFocusPolicy(Qt.TabFocus)
            tab.setToolTip(f"Ctrl+{index + 1}")
            self.tabs.addButton(tab, index)
            layout.addWidget(tab, 0, Qt.AlignVCenter)
        layout.addStretch()
        self.tabs.idClicked.connect(lambda index: self.goto(self.names[index]))
        return bar

    def status_line(self):
        bar, layout = frame("status", 10, (32, 0, 14, 0), True)
        bar.setFixedHeight(42)
        self.status = Elided(mode=Qt.ElideRight)
        self.meter = QProgressBar()
        self.meter.setTextVisible(False)
        self.meter.setFixedSize(140, 4)
        self.meter.hide()
        self.reading = label()
        layout.addWidget(self.status, 1)
        layout.addWidget(self.meter)
        layout.addWidget(self.reading)
        layout.addWidget(button("Controls", lambda: ControlsDialog(self).show_modal(), "quiet"))
        layout.addWidget(button("Logs", self.logs, "quiet"))
        return bar

    def goto(self, name):
        page = self.pages[name]
        tab = self.tabs.button(self.names.index(name))
        tab.setChecked(True)
        if self.focusWidget() in self.tabs.buttons():
            tab.setFocus()
        self.stack.setCurrentWidget(page)
        if hasattr(page, "shown"):
            page.shown()

    def find(self):
        self.goto("Graphics")
        self.pages["Graphics"].find()

    def reload(self):
        if not self.runner.active:
            self.state.load()
        self.history.reload()
        self.monitor.poll()
        page = self.stack.currentWidget()
        if hasattr(page, "shown"):
            page.shown()

    def message(self, text, problem=False):
        self.status.setText(text)
        self.status.setStyleSheet(f"color:{PROBLEM}" if problem else "")

    def open(self, path):
        if not path.exists() or not QDesktopServices.openUrl(QUrl.fromLocalFile(str(path))):
            self.message(f"Could not open {path}", True)

    def logs(self):
        files = [path for path in (self.runner.log, *LOG_FILES) if path.is_file()]
        if files:
            TextDialog(self, "Logs", files).show_modal()
        else:
            self.message("There are no logs yet.")

    def show_reading(self, reading):
        parts = []
        if reading.vram:
            parts.append(f"VRAM {reading.vram[0] / 1024:.1f} of {reading.vram[1] / 1024:.0f} GB")
        if reading.temperature is not None:
            parts.append(f"GPU {reading.temperature:.0f} °C")
        self.reading.setText("   ".join(parts))

    def launch(self, command, first_uses=False):
        """Start the game or a task. A running update makes way for it."""
        if not self.runner.active:
            self.updates.make_way(lambda: self.runner.start(command, first_uses))

    def updated(self, text, problem):
        if not self.runner.active:
            self.message(text, problem)
        # The update may have changed the preset files.
        self.state.load()

    def show_changes(self):
        ChangesDialog(self).show_modal()

    def go_back(self, original=False):
        info = self.updates.versions.original.back() if original else self.updates.back()
        if not info:
            return
        question = QMessageBox(self)
        question.setWindowTitle(f"Go back - {APP}")
        which, settings = ("the separate PengVIn", "settings") if original else ("Overpass", "preset files")
        other = "Overpass" if original else "The separate PengVIn"
        question.setText(f"Go back to PengVIn {short(info['commit'])} in {which}?")
        question.setInformativeText(
            f"Its program, graphics driver and {settings} return as they were. Your saves stay as they are, "
            f"and a backup is made first. {other} does not change.\n\nThe newer version will not install by "
            "itself again, and you can return to it in Setup."
            + ("\n\nClose the separate PengVIn before you continue." if original else "")
        )
        accept = question.addButton("Go back", QMessageBox.AcceptRole)
        question.addButton(QMessageBox.Cancel)
        question.exec()
        if question.clickedButton() is accept:
            self.updates.start("original-revert" if original else "revert", info["commit"])

    def started(self, _command):
        self.state.changed.emit()
        self.meter.show()

    def progressed(self, phase, percent):
        self.meter.setRange(0, 0 if percent is None else 100)
        if percent is not None:
            self.meter.setValue(percent)
        done = "" if percent is None else f" {percent}%"
        minutes, seconds = divmod(self.runner.elapsed, 60)
        self.message(f"{phase}{done}, {minutes}:{seconds:02d}")
        if self.runner.command == "play":
            self.pages["Play"].say(phase + done, percent)

    def playing(self):
        self.meter.hide()
        self.message("The game is running.")
        self.pages["Play"].say("Playing")
        if self.state.on("minimize"):
            self.showMinimized()

    def ended(self, command, reason):
        self.meter.hide()
        # The in-game menu may have changed the preset file.
        self.state.load()
        if self.isMinimized():
            self.showNormal()
        if command == "play":
            self.history.reload()
            if reason:
                self.goto("Sessions")
        self.message(f"{reason} Open Logs for details." if reason else DONE[command], bool(reason))

    def showEvent(self, event):
        super().showEvent(event)
        if not self.isMinimized():
            self.monitor.start()

    def hideEvent(self, event):
        self.monitor.timer.stop()
        super().hideEvent(event)

    def closeEvent(self, event):
        if self.runner.active:
            self.showMinimized()
            event.ignore()
            return
        if self.updates.active:
            self.message("Closing after the update stops.")
            self.updates.waiting = ()
            self.updates.stop(self.close)
            event.ignore()
            return
        self.updates.clock.stop()
        self.updates.guard.stop()
        self.monitor.stop()
        event.accept()


def main():
    app = QApplication(sys.argv)
    app.setApplicationName(APP)
    app.setDesktopFileName(APP_ID)
    app.setStyle("Fusion")
    load_fonts()
    window = Window()
    window.show()
    window.updates.begin()
    result = app.exec()
    QThreadPool.globalInstance().waitForDone()
    return result
