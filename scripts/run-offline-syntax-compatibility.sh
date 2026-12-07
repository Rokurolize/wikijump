#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [[ "${WIKIJUMP_TEST_NETWORK_GUARD_ACTIVE:-}" != "1" ]]; then
  # The channel comes from the tree's own rust-toolchain.toml, so a
  # toolchain bump needs no change here.
  channel="$(sed -n 's/^channel = "\([^"]*\)"/\1/p' "${ROOT}/rust-toolchain.toml")"
  if [[ -z "${channel}" ]]; then
    echo "offline syntax compatibility could not read the Rust channel from rust-toolchain.toml" >&2
    exit 2
  fi

  WIKIJUMP_OFFLINE_CARGO="$(rustup which --toolchain "${channel}" cargo)"
  WIKIJUMP_OFFLINE_RUSTC="$(rustup which --toolchain "${channel}" rustc)"
  WIKIJUMP_OFFLINE_RUSTDOC="$(rustup which --toolchain "${channel}" rustdoc)"
  export WIKIJUMP_OFFLINE_CARGO WIKIJUMP_OFFLINE_RUSTC WIKIJUMP_OFFLINE_RUSTDOC
  exec "${ROOT}/scripts/run-test-no-external-network.sh" "$0" "$@"
fi

CARGO="${WIKIJUMP_OFFLINE_CARGO:-$(command -v cargo)}"
RUSTC="${WIKIJUMP_OFFLINE_RUSTC:-$(command -v rustc)}"
RUSTDOC="${WIKIJUMP_OFFLINE_RUSTDOC:-$(command -v rustdoc)}"
if [[ ! -x "${CARGO}" || ! -x "${RUSTC}" || ! -x "${RUSTDOC}" ]]; then
  echo "offline syntax compatibility requires executable Cargo, rustc, and rustdoc paths" >&2
  exit 2
fi
export RUSTC
export RUSTDOC

OUTPUT="${1:-}"
TMP=""
if [[ -z "${OUTPUT}" ]]; then
  TMP="$(mktemp -d "${TMPDIR:-/tmp}/wikijump-offline-syntax.XXXXXX")"
  trap 'rm -rf -- "${TMP}"' EXIT
  OUTPUT="${TMP}/verdict.json"
fi

"${CARGO}" build \
  --offline \
  --locked \
  --manifest-path "${ROOT}/deepwell/Cargo.toml" \
  --package deepwell --bin wikidot_syntax_renderer

TARGET_DIR="$("${CARGO}" metadata \
  --offline \
  --locked \
  --no-deps \
  --format-version 1 \
  --manifest-path "${ROOT}/deepwell/Cargo.toml" \
  | jq -r .target_directory)"

node "${ROOT}/install/local/wikidot-verification/scripts/run-syntax-differential.mjs" \
  --references "${ROOT}/install/local/wikidot-verification/fixtures/syntax-differential/preview-references.jsonl" \
  --renderer "${TARGET_DIR}/debug/wikidot_syntax_renderer" \
  --output "${OUTPUT}"

if [[ -z "${TMP}" ]]; then
  printf '%s\n' "offline syntax verdict: ${OUTPUT}"
fi
