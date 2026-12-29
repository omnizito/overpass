#!/usr/bin/env bash
# Build native/ by hand, for work on it. Releases are installed by ./update.
set -euo pipefail
cd "$(dirname "$(realpath "$0")")"
mkdir -p bin .local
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
# Replace only a completed local build. Leave a running executable alone.
tmp=$(mktemp bin/vi-rtx8.XXXXXX)
trap 'rm -f -- "$tmp"' EXIT
strip --strip-debug native/target/release/pengvin -o "$tmp"
chmod 755 "$tmp"
mv -f "$tmp" bin/vi-rtx8
echo "$new" > bin/vi-rtx8.revision
bin/vi-rtx8 --version
if [[ -n $old && $old != "$new" ]]; then
    ./vi setup
fi
