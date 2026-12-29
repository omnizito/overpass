"""Small Qt building blocks shared by every page."""

from bisect import bisect_left

from PySide6.QtCore import QPointF, QRectF, QSize, Qt, Signal
from PySide6.QtGui import QColor, QFontMetrics, QIcon, QPainter, QPen, QPixmap, QPolygonF
from PySide6.QtSvg import QSvgRenderer
from PySide6.QtWidgets import (
    QAbstractButton,
    QButtonGroup,
    QComboBox,
    QFrame,
    QHBoxLayout,
    QLabel,
    QListView,
    QPushButton,
    QScrollArea,
    QSizePolicy,
    QVBoxLayout,
    QWidget,
)

from .theme import ACCENT, DIM, EDGE, GROUND, LINE, TEXT, type_at

PATHS = {
    "play": "M7 4.5Q7 3 8.5 3.8L20 11Q21 12 20 13L8.5 20.2Q7 21 7 19.5Z",
    "reset": "M4 10A9 9 0 1 1 5 17M4 4V10H10",
    "alert": "M11 4Q12 2 13 4L22 20H2Z M12 9V13M12 16V16.3",
}


def icon(key, color=DIM, size=18):
    svg = (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="{PATHS[key]}" '
        f'stroke="{color}" stroke-width="2" fill="{color if key == "play" else "none"}" '
        'stroke-linecap="round" stroke-linejoin="round"/></svg>'
    )
    pix = QPixmap(size * 2, size * 2)
    pix.fill(Qt.transparent)
    painter = QPainter(pix)
    QSvgRenderer(svg.encode()).render(painter)
    painter.end()
    pix.setDevicePixelRatio(2)
    return QIcon(pix)


def label(text="", name="note", wrap=False):
    w = QLabel(text)
    w.setTextFormat(Qt.PlainText)
    w.setObjectName(name)
    w.setWordWrap(wrap)
    return w


class Elided(QLabel):
    """A single line that shortens in the middle instead of widening the window."""

    def __init__(self, name="note", mode=Qt.ElideMiddle):
        super().__init__()
        self.setObjectName(name)
        self.setTextFormat(Qt.PlainText)
        self.setSizePolicy(QSizePolicy.Ignored, QSizePolicy.Preferred)
        self.mode = mode
        self.full = ""

    def setText(self, text):
        self.full = text
        self.setToolTip(text)
        self.fit()

    def fit(self):
        super().setText(QFontMetrics(self.font()).elidedText(self.full, self.mode, max(0, self.width() - 2)))

    def resizeEvent(self, event):
        super().resizeEvent(event)
        self.fit()


def button(text, call=None, name="", glyph=None, color=DIM, tip=""):
    w = QPushButton(text)
    w.setObjectName(name)
    w.setCursor(Qt.PointingHandCursor)
    if glyph:
        w.setIcon(icon(glyph, color))
        w.setIconSize(QSize(18, 18))
    if tip:
        w.setToolTip(tip)
        w.setAccessibleName(tip)
    if call:
        w.clicked.connect(lambda _checked=False: call())
    return w


def box(parent=None, gap=10, pad=0, row=False):
    layout = (QHBoxLayout if row else QVBoxLayout)(parent)
    layout.setSpacing(gap)
    layout.setContentsMargins(*(pad if isinstance(pad, tuple) else (pad,) * 4))
    return layout


def row(*items, gap=10):
    layout = box(gap=gap, row=True)
    for item in items:
        if item is None:
            layout.addStretch()
        elif isinstance(item, QWidget):
            layout.addWidget(item)
        else:
            layout.addLayout(item)
    return layout


def frame(name, gap=10, pad=0, horizontal=False):
    """Return a named frame and its layout."""
    w = QFrame()
    w.setObjectName(name)
    return w, box(w, gap, pad, horizontal)


def rule():
    w = QFrame()
    w.setObjectName("rule")
    w.setFixedHeight(1)
    return w


def described(title, note, *controls):
    """A setting: name and help on the left, its controls on the right."""
    text = box(gap=2)
    text.addWidget(label(title, "strong"))
    text.addWidget(label(note, wrap=True))
    line = box(gap=12, row=True)
    line.addLayout(text, 1)
    for control in controls:
        line.addWidget(control, 0, Qt.AlignVCenter)
    return line


def scrolled(widget):
    area = QScrollArea()
    area.setWidgetResizable(True)
    area.setHorizontalScrollBarPolicy(Qt.ScrollBarAlwaysOff)
    area.setWidget(widget)
    return area


class Segments(QFrame):
    """Mutually exclusive choices, all visible at once."""

    picked = Signal(int)

    def __init__(self, names, tips=()):
        super().__init__()
        self.setObjectName("segments")
        self.setSizePolicy(QSizePolicy.Maximum, QSizePolicy.Fixed)
        self.group = QButtonGroup(self)
        layout = box(self, 2, 3, True)
        for index, name in enumerate(names):
            w = button(name, name="segment", tip=tips[index] if tips else "")
            w.setCheckable(True)
            w.setMinimumWidth(QFontMetrics(type_at(15)).horizontalAdvance(name) + 34)
            self.group.addButton(w, index)
            layout.addWidget(w)
        self.group.idClicked.connect(self.picked)

    def button(self, index):
        return self.group.button(index)

    def select(self, index):
        self.button(index).setChecked(True)


class Switch(QAbstractButton):
    """An on/off control. Pink marks a value changed from the preset."""

    def __init__(self, name=""):
        super().__init__()
        self.setCheckable(True)
        self.setCursor(Qt.PointingHandCursor)
        self.setFocusPolicy(Qt.StrongFocus)
        self.setAccessibleName(name)
        self.setFixedSize(48, 30)
        self.changed = False

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        if not self.isEnabled():
            p.setOpacity(0.4)
        on = self.isChecked()
        lit = ACCENT if self.changed else TEXT
        p.setPen(QPen(QColor(lit if on or self.changed else EDGE), 1.5))
        p.setBrush(QColor(lit if on else GROUND))
        p.drawRoundedRect(QRectF(4, 4, 40, 22), 11, 11)
        p.setPen(Qt.NoPen)
        p.setBrush(QColor(GROUND if on else lit if self.changed else DIM))
        p.drawEllipse(QRectF(26 if on else 8, 8, 14, 14))
        if self.hasFocus():
            p.setBrush(Qt.NoBrush)
            p.setPen(QPen(QColor(TEXT), 1.5))
            p.drawRoundedRect(QRectF(1, 1, 46, 28), 14, 14)
        p.end()


class Select(QComboBox):
    def __init__(self, name="", width=None):
        super().__init__()
        self.setView(QListView())
        self.setAccessibleName(name)
        self.setMinimumContentsLength(4)
        self.setSizeAdjustPolicy(QComboBox.AdjustToMinimumContentsLengthWithIcon)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Fixed)
        self.setCursor(Qt.PointingHandCursor)
        if width:
            self.setFixedWidth(width)

    def wheelEvent(self, event):
        # Scrolling a page should never change a saved setting.
        event.ignore()


MONTHS = ("Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec")


def date(moment, joint=", "):
    """English on every system, like the rest of the app."""
    return f"{moment.day} {MONTHS[moment.month - 1]}{joint}{moment:%H:%M}"


def clock(seconds):
    if seconds < 60:
        return f"{int(seconds)} s"
    minutes = int(seconds // 60)
    return f"{minutes // 60} h {minutes % 60:02d} min" if minutes >= 60 else f"{minutes} min"


class Chart(QWidget):
    """Lines over session time. Breaks in a line are menus or loading."""

    GAP = 60

    def __init__(self, unit, empty="", height=150):
        super().__init__()
        self.unit = unit
        self.empty = empty
        self.series = []
        self.filled = False
        self.span = (0, 1)
        self.hover = None
        self.setMouseTracking(True)
        self.setMinimumSize(260, height)
        self.setSizePolicy(QSizePolicy.Expanding, QSizePolicy.Expanding)

    def show_series(self, series, span=None):
        """Take (name, colour, [(seconds, value)]) entries."""
        self.series = [entry for entry in series if entry[2]]
        ends = [t for _, _, points in self.series for t in (points[0][0], points[-1][0])]
        self.span = span or ((min(ends), max(ends)) if ends else (0, 1))
        self.hover = None
        self.update()

    def area(self):
        return QRectF(38, 24, max(1, self.width() - 46), max(1, self.height() - 50))

    def mouseMoveEvent(self, event):
        area = self.area()
        ratio = max(0, min(1, (event.position().x() - area.left()) / area.width()))
        self.hover = self.span[0] + ratio * (self.span[1] - self.span[0])
        self.update()

    def leaveEvent(self, event):
        self.hover = None
        self.update()

    def readings(self):
        """Values nearest to the pointer, skipping series with no sample there."""
        found = []
        for name, color, points in self.series:
            at = bisect_left(points, (self.hover,))
            nearest = min(points[max(0, at - 1) : at + 1], key=lambda p: abs(p[0] - self.hover))
            if abs(nearest[0] - self.hover) <= self.GAP:
                found.append((name, color, nearest))
        return found

    def paintEvent(self, event):
        p = QPainter(self)
        p.setRenderHint(QPainter.Antialiasing)
        area = self.area()
        if not self.series:
            p.setPen(QColor(DIM))
            p.drawText(self.rect(), Qt.AlignCenter | Qt.TextWordWrap, self.empty)
            p.end()
            return
        # Brief spikes run off the top instead of flattening everything else.
        values = sorted(v for _, _, points in self.series for _, v in points)
        high = min(values[-1], 1.25 * values[int(0.98 * (len(values) - 1))])
        step = next(s for s in (5, 10, 20, 25, 50, 100, 200, 500, 1000, 10**9) if high / s <= 4)
        top = step * (int(high // step) + 1)
        start, length = self.span[0], max(1, self.span[1] - self.span[0])

        def place(t, v):
            return QPointF(
                area.left() + area.width() * (t - start) / length, area.bottom() - area.height() * v / top
            )

        for value in range(0, top + 1, step):
            y = place(start, value).y()
            p.setPen(QPen(QColor(LINE), 1))
            p.drawLine(QPointF(area.left(), y), QPointF(area.right(), y))
            p.setPen(QColor(DIM))
            p.drawText(QRectF(0, y - 10, 30, 20), Qt.AlignRight | Qt.AlignVCenter, str(value))
        p.drawText(QRectF(area.left(), area.bottom() + 6, 120, 20), Qt.AlignLeft, "Start")
        p.drawText(QRectF(area.right() - 160, area.bottom() + 6, 160, 20), Qt.AlignRight, clock(length))
        x = area.left()
        solid = self.series[-1][0] if self.filled else None
        for name, color, points in self.series:
            p.setPen(QPen(QColor(color), 2, Qt.SolidLine, Qt.RoundCap, Qt.RoundJoin))
            p.save()
            p.setClipRect(area.adjusted(-2, -2, 2, 2))
            line = []
            for t, v in points:
                if line and t - before > self.GAP:
                    self.stroke(p, line, area, name == solid)
                    line = []
                line.append(place(t, v))
                before = t
            self.stroke(p, line, area, name == solid)
            p.restore()
            p.drawLine(QPointF(x, 10), QPointF(x + 14, 10))
            p.setPen(QColor(TEXT))
            width = p.fontMetrics().horizontalAdvance(name)
            p.drawText(QRectF(x + 20, 0, width + 4, 20), Qt.AlignVCenter, name)
            x += width + 44
        if self.hover is not None and (found := self.readings()):
            self.draw_reading(p, area, place, found)
        p.end()

    def stroke(self, p, line, area, solid):
        if solid:
            pen = p.pen()
            p.setPen(Qt.NoPen)
            tint = pen.color()
            tint.setAlphaF(0.22)
            p.setBrush(tint)
            floor = [QPointF(line[-1].x(), area.bottom()), QPointF(line[0].x(), area.bottom())]
            p.drawPolygon(QPolygonF(line + floor))
            p.setPen(pen)
        p.drawPolyline(QPolygonF(line))

    def draw_reading(self, p, area, place, found):
        x = place(self.hover, 0).x()
        p.setPen(QPen(QColor(EDGE), 1.5))
        p.drawLine(QPointF(x, area.top()), QPointF(x, area.bottom()))
        for _, color, point in found:
            p.setBrush(QColor(color))
            p.setPen(QPen(QColor(GROUND), 2))
            spot = place(*point)
            p.drawEllipse(QPointF(spot.x(), max(area.top(), spot.y())), 5, 5)
        text = "   ".join(f"{name} {v:.0f}{self.unit}" for name, _, (_, v) in found)
        text = f"{clock(self.hover - self.span[0])}   {text}"
        width = p.fontMetrics().horizontalAdvance(text) + 22
        tag = QRectF(max(area.left(), min(area.right() - width, x - width / 2)), area.top() + 2, width, 27)
        p.setPen(Qt.NoPen)
        p.setBrush(QColor(TEXT))
        p.drawRoundedRect(tag, 6, 6)
        p.setPen(QColor(GROUND))
        p.drawText(tag, Qt.AlignCenter, text)
