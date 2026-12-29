#!/usr/bin/env bash
# Prepare Overpass on this PC: get PengVIn's source, add this project's changes, build it, and add a menu entry.
# Usage: ./setup.sh [GAME FOLDER]
# It can be repeated: finished steps are skipped.
set -euo pipefail
cd "$(dirname "$(realpath "$0")")"

# PengVIn's repository on Radicle, read over HTTPS. The pinned commit identifies the exact source.
source=https://oak.radicle.garden/z2K8fticzSEZb5PF9YDFk2GHY3V3b.git
maintainer=z6MkkqggdCL9gzKmDcrEYVjT4NW5TbB8E6jmkrnW34sj9oih
commit=$(<pengvin.commit)

step() { printf '\n==> %s\n' "$1"; }
stop() { printf '%s\n' "$1" >&2; exit 1; }

step "Checking this PC"
[[ $(uname -sm) == "Linux x86_64" ]] || stop "Overpass needs x86-64 Linux."
[[ $(id -u) != 0 ]] || stop "Run this as your own user, not as root."
grep -qw avx2 /proc/cpuinfo || stop "The game needs a CPU with AVX2."
PATH=$HOME/.cargo/bin:$PATH
missing=()
for tool in git python3 cc cargo rustup glslangValidator strip vulkaninfo; do
    command -v "$tool" >/dev/null || missing+=("$tool")
done
python3 -c 'import sys; sys.exit(sys.version_info < (3, 12))' 2>/dev/null || missing+=("Python 3.12 or newer")
python3 -c 'import PySide6.QtSvg' 2>/dev/null || missing+=("PySide6")
if ((${#missing[@]})); then
    printf 'Missing: %s\n' "${missing[@]}" >&2
    stop "Install these first. The README lists the packages."
fi
game=${1:-${VI_GAME:-$HOME/gta/GTA6.v1.0.2.1}}
[[ -f $game/game_scarlett_master.exe ]] ||
    stop "No game in $game. Run ./setup.sh with the folder that contains game_scarlett_master.exe."
game=$(realpath "$game")

if [[ ! -e native/.git ]]; then
    step "Getting PengVIn ${commit:0:8}"
    rm -rf native.new
    git init -q native.new
    git -C native.new fetch --no-tags "$source" \
        "+refs/namespaces/$maintainer/refs/heads/unstable:refs/remotes/pengvin/unstable"
    git -C native.new checkout -q -b linux-rtx8 "$commit"
    step "Adding this project's changes"
    git -C native.new apply --whitespace=nowarn ../native-changes.patch
    mv native.new native
fi

step "Building. The first time takes a while and needs about 15 GB"
(cd native && cargo fetch --locked --target x86_64-unknown-linux-gnu)
if [[ -z ${JOBS:-} ]]; then
    # About 2 GB of free memory for each job.
    JOBS=$(awk '/^MemAvailable:/ {n = int($2 / 2097152); print (n < 1 ? 1 : (n > 8 ? 8 : n))}' /proc/meminfo)
fi
JOBS=$JOBS ./build.sh

step "Preparing the graphics driver"
VI_GAME=$game ./vi setup

step "Adding Overpass to the application menu"
VI_GAME_CHOICE=$game python3 -B - <<'PY'
import os
from pathlib import Path

from ui.model import DEFAULT_GAME, ROOT, save, settings

game = Path(os.environ["VI_GAME_CHOICE"])
prefs = settings()
if game != DEFAULT_GAME:
    prefs["game"] = str(game)
else:
    prefs.pop("game", None)
save(prefs)


def quoted(path):
    text = str(path)
    for mark in ("\\", '"', "`", "$"):
        text = text.replace(mark, "\\" + mark)
    # A desktop file unescapes the line once more, and % starts a field code.
    return '"' + text.replace("\\", "\\\\").replace("%", "%%") + '"'


entry = ROOT / "Overpass.desktop"
entry.write_text(f"""[Desktop Entry]
Type=Application
Name=Overpass
Comment=Play Grand Theft Auto VI on Linux
Exec={quoted(ROOT / "overpass")}
Path={ROOT}
Icon={ROOT / "ui/icon.svg"}
Terminal=false
Categories=Game;
Keywords=GTA;Grand Theft Auto;VI;PengVIn;
StartupWMClass=overpass
""")
data = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share")
menu = data / "applications/overpass.desktop"
menu.parent.mkdir(parents=True, exist_ok=True)
menu.unlink(missing_ok=True)
menu.symlink_to(entry)
PY

step "Ready. Open Overpass from the application menu, or run ./overpass"
