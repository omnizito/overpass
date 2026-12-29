"""Live, read-only readings of this computer."""

import os
import re
import shutil
import subprocess
from dataclasses import dataclass
from pathlib import Path

from PySide6.QtCore import QObject, QProcess, QTimer, Signal

QUERY = "pci.device_id,name,temperature.gpu,utilization.gpu,power.draw,memory.used,memory.total,driver_version"
DRIVERS = {"nvidia": "NVIDIA", "nouveau": "Nouveau"}


@dataclass
class Reading:
    """None marks a value the driver does not provide."""

    name: str = "No NVIDIA GPU"
    driver: str = ""
    temperature: float | None = None
    load: float | None = None
    power: float | None = None
    vram: tuple | None = None  # used and total MiB


def read(path):
    try:
        return path.read_text().strip()
    except OSError:
        return ""


def number(text, scale=1):
    try:
        return float(text) / scale
    except ValueError:
        return None


def card():
    for path in sorted(Path("/sys/class/drm").glob("card[0-9]*")):
        dev = path / "device"
        if re.fullmatch("card[0-9]+", path.name) and read(dev / "vendor") == "0x10de":
            selected = os.getenv("VI_GPU", "").lower()
            if not selected or selected == "10de:" + read(dev / "device")[2:]:
                return dev
    return None


def driver_name(dev):
    return (dev / "driver").resolve().name if dev else ""


def card_name(dev):
    """Nouveau does not report a product name, so ask lspci."""
    try:
        text = subprocess.check_output(
            ["lspci", "-s", dev.resolve().name], text=True, timeout=1, stderr=subprocess.DEVNULL
        )
    except (OSError, subprocess.SubprocessError):
        text = ""
    match = re.search(r"(RTX|GTX) [0-9]+(?: Ti)?(?: SUPER)?", text)
    return match[0] if match else "NVIDIA GPU"


def smi_reading(text, device):
    for line in text.splitlines():
        parts = [part.strip() for part in line.split(",")]
        if len(parts) != 8 or not parts[0].lower().startswith(device.lower()):
            continue
        _, name, temperature, load, power, used, total, version = parts
        used, total = number(used), number(total)
        return Reading(
            name.replace("NVIDIA GeForce ", "").replace(" Laptop GPU", ""),
            f"NVIDIA {version}",
            number(temperature),
            number(load),
            number(power),
            (used, total) if total and used is not None else None,
        )
    return None


def memory():
    """Used and total system memory in MiB."""
    try:
        lines = Path("/proc/meminfo").read_text().splitlines()
        values = {line.split(":")[0]: int(line.split()[1]) / 1024 for line in lines}
        return values["MemTotal"] - values["MemAvailable"], values["MemTotal"]
    except (OSError, KeyError, ValueError, IndexError):
        return None


def disk(path):
    """Used and total space on the game's drive in MiB."""
    try:
        usage = shutil.disk_usage(path)
        return (usage.total - usage.free) / 2**20, usage.total / 2**20
    except OSError:
        return None


class Monitor(QObject):
    changed = Signal(object)

    def __init__(self, parent=None):
        super().__init__(parent)
        self.dev = card()
        self.reading = Reading()
        if self.dev:
            driver = driver_name(self.dev)
            self.reading = Reading(card_name(self.dev), DRIVERS.get(driver, driver))
        self.process = QProcess(self)
        self.process.finished.connect(self.smi)
        self.timer = QTimer(self, interval=3500)
        self.timer.timeout.connect(self.poll)

    def start(self):
        self.poll()
        self.timer.start()

    def stop(self):
        self.timer.stop()
        if self.process.state() != QProcess.NotRunning:
            self.process.kill()
            self.process.waitForFinished(1000)

    def poll(self):
        if driver_name(self.dev) == "nvidia":
            if self.process.state() == QProcess.NotRunning:
                self.process.start("nvidia-smi", [f"--query-gpu={QUERY}", "--format=csv,noheader,nounits"])
            return
        if self.dev:
            sensors = next((self.dev / "hwmon").glob("hwmon*"), self.dev)
            self.show(
                Reading(
                    self.reading.name,
                    "Nouveau",
                    number(read(sensors / "temp1_input"), 1000),
                    number(read(self.dev / "gpu_busy_percent")),
                    number(read(sensors / "power1_average"), 1e6),
                )
            )

    def smi(self, *_):
        text = bytes(self.process.readAllStandardOutput()).decode(errors="ignore")
        found = smi_reading(text, read(self.dev / "device"))
        self.show(found or Reading(self.reading.name, self.reading.driver))

    def show(self, reading):
        self.reading = reading
        self.changed.emit(reading)
