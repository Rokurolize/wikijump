#!/usr/bin/env bash
# Dedicated code-coverage runner for Deepwell's FTML integration modules (WJ-513 / WJ-564).
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
FAIL_UNDER="${FTML_COVERAGE_MIN:-94}"

if command -v cargo-tarpaulin >/dev/null 2>&1; then
  exec cargo tarpaulin \
    --manifest-path "${REPO_ROOT}/deepwell/Cargo.toml" \
    --config "${REPO_ROOT}/deepwell/.tarpaulin.toml" \
    --fail-under "${FAIL_UNDER}" \
    -- services::render::
elif command -v cargo-llvm-cov >/dev/null 2>&1; then
  exec cargo llvm-cov \
    --manifest-path "${REPO_ROOT}/deepwell/Cargo.toml" \
    -p deepwell-core \
    --lib \
    --fail-under-lines "${FAIL_UNDER}" \
    -- services::render::
else
  echo "Neither cargo-tarpaulin nor cargo-llvm-cov is installed in PATH." >&2
  exit 1
fi
