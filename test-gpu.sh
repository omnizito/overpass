#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$(realpath "$0")")"
mkdir -p .local
cc -std=c17 -O2 -Wall -Wextra -Werror tests/vram.c -lvulkan -o .local/rtx-budget-test
export VK_DRIVER_FILES="${VI_DEPS:-$PWD/.local/deps}/nvk-inst/share/vulkan/icd.d/nouveau_icd.x86_64.json"
export NVK_EXPERIMENTAL=dlss,late_binds
exec .local/rtx-budget-test
