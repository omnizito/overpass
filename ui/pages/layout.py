"""The frame shared by the inner pages: a side column on the left, work on the right."""

from PySide6.QtWidgets import QWidget

from ..widgets import box


def spread(page, width=226):
    """Return the layouts of the side column and the main area."""
    outer = box(page, 0, (18, 14, 0, 0), row=True)
    column = QWidget()
    column.setFixedWidth(width)
    side, main = box(column, 12, (0, 0, 0, 16)), box(gap=14)
    outer.addWidget(column)
    outer.addLayout(main, 1)
    return side, main
