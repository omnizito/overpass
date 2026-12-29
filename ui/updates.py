"""Runs ./update as a separate process and puts the state of PengVIn's version into words."""

import json
from datetime import datetime

from PySide6.QtCore import QObject, QProcess, QTimer, Signal

from .model import LOGS, ROOT, tail
from .versions import MARK, Versions, short
from .widgets import date

LOG = "update.log"
STOPPED = 130
EVERY = 4 * 60 * 60 * 1000


def moment(text):
    try:
        return date(datetime.fromisoformat(text).astimezone(), " at ")
    except (TypeError, ValueError):
        return ""


class Updates(QObject):
    """One update command at a time. The game and other tasks always go first."""

    changed = Signal()
    # What happened, and whether it is a problem.
    finished = Signal(str, bool)

    def __init__(self, state, runner, root=None, parent=None):
        super().__init__(parent)
        self.root = root or ROOT
        self.state, self.runner = state, runner
        self.versions = Versions(self.root)
        self.log = LOGS / LOG
        self.command = ()
        self.stage, self.percent = "", None
        self.stopping = False
        self.waiting = ()  # A command to run again after the game or task.
        self.after = None
        self.before = (None, None)  # The last changes of version when the command began.
        self.process = QProcess(self)
        self.process.setProcessChannelMode(QProcess.MergedChannels)
        self.process.finished.connect(self.finish)
        self.process.errorOccurred.connect(self.fail)
        self.poller = QTimer(self, interval=500)
        self.poller.timeout.connect(self.poll)
        self.guard = QTimer(self, interval=3000)
        self.guard.timeout.connect(self.watch)
        self.clock = QTimer(self, interval=EVERY)
        self.clock.timeout.connect(self.routine)
        runner.ended.connect(lambda *_: self.resume())

    # Running

    @property
    def active(self):
        return bool(self.command)

    def begin(self):
        """Look for updates now and every few hours."""
        self.clock.start()
        self.guard.start()
        self.routine()

    def watch(self):
        """A build also makes way for a game started from the separate PengVIn."""
        if (self.active and not self.stopping) or (self.waiting and not self.active):
            playing = self.versions.original.playing
            if self.active and playing:
                self.make_way(None)
            elif not self.active and not playing and not self.runner.active:
                self.resume()

    def routine(self):
        self.start("auto" if self.state.on("updates") else "check")

    def automatic(self, on):
        """Turning it on starts at once. Turning it off stops an update that began by itself."""
        self.state.set("updates", on)
        if on:
            self.routine()
        else:
            self.waiting = () if self.waiting == ("auto",) else self.waiting
            if self.command == ("auto",):
                self.stop()

    def start(self, *command):
        if self.active:
            return
        if self.runner.active or self.versions.original.playing:
            self.waiting = command
            return
        self.command, self.waiting = command, ()
        self.stage, self.percent, self.stopping = "Starting", None, False
        self.before = self.events()
        try:
            LOGS.mkdir(parents=True, exist_ok=True)
            self.log.write_text("")
        except OSError as exc:
            self.close(f"Cannot write to the log folder. {exc}", True)
            return
        self.process.setWorkingDirectory(str(self.root))
        # A file, not a pipe: an update must survive the end of this app.
        self.process.setStandardOutputFile(str(self.log))
        self.process.start(str(self.root / "update"), list(command))
        self.poller.start()
        self.changed.emit()

    def stop(self, then=None):
        """Stop a build at once, or let a swap finish. Then do something else."""
        if not self.active:
            if then:
                then()
            return
        self.after = then
        self.stopping = True
        self.process.terminate()
        self.changed.emit()

    def make_way(self, then):
        """Stop for the game or a task, and carry on after it."""
        if self.active and not self.stopping:
            self.waiting = self.command
        self.stop(then)

    def resume(self):
        if self.waiting:
            self.start(*self.waiting)

    def poll(self):
        for line in reversed(tail(self.log, 16000).splitlines()):
            if line.startswith(MARK):
                try:
                    data = json.loads(line.removeprefix(MARK))
                except ValueError:
                    continue
                if (data["stage"], data["percent"]) != (self.stage, self.percent):
                    self.stage, self.percent = data["stage"], data["percent"]
                    self.changed.emit()
                return

    def fail(self, error):
        if error == QProcess.FailedToStart:
            self.close("Cannot start ./update. Check that it is executable.", True)

    def finish(self, code, status):
        name = self.command[0]
        event, other = self.events()
        problem = status == QProcess.CrashExit or code not in (0, STOPPED)
        if problem:
            lines = tail(self.log).strip().splitlines()
            text = lines[-1] if lines and not lines[-1].startswith(MARK) else "The update stopped unexpectedly."
        elif code == STOPPED:
            text = "The update is paused." if self.waiting else "The update was stopped."
        else:
            self.waiting = ()
            text = ""
            if other and other != self.before[1]:
                verb = "was updated to" if other["kind"] == "updated" else "went back to"
                text = f" The separate PengVIn {verb} {short(other['to'])}. Reopen it if it is open."
            if event and event != self.before[0]:
                verb = "Updated to" if event["kind"] == "updated" else "Went back to"
                text = f"{verb} PengVIn {short(event['to'])}.{text}"
            text = text.strip()
        # An unattended check without a connection is not worth an alarm. The version line shows it.
        self.close(text, problem and name not in ("check", "auto"))

    def events(self):
        return self.versions.state.get("event"), self.versions.original.state.get("event")

    def close(self, text, problem):
        self.command, self.stopping = (), False
        self.poller.stop()
        self.changed.emit()
        if text:
            self.finished.emit(text, problem)
        then, self.after = self.after, None
        if then:
            then()

    # Describing

    def back(self):
        """The version that Go back would bring, or None."""
        newer = [release["commit"] for release in self.versions.newer()]
        return next((info for info in self.versions.earlier() if info["commit"] not in newer), None)

    def news(self):
        """Titles and lists of changes: what is available, then what the last update brought."""
        state, current = self.versions.state, self.versions.current
        releases = state.get("releases", [])
        commits = [release["commit"] for release in releases]
        event = state.get("event") or {}
        newer = self.versions.newer()
        used = releases[len(newer) :] if self.versions.released else []
        if event.get("kind") == "updated" and event.get("to") == current and event.get("from") in commits:
            used = releases[len(newer) : commits.index(event["from"])]
        else:
            used = used[:1]
        return [("Not installed", release) for release in newer] + [("In use", release) for release in used]

    def describe(self):
        """The version in use, its state in a sentence, and whether that is a problem."""
        versions, state = self.versions, self.versions.state
        name = f"PengVIn {short(versions.current)}" if versions.current else "PengVIn"
        if self.active:
            if self.stopping:
                return name, "Stopping the update…", False
            done = "" if self.percent is None else f" {self.percent}%"
            return name, f"{self.stage}{done}", False
        release, failed, event = versions.available(), state.get("failed") or {}, state.get("event") or {}
        if state.get("unfinished"):
            return name, "An update was interrupted. Check for updates to restore the previous version.", True
        if self.waiting:
            return name, "The update continues after the game or task.", False
        if release and failed.get("commit") == release["commit"]:
            return name, f"The update to {short(release['commit'])} failed. You are still on the version that works.", True
        if error := state.get("error"):
            return name, error["text"], True
        if release:
            new = short(release["commit"])
            if state.get("skipped") == release["commit"]:
                return name, f"You went back from a newer version. {new} will not install by itself.", False
            return name, f"Version {new} is available.", False
        if not state.get("checked"):
            return name, "Not checked for updates yet.", False
        if not versions.released:
            return name, "This is not one of PengVIn’s releases, so it cannot update automatically.", False
        if event.get("kind") == "updated" and event.get("to") == versions.current:
            return name, f"Updated on {moment(event.get('when'))}. This is the newest version.", False
        return name, f"Up to date. Checked on {moment(state['checked'])}.", False

    def describe_original(self):
        """The same for the separately installed PengVIn."""
        original = self.versions.original
        state, current, ours = original.state, original.current, self.versions.current
        if not current:
            return "Separate PengVIn", "It is not installed.", False
        name = f"Separate PengVIn {short(current)}"
        failed = state.get("failed") or {}
        if state.get("unfinished"):
            return name, "An update was interrupted. Check for updates to restore the previous version.", True
        if state.get("preparing") == current:
            return name, "Its graphics driver is not ready yet. Update now finishes that.", True
        if target := original.behind():
            if failed.get("commit") == target:
                return name, f"{failed['text']} It keeps the version that works.", True
            if state.get("skipped") == target:
                return name, f"You went back in this one. {short(target)} will not install by itself.", False
            return name, f"Will change to {short(target)}, which already works in Overpass.", False
        if current == ours:
            return name, "The same version as Overpass.", False
        if self.versions.available():
            return name, "Follows once Overpass has the newest version.", False
        return name, "Newer than the version in Overpass.", False
