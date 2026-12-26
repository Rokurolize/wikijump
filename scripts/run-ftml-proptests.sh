#!/usr/bin/env bash
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export FTML_PROPTEST_CASES="${FTML_PROPTEST_CASES:-500}"
export FTML_PROPTEST_SEED="${FTML_PROPTEST_SEED:-944800020261211}"

cargo test \
  --manifest-path "${REPO_ROOT}/deepwell/Cargo.toml" \
  -p deepwell-core \
  --test ftml_proptests \
  -- --ignored --nocapture --test-threads=2
