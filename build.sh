#!/usr/bin/env bash
# Build by hand. Releases of PengVIn are installed by ./update.
# ./build.sh app builds only Overpass, and ./build.sh builds only PengVIn from native/.
set -euo pipefail
cd "$(dirname "$(realpath "$0")")"
mkdir -p bin .local

# Replace a program only with a completed one. Leave a running program alone.
install_program() {
    tmp=$(mktemp "$2.XXXXXX")
    trap 'rm -f -- "$tmp"' EXIT
    strip --strip-debug "$1" -o "$tmp"
    chmod 755 "$tmp"
    mv -f "$tmp" "$2"
}

if [[ ${1:-} == app ]]; then
    # A new Rustup has no toolchain yet.
    rustup run stable rustc --version >/dev/null 2>&1 || rustup toolchain install stable --profile minimal
    cargo +stable build --locked --release -j "${JOBS:-4}"
    install_program target/release/overpass bin/overpass
    bin/overpass --version
    exit
fi
(
    cd native
    cargo build --locked --offline --release -p pengvin --no-default-features -j "${JOBS:-4}"
)
old=$(cat bin/vi-rtx8.revision 2>/dev/null || true)
new=$(git -C native rev-parse HEAD)
# Keep a different version whole first, so that ./update revert can bring it back.
if [[ -f bin/vi-rtx8 && -n $old && $old != "$new" ]]; then
    echo "Changing from PengVIn ${old:0:8} to ${new:0:8}."
    ./update keep
fi
install_program native/target/release/pengvin bin/vi-rtx8
echo "$new" > bin/vi-rtx8.revision
bin/vi-rtx8 --version
if [[ -n $old && $old != "$new" ]]; then
    ./vi setup
fi
