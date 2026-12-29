#!/usr/bin/env python3
"""Summarize real game frames in local logs, excluding low-draw menus."""

import argparse
import re
from dataclasses import dataclass, field
from datetime import datetime
from pathlib import Path
from statistics import median

LAST = Path(__file__).resolve().parent / ".local/state/PengVIn/runs/last.log"
PRESENT = re.compile(r"d3d12x PresentX frame=(\d+) .*?presented=true draws=(\d+)")
HEADROOM = re.compile(r"card memory order: .*? free_mb=(\d+)\b")
SHOWN = re.compile(r"last 5 s of paced presents.*? presents=(\d+)")
MIN_DRAWS = 1000


@dataclass
class Summary:
    """Samples are (epoch seconds, value) pairs."""

    start: float | None = None
    end: float | None = None
    base: list = field(default_factory=list)
    shown: list = field(default_factory=list)
    headroom: list = field(default_factory=list)
    texture_changes: int = 0

    @property
    def fps(self):
        return [value for _, value in self.base]


def stamp(line):
    try:
        return datetime.fromisoformat(line.split(maxsplit=1)[0]).timestamp()
    except (ValueError, IndexError):
        return None


def summarize(lines):
    result = Summary()
    last = shown = None
    for line in lines:
        now = stamp(line)
        if now is not None:
            result.start = now if result.start is None else result.start
            result.end = now
        if match := HEADROOM.search(line):
            result.headroom.append(int(match[1]))
        elif "RTX8 texture limit changed" in line:
            result.texture_changes += 1
        elif now is None:
            continue
        elif match := SHOWN.search(line):
            # Longer gaps are menus or loading, where the counters pause.
            if shown and 3 < now - shown < 8:
                result.shown.append((now, int(match[1]) / (now - shown)))
            shown = now
        elif match := PRESENT.search(line):
            frame, draws = map(int, match.groups())
            if last:
                dt, count = now - last[0], frame - last[1]
                if dt > 0 and count > 0 and draws - last[2] >= MIN_DRAWS * count:
                    result.base.append((now, count / dt))
            last = now, frame, draws
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("logs", nargs="*", type=Path)
    files = parser.parse_args().logs or [p for p in (LAST,) if p.is_file()]
    if not files:
        raise SystemExit("No runs recorded yet.")
    for path in files:
        with path.open(errors="replace") as stream:
            run = summarize(stream)
        print(path.name)
        if fps := run.fps:
            print(
                f"  {len(fps)} high-draw windows, median {median(fps):.1f} FPS,"
                f" range {min(fps):.1f}–{max(fps):.1f}"
            )
        else:
            print("  No qualifying frame windows yet.")
        if run.shown:
            print(f"  Shown with frame generation, median {median(v for _, v in run.shown):.1f} FPS")
        if rooms := run.headroom:
            low = sum(x < 512 for x in rooms)
            print(
                f"  VRAM headroom, median {median(rooms):.0f} MiB,"
                f" minimum {min(rooms)} MiB, {low}/{len(rooms)} samples below 512 MiB"
            )
        print(f"  {run.texture_changes} texture limit changes")


if __name__ == "__main__":
    main()
