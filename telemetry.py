#!/usr/bin/env python3
"""Session sensor log. Records every 2 s; `./telemetry.py [CSV]` summarises each minute."""

import csv
import os
import subprocess
import sys
import threading
import time
from contextlib import contextmanager
from datetime import datetime, timezone
from pathlib import Path

FOLDER = Path(__file__).resolve().parent / ".local/logs/telemetry"
CPU = Path("/sys/devices/system/cpu")
PERIOD = 2
KEEP = 30
GPU_FIELDS = {
    "gpu_c": "temperature.gpu",
    "gpu_mhz": "clocks.gr",
    "gpu_mem_mhz": "clocks.mem",
    "gpu_w": "power.draw.instant",
    "gpu_limit_w": "enforced.power.limit",
    "gpu_busy": "utilization.gpu",
    "vram_mb": "memory.used",
    "gpu_reasons": "clocks_event_reasons.active",
}
# NVIDIA's cumulative slowdown counters are left out: on driver 620 they also grow at idle.
GPU_THERMAL = 0x20 | 0x40  # software and hardware thermal slowdown
GPU_POWER = 0x04 | 0x80  # power cap and power brake
# CPU throttle columns are cumulative since boot, so differences between rows are what matter.
FIELDS = [
    "time", "cpu_c", "cpu_mhz_mean", "cpu_mhz_max", "cpu_busy",
    "cpu_throttle_ms", "cpu_core_throttle_ms", "ram_free_mb", *GPU_FIELDS,
]  # fmt: skip


def number(path):
    try:
        return int(Path(path).read_text())
    except (OSError, ValueError):
        return None


def highest(paths):
    return max((v for v in map(number, paths) if v is not None), default="")


def package_sensor():
    for folder in Path("/sys/class/hwmon").glob("*"):
        try:
            if (folder / "name").read_text().strip() == "coretemp":
                return folder / "temp1_input"
        except OSError:
            continue
    return None


def cpu_times():
    values = [int(v) for v in Path("/proc/stat").read_text().splitlines()[0].split()[1:9]]
    return sum(values), values[3] + values[4]


def cpu_sample(sensor, before):
    now = cpu_times()
    total, idle = now[0] - before[0], now[1] - before[1]
    temp = number(sensor) if sensor else None
    clocks = [v for v in map(number, CPU.glob("cpu[0-9]*/cpufreq/scaling_cur_freq")) if v]
    memory = dict(line.split(":") for line in Path("/proc/meminfo").read_text().splitlines())
    row = {
        "cpu_c": "" if temp is None else temp // 1000,
        "cpu_mhz_mean": sum(clocks) // len(clocks) // 1000 if clocks else "",
        "cpu_mhz_max": max(clocks) // 1000 if clocks else "",
        "cpu_busy": round(100 * (total - idle) / total) if total else "",
        "cpu_throttle_ms": highest(CPU.glob("cpu[0-9]*/thermal_throttle/package_throttle_total_time_ms")),
        "cpu_core_throttle_ms": highest(CPU.glob("cpu[0-9]*/thermal_throttle/core_throttle_total_time_ms")),
        "ram_free_mb": int(memory["MemAvailable"].split()[0]) // 1024,
    }
    return row, now


def gpu_row(line):
    values = [v.strip() for v in line.split(",")]
    if len(values) != len(GPU_FIELDS):
        return {}
    return {k: "" if v.startswith("[") else v for k, v in zip(GPU_FIELDS, values)}


def write_samples(path, stop, latest):
    try:
        sensor, before = package_sensor(), cpu_times()
        with path.open("w", newline="", buffering=1) as file:
            out = csv.DictWriter(file, FIELDS)
            out.writeheader()
            while not stop.wait(PERIOD):
                row, before = cpu_sample(sensor, before)
                stamp, gpu = latest.get("gpu", (0, {}))
                if time.monotonic() - stamp < 3 * PERIOD:
                    row.update(gpu)
                row["time"] = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
                out.writerow(row)
    except (OSError, ValueError, KeyError) as exc:
        print(f"Sensor log stopped: {exc}", file=sys.stderr)


def read_gpu(pipe, latest):
    for line in pipe:
        latest["gpu"] = time.monotonic(), gpu_row(line)


@contextmanager
def recording():
    """Best effort: a sensor problem never stops the game from starting."""
    if os.getenv("VI_TELEMETRY", "on") == "off":
        yield None
        return
    path = FOLDER / f"{datetime.now(timezone.utc):%Y%m%d-%H%M%S}.csv"
    try:
        FOLDER.mkdir(parents=True, exist_ok=True)
        for old in sorted(FOLDER.glob("*.csv"))[: 1 - KEEP]:
            old.unlink()
    except OSError as exc:
        print(f"Sensor log unavailable: {exc}", file=sys.stderr)
        yield None
        return
    latest, stop, smi = {}, threading.Event(), None
    try:
        smi = subprocess.Popen(
            ["nvidia-smi", f"--query-gpu={','.join(GPU_FIELDS.values())}",
             "--format=csv,noheader,nounits", f"--loop={PERIOD}"],
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
        )  # fmt: skip
        threading.Thread(target=read_gpu, args=(smi.stdout, latest), daemon=True).start()
    except OSError:
        print("nvidia-smi unavailable. Recording CPU sensors only.", file=sys.stderr)
    writer = threading.Thread(target=write_samples, args=(path, stop, latest), daemon=True)
    writer.start()
    print(f"Sensor log: {path}", flush=True)
    try:
        yield path
    finally:
        stop.set()
        writer.join(timeout=5)
        if smi:
            smi.terminate()
            smi.wait()


def summary(path):
    minutes = {}
    with open(path, newline="") as file:
        for row in csv.DictReader(file):
            minutes.setdefault(row["time"][11:16], []).append(row)

    def values(rows, key):
        return [float(r[key]) for r in rows if r[key]]

    def mean(rows, key):
        found = values(rows, key)
        return f"{sum(found) / len(found):.0f}" if found else "-"

    def peak(rows, key):
        return f"{max(values(rows, key), default=0):.0f}"

    lines = ["UTC    CPU°C  CPU MHz  CPU%  CPU throttle ms  GPU°C  GPU MHz  GPU W  GPU thermal %  GPU power-cap %"]
    last = None
    for minute, rows in minutes.items():
        span = ([last] if last else []) + rows

        def grew(key):
            found = values(span, key)
            return found[-1] - found[0] if found else 0

        reasons = [int(r["gpu_reasons"], 16) for r in rows if r["gpu_reasons"]]

        def active(mask):
            return f"{100 * sum(bool(v & mask) for v in reasons) / len(reasons):.0f}" if reasons else "-"

        lines.append(
            f"{minute}  {peak(rows, 'cpu_c'):>5}  {mean(rows, 'cpu_mhz_mean'):>7}  {mean(rows, 'cpu_busy'):>4}  "
            f"{grew('cpu_throttle_ms'):>15.0f}  {peak(rows, 'gpu_c'):>5}  {mean(rows, 'gpu_mhz'):>7}  "
            f"{mean(rows, 'gpu_w'):>5}  {active(GPU_THERMAL):>13}  {active(GPU_POWER):>15}"
        )
        last = rows[-1]
    return "\n".join(lines)


if __name__ == "__main__":
    logs = sys.argv[1:] or [str(p) for p in sorted(FOLDER.glob("*.csv"))[-1:]]
    if not logs:
        sys.exit("No sensor logs yet.")
    print(summary(logs[0]))
