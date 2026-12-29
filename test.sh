#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$(realpath "$0")")"
mkdir -p .local
rustc --edition 2024 --test tests/controller.rs -o .local/rtx-test
.local/rtx-test
python3 -B -m unittest discover -s tests
./vi check
./vi check --preset lean
if [[ ${1:-} == --full ]]; then
    ./test-gpu.sh
    (
        cd native
        cargo test --locked --offline --release -j "${JOBS:-2}" -p pengvin-game --test rtx8
        cargo test --locked --offline --release -j "${JOBS:-2}" -p pengvin-game --lib mips::
    )
fi
