"""Graphics: every option of the current preset, with search and per-option restore."""

from PySide6.QtCore import Qt
from PySide6.QtWidgets import QButtonGroup, QWidget

from ..dialogs import ProfilesDialog, search_field
from ..graphics import SECTIONS, SWITCH, WORLD_GROUPS, availability, graphics_conflict
from ..model import OPTIONS, PRESET_NAMES
from .layout import spread
from ..theme import ACCENT
from ..widgets import Segments, Select, Switch, box, button, described, label, row, rule, scrolled


def show_choice(select, choices, value, changed):
    """Select a value, and mark it when it differs from the preset."""
    select.setProperty("changed", changed)
    select.style().unpolish(select)
    select.style().polish(select)
    while select.count() > len(choices):
        select.removeItem(len(choices))
    index = select.findData(value)
    if index < 0:
        # A value set in the game or the preset file that this app does not offer.
        select.addItem(value or "Game default", None)
        index = len(choices)
    select.setCurrentIndex(index)


class Option(QWidget):
    """One setting: its name and help, a restore button and a control."""

    def __init__(self, key, description, section, choose):
        super().__init__()
        self.key = key
        self.title, self.choices = OPTIONS[key]
        self.description = description
        self.text = f"{section} {self.title} {key} {description}".casefold()
        self.switch = self.choices == SWITCH
        if self.switch:
            self.control = Switch(self.title)
            self.control.clicked.connect(lambda on: choose(key, "true" if on else "false"))
        else:
            self.control = Select(self.title, 190)
            for value, caption in self.choices.items():
                self.control.addItem(caption, value)
            self.control.activated.connect(lambda _: choose(key, self.control.currentData()))
        self.restore = button("", lambda: choose(key, None), "quiet", "reset", ACCENT, f"Restore {self.title}")
        policy = self.restore.sizePolicy()
        policy.setRetainSizeWhenHidden(True)
        self.restore.setSizePolicy(policy)
        layout = box(self, 11, (0, 11, 0, 0))
        line = described(self.title, description, self.restore, self.control)
        self.note = line.itemAt(0).layout().itemAt(1).widget()
        layout.addLayout(line)
        layout.addWidget(rule())

    def refresh(self, values, base, overrides):
        value = values.get(self.key, "")
        changed = self.key in overrides
        if self.switch:
            self.control.setChecked(value == "true")
            self.control.changed = changed
            self.control.update()
        else:
            show_choice(self.control, self.choices, value, changed)
        default = base.get(self.key)
        self.restore.setVisible(changed)
        self.restore.setToolTip(f"Restore {self.choices.get(default, default or 'the game default')}")
        needs = availability(self.key, values)
        self.control.setEnabled(not needs)
        self.note.setText(f"{self.description} {needs}".strip())


class GraphicsPage(QWidget):
    def __init__(self, app):
        super().__init__()
        self.app = app
        side, layout = spread(self)
        layout.setContentsMargins(28, 0, 12, 0)
        self.preset = Segments(PRESET_NAMES)
        self.preset.picked.connect(app.state.select_preset)
        self.profiles = button("Profiles…", lambda: ProfilesDialog(app).show_modal())
        self.reset = button("Restore all", lambda: app.state.replace_overrides({}))
        header = row(self.preset, None, self.profiles, self.reset)
        header.setContentsMargins(0, 0, 12, 0)
        layout.addLayout(header)
        self.search = search_field("Search settings (Ctrl+F)")
        self.search.textChanged.connect(self.filter)
        self.only_changed = Switch("Changed only")
        self.only_changed.toggled.connect(self.filter)
        tools = row(self.search, label("Changed only", "strong"), self.only_changed, gap=12)
        tools.setContentsMargins(0, 0, 12, 0)
        layout.addLayout(tools)

        side.setSpacing(2)
        self.tabs = QButtonGroup(self)
        self.form = QWidget()
        content = box(self.form, 0, (0, 0, 12, 24))
        self.sections = []
        self.options = {}
        for index, (name, _, entries) in enumerate(SECTIONS):
            tab = button(name.replace("&", "&&"), name="pick")
            tab.setCheckable(True)
            self.tabs.addButton(tab, index)
            side.addWidget(tab)
            known = {entry[0]: entry[2] for entry in entries}
            groups = WORLD_GROUPS if name.startswith("World") else ((name, tuple(known)),)
            for title, keys in groups:
                heading = label(title, "h2")
                heading.setContentsMargins(0, 14 if title != groups[0][0] else 4, 0, 0)
                content.addWidget(heading)
                options = [Option(key, known[key], f"{name} {title}", app.state.choose) for key in keys]
                for option in options:
                    content.addWidget(option)
                    self.options[option.key] = option
                self.sections.append((index, heading, options))
        side.addStretch()
        self.empty = label("", "strong", True)
        content.addWidget(self.empty)
        content.addStretch()
        self.view = scrolled(self.form)
        layout.addWidget(self.view, 1)
        self.note = label("", wrap=True)
        self.note.setContentsMargins(0, 0, 12, 12)
        layout.addWidget(self.note)
        self.tabs.button(0).setChecked(True)
        self.tabs.idClicked.connect(self.pick)
        app.state.changed.connect(self.refresh)
        self.refresh()

    def pick(self, _index):
        self.search.clear()
        self.only_changed.setChecked(False)
        self.filter()

    def find(self):
        self.search.setFocus(Qt.ShortcutFocusReason)
        self.search.selectAll()

    def refresh(self):
        state, active = self.app.state, self.app.runner.active
        values, overrides = state.values, state.overrides
        for option in self.options.values():
            option.refresh(values, state.base, overrides)
        for index, (name, _, entries) in enumerate(SECTIONS):
            changed = sum(entry[0] in overrides for entry in entries)
            self.tabs.button(index).setText(name.replace("&", "&&") + (f"  ({changed})" if changed else ""))
        self.preset.select(state.preset)
        self.reset.setEnabled(bool(overrides) and not active)
        for widget in (self.preset, self.profiles, self.form):
            widget.setEnabled(not active)
        conflict = graphics_conflict(values)
        self.note.setObjectName("warn" if conflict else "note")
        self.note.style().unpolish(self.note)
        self.note.style().polish(self.note)
        self.note.setText(
            conflict
            or (
                "Settings are locked while the game or a task is running."
                if active
                else f"Changes apply the next time you play. Pink marks what differs from {PRESET_NAMES[state.preset]}."
            )
        )
        self.filter(keep_position=True)

    def filter(self, *_, keep_position=False):
        words = self.search.text().casefold().split()
        changed, overrides = self.only_changed.isChecked(), self.app.state.overrides
        everywhere = bool(words) or changed
        found = False
        for index, heading, options in self.sections:
            any_shown = False
            for option in options:
                shown = (
                    (everywhere or index == self.tabs.checkedId())
                    and all(word in option.text for word in words)
                    and (not changed or option.key in overrides)
                )
                option.setVisible(shown)
                any_shown |= shown
            heading.setVisible(any_shown)
            found |= any_shown
        self.empty.setText("No setting matches your search." if words else "Nothing differs from the preset.")
        self.empty.setVisible(not found)
        if not keep_position:
            self.view.verticalScrollBar().setValue(0)
