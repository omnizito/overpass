"""The drawn banner behind Play."""

from PySide6.QtCore import QRectF, Qt
from PySide6.QtGui import QPainter, QPixmap
from PySide6.QtWidgets import QWidget

from .model import ROOT


class Banner(QWidget):
    """Traffic on an overpass at night, in large pixels. Its script is .local/tools/draw_trails.py."""

    PIXEL = 2

    def __init__(self, parent):
        super().__init__(parent)
        self.image = QPixmap(str(ROOT / "ui/trails.png"))
        self.setAttribute(Qt.WA_TransparentForMouseEvents)
        self.lower()

    def paintEvent(self, event):
        p = QPainter(self)
        # Whole multiples keep every pixel the same size.
        pixel = self.PIXEL
        while self.image.width() * pixel < self.width() or self.image.height() * pixel < self.height():
            pixel += 1
        w, h = self.image.width() * pixel, self.image.height() * pixel
        p.drawPixmap(QRectF(self.width() - w, self.height() - h, w, h), self.image, QRectF(self.image.rect()))
        p.end()
