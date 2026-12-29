"""Sessions: how each run performed, how it ended, and what the sensors saw."""

from statistics import median

from PySide6.QtCore import QSignalBlocker, QSize, Qt
from PySide6.QtWidgets import QApplication, QListWidget, QListWidgetItem, QWidget

from ..dialogs import TextDialog
from ..sessions import CLOCKS, SENSORS
from .layout import spread
from ..theme import ACCENT, PROBLEM, SECOND
from ..widgets import Chart, Segments, Select, box, button, clock, date, label, row, rule, scrolled

VIEWS = ("Frame rate", "Temperature", "Clock speed")
UNITS = (" FPS", " °C", " MHz")


def when(session):
    return date(session.start) if session.start else session.path.stem


def figure(name):
    value = label("—", "figure")
    column = box(gap=0)
    column.addWidget(value)
    column.addWidget(label(name))
    return value, column


def entry(session):
    widget = QWidget()
    layout = box(widget, 1, (12, 8, 12, 7))
    layout.addWidget(label(when(session), "strong"))
    length = clock(session.seconds) if session.seconds is not None else ""
    problem = f"Xid {session.codes[0]}" if session.codes else session.outcome if session.failed else ""
    layout.addWidget(label(", ".join(filter(None, (length, problem))) or "No report", "warn" if problem else "note"))
    return widget


def compared(this, other):
    """Differences in base frame rate, this session minus the other."""
    a, b = this.summary.fps, other.summary.fps
    if not a or not b:
        return "One of these sessions has no frame samples."
    return f"Median {median(a) - median(b):+.1f} FPS, lowest {min(a) - min(b):+.1f} FPS"


class SessionsPage(QWidget):
    def __init__(self, app):
        super().__init__()
        self.app = app
        self.session = self.samples = None
        side, main = spread(self)
        side.setContentsMargins(0, 0, 0, 8)
        self.list = QListWidget()
        self.list.setAccessibleName("Recorded sessions")
        self.list.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
        self.list.currentRowChanged.connect(self.select)
        side.addWidget(self.list, 1)

        content = QWidget()
        page = box(content, 14, (28, 4, 24, 20))
        main.addWidget(scrolled(content), 1)
        self.title = label("", "h2")
        self.log = button("Open log", self.open_log)
        self.copy = button("Copy summary", self.copy_summary)
        page.addLayout(row(self.title, None, self.copy, self.log))
        self.outcome = label("", "strong", True)
        self.config = label("", wrap=True)
        heading = box(gap=2)
        heading.addWidget(self.outcome)
        heading.addWidget(self.config)
        page.addLayout(heading)
        figures = box(gap=20, row=True)
        self.figures = []
        for name in ("Median base FPS", "Lowest base FPS", "Median shown FPS", "Lowest free VRAM"):
            value, column = figure(name)
            self.figures.append(value)
            figures.addLayout(column, 1)
        page.addLayout(figures)
        self.view = Segments(VIEWS)
        self.view.select(0)
        self.view.picked.connect(lambda _: self.draw())
        page.addWidget(self.view)
        self.chart = Chart(UNITS[0], height=210)
        page.addWidget(self.chart, 1)
        self.more = label("", wrap=True)
        page.addWidget(self.more)
        page.addWidget(rule())
        self.other = Select("Compare with session", 210)
        self.other.currentIndexChanged.connect(self.compare)
        self.delta = label("", "strong", True)
        line = row(label("Compare with", "strong"), self.other, gap=12)
        line.addWidget(self.delta, 1)
        page.addLayout(line)
        app.history.changed.connect(self.fill)
        app.history.ready.connect(self.receive)
        self.fill()

    def fill(self):
        """Show the current list and keep the selection, unless a newer session has arrived."""
        items = self.app.history.items
        known = getattr(self, "newest", None)
        self.newest = items[0].path if items else None
        keep = self.session.path if self.session and known == self.newest else self.newest
        with QSignalBlocker(self.list), QSignalBlocker(self.other):
            other = self.other.currentData()
            self.list.clear()
            self.other.clear()
            self.other.addItem("Choose a session", None)
            for session in items:
                item = QListWidgetItem(self.list)
                widget = entry(session)
                item.setSizeHint(QSize(0, widget.sizeHint().height() + 3))
                item.setData(Qt.AccessibleTextRole, when(session))
                self.list.setItemWidget(item, widget)
                self.other.addItem(when(session), str(session.path))
            self.other.setCurrentIndex(max(0, self.other.findData(other)))
        paths = [session.path for session in items]
        index = paths.index(keep) if keep in paths else -1
        with QSignalBlocker(self.list):
            self.list.setCurrentRow(index)
        self.select(index)

    def select(self, index):
        items = self.app.history.items
        self.session = items[index] if 0 <= index < len(items) else None
        self.samples = None
        for widget in (self.log, self.copy, self.other):
            widget.setEnabled(bool(self.session))
        if self.session:
            length = f", {clock(self.session.seconds)}" if self.session.seconds is not None else ""
            self.title.setText(when(self.session) + length)
            self.outcome.setText(self.session.outcome + ".")
            self.outcome.setStyleSheet(f"color:{PROBLEM}" if self.session.failed else "")
            build = f"Build {self.session.commit}. " if self.session.commit else ""
            self.config.setText(f"{build}{self.session.config}.".replace("..", ".") if self.session.config else build)
            self.samples = self.app.history.request(self.session.path)
        else:
            self.title.setText("No sessions yet")
            self.outcome.setText("Play the game once to record its frame rate, VRAM and sensors.")
            self.config.clear()
        self.show_samples()

    def receive(self, samples):
        if self.session and samples.path == self.session.path:
            self.samples = samples
            self.show_samples()
        elif str(samples.path) == self.other.currentData():
            self.compare()

    def show_samples(self):
        run = self.samples.summary if self.samples else None
        fps = run.fps if run else []
        shown = [value for _, value in run.shown] if run else []
        texts = (
            f"{median(fps):.1f}" if fps else "—",
            f"{min(fps):.1f}" if fps else "—",
            f"{median(shown):.1f}" if shown else "—",
            f"{min(run.headroom)} MB" if run and run.headroom else "—",
        )
        for widget, text in zip(self.figures, texts):
            widget.setText(text)
        notes = []
        if self.samples and self.samples.error:
            notes.append("The session log could not be read.")
        elif self.samples:
            if self.samples.dlss_fault:
                notes.append("The GPU stalled in a DLSS frame generation kernel.")
            elif self.session.codes:
                notes.append("The end of the log lists the last GPU commands.")
            notes.append("Base FPS leaves out generated frames, menus and loading.")
            if self.samples.generated is not None:
                notes.append(f"{self.samples.generated:,} generated frames.")
            count = run.texture_changes
            notes.append(f"Texture detail changed {count} time{'' if count == 1 else 's'}.")
        self.more.setText(" ".join(notes))
        self.draw()
        self.compare()

    def draw(self):
        view = self.view.group.checkedId()
        self.chart.unit = UNITS[view]
        self.chart.filled = view == 0
        if not self.samples:
            self.chart.empty = "Reading session…" if self.session else ""
            self.chart.show_series([])
            return
        run = self.samples.summary
        if view == 0:
            self.chart.empty = "This session has no frame samples. Short sessions often have none."
            series = [("Shown", SECOND, run.shown), ("Base", ACCENT, run.base)]
        else:
            self.chart.empty = "No sensor readings for this session. New sessions record them."
            names = (SENSORS, CLOCKS)[view - 1]
            series = [
                (name, color, self.samples.sensors.get(key, []))
                for (key, name), color in zip(names.items(), (SECOND, ACCENT))
            ]
        span = (run.start, run.end) if run.start and run.end else None
        self.chart.show_series(series, span)

    def compare(self, *_):
        path = self.other.currentData()
        self.delta.clear()
        if not path or not self.session:
            return
        if path == str(self.session.path):
            self.delta.setText("This is the same session.")
            return
        session = next(item for item in self.app.history.items if str(item.path) == path)
        other = self.app.history.request(session.path)
        self.delta.setText(compared(self.samples, other) if other and self.samples else "Reading session…")

    def open_log(self):
        path = self.session.path
        TextDialog(self.app, "Session log", [path, path.with_suffix(".kernel.log")]).show_modal()

    def copy_summary(self):
        names = ("Median base FPS", "Lowest base FPS", "Median shown FPS", "Lowest free VRAM")
        lines = [self.title.text(), self.outcome.text(), self.config.text()]
        lines += [f"{name}: {value.text()}" for name, value in zip(names, self.figures)]
        reading = self.app.monitor.reading
        lines += [self.more.text(), f"{reading.name}, {reading.driver}"]
        QApplication.clipboard().setText("\n".join(filter(None, lines)))
        self.app.message("Session summary copied.")
