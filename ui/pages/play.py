"""Play: whether the game is ready, what it will launch, and how it ran last time."""

from datetime import datetime
from statistics import median

from PySide6.QtCore import QEvent, QPoint, QPointF, QRectF, Qt
from PySide6.QtGui import QColor, QFont, QFontMetricsF, QPainter, QPainterPath, QPen
from PySide6.QtWidgets import QPushButton, QSizePolicy, QWidget

from .. import archive
from ..art import Banner
from ..graphics import availability
from ..model import OPTIONS, PRESET_NAMES
from ..theme import ACCENT, GROUND, HOVER, PROBLEM, SECOND, TEXT, type_at
from ..widgets import Chart, Elided, Segments, Select, box, button, clock, date, label, row
from .graphics import show_choice

QUICK = {
    "display.output": "Resolution",
    "display.upscaler_quality": "Upscaling quality",
    "display.frame_generation": "Frame generation",
    "display.ray_tracing": "Ray tracing",
    "display.texture_detail": "Textures",
}


class PlayButton(QPushButton):
    """The launch button. While the game gets ready it fills up like a gauge."""

    def __init__(self, call):
        super().__init__("Play")
        self.percent = None
        self.setCursor(Qt.PointingHandCursor)
        self.setObjectName("play")
        self.setAttribute(Qt.WA_Hover)
        self.clicked.connect(lambda _=False: call())

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        area = QRectF(self.rect())
        shape = QPainterPath()
        shape.addRoundedRect(area, 12, 12)
        lively = self.underMouse() or self.isDown()
        p.fillPath(shape, QColor(HOVER if not self.isEnabled() else "#ffa3c6" if lively else ACCENT))
        if self.percent is not None:
            p.save()
            p.setClipRect(QRectF(0, 0, area.width() * self.percent / 100, area.height()))
            p.fillPath(shape, QColor("#8a4a62"))
            p.restore()
        size = 22
        while size > 13:
            p.setFont(type_at(size, QFont.DemiBold))
            if p.fontMetrics().horizontalAdvance(self.text()) <= area.width() - 28:
                break
            size -= 1
        p.setPen(QColor(GROUND if self.isEnabled() else TEXT))
        p.drawText(area, Qt.AlignCenter, self.text())
        if self.hasFocus():
            p.setPen(QPen(QColor(GROUND if self.isEnabled() else TEXT), 2))
            p.drawRoundedRect(area.adjusted(4, 4, -4, -4), 9, 9)
        p.end()


class Headline(QWidget):
    """The game and its state, in one large sentence each."""

    def __init__(self):
        super().__init__()
        self.state, self.color = "", ACCENT
        self.setMinimumSize(380, 100)
        self.setMaximumHeight(170)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Expanding)

    def show_state(self, text, color=ACCENT):
        self.state, self.color = text, color
        self.setAccessibleName(f"Grand Theft Auto VI. {text}")
        self.update()

    def paintEvent(self, event):
        lines = ("Grand Theft Auto VI", TEXT), (self.state, self.color)
        size = min(66, self.height() / 2.3)
        font = type_at(size, QFont.DemiBold)
        font.setLetterSpacing(QFont.PercentageSpacing, 96)
        widest = max(QFontMetricsF(font).horizontalAdvance(text) for text, _ in lines)
        if widest > self.width():
            font.setPixelSize(int(font.pixelSize() * self.width() / widest))
        p = QPainter(self)
        p.setFont(font)
        step = font.pixelSize() * 1.12
        for index, (text, color) in enumerate(lines):
            p.setPen(QColor(color))
            p.drawText(QPointF(-font.pixelSize() * 0.04, font.pixelSize() * 0.92 + index * step), text)
        p.end()


class PlayPage(QWidget):
    def __init__(self, app):
        super().__init__()
        self.app = app
        self.fix_page = "Setup"
        self.banner = Banner(app)
        page = box(self, 0, (32, 14, 32, 18))
        self.headline = Headline()
        page.addWidget(self.headline, 1)
        page.addSpacing(18)
        self.reason = label("", "alert")
        self.fix = button("", lambda: app.goto(self.fix_page))
        self.trouble = QWidget()
        trouble = box(self.trouble, 18, (0, 0, 0, 16), True)
        trouble.addWidget(self.reason)
        trouble.addWidget(self.fix)
        trouble.addStretch()
        page.addWidget(self.trouble)
        self.start = PlayButton(lambda: app.launch("play"))
        self.preset = Segments(PRESET_NAMES, ("Your usual settings", "Lower settings that use less GPU memory"))
        self.preset.picked.connect(app.state.select_preset)
        page.addLayout(row(self.start, self.preset, None, gap=14))
        page.addStretch(1)

        self.lower = QWidget()
        page.addWidget(self.lower)
        lower = box(self.lower, 18, (0, 16, 0, 0))
        lower.addLayout(self.version_line())
        columns = box(gap=48, row=True)
        lower.addLayout(columns, 1)
        settings, last = box(gap=6), box(gap=0)
        columns.addLayout(settings, 2)
        columns.addLayout(last, 3)
        every = button("All settings", lambda: app.goto("Graphics"), "quiet")
        settings.addLayout(row(label("Next launch", "h2"), None, every))
        self.choices = {}
        for key, name in QUICK.items():
            select = Select(name, 176)
            for value, caption in OPTIONS[key][1].items():
                select.addItem(caption, value)
            select.activated.connect(lambda _, k=key, s=select: app.state.choose(k, s.currentData()))
            self.choices[key] = select
            settings.addLayout(row(label(name), None, select))
        settings.addStretch()

        self.more = button("See session", lambda: app.goto("Sessions"), "quiet")
        last.addLayout(row(label("Last session", "h2"), None, self.more))
        self.score = label("", "score")
        self.length = label("")
        self.saved = button("", lambda: app.goto("Saves"), "link", tip="Open Saves")
        unit = box(gap=0)
        unit.addStretch()
        self.unit = label("median base FPS", "strong")
        unit.addWidget(self.unit)
        unit.addWidget(self.length)
        unit.addSpacing(9)
        saved = box(gap=0)
        saved.addStretch()
        saved.addWidget(label("Progress saved"))
        saved.addWidget(self.saved)
        saved.addSpacing(6)
        last.addLayout(row(self.score, unit, None, saved, gap=14))
        self.chart = Chart(" FPS", height=130)
        self.chart.filled = True
        last.addWidget(self.chart, 1)

        app.state.changed.connect(self.refresh)
        app.updates.changed.connect(self.show_version)
        app.history.changed.connect(self.show_latest)
        app.history.ready.connect(self.show_samples)
        self.refresh()
        self.show_version()

    def version_line(self):
        """The version of PengVIn and what is happening to it. Always visible."""
        app = self.app
        self.version = label("", "strong")
        self.news = Elided(mode=Qt.ElideRight)
        self.update_now = button("Update now", lambda: app.updates.start("install"))
        self.changes = button("What changed", app.show_changes, "quiet")
        self.back = button("Go back", app.go_back, "quiet")
        line = row(self.version, gap=12)
        line.addWidget(self.news, 1)
        for control in (self.changes, self.back, self.update_now):
            line.addWidget(control)
        return line

    def show_version(self):
        updates = self.app.updates
        name, text, problem = updates.describe()
        self.version.setText(name)
        self.news.setText(text)
        self.news.setStyleSheet(f"color:{PROBLEM}" if problem else "")
        idle = not updates.active and not self.app.runner.active
        self.update_now.setVisible(idle and bool(updates.versions.available()))
        self.changes.setVisible(not updates.active and bool(updates.news()))
        self.back.setVisible(idle and bool(updates.back()))
        if updates.stopping and updates.after and not self.app.runner.active:
            self.start.setEnabled(False)
            self.start.setText("Pausing update")
        elif self.start.text() == "Pausing update" and not updates.active:
            self.refresh()

    def event(self, event):
        done = super().event(event)
        if event.type() in (QEvent.Resize, QEvent.LayoutRequest, QEvent.Show):
            # The banner reaches behind the tabs, up to the top of the window.
            floor = self.mapTo(self.app, QPoint(0, self.lower.y())).y()
            self.banner.setGeometry(0, 0, self.app.width(), max(0, floor))
        return done

    def showEvent(self, event):
        super().showEvent(event)
        self.banner.show()

    def hideEvent(self, event):
        super().hideEvent(event)
        self.banner.hide()

    def say(self, text, percent=None):
        self.start.setText(text)
        self.start.percent = percent
        self.start.update()
        if self.app.runner.active:
            self.headline.show_state("Playing now." if text == "Playing" else "Getting ready.")

    def refresh(self):
        state, active = self.app.state, self.app.runner.active
        self.preset.select(state.preset)
        self.preset.setEnabled(not active)
        values = state.values
        for key, select in self.choices.items():
            show_choice(select, OPTIONS[key][1], values.get(key, ""), key in state.overrides)
            needs = availability(key, values)
            select.setEnabled(not active and not needs)
            select.setToolTip(needs)
        blocked = None if active else state.blocked
        self.start.setEnabled(not active and not blocked)
        if active:
            busy = "Getting ready." if self.app.runner.command == "play" else "Busy with a task."
            self.headline.show_state(busy)
        else:
            self.say("Play")
            self.headline.show_state(*(("Can’t start yet.", PROBLEM) if blocked else ("Ready to play.",)))
        self.trouble.setVisible(bool(blocked))
        if blocked:
            self.reason.setText(blocked[0])
            self.fix_page = blocked[1]
            self.fix.setText(f"Open {blocked[1]}")
        files, _ = archive.inventory(state.save_dir)
        self.show_version()
        self.saved.setText(date(datetime.fromtimestamp(files[0][0]), " at ") if files else "Nothing yet")

    def show_latest(self):
        self.refresh()
        latest = self.app.history.latest
        self.more.setVisible(bool(latest))
        self.show_score([])
        self.length.clear()
        self.chart.empty = "Reading session…" if latest else "Your frame rate appears here after you play."
        self.chart.show_series([])
        if latest and (samples := self.app.history.request(latest.path)):
            self.show_samples(samples)

    def show_score(self, rates):
        self.score.setText(f"{median(rates):.0f}" if rates else "")
        self.score.setVisible(bool(rates))
        self.unit.setVisible(bool(rates))

    def show_samples(self, samples):
        latest = self.app.history.latest
        if not latest or samples.path != latest.path:
            return
        run = samples.summary
        parts = [date(latest.start)] if latest.start else []
        if latest.seconds is not None:
            parts.append(clock(latest.seconds))
        self.length.setText(", ".join(parts))
        self.length.setStyleSheet(f"color:{PROBLEM}" if latest.failed else "")
        self.show_score(run.fps)
        self.chart.empty = "This session was too short to measure its frame rate."
        span = (run.start, run.end) if run.start and run.end else None
        self.chart.show_series([("Shown", SECOND, run.shown), ("Base", ACCENT, run.base)], span)
