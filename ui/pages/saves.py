"""Saves: which progress the game loads, and backups of it."""

from datetime import datetime

from PySide6.QtWidgets import QButtonGroup, QWidget

from .. import archive
from ..model import PENGVIN_SAVES, PRIVATE_SAVES
from .layout import spread
from ..widgets import box, button, date, described, label, row, rule, scrolled

PLACES = ("Private copy", "Shared with PengVIn")


def when(stamp):
    return date(datetime.fromtimestamp(stamp), " at ")


def size(count):
    return f"{count / 2**20:.1f} MB"


def clear(layout):
    while item := layout.takeAt(0):
        if item.widget():
            item.widget().hide()
            item.widget().deleteLater()


class SavesPage(QWidget):
    def __init__(self, app):
        super().__init__()
        self.app = app
        content = QWidget()
        side, main = spread(self)
        main.addWidget(scrolled(content))
        layout = box(content, 14, (28, 4, 24, 24))
        self.backup = button("Back up now", self.back_up)
        self.place = QButtonGroup(self)
        heading = label("Play with", "h2")
        heading.setContentsMargins(12, 4, 0, 0)
        side.addWidget(heading)
        picks = box(gap=2)
        side.addLayout(picks)
        for index, name in enumerate(PLACES):
            pick = button(name, name="pick")
            pick.setCheckable(True)
            self.place.addButton(pick, index)
            picks.addWidget(pick)
        self.place.idClicked.connect(lambda index: app.state.set("shared_saves", bool(index)))
        advice = label(
            "Switching never copies or merges progress. Close the installed PengVIn before playing shared saves.",
            wrap=True,
        )
        advice.setContentsMargins(12, 0, 0, 0)
        side.addWidget(advice)
        side.addStretch()
        layout.addWidget(label("Save folders", "h2"))
        self.places = []
        for name, path in zip(PLACES, (PRIVATE_SAVES, PENGVIN_SAVES)):
            if self.places:
                layout.addWidget(rule())
            line = described(name, "", button("Open folder", lambda p=path: app.open(p)))
            title, note = (line.itemAt(0).layout().itemAt(i).widget() for i in range(2))
            note.setToolTip(str(path))
            self.places.append((name, path, title, note))
            layout.addLayout(line)
        layout.addSpacing(14)
        layout.addLayout(
            row(label("Backups", "h2"), None, button("Open backups", lambda: app.open(archive.BACKUPS)), self.backup)
        )
        layout.addWidget(
            label("Verify reads every file back from the archive. It cannot tell whether the game will load it.", wrap=True)
        )
        self.history = box(gap=12)
        layout.addLayout(self.history)
        layout.addStretch()
        app.state.changed.connect(self.refresh)
        self.refresh()

    def shown(self):
        self.refresh()
        self.list_backups()

    def refresh(self):
        state, active = self.app.state, self.app.runner.active
        self.place.button(int(state.shared)).setChecked(True)
        for pick in self.place.buttons():
            pick.setEnabled(not active)
        self.backup.setEnabled(not active)
        self.backup.setToolTip("Close the game before backing up." if active else "")
        if not self.isVisible():
            return
        for name, path, title, note in self.places:
            title.setText(name + (" (in use)" if path == state.save_dir else ""))
            files, slots = archive.inventory(path)
            if files:
                total = sum(entry[2] for entry in files)
                note.setText(
                    f"{len(files)} files, {size(total)}. Last saved {when(files[0][0])}. "
                    f"{len(slots)} save entr{'y' if len(slots) == 1 else 'ies'}."
                )
            else:
                note.setText("No save files here yet.")

    def list_backups(self):
        clear(self.history)
        found = archive.backups()
        if not found:
            self.history.addWidget(label("No backups yet. Use “Back up now” to make one."))
        for stamp, path, count in found:
            item = QWidget()
            line = box(item, 12)
            line.addWidget(rule())
            check = button("Verify")
            entry = described(path.stem, f"{when(stamp)}, {size(count)}", check)
            note = entry.itemAt(0).layout().itemAt(1).widget()
            check.clicked.connect(lambda _=False, p=path, n=note, t=note.text(): self.verify(p, n, t))
            line.addLayout(entry)
            self.history.addWidget(item)

    def verify(self, path, note, text):
        good, result = archive.verify(path)
        note.setText(f"{text}. {result}.")
        self.app.message(f"{path.name}: {result}.", not good)

    def back_up(self):
        state = self.app.state
        if self.app.runner.active:
            return
        try:
            target = archive.back_up(state.save_dir, "pengvin" if state.shared else "private")
        except OSError as exc:
            self.app.message(f"The backup failed. {exc}", True)
            return
        if target is None:
            self.app.message("There are no save files to back up yet.", True)
            return
        self.list_backups()
        self.app.message(f"Backup saved as {target.name}.")
