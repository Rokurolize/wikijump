#!/usr/bin/env bash

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
FRAMERAIL_ROOT="${ROOT}/framerail"

if [[ "${WIKIJUMP_TEST_NETWORK_GUARD_ACTIVE:-}" != "1" ]]; then
  exec "${ROOT}/scripts/run-test-no-external-network.sh" "$0" "$@"
fi

cd "${FRAMERAIL_ROOT}"
export PATH="${FRAMERAIL_ROOT}/node_modules/.bin:${PATH}"

if [[ -z "${WIKIJUMP_GIT_COMMIT:-}" ]]; then
  WIKIJUMP_GIT_COMMIT="$(git rev-parse HEAD 2>/dev/null || true)"
  if [[ -n "${WIKIJUMP_GIT_COMMIT}" ]]; then
    export WIKIJUMP_GIT_COMMIT
  fi
fi

svelte-kit sync

if [[ $# -eq 0 ]]; then
  shopt -s nullglob
  set -- tests/*.test.js tests/*.test.ts
  shopt -u nullglob
else
  normalized=()
  for argument in "$@"; do
    if [[ "${argument}" == framerail/* ]]; then
      argument="${argument#framerail/}"
    fi
    normalized+=("${argument}")
  done
  set -- "${normalized[@]}"
fi

exec node tests/unit-test-runner.ts --test-concurrency="${FRAMERAIL_TEST_CONCURRENCY:-8}" "$@"
