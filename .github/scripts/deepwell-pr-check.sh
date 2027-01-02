#!/usr/bin/env bash
set -euo pipefail

samples="$(mktemp)"
while true; do
  awk '/^MemAvailable:/ { print $2 }' /proc/meminfo
  sleep 2
done > "$samples" &
sampler=$!

report_memory() {
  kill "$sampler" 2>/dev/null || true
  wait "$sampler" 2>/dev/null || true
  awk '
    /^MemTotal:/ { total = $2 }
    /^MemAvailable:/ { minimum = $2 }
    NR != FNR && $1 < minimum { minimum = $1 }
    END { printf "Runner memory (MiB): total %.0f, minimum available %.0f (2s samples)\n", total / 1024, minimum / 1024 }
  ' /proc/meminfo "$samples"
  rm -f "$samples"
}
trap report_memory EXIT

case "$1" in
  static)
    cargo fmt --manifest-path deepwell/Cargo.toml --all --check
    cargo check --manifest-path deepwell/Cargo.toml -p deepwell --bins --locked --profile ci
    cargo clippy --manifest-path deepwell/Cargo.toml --workspace --tests --locked --profile ci --no-deps -- -D warnings
    ;;
  tests)
    cargo test --manifest-path deepwell/Cargo.toml --workspace --lib --locked --profile ci
    cargo test --manifest-path deepwell/Cargo.toml -p deepwell --test page_endpoints --features watch --locked --profile ci
    ;;
  *)
    echo "Unknown Deepwell check: $1" >&2
    exit 1
    ;;
esac
