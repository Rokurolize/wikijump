#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="${1:-${ROOT}/deepwell/target/profiles}"
mkdir -p "${OUT_DIR}"

if command -v cargo-flamegraph >/dev/null 2>&1; then
  exec cargo flamegraph \
    --manifest-path "${ROOT}/deepwell/Cargo.toml" \
    --output "${OUT_DIR}/deepwell-flamegraph.svg" \
    --bin deepwell -- "${@:2}"
elif command -v perf >/dev/null 2>&1; then
  exec perf record -g -o "${OUT_DIR}/deepwell.perf.data" -- \
    cargo run --release --manifest-path "${ROOT}/deepwell/Cargo.toml" --bin deepwell -- "${@:2}"
else
  echo "Install cargo-flamegraph or perf to record Deepwell CPU profiles." >&2
  exit 1
fi
