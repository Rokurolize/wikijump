#!/usr/bin/env bash
# Fail-fast pre-flight gate with 1:1 pr-checks.yml parity for wave PRs.
#
# Usage:
#   scripts/wave-preflight.sh [--base <ref>] [--pr-body-file <path>] [--skip-tests] [--consolidated] [--teardown-worktree <path>]

set -euo pipefail

ensure_toolchain_path() {
  local cargo_bin="${CARGO_HOME:-$HOME/.cargo}/bin"
  if [[ -d "$cargo_bin" && ":$PATH:" != *":$cargo_bin:"* ]]; then
    export PATH="$cargo_bin:$PATH"
  fi

  if ! command -v node >/dev/null 2>&1; then
    local nvm_dir="${NVM_DIR:-$HOME/.nvm}"
    if [[ -s "$nvm_dir/nvm.sh" ]]; then
      set +u
      # shellcheck disable=SC1091
      . "$nvm_dir/nvm.sh" --no-use >/dev/null 2>&1 || true
      nvm use default >/dev/null 2>&1 || true
      set -u
    fi
    if ! command -v node >/dev/null 2>&1 && [[ -d "$nvm_dir/versions/node" ]]; then
      local latest_node_dir
      latest_node_dir="$(ls -1 "$nvm_dir/versions/node" 2>/dev/null | sort -V | tail -n 1 || true)"
      if [[ -n "$latest_node_dir" && -d "$nvm_dir/versions/node/$latest_node_dir/bin" ]]; then
        export PATH="$nvm_dir/versions/node/$latest_node_dir/bin:$PATH"
      fi
    fi
  fi
}
ensure_toolchain_path

BASE="origin/develop"
PR_BODY_FILE=""
SKIP_TESTS=0
CONSOLIDATED=0
TEARDOWN_WORKTREE=""

usage() {
  cat <<'EOF'
Usage: scripts/wave-preflight.sh [options]

Options:
  --base <ref>                Base ref to diff against (default: origin/develop)
  --pr-body-file <path>       Optional PR body file to validate for agent text and Fixes trailers
  --skip-tests                Run fast lint, formatting, and type checks only
  --consolidated              Run consolidated-validation parity checks (all policy tests including preflight.test.mjs, cargo machete deepwell, and eslint/stylelint --max-warnings 0)
  --teardown-worktree <path>  Safely remove the given git worktree and prune after checks pass
  -h, --help                  Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --base)
      [[ $# -ge 2 ]] || { echo "wave-preflight: --base requires an argument" >&2; exit 2; }
      BASE="$2"
      shift 2
      ;;
    --pr-body-file)
      [[ $# -ge 2 ]] || { echo "wave-preflight: --pr-body-file requires an argument" >&2; exit 2; }
      PR_BODY_FILE="$2"
      shift 2
      ;;
    --skip-tests)
      SKIP_TESTS=1
      shift
      ;;
    --consolidated)
      CONSOLIDATED=1
      shift
      ;;
    --teardown-worktree)
      [[ $# -ge 2 ]] || { echo "wave-preflight: --teardown-worktree requires an argument" >&2; exit 2; }
      TEARDOWN_WORKTREE="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "wave-preflight: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [[ -n "$PR_BODY_FILE" && ! -f "$PR_BODY_FILE" ]]; then
  echo "wave-preflight: --pr-body-file not found: $PR_BODY_FILE" >&2
  exit 2
fi

REPO_ROOT="$(git rev-parse --show-toplevel)"
cd "$REPO_ROOT"

MERGE_BASE="$(git merge-base HEAD "$BASE")"

TMP_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT

CHANGED_FILES_PATH="${TMP_DIR}/changed-files.txt"

check_agent_text() {
  local args=(--base "$MERGE_BASE" --worktree)
  if [[ -n "$PR_BODY_FILE" ]]; then
    args+=(--prose-file "$PR_BODY_FILE")
  fi
  echo "[wave-preflight] agent-text policy"
  node scripts/check-agent-text.mjs "${args[@]}"
}

check_fixes_trailers() {
  echo "[wave-preflight] single-line Fixes trailers"
  node - "$MERGE_BASE" "$PR_BODY_FILE" <<'NODE'
const { execFileSync } = require("node:child_process");
const { readFileSync } = require("node:fs");

const [mergeBase, prBodyFile] = process.argv.slice(2);
const sources = [];

const logOutput = execFileSync("git", ["log", "--format=%B%x00", `${mergeBase}..HEAD`], {
  encoding: "utf8",
  maxBuffer: 16 * 1024 * 1024,
});
for (const [idx, raw] of logOutput.split("\0").entries()) {
  const text = raw.trim();
  if (text) sources.push({ label: `commit ${idx + 1}`, text });
}
if (prBodyFile) {
  sources.push({ label: `pr-body (${prBodyFile})`, text: readFileSync(prBodyFile, "utf8") });
}

const violations = [];
const trailerStartRe = /^(?:Fixes|Closes|Resolves)\s+#\d+/i;
const wrappedKeywordRe = /\b(?:Fixes|Closes|Resolves)\s*$/i;
const bareCommaIssueRe = /,\s*#\d+/;

for (const { label, text } of sources) {
  const lines = text.split(/\r?\n/);
  let inFence = false;
  const trailerLines = [];
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    if (/^(?:```|~~~)/.test(line.trim())) {
      inFence = !inFence;
      continue;
    }
    if (inFence) continue;
    const trimmed = line.trim();
    if (trailerStartRe.test(trimmed)) {
      trailerLines.push(i + 1);
      if (bareCommaIssueRe.test(trimmed)) {
        violations.push(`${label}:${i + 1}: bare issue number after comma; repeat keyword (e.g. 'Fixes #1, Fixes #2')`);
      }
      if (wrappedKeywordRe.test(trimmed) && i + 1 < lines.length && /^#\d+/.test(lines[i + 1].trim())) {
        violations.push(`${label}:${i + 1}: wrapped Fixes/Closes/Resolves trailer across lines`);
      }
    }
  }
  if (trailerLines.length > 1) {
    violations.push(`${label}: multiple Fixes/Closes/Resolves trailer lines (${trailerLines.join(", ")}); combine onto a single line`);
  }
}

if (violations.length > 0) {
  for (const v of violations) console.error(v);
  process.exit(1);
}
console.log("fixes trailers: ok");
NODE
}

check_migration_timestamps() {
  echo "[wave-preflight] migration timestamp uniqueness"
  if [[ ! -d deepwell/migrations ]]; then
    return 0
  fi
  local touched_migrations
  touched_migrations="$(grep -E '^deepwell/migrations/[0-9]+_.*\.sql$' "$CHANGED_FILES_PATH" || true)"
  if [[ -z "$touched_migrations" ]]; then
    echo "migration timestamps: ok (no migrations changed)"
    return 0
  fi
  local duplicates
  duplicates="$(
    node - "$CHANGED_FILES_PATH" <<'NODE'
const { readdirSync, readFileSync } = require("node:fs");
const changed = new Set(
  readFileSync(process.argv[2], "utf8")
    .split(/\r?\n/)
    .filter((p) => /^deepwell\/migrations\/[0-9]+_.*\.sql$/.test(p))
    .map((p) => p.slice("deepwell/migrations/".length))
);
const byTs = new Map();
for (const name of readdirSync("deepwell/migrations")) {
  const match = name.match(/^([0-9]+)_.*\.sql$/);
  if (!match) continue;
  const ts = match[1];
  if (!byTs.has(ts)) byTs.set(ts, []);
  byTs.get(ts).push(name);
}
const lines = [];
for (const [ts, files] of byTs.entries()) {
  if (files.length > 1 && files.some((f) => changed.has(f))) {
    lines.push(`${ts}: ${files.sort().join(", ")}`);
  }
}
for (const line of lines.sort()) console.log(line);
NODE
  )"
  if [[ -n "$duplicates" ]]; then
    echo "duplicate migration timestamps detected in deepwell/migrations/:" >&2
    printf '%s\n' "$duplicates" >&2
    exit 1
  fi
  echo "migration timestamps: ok"
}

collect_changed_files() {
  {
    git diff --name-only "$MERGE_BASE" HEAD
    git diff --name-only --cached
    git diff --name-only
    git ls-files --others --exclude-standard
  } | awk 'NF && !seen[$0]++' | sort > "$CHANGED_FILES_PATH"
}

run_deepwell_checks() {
  echo "[wave-preflight] deepwell fmt check"
  cargo fmt --manifest-path deepwell/Cargo.toml --all -- --check
  if [[ "$CONSOLIDATED" -eq 1 ]]; then
    if cargo machete --version >/dev/null 2>&1; then
      echo "[wave-preflight] deepwell cargo machete"
      cargo machete deepwell
    else
      echo "[wave-preflight] skipping cargo machete deepwell (cargo-machete not installed)"
    fi
  fi
  if [[ "$SKIP_TESTS" -eq 1 ]]; then
    echo "[wave-preflight] skipping deepwell tests (--skip-tests)"
    return 0
  fi
  if cargo nextest --version >/dev/null 2>&1; then
    echo "[wave-preflight] deepwell nextest (--workspace --lib --locked --cargo-profile ci)"
    OFFLINE_LOCK=1 WIKIDOT_LIVE_DISABLED=1 \
      cargo nextest run --manifest-path deepwell/Cargo.toml --workspace --lib --locked --cargo-profile ci
  else
    echo "[wave-preflight] deepwell cargo test (--workspace --lib --locked --profile ci)"
    OFFLINE_LOCK=1 WIKIDOT_LIVE_DISABLED=1 \
      cargo test --manifest-path deepwell/Cargo.toml --workspace --lib --locked --profile ci
  fi
}

run_framerail_checks() {
  echo "[wave-preflight] framerail svelte-kit sync"
  pnpm --dir framerail exec svelte-kit sync

  echo "[wave-preflight] framerail lint and typecheck"
  local eslint_args=(--cache --cache-strategy content --cache-location node_modules/.cache/eslint/.eslintcache)
  local stylelint_args=()
  if [[ "$CONSOLIDATED" -eq 1 ]]; then
    eslint_args+=(--max-warnings 0)
    stylelint_args+=(--max-warnings=0)
  fi

  local pids=()
  pnpm --dir framerail exec prettier --check . & pids+=($!)
  pnpm --dir framerail exec eslint "${eslint_args[@]}" . & pids+=($!)
  pnpm --dir framerail exec stylelint "${stylelint_args[@]}" './src/**/*.{css,scss,svelte}' & pids+=($!)
  pnpm --dir framerail exec tsc -p tsconfig.node-runtime.json & pids+=($!)
  pnpm --dir framerail exec svelte-check --tsconfig ./tsconfig.json & pids+=($!)

  local status=0
  local pid
  for pid in "${pids[@]}"; do
    if ! wait "$pid"; then
      status=1
    fi
  done
  if [[ "$status" -ne 0 ]]; then
    exit "$status"
  fi

  if [[ "$SKIP_TESTS" -eq 1 ]]; then
    echo "[wave-preflight] skipping framerail unit tests (--skip-tests)"
    return 0
  fi
  echo "[wave-preflight] framerail test:unit"
  pnpm --dir framerail test:unit
}

run_policy_tests() {
  if [[ "$SKIP_TESTS" -eq 1 ]]; then
    echo "[wave-preflight] skipping policy tests (--skip-tests)"
    return 0
  fi
  echo "[wave-preflight] policy test suite"
  local policy_tests=()
  local test_file
  for test_file in .github/tests/*.test.mjs; do
    if [[ "$CONSOLIDATED" -ne 1 && "$test_file" == ".github/tests/preflight.test.mjs" ]]; then
      continue
    fi
    policy_tests+=("$test_file")
  done
  node --test "${policy_tests[@]}"
}

teardown_worktree() {
  local target="$1"
  local resolved_target
  resolved_target="$(realpath -m "$target")"
  local main_worktree
  main_worktree="$(git worktree list --porcelain | awk '/^worktree / { sub(/^worktree /, ""); print; exit }')"
  local resolved_main
  resolved_main="$(realpath -m "$main_worktree")"

  if [[ "$resolved_target" == "$resolved_main" ]]; then
    echo "wave-preflight: refusing to remove main checkout: $resolved_target" >&2
    exit 1
  fi

  echo "[wave-preflight] removing worktree: $resolved_target"
  cd "$resolved_main"
  git worktree remove --force "$resolved_target"
  git worktree prune
  echo "[wave-preflight] worktree removed and pruned"
}

collect_changed_files

check_agent_text
check_fixes_trailers
check_migration_timestamps

has_deepwell=0
has_framerail=0
has_policy=0
has_formal=0
has_compat=0

while IFS= read -r file; do
  [[ -z "$file" ]] && continue
  case "$file" in
    deepwell/Cargo.toml)
      has_deepwell=1
      has_policy=1
      ;;
    deepwell/*)
      has_deepwell=1
      ;;
    framerail/*)
      has_framerail=1
      ;;
    .github/*|scripts/*|install/local/formal/*|docs/wikidot-specifications/*)
      has_policy=1
      ;;
  esac
done < "$CHANGED_FILES_PATH"

if [[ -s "$CHANGED_FILES_PATH" ]]; then
  formal_selection="$(node install/local/formal/select-checks.mjs --paths-file "$CHANGED_FILES_PATH")"
  if [[ "$formal_selection" != '{"checks":[],"mutations":[]}' ]]; then
    has_formal=1
  fi
  compat_selection="$(node install/local/wikidot-verification/select-compat-checks.mjs --paths-file "$CHANGED_FILES_PATH")"
  if [[ "$compat_selection" != '{"checks":[]}' ]]; then
    has_compat=1
  fi
fi

if [[ "$CONSOLIDATED" -eq 1 ]]; then
  has_deepwell=1
  has_framerail=1
  has_policy=1
fi

echo "[wave-preflight] selected gates: deepwell=$has_deepwell framerail=$has_framerail formal=$has_formal compat=$has_compat policy=$has_policy consolidated=$CONSOLIDATED"

if [[ "$has_deepwell" -eq 1 ]]; then
  run_deepwell_checks
fi

if [[ "$has_framerail" -eq 1 ]]; then
  run_framerail_checks
fi

if [[ "$has_formal" -eq 1 ]]; then
  if [[ "$SKIP_TESTS" -eq 1 ]]; then
    echo "[wave-preflight] skipping formal checks (--skip-tests)"
  else
    echo "[wave-preflight] formal checks"
    node install/local/formal/run-selected.mjs --paths-file "$CHANGED_FILES_PATH"
  fi
fi

if [[ "$has_compat" -eq 1 ]]; then
  if [[ "$SKIP_TESTS" -eq 1 ]]; then
    echo "[wave-preflight] skipping compat checks (--skip-tests)"
  else
    echo "[wave-preflight] compat checks"
    node install/local/wikidot-verification/run-compat-checks.mjs --paths-file "$CHANGED_FILES_PATH" --mode checkpoint
  fi
fi

if [[ "$has_policy" -eq 1 ]]; then
  run_policy_tests
fi

if [[ -n "$TEARDOWN_WORKTREE" ]]; then
  teardown_worktree "$TEARDOWN_WORKTREE"
fi

echo "[wave-preflight] all checks passed"
