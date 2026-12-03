#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
scratch="$(mktemp -d)"
trap 'rm -rf -- "$scratch"' EXIT
mkdir -m 700 "$scratch/runtime" "$scratch/data"
export XDG_RUNTIME_DIR="$scratch/runtime"
export VIE_DESKTOP_DATA_DIR="$scratch/data"
unset VIE_MODELS_DIR
cargo test --features ui-smoke offline_user_journey -- --ignored --nocapture
