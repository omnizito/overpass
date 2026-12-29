"""Recorded game sessions: run reports, frame samples and the matching sensor log."""

import csv
import json
from dataclasses import dataclass, field
from datetime import datetime, timezone

from PySide6.QtCore import QCoreApplication, QObject, QRunnable, QThreadPool, Signal, Slot

from report import Summary, summarize
from telemetry import FOLDER

from .model import OPTIONS, RUNS, dlss_fg_fault, generated_frames, tail

SENSORS = {"cpu_c": "CPU", "gpu_c": "GPU"}
CLOCKS = {"cpu_mhz_mean": "CPU", "gpu_mhz": "GPU"}


@dataclass
class Session:
    path: object
    start: datetime | None = None
    end: datetime | None = None
    outcome: str = "No report"
    failed: bool = False
    codes: tuple = ()
    config: str = ""
    commit: str = ""

    @property
    def seconds(self):
        return (self.end - self.start).total_seconds() if self.start and self.end else None


@dataclass
class Samples:
    path: object
    stamp: int = 0
    summary: Summary = field(default_factory=Summary)
    generated: int | None = None
    dlss_fault: bool = False
    sensors: dict = field(default_factory=dict)
    error: bool = False


def moment(text):
    try:
        return datetime.strptime(text, "%Y-%m-%dT%H:%M:%S%z").astimezone()
    except (TypeError, ValueError):
        return None


def configuration(display):
    def name(key):
        value = str(display.get(key) or "").lower()
        return OPTIONS["display." + key][1].get(value, value)

    parts = [name("output"), name("upscaler").removeprefix("NVIDIA ").removeprefix("AMD ")]
    if parts[1]:
        parts[1] += " " + name("upscaler_quality")
    if mode := name("frame_generation"):
        if mode != "Off":
            mode += " " + name("frame_generation_frames")
        parts.append("frame generation " + (mode if mode != "Off" else "off"))
    return ", ".join(part.strip() for part in parts if part)


def read_session(path):
    result = Session(path)
    try:
        # Runs that never wrote a report still have their UTC start in the name.
        began = datetime.strptime(path.stem[:15], "%Y%m%d-%H%M%S")
        result.start = began.replace(tzinfo=timezone.utc).astimezone()
    except ValueError:
        pass
    try:
        data = json.loads(tail(path.with_suffix(".json"), 2_000_000))
        result.start = moment(data.get("started")) or result.start
        result.end = moment(data.get("ended"))
        result.codes = tuple(
            sorted({x["number"] for x in data.get("xids") or [] if type(x.get("number")) is int})
        )
        outcome = str(data.get("outcome") or "unknown")
        result.failed = bool(result.codes) or outcome not in ("exited", "unknown")
        result.outcome = {"exited": "Closed normally", "device_lost": "GPU connection lost"}.get(
            outcome, outcome.replace("_", " ").capitalize()
        )
        if result.codes:
            result.outcome += f" (Xid {', '.join(map(str, result.codes))})"
        result.commit = str(data.get("commit") or "")
        result.config = configuration((data.get("settings") or {}).get("display") or {})
    except (ValueError, AttributeError, TypeError, KeyError):
        pass
    return result


def sessions(folder=RUNS):
    """Newest first. Run names start with their UTC date and time."""
    paths = [p for p in folder.glob("20*.log") if not p.name.endswith(".kernel.log")]
    return [read_session(p) for p in sorted(paths, reverse=True)]


def sensor_log(start, folder=FOLDER):
    """Find the sensor log that covers a session. It starts moments before the game does."""
    for path in sorted(folder.glob("20*.csv"), reverse=True):
        try:
            began = datetime.strptime(path.stem, "%Y%m%d-%H%M%S").replace(tzinfo=timezone.utc).timestamp()
        except ValueError:
            continue
        if start and began <= start + 5:
            return path if last_time(path) >= start else None
    return None


def last_time(path):
    lines = tail(path, 4096).strip().splitlines()
    found = moment(lines[-1].split(",")[0].replace("Z", "+0000")) if lines else None
    return found.timestamp() if found else 0


def read_sensors(path):
    result = {key: [] for key in (*SENSORS, *CLOCKS)}
    try:
        with path.open(newline="") as file:
            for row in csv.DictReader(file):
                when = moment((row.get("time") or "").replace("Z", "+0000"))
                for key, points in result.items():
                    try:
                        points.append((when.timestamp(), float(row[key])))
                    except (AttributeError, KeyError, TypeError, ValueError):
                        continue
    except (OSError, csv.Error):
        pass
    return {key: points for key, points in result.items() if points}


def read_samples(path):
    result = Samples(path)
    try:
        result.stamp = path.stat().st_mtime_ns
        with path.open(errors="replace") as stream:
            result.summary = summarize(stream)
        result.generated = generated_frames(path)
        result.dlss_fault = dlss_fg_fault(tail(path, 131072))
        if log := sensor_log(result.summary.start):
            result.sensors = read_sensors(log)
    except OSError:
        result.error = True
    return result


class Job(QRunnable):
    def __init__(self, path, done):
        super().__init__()
        self.path = path
        self.done = done

    @Slot()
    def run(self):
        result = read_samples(self.path)
        # Reading can finish after the last window has closed.
        if not QCoreApplication.closingDown():
            self.done.emit(result)


class History(QObject):
    """The session list, with frame samples read in the background and kept."""

    changed = Signal()
    ready = Signal(object)

    def __init__(self, parent=None):
        super().__init__(parent)
        self.items = []
        self.cache = {}
        self.pending = set()
        self.ready.connect(self.keep)

    @property
    def latest(self):
        return self.items[0] if self.items else None

    def reload(self):
        self.items = sessions()
        self.changed.emit()
        if self.latest:
            self.request(self.latest.path)

    def request(self, path):
        """Return the samples if they are current. Otherwise `ready` brings them later."""
        try:
            known = self.cache.get(path)
            if known and known.stamp == path.stat().st_mtime_ns:
                return known
        except OSError:
            pass
        if path not in self.pending:
            self.pending.add(path)
            QThreadPool.globalInstance().start(Job(path, self.ready))
        return None

    def keep(self, result):
        self.pending.discard(result.path)
        self.cache[result.path] = result
