#!/usr/bin/env bash
#
# Run path-focused local validation for the files you actually changed. The
# default checkpoint does not compile Cargo targets; --final adds the complete
# candidate barrier.
#
# The point is to fail here rather than eight minutes into a CI run. Which
# checks apply is decided by .github/scripts/classify-changes.mjs, the same
# script the consolidated-validation workflow uses, so this cannot drift from CI's own idea of what a
# change touches.
#
# Usage:
#   scripts/preflight.sh [--base <ref>] [--final] [--groups <a,b>] [--jobs <n>] [--list]
#                         [--patch-cov] [--coverage-report <path>]
#
#   --base <ref>    Compare against this ref instead of origin/develop.
#   --final         Run the complete candidate barrier, including Clippy, full
#                   tests, validators, and the Framerail production build.
#   --groups <a,b>  Run exactly these groups, whatever the change-set selects
#                   Unknown group names are refused. Without it, the
#                   groups come from the changes against the base.
#   --jobs <n>      Run up to n check groups at once (0: all; the default in
#                   both modes), in two waves: the suites with
#                   wall-clock deadlines plus the compile-only lint groups,
#                   then the Deepwell tests beside the small Rust groups.
#                   Checks within a group stay in order, except the groups
#                   that opt into run_checks_concurrent; the WWS and locales
#                   groups build in their own target directories under
#                   target/preflight, and the Deepwell groups share the
#                   canonical target (see
#                   docs/development/cargo-target-policy.md). In --final
#                   parallel mode the small Rust groups (wws, locales) are
#                   capped at 4 cargo jobs and Deepwell gets max(1, N-4) of
#                   the total cargo job budget.
#   --list          Print the selected groups and the checks, then exit.
#   --patch-cov     Check changed executable lines against supplied coverage
#                   reports. Off by default; no coverage is generated.
#   --coverage-report <path>
#                   Coverage report for --patch-cov; repeatable. .info and
#                   .lcov files are read as LCOV; .xml files as Cobertura.
#
# Exit code is non-zero if any check fails.

set -uo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "${REPO_ROOT}" || exit 1

BASE="origin/develop"
MODE="checkpoint"
LIST=false
ONLY_GROUPS=""
JOBS="${PREFLIGHT_JOBS:-}"
PATCH_COV=false
COVERAGE_REPORTS=()
TEST_NETWORK_GUARD="${REPO_ROOT}/scripts/run-test-no-external-network.sh"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --base) BASE="$2"; shift 2 ;;
    --final) MODE="final"; shift ;;
    --groups) ONLY_GROUPS="$2"; shift 2 ;;
    --jobs) JOBS="$2"; shift 2 ;;
    --list) LIST=true; shift ;;
    --patch-cov) PATCH_COV=true; shift ;;
    --coverage-report) COVERAGE_REPORTS+=("$2"); shift 2 ;;
    -h|--help) sed -n '2,/^# Exit code/p' "${BASH_SOURCE[0]}" | sed 's/^# \?//'; exit 0 ;;
    *) echo "preflight: unknown argument: $1" >&2; exit 2 ;;
  esac
done

if ! git rev-parse --verify --quiet "${BASE}" >/dev/null; then
  echo "preflight: base ref '${BASE}' not found; fetch it or pass --base" >&2
  exit 2
fi

MERGE_BASE="$(git merge-base HEAD "${BASE}")"

CHANGED_PATHS_FILE="$(mktemp)" || {
  echo "preflight: failed to create changed path file" >&2
  exit 2
}
trap 'rm -f -- "${CHANGED_PATHS_FILE}"' EXIT
if ! {
  git diff --no-renames --name-only -z "${MERGE_BASE}" HEAD &&
    git diff --no-renames --name-only -z HEAD &&
    git diff --no-renames --name-only -z --cached
} | sort -zu > "${CHANGED_PATHS_FILE}"; then
  echo "preflight: failed to collect changed paths" >&2
  exit 2
fi
mapfile -d '' -t CHANGED_PATHS < "${CHANGED_PATHS_FILE}"

list_is_query() {
  [[ ${#CHANGED_PATHS[@]} -eq 0 && -z "${ONLY_GROUPS}" && "${LIST}" != true && "${PATCH_COV}" != true ]]
}

if list_is_query; then
  echo "preflight: no changes against ${BASE}; nothing to check"
  exit 0
fi

if ! SELECTED="$(printf '%s\0' "${CHANGED_PATHS[@]}" | node .github/scripts/classify-changes.mjs)"; then
  echo "preflight: failed to classify changed paths" >&2
  exit 2
fi
if [[ -n "${ONLY_GROUPS}" ]]; then
  for requested in ${ONLY_GROUPS//,/ }; do
    if ! grep -q "^${requested}=" <<<"${SELECTED}"; then
      echo "preflight: unknown group in --groups: ${requested}" >&2
      exit 2
    fi
  done
  RESTRICTED=""
  while IFS='=' read -r group value; do
    [[ ",${ONLY_GROUPS}," == *",${group},"* ]] && value=true || value=false
    RESTRICTED+="${group}=${value}"$'\n'
  done <<<"${SELECTED}"
  SELECTED="${RESTRICTED%$'\n'}"
fi
group_selected() { grep -qx "$1=true" <<<"${SELECTED}"; }

echo "preflight: ${BASE}...HEAD"
echo "preflight: mode: ${MODE}"
echo "preflight: ${#CHANGED_PATHS[@]} changed path(s)"
echo "preflight: groups: $(tr '\n' ' ' <<<"${SELECTED}")"

AGENT_TEXT_FAILED=false
if (( ${#CHANGED_PATHS[@]} > 0 )); then
  if "${LIST}"; then
    echo "  would run: agent text policy"
  else
    echo ""
    echo "=== agent text policy"
    started="${SECONDS}"
    if node scripts/check-agent-text.mjs --base "${MERGE_BASE}" --worktree; then
      echo "--- agent text policy: ok ($((SECONDS - started))s)"
    else
      echo "--- agent text policy: FAILED ($((SECONDS - started))s)"
      AGENT_TEXT_FAILED=true
    fi
  fi
fi

PATCH_COV_FAILED=false
if [[ "${PATCH_COV}" == true ]]; then
  if "${LIST}"; then
    echo "  would run: patch coverage"
  else
    echo ""
    echo "=== patch coverage"
    started="${SECONDS}"
    if (( ${#COVERAGE_REPORTS[@]} == 0 )); then
      echo "--- patch coverage: FAILED (no coverage report supplied) ($((SECONDS - started))s)"
      echo "preflight: --patch-cov needs at least one --coverage-report <path> (.info/.lcov for LCOV, .xml for Cobertura)." >&2
      echo "preflight: generate a report first (Framerail: scripts/run-framerail-coverage.mjs; Deepwell/WWS: cargo llvm-cov --cobertura), then rerun." >&2
      PATCH_COV_FAILED=true
    else
      cov_args=(--base "${BASE}" --worktree)
      cov_reports_ok=true
      for report in "${COVERAGE_REPORTS[@]}"; do
        case "${report}" in
          *.xml) cov_args+=(--cobertura "${report}") ;;
          *.info|*.lcov) cov_args+=(--lcov "${report}") ;;
          *)
            echo "preflight: unsupported coverage report extension: ${report} (expected .info, .lcov, or .xml)" >&2
            cov_reports_ok=false
            ;;
        esac
      done
      if [[ "${cov_reports_ok}" == true ]] && node scripts/check-patch-coverage.mjs "${cov_args[@]}"; then
        echo "--- patch coverage: ok ($((SECONDS - started))s)"
      else
        echo "--- patch coverage: FAILED ($((SECONDS - started))s)"
        PATCH_COV_FAILED=true
      fi
    fi
  fi
fi

if [[ "${LIST}" != true ]] && ! grep -q '=true' <<<"${SELECTED}"; then
  echo "preflight: no further validation groups selected for these changed paths"
  if [[ "${AGENT_TEXT_FAILED}" == true || "${PATCH_COV_FAILED}" == true ]]; then
    failures=()
    [[ "${AGENT_TEXT_FAILED}" == true ]] && failures+=("agent text policy")
    [[ "${PATCH_COV_FAILED}" == true ]] && failures+=("patch coverage")
    echo "preflight: FAILED: ${failures[*]}"
    exit 1
  fi
  exit 0
fi

# A user-managed Python may shadow the system interpreter with PyYAML.
# Resolve only for the suite that imports it, before launching build groups.
standing_python=python3
if group_selected verification && [[ "$MODE" == final && "$LIST" != true ]]; then
  standing_python=""
  while IFS= read -r candidate; do
    if "$candidate" -c 'from yaml import safe_load' >/dev/null 2>&1; then
      standing_python="$candidate"
      break
    fi
  done < <(type -ap python3)
  if [[ -z "$standing_python" ]]; then
    echo "preflight: Standing tests require PyYAML. Install PyYAML in a python3 environment on PATH." >&2
    exit 2
  fi
  echo "preflight: Standing tests use $standing_python"
fi

if [[ -z "${JOBS}" ]]; then
  JOBS=0
fi
if ! [[ "${JOBS}" =~ ^[0-9]+$ ]]; then
  echo "preflight: --jobs must be a non-negative integer" >&2
  exit 2
fi

PREFLIGHT_TARGET_ROOT="${PREFLIGHT_TARGET_ROOT:-${REPO_ROOT}/target/preflight}"
# Preflight is a one-shot verification build: incremental state is never
# reused across worktrees, it is the largest part of a target directory, and
# sccache does not cache incremental invocations. CI sets the same
# (.github/workflows/consolidated-validation.yml). Interactive development
# outside preflight keeps the caller's setting.
export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
PREFLIGHT_PNPM_MARKER_ROOT="${PREFLIGHT_PNPM_MARKER_ROOT:-${REPO_ROOT}}"
TOTAL_CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || printf '1')}"
if ! [[ "${TOTAL_CARGO_BUILD_JOBS}" =~ ^[0-9]+$ ]] || [[ "${TOTAL_CARGO_BUILD_JOBS}" -lt 1 ]]; then
  TOTAL_CARGO_BUILD_JOBS=1
fi
PARALLEL_RUST_GROUPS=0
for rust_group in deepwell wws locales; do
  group_selected "${rust_group}" && PARALLEL_RUST_GROUPS=$((PARALLEL_RUST_GROUPS + 1))
done
# In final parallel runs the small Rust groups build beside Deepwell's tests
# (wave 2); cap them so Deepwell's large graph keeps the rest of the budget
# instead of splitting it evenly across the groups.
if [[ "${MODE}" == "final" ]]; then
  if [[ "${TOTAL_CARGO_BUILD_JOBS}" -ge 8 ]]; then
    SMALL_RUST_CARGO_BUILD_JOBS=4
  else
    SMALL_RUST_CARGO_BUILD_JOBS=$((TOTAL_CARGO_BUILD_JOBS / 4))
    if [[ "${SMALL_RUST_CARGO_BUILD_JOBS}" -lt 1 ]]; then
      SMALL_RUST_CARGO_BUILD_JOBS=1
    fi
  fi
  DEEPWELL_CARGO_BUILD_JOBS=$((TOTAL_CARGO_BUILD_JOBS - SMALL_RUST_CARGO_BUILD_JOBS))
  if [[ "${DEEPWELL_CARGO_BUILD_JOBS}" -lt 1 ]]; then
    DEEPWELL_CARGO_BUILD_JOBS=1
  fi
else
  if [[ "${PARALLEL_RUST_GROUPS}" -gt 0 ]]; then
    PARALLEL_CARGO_BUILD_JOBS=$((TOTAL_CARGO_BUILD_JOBS / PARALLEL_RUST_GROUPS))
    [[ "${PARALLEL_CARGO_BUILD_JOBS}" -lt 1 ]] && PARALLEL_CARGO_BUILD_JOBS=1
  else
    PARALLEL_CARGO_BUILD_JOBS="${TOTAL_CARGO_BUILD_JOBS}"
  fi
  SMALL_RUST_CARGO_BUILD_JOBS="${PARALLEL_CARGO_BUILD_JOBS}"
  DEEPWELL_CARGO_BUILD_JOBS="${PARALLEL_CARGO_BUILD_JOBS}"
fi

echo "preflight: cargo build jobs: total=${TOTAL_CARGO_BUILD_JOBS} deepwell=${DEEPWELL_CARGO_BUILD_JOBS} small-rust=${SMALL_RUST_CARGO_BUILD_JOBS} rust-groups=${PARALLEL_RUST_GROUPS}"

ensure_pnpm_deps() {
  local dir="$1"
  local marker="$2"
  if [[ ! -e "${PREFLIGHT_PNPM_MARKER_ROOT}/${dir}/${marker}" ]]; then
    run "ensure pnpm dependencies (${dir})" \
      node install/local/wikidot-verification/scripts/ensure-pnpm-dependencies.mjs \
      --dir "${dir}" --require-path "${marker}"
  fi
}

if [[ "${LIST}" != true ]]; then
  if { group_selected deepwell || group_selected wws; } && ! command -v cargo >/dev/null 2>&1; then
    echo "preflight: cargo not found on PATH; the Rust check groups need it — run from a login shell or add \$HOME/.cargo/bin to PATH" >&2
    exit 2
  fi
  if group_selected deepwell && ! command -v sqlx >/dev/null 2>&1; then
    echo "preflight: sqlx not found on PATH; the Deepwell test stack runs sqlx migrate — run from a login shell or add \$HOME/.cargo/bin to PATH" >&2
    exit 2
  fi
  # An out-of-tree PREFLIGHT_TARGET_ROOT (an explicit override) records which
  # checkout owns it, so a reaper can tell a live root from an orphaned one.
  case "${PREFLIGHT_TARGET_ROOT}" in
    "${REPO_ROOT}"/*) ;;
    *) mkdir -p "${PREFLIGHT_TARGET_ROOT}" && printf '%s\n' "${REPO_ROOT}" > "${PREFLIGHT_TARGET_ROOT}/.repo-root" ;;
  esac
  # Disk admission: a --final run writes tens of GiB of build output. Refuse
  # to start on a nearly full volume instead of dying mid-write.
  PREFLIGHT_MIN_FREE_GIB="${PREFLIGHT_MIN_FREE_GIB:-60}"
  if [[ "${PREFLIGHT_MIN_FREE_GIB}" =~ ^[0-9]+$ ]] && [[ "${PREFLIGHT_MIN_FREE_GIB}" -gt 0 ]]; then
    FREE_KIB="$(df -Pk "${REPO_ROOT}" | awk 'NR==2 {print $4}')"
    if [[ "${FREE_KIB}" =~ ^[0-9]+$ ]] && [[ "${FREE_KIB}" -lt $((PREFLIGHT_MIN_FREE_GIB * 1024 * 1024)) ]]; then
      echo "preflight: refusing to start: only $((FREE_KIB / 1024 / 1024)) GiB free on the volume holding ${REPO_ROOT} (floor ${PREFLIGHT_MIN_FREE_GIB} GiB). Free disk space first, or set PREFLIGHT_MIN_FREE_GIB=0 to override." >&2
      exit 2
    fi
  fi
fi

FAILED=()
run() {
  local name="$1"; shift
  if "${LIST}"; then
    echo "  would run: ${name}"
    return 0
  fi
  echo ""
  echo "=== ${name}"
  local started="${SECONDS}"
  if "$@"; then
    echo "--- ${name}: ok ($((SECONDS - started))s)"
  else
    echo "--- ${name}: FAILED ($((SECONDS - started))s)"
    FAILED+=("${name}")
  fi
}

run_test() {
  local name="$1"; shift
  run "${name}" "${TEST_NETWORK_GUARD}" "$@"
}

run_checks_concurrent() {
  local dir fn pid
  dir="$(mktemp -d)" || return 1
  local -a pids=()
  for fn in "$@"; do
    (
      FAILED=()
      "${fn}"
      : > "${dir}/${fn}.failed"
      (( ${#FAILED[@]} == 0 )) || printf '%s\n' "${FAILED[@]}" > "${dir}/${fn}.failed"
    ) > "${dir}/${fn}.log" 2>&1 &
    pids+=("$!")
  done
  for pid in "${pids[@]}"; do wait "${pid}"; done
  for fn in "$@"; do
    cat "${dir}/${fn}.log"
    if [[ -s "${dir}/${fn}.failed" ]]; then
      local -a part=()
      mapfile -t part < "${dir}/${fn}.failed"
      FAILED+=("${part[@]}")
    fi
  done
  rm -rf -- "${dir}"
}

group_theme_lab() {
  if group_selected theme_lab; then
    ensure_pnpm_deps framerail node_modules/@playwright/test/package.json
    run "Theme Lab tests" scripts/run-browser-test-no-external-network.sh npm --prefix install/local/theme-lab test
    if [[ "${MODE}" == "final" ]]; then
      run_test "Theme Lab Python tests" python3 -m unittest discover -s install/local/theme-lab/tests -p 'test_*.py'
    fi
  fi
}

group_workflow() {
  if group_selected workflow; then
    run "actionlint" bash -c \
      'if command -v actionlint >/dev/null 2>&1; then actionlint; else echo "actionlint not installed; skipped"; fi'
    run_test "workflow policy" bash -c 'node --test .github/tests/*.test.mjs'
  fi
}

check_wikidot_verification_tests() {
  ensure_pnpm_deps install/local/wikidot-verification node_modules/pg/package.json
  run_test "wikidot verification tests" pnpm --dir install/local/wikidot-verification test
}

check_standing_runtime_tests() {
  run_test "standing runtime tests" "$standing_python" -m unittest discover -s install/standing/tests -p 'test_*.py'
}

check_install_tests() {
  run_test "komodo variable policy tests" python3 -m unittest discover -s install/dev/komodo/tests -p 'test_variables.py'
  run_test "komodo alerter tests" node --test install/dev/komodo/tests/alerters.test.mjs
  run_test "local install tests" python3 -m unittest discover -s install/local/tests -p 'test_*.py'
  run_test "production caddyfile test" node --test install/prod/caddy/tests/provisional-caddyfile.test.mjs
}

group_formal() {
  if group_selected formal; then
    run "formal model checks" node install/local/formal/run-selected.mjs --paths-file "${CHANGED_PATHS_FILE}"
  fi
}

group_compat() {
  if group_selected compat; then
    if node install/local/wikidot-verification/select-compat-checks.mjs --paths-file "${CHANGED_PATHS_FILE}" | grep -q network-replay; then
      ensure_pnpm_deps install/local/wikidot-verification node_modules/pg/package.json
    fi
    run "compatibility checks" node install/local/wikidot-verification/run-compat-checks.mjs --paths-file "${CHANGED_PATHS_FILE}" --mode "${MODE}"
  fi
}

group_verification() {
  if group_selected verification && [[ "${MODE}" == "final" ]]; then
    if "${LIST}" || [[ "${JOBS}" == 1 ]]; then
      check_wikidot_verification_tests
      check_standing_runtime_tests
      check_install_tests
    else
      # Independent suites with separate outputs; in series they summed to
      # the wave's critical path while the other groups waited.
      run_checks_concurrent \
        check_wikidot_verification_tests \
        check_standing_runtime_tests \
        check_install_tests
    fi
  fi
}

group_deepwell_lint() {
  # The lint group runs in wave 1 and the Deepwell test group in wave 2, so
  # the two never overlap: both use the canonical target directory, and the
  # test build reuses the lint build's artifacts instead of duplicating the
  # whole Deepwell graph in a second target directory.
  if group_selected deepwell; then
    run "deepwell fmt" cargo fmt --manifest-path deepwell/Cargo.toml --all --check
    if [[ "${MODE}" == "final" ]]; then
      run "deepwell dependencies" cargo machete deepwell
      run "deepwell clippy" cargo clippy --manifest-path deepwell/Cargo.toml --workspace --tests --no-deps -- -D warnings
    fi
  fi
}

group_deepwell() {
  # Wave 2: the lint group (wave 1) has finished, so the canonical target
  # directory is free, and the integration runner inherits it from here.
  # The WWS and locales groups run beside this one and keep their own
  # target directories under PREFLIGHT_TARGET_ROOT.
  if [[ "${JOBS}" != 1 ]]; then export CARGO_BUILD_JOBS="${DEEPWELL_CARGO_BUILD_JOBS}"; fi
  if group_selected deepwell && [[ "${MODE}" == "final" ]]; then
    # The integration runner builds with --offline, so the complete
    # lockfile graph (including crates only an --all-features metadata
    # resolution reaches) must already sit in the local registry cache.
    # Fetch is a no-op when it does, and downloads it when it does not.
    run "deepwell fetch" cargo fetch --manifest-path deepwell/Cargo.toml --locked
    # Nextest partitions, each on its own task-owned stack, side by side.
    run_test "deepwell full tests" env WIKIJUMP_DEEPWELL_TEST_SHARDS="${WIKIJUMP_DEEPWELL_TEST_SHARDS:-12}" node \
      install/local/wikidot-verification/scripts/run-deepwell-integration-validation.mjs
  fi
}

run_wws_nextest_with_timeout_retry() {
  local -a nextest_cmd=(
    cargo nextest run
    --manifest-path wws/Cargo.toml
    --locked
    --all-features
    --profile preflight
    --no-fail-fast
    --test-threads 1
  )
  if "${LIST}"; then
    run_test "wws full tests" "${nextest_cmd[@]}"
    return 0
  fi

  local log_file rc=0 started="${SECONDS}" plan_json should_retry filterset
  log_file="$(mktemp)" || {
    FAILED+=("wws full tests")
    return 0
  }
  echo ""
  echo "=== wws full tests"
  if "${TEST_NETWORK_GUARD}" "${nextest_cmd[@]}" > "${log_file}" 2>&1; then
    cat "${log_file}"
    rm -f -- "${log_file}"
    echo "--- wws full tests: ok ($((SECONDS - started))s)"
    return 0
  else
    rc=$?
  fi
  cat "${log_file}"

  plan_json="$(node install/local/wikidot-verification/scripts/plan-nextest-timeout-retry.mjs "${log_file}" "${rc}" 2>/dev/null || true)"
  rm -f -- "${log_file}"
  should_retry="$(printf '%s' "${plan_json}" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{try{const p=JSON.parse(s);process.stdout.write(p.shouldRetry?"true":"false")}catch{process.stdout.write("false")}})' 2>/dev/null || echo false)"
  if [[ "${should_retry}" == "true" ]]; then
    filterset="$(printf '%s' "${plan_json}" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{const p=JSON.parse(s);process.stdout.write(p.filterset||"")})' 2>/dev/null || true)"
    if [[ -n "${filterset}" ]]; then
      echo "--- wws full tests: TIMEOUT-only failure; running one unloaded retry (-E ${filterset})"
      if "${TEST_NETWORK_GUARD}" "${nextest_cmd[@]}" --no-tests fail -E "${filterset}"; then
        echo "--- wws full tests: ok after timeout retry ($((SECONDS - started))s)"
        return 0
      fi
    fi
  fi

  echo "--- wws full tests: FAILED ($((SECONDS - started))s)"
  FAILED+=("wws full tests")
  return 0
}

group_wws() {
  # Beside Deepwell, a Rust group builds in its own target directory: cargo
  # locks a target directory, so a shared one would serialize the groups.
  if [[ "${JOBS}" != 1 ]]; then
    export CARGO_TARGET_DIR="${PREFLIGHT_TARGET_ROOT}/wws"
    export CARGO_BUILD_JOBS="${SMALL_RUST_CARGO_BUILD_JOBS}"
  fi
  if group_selected wws; then
    run "wws fmt" cargo fmt --manifest-path wws/Cargo.toml --check
    if [[ "${MODE}" == "final" ]]; then
      run "wws dependencies" cargo machete wws
      run "wws clippy" cargo clippy --manifest-path wws/Cargo.toml --tests --no-deps -- -D warnings
      if ! command -v cargo-nextest >/dev/null 2>&1; then
        echo "wws full tests: cargo-nextest is required (the per-test timeout is enforced there); install cargo-nextest or run scripts/preflight.sh without --final" >&2
        FAILED+=("wws full tests (cargo-nextest missing)")
      else
        run_wws_nextest_with_timeout_retry
      fi
      run_test "wws resize iframe tests" node --test wws/tests/resize-iframe.test.mjs
    fi
  fi
}

check_framerail_lint() {
  # The CI Framerail lint tools beside svelte-check (which stays in the
  # framerail group as `pnpm check`), run in parallel with the CI cache
  # locations so local and CI cache entries match.
  local -a pids=()
  local pid status=0
  pnpm --dir framerail exec prettier --cache --cache-strategy content --cache-location node_modules/.cache/prettier/.prettier-cache --check . & pids+=($!)
  pnpm --dir framerail exec eslint --cache --cache-strategy content --cache-location node_modules/.cache/eslint/.eslintcache . & pids+=($!)
  pnpm --dir framerail exec stylelint "./src/**/*.{css,scss,svelte}" & pids+=($!)
  pnpm --dir framerail exec tsc -p tsconfig.node-runtime.json & pids+=($!)
  for pid in "${pids[@]}"; do
    if ! wait "${pid}"; then status=1; fi
  done
  return "${status}"
}

group_framerail_lint() {
  if group_selected framerail; then
    ensure_pnpm_deps framerail node_modules/.modules.yaml
    run "framerail lint" check_framerail_lint
  fi
}

group_framerail() {
  # The unit tests and the build both regenerate .svelte-kit, so they stay in
  # one job.
  if group_selected framerail; then
    ensure_pnpm_deps framerail node_modules/.modules.yaml
    run "framerail check" pnpm --dir framerail check
    run_test "framerail unit tests" pnpm --dir framerail test:unit
    if [[ "${MODE}" == "final" ]]; then
      run "framerail build" pnpm --dir framerail build
      run_test "framerail production boot test" node --test framerail/tests/production-boot.test.ts
    fi
  fi
}

group_locales() {
  # Beside Deepwell, a Rust group builds in its own target directory: cargo
  # locks a target directory, so a shared one would serialize the groups.
  if [[ "${JOBS}" != 1 ]]; then
    export CARGO_TARGET_DIR="${PREFLIGHT_TARGET_ROOT}/locales"
    export CARGO_BUILD_JOBS="${SMALL_RUST_CARGO_BUILD_JOBS}"
  fi
  if group_selected locales; then
    run "locales fmt" cargo fmt --manifest-path locales/validator/Cargo.toml --all -- --check
    if [[ "${MODE}" == "final" ]]; then
      run "locales clippy" cargo clippy --manifest-path locales/validator/Cargo.toml --locked --tests --no-deps -- -A unused -D warnings
      run "locales validator" cargo run --manifest-path locales/validator/Cargo.toml --locked
    fi
  fi
}

GROUP_ORDER=(theme_lab workflow formal compat verification deepwell_lint deepwell wws framerail_lint framerail locales)

if "${LIST}" || [[ "${JOBS}" == 1 ]]; then
  for group in "${GROUP_ORDER[@]}"; do "group_${group}"; done
else
  # Each group runs in its own job with its own log; logs are printed in the
  # fixed group order once every job has finished.
  GROUP_DIR="$(mktemp -d)" || exit 2
  trap 'rm -rf -- "${CHANGED_PATHS_FILE}" "${GROUP_DIR}"' EXIT
  declare -A GROUP_OF_PID=()
  running=0
  finish_one() {
    local pid
    wait -n -p pid
    running=$((running - 1))
    echo "preflight: finished group ${GROUP_OF_PID[${pid}]}"
  }
  # Two waves. The test suites that give subprocesses and timers wall-clock
  # deadlines run first, without the Deepwell shards: beside them they missed
  # those deadlines. The compile-only Deepwell lint group runs here too: its
  # full-crate Clippy build beside the shards starved them (in the
  # 2026-10-24 standing promotion the Deepwell tests took 893s against
  # ~160s of uncontended shard execution). The Deepwell tests then run
  # beside only the small Rust groups.
  WAVES=(
    "theme_lab workflow formal compat verification deepwell_lint framerail_lint framerail"
    "deepwell wws locales"
  )
  for wave in "${WAVES[@]}"; do
    for group in ${wave}; do
      if [[ "${JOBS}" != 0 ]] && (( running >= JOBS )); then finish_one; fi
      (
        FAILED=()
        "group_${group}"
        : > "${GROUP_DIR}/${group}.failed"
        (( ${#FAILED[@]} == 0 )) || printf '%s\n' "${FAILED[@]}" > "${GROUP_DIR}/${group}.failed"
      ) > "${GROUP_DIR}/${group}.log" 2>&1 &
      GROUP_OF_PID[$!]="${group}"
      running=$((running + 1))
    done
    while (( running > 0 )); do finish_one; done
  done
  for group in "${GROUP_ORDER[@]}"; do
    cat "${GROUP_DIR}/${group}.log"
    if [[ -s "${GROUP_DIR}/${group}.failed" ]]; then
      mapfile -t group_failed < "${GROUP_DIR}/${group}.failed"
      FAILED+=("${group_failed[@]}")
    elif [[ ! -e "${GROUP_DIR}/${group}.failed" ]]; then
      FAILED+=("${group} (group exited before reporting)")
    fi
  done
fi

if "${LIST}"; then
  exit 0
fi

if [[ "${AGENT_TEXT_FAILED}" == true ]]; then
  FAILED+=("agent text policy")
fi
if [[ "${PATCH_COV_FAILED}" == true ]]; then
  FAILED+=("patch coverage")
fi

echo ""
if [[ ${#FAILED[@]} -gt 0 ]]; then
  echo "preflight: FAILED: ${FAILED[*]}"
  exit 1
fi
echo "preflight: all selected checks passed"
