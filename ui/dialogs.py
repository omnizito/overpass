"""Logs, the controls guide and named graphics profiles."""

from pathlib import Path

from PySide6.QtCore import Qt
from PySide6.QtWidgets import (
    QDialog,
    QGridLayout,
    QInputDialog,
    QLineEdit,
    QListWidget,
    QMessageBox,
    QPlainTextEdit,
    QPushButton,
    QWidget,
)

from .model import APP, LOGS, OPTIONS, PRESET_NAMES, ROOT, RUNS, bindings, tail
from .widgets import Select, box, button, label, row, scrolled

KEYS = ROOT / "native/KEYBINDS.txt"
LOG_FILES = (
    LOGS / "launcher.log",
    RUNS / "last.log",
    LOGS / "check.log",
    LOGS / "update.log",
    LOGS / "prepare.log",
    LOGS / "native-plan.txt",
    LOGS / "native-bind.txt",
)


class Dialog(QDialog):
    def __init__(self, app, title, width, height):
        super().__init__(app)
        self.app = app
        self.setWindowTitle(f"{title} - {APP}")
        self.resize(min(width, app.width() - 40), min(height, app.height() - 40))
        self.body = box(self, 14, 22)

    def show_modal(self):
        # Enter belongs to the search fields here, not to whichever button comes first.
        for control in self.findChildren(QPushButton):
            control.setAutoDefault(False)
        self.exec()
        self.deleteLater()


def search_field(hint):
    field = QLineEdit()
    field.setPlaceholderText(hint)
    field.setAccessibleName(hint)
    field.setClearButtonEnabled(True)
    return field


class TextDialog(Dialog):
    """Read one of several text files. Logs open at their end."""

    LIMIT = 200_000

    def __init__(self, app, title, paths):
        super().__init__(app, title, 960, 640)
        self.files = Select("File")
        for path in dict.fromkeys(paths):
            if path.is_file():
                self.files.addItem(path.name, str(path))
        self.search = search_field("Find text")
        self.view = QPlainTextEdit()
        self.view.setReadOnly(True)
        self.files.setVisible(self.files.count() > 1)
        self.body.addWidget(label(title, "h2"))
        self.body.addLayout(
            row(self.files, self.search, button("Find next", self.find), button("Reload", self.load))
        )
        self.body.addWidget(self.view, 1)
        self.body.addLayout(
            row(
                label("Shows the last 200 KB of the file."),
                None,
                button("Open folder", lambda: app.open(self.path.parent)),
                button("Close", self.accept),
            )
        )
        self.search.returnPressed.connect(self.find)
        self.files.currentIndexChanged.connect(self.load)
        self.load()

    @property
    def path(self):
        return Path(self.files.currentData())

    def load(self, *_):
        self.view.setPlainText(tail(self.path, self.LIMIT) or "This file is empty.")
        if self.path.suffix == ".log":
            self.view.moveCursor(self.view.textCursor().MoveOperation.End)

    def find(self):
        text = self.search.text()
        if text and not self.view.find(text):
            self.view.moveCursor(self.view.textCursor().MoveOperation.Start)
            self.view.find(text)


class ChangesDialog(Dialog):
    """What PengVIn's releases changed, in their own words."""

    def __init__(self, app):
        super().__init__(app, "What changed in PengVIn", 720, 560)
        content = QWidget()
        lines = box(content, 6, (0, 0, 14, 0))
        news = app.updates.news()
        for index, (place, release) in enumerate(news):
            title = label(f"{release['commit'][:8]}   {release.get('date', '')}", "h2")
            title.setContentsMargins(0, 14 if index else 0, 0, 0)
            lines.addWidget(title)
            lines.addWidget(label(place, "strong"))
            for change in release.get("changes") or ["No notes for this version."]:
                lines.addWidget(label(change, wrap=True))
        if not news:
            lines.addWidget(label("There are no notes yet. Check for updates first."))
        lines.addStretch()
        self.body.addWidget(scrolled(content), 1)
        self.body.addLayout(row(None, button("Close", self.accept)))


class ControlsDialog(Dialog):
    def __init__(self, app):
        super().__init__(app, "Keyboard and mouse", 760, 680)
        self.search = search_field("Search by key or action")
        self.body.addWidget(label("Keyboard and mouse", "h2"))
        self.body.addWidget(self.search)
        content = QWidget()
        grid = QGridLayout(content)
        grid.setContentsMargins(0, 0, 12, 0)
        grid.setHorizontalSpacing(22)
        grid.setVerticalSpacing(9)
        grid.setColumnMinimumWidth(0, 170)
        grid.setColumnStretch(1, 1)
        self.sections = []
        previous = None
        for section, key, action in bindings(tail(KEYS)):
            if section != previous:
                heading = label(section, "h2")
                heading.setContentsMargins(0, 12 if previous else 0, 0, 2)
                grid.addWidget(heading, grid.rowCount(), 0, 1, 2)
                self.sections.append((heading, []))
                previous = section
            line = grid.rowCount()
            widgets = label(key, "strong", True), label(action, "note", True)
            for column, widget in enumerate(widgets):
                grid.addWidget(widget, line, column, Qt.AlignTop)
            self.sections[-1][1].append((f"{key} {action}".casefold(), widgets))
        grid.setRowStretch(grid.rowCount(), 1)
        self.body.addWidget(scrolled(content), 1)
        self.count = label()
        self.body.addLayout(row(self.count, None, button("Close", self.accept)))
        self.search.textChanged.connect(self.filter)
        self.filter()

    def filter(self, *_):
        words = self.search.text().casefold().split()
        shown = 0
        for heading, entries in self.sections:
            found = 0
            for text, widgets in entries:
                match = all(word in text for word in words)
                found += match
                for widget in widgets:
                    widget.setVisible(match)
            heading.setVisible(bool(found))
            shown += found
        self.count.setText(f"{shown} controls" if shown else "Nothing matches. Try another word.")


class ProfilesDialog(Dialog):
    """Named copies of the graphics settings."""

    def __init__(self, app):
        super().__init__(app, "Graphics profiles", 760, 540)
        self.state = app.state
        self.body.addWidget(label("Graphics profiles", "h2"))
        self.body.addWidget(
            label("A profile keeps every graphics setting in this app under one name.", wrap=True)
        )
        self.list = QListWidget()
        self.list.setAccessibleName("Saved profiles")
        self.list.setFixedWidth(220)
        self.list.setStyleSheet("QListWidget::item {padding:8px 10px 6px}")
        self.details = QPlainTextEdit()
        self.details.setReadOnly(True)
        self.body.addLayout(row(self.list, self.details, gap=14), 1)
        self.delete = button("Delete", self.ask_delete)
        self.use = button("Use this profile", self.apply)
        self.body.addLayout(
            row(
                button("Save current settings…", self.ask_name),
                self.delete,
                None,
                button("Close", self.reject),
                self.use,
            )
        )
        self.list.currentRowChanged.connect(self.preview)
        self.fill()

    @property
    def profiles(self):
        return self.state.prefs.get("profiles", {})

    @property
    def name(self):
        item = self.list.currentItem()
        return item.text() if item else ""

    def fill(self, name=""):
        names = sorted(self.profiles, key=str.casefold)
        self.list.clear()
        self.list.addItems(names)
        if names:
            self.list.setCurrentRow(names.index(name) if name in names else 0)
        self.preview()

    def preview(self, *_):
        values = self.profiles.get(self.name)
        self.delete.setEnabled(bool(values))
        self.use.setEnabled(bool(values) and not self.app.runner.active)
        if not values:
            self.details.setPlainText("No profiles yet. Save the current settings to make the first one.")
            return
        now = self.state.snapshot()
        after = {k: v for k, v in self.state.base.items() if k in now} | values
        changes = [
            f"{title}: {choices.get(now.get(key), 'Default')} → {choices.get(after.get(key), 'Default')}"
            for key, (title, choices) in OPTIONS.items()
            if now.get(key) != after.get(key)
        ]
        self.details.setPlainText(
            f"Using this profile changes the {PRESET_NAMES[self.state.preset]} preset:\n\n" + "\n".join(changes)
            if changes
            else "This profile matches the current settings."
        )

    def ask_name(self):
        name, accepted = QInputDialog.getText(self, "Save profile", "Profile name")
        if accepted:
            self.create(name)

    def create(self, name):
        name = name.strip()[:40]
        if not name:
            return
        if name.casefold() in {known.casefold() for known in self.profiles}:
            QMessageBox.information(self, "Save profile", f"“{name}” already exists. Choose another name.")
            return
        self.state.set("profiles", self.profiles | {name: self.state.snapshot()})
        self.fill(name)

    def ask_delete(self):
        question = f"Delete “{self.name}”? This cannot be undone."
        if QMessageBox.question(self, "Delete profile", question) == QMessageBox.Yes:
            self.remove()

    def remove(self):
        self.state.set("profiles", {k: v for k, v in self.profiles.items() if k != self.name})
        self.fill()

    def apply(self):
        self.state.replace_overrides(self.profiles[self.name])
        self.app.message(f"Now using the profile “{self.name}”.")
        self.accept()
