"""Palette, type and stylesheet: neutral greys and one pink, so the picture supplies the colour."""

from PySide6.QtGui import QFont, QFontDatabase

from .model import ROOT

FAMILY = "Instrument Sans"
GROUND = "#191919"
RAISED = "#262626"
HOVER = "#343434"
LINE = "#2e2e2e"
EDGE = "#5c5c5c"
TEXT = "#f3f3f3"
DIM = "#a9a9a9"
FAINT = "#747474"
ACCENT = "#ff86b3"
SECOND = "#8fc7e8"
PROBLEM = "#ff9d7a"

STYLE = f"""
QWidget {{color:{TEXT};font-family:'{FAMILY}','Noto Sans';font-size:15px;background:transparent}}
QWidget#root,QDialog,QMessageBox {{background:{GROUND}}}
QToolTip {{color:{GROUND};background:{TEXT};border:0;padding:6px}}

QFrame#rule {{background:{LINE}}}
QFrame#status {{border-top:1px solid {LINE}}}

QLabel#h2 {{font-size:20px;font-weight:600}}
QLabel#strong {{font-weight:500}}
QLabel#figure {{font-size:34px;font-weight:500}}
QLabel#score {{font-size:52px;font-weight:600;color:{ACCENT}}}
QLabel#note {{font-size:14px;color:{DIM}}}
QLabel#warn {{font-size:14px;color:{PROBLEM}}}
QLabel#alert {{font-weight:500;color:{PROBLEM};background:{GROUND};border-radius:8px;padding:6px 10px 6px 0}}

QPushButton {{background:{RAISED};border:2px solid {RAISED};border-radius:8px;
 padding:6px 14px;font-weight:500;min-height:18px}}
QPushButton:hover {{background:{HOVER};border-color:{HOVER}}}
QPushButton:pressed {{background:{LINE}}}
QPushButton:focus {{border-color:{TEXT}}}
QPushButton:disabled {{color:{FAINT};background:#202020;border-color:#202020}}

QPushButton#play {{min-width:216px;min-height:60px;max-height:60px;padding:0;border:0}}

QPushButton#tab {{background:transparent;color:{DIM};font-size:16px;border-color:transparent;padding:6px 10px}}
QPushButton#tab:hover,QPushButton#tab:checked {{color:{TEXT}}}
QPushButton#tab:checked {{font-weight:600}}
QPushButton#tab:focus {{border-color:{EDGE}}}

QPushButton#quiet {{background:transparent;border-color:transparent;color:{DIM};padding:5px 9px}}
QPushButton#quiet:hover {{background:{RAISED};color:{TEXT}}}
QPushButton#quiet:focus {{border-color:{TEXT}}}
QPushButton#quiet:disabled {{color:{FAINT}}}

QPushButton#link {{background:transparent;border:0;border-radius:0;padding:0;text-align:left;min-height:22px}}
QPushButton#link:hover,QPushButton#link:focus {{color:{ACCENT}}}

QPushButton#pick {{background:transparent;border-color:transparent;color:{DIM};text-align:left;padding:7px 12px}}
QPushButton#pick:hover {{color:{TEXT}}}
QPushButton#pick:checked {{background:{RAISED};border-color:{RAISED};color:{TEXT}}}
QPushButton#pick:focus {{border-color:{EDGE}}}
QPushButton#pick:disabled {{color:{FAINT}}}

QFrame#segments {{background:{RAISED};border-radius:10px}}
QPushButton#segment {{background:transparent;border-color:transparent;color:{DIM};padding:5px 14px;border-radius:7px}}
QPushButton#segment:hover {{color:{TEXT}}}
QPushButton#segment:checked {{background:#474747;border-color:#474747;color:{TEXT}}}
QPushButton#segment:focus {{border-color:{DIM}}}
QPushButton#segment:disabled {{color:{FAINT}}}

QComboBox,QLineEdit {{background:{RAISED};border:2px solid {RAISED};border-radius:8px;padding:5px 11px;min-height:18px}}
QComboBox:hover,QLineEdit:hover {{border-color:{HOVER}}}
QComboBox:focus,QLineEdit:focus,QPlainTextEdit:focus,QListWidget:focus {{border-color:{EDGE}}}
QComboBox:disabled {{color:{FAINT};background:#202020;border-color:#202020}}
QComboBox[changed="true"] {{color:{ACCENT}}}
QComboBox::drop-down {{width:28px;border:none}}
QComboBox::down-arrow {{image:url({ROOT / "ui/arrow.svg"});width:14px;height:14px}}
QComboBox QAbstractItemView {{background:{RAISED};selection-background-color:#474747;border:1px solid {EDGE};
 outline:none;padding:4px}}
QComboBox QAbstractItemView::item {{min-height:28px;padding:4px}}
QLineEdit,QPlainTextEdit {{selection-background-color:{EDGE}}}
QPlainTextEdit {{background:#121212;border:2px solid #121212;border-radius:8px;padding:8px;
 font:13px 'Adwaita Mono','Noto Sans Mono',monospace}}

QListWidget {{background:transparent;border:2px solid transparent;border-radius:8px;outline:none}}
QListWidget::item {{padding:0;margin:0 0 2px;border-radius:8px}}
QListWidget::item:hover {{background:#202020}}
QListWidget::item:selected {{background:{RAISED}}}

QProgressBar {{background:{HOVER};border:0;border-radius:2px}}
QProgressBar::chunk {{background:{TEXT};border-radius:2px}}
QScrollArea {{border:none}}
QScrollBar:vertical {{background:transparent;width:8px}}
QScrollBar::handle:vertical {{background:{HOVER};min-height:28px;border-radius:4px}}
QScrollBar::handle:vertical:hover {{background:{EDGE}}}
QScrollBar::add-line:vertical,QScrollBar::sub-line:vertical {{height:0}}
QScrollBar::add-page:vertical,QScrollBar::sub-page:vertical {{background:none}}
"""


def load_fonts():
    for path in (ROOT / "ui/fonts").glob("*.ttf"):
        QFontDatabase.addApplicationFont(str(path))


def type_at(pixels, weight=QFont.Medium):
    font = QFont(FAMILY, weight=weight)
    font.setPixelSize(max(1, round(pixels)))
    return font
