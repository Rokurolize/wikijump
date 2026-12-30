import assert from "node:assert/strict"
import { chmodSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import path from "node:path"
import { spawnSync } from "node:child_process"
import test from "node:test"
import { fileURLToPath } from "node:url"

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..")
const headOid = "1".repeat(40)
const remoteOid = "2".repeat(40)
const agentTextCommand = `node scripts/check-agent-text.mjs --base ${remoteOid} --worktree`
const framerailLintCommands = [
  "pnpm --dir framerail exec prettier --cache --cache-strategy content --cache-location node_modules/.cache/prettier/.prettier-cache --check .",
  "pnpm --dir framerail exec eslint --cache --cache-strategy content --cache-location node_modules/.cache/eslint/.eslintcache .",
  "pnpm --dir framerail exec stylelint ./src/**/*.{css,scss,svelte}",
  "pnpm --dir framerail exec tsc -p tsconfig.node-runtime.json"
]
const isFramerailLintCommand = (command) => framerailLintCommands.includes(command)

const writeExecutable = (file, source) => {
  writeFileSync(file, source)
  chmodSync(file, 0o755)
}

function createHarness(t) {
  const directory = mkdtempSync(path.join(tmpdir(), "wikijump-preflight-"))
  const bin = path.join(directory, "bin")
  const commandLog = path.join(directory, "commands.log")
  const pathLog = path.join(directory, "paths.log")
  const markerRoot = path.join(directory, "markers")
  mkdirSync(bin)
  mkdirSync(path.join(directory, "evidence-store"), { recursive: true })
  mkdirSync(path.join(markerRoot, "framerail/node_modules/@playwright/test"), { recursive: true })
  mkdirSync(path.join(markerRoot, "install/local/wikidot-verification/node_modules/pg"), { recursive: true })
  writeFileSync(path.join(markerRoot, "framerail/node_modules/@playwright/test/package.json"), "{}")
  writeFileSync(path.join(markerRoot, "framerail/node_modules/.modules.yaml"), "")
  writeFileSync(path.join(markerRoot, "install/local/wikidot-verification/node_modules/pg/package.json"), "{}")
  writeFileSync(commandLog, "")
  writeFileSync(pathLog, "")
  t.after(() => rmSync(directory, { recursive: true, force: true }))

  writeExecutable(path.join(bin, "git"), `#!/usr/bin/env bash
set -euo pipefail

if [[ "\${1:-}" == -C ]]; then shift 2; fi

emit_scope() {
  case "$1" in
    all)
      printf '%s\\0' \
        deepwell/src/lib.rs \
        wws/src/lib.rs \
        framerail/src/lib.ts \
        locales/validator/src/main.rs
      ;;
    deepwell) printf '%s\\0' deepwell/src/lib.rs ;;
    theme_lab) printf '%s\\0' install/local/theme-lab/src/example.mjs ;;
    deepwell_space) printf '%s\\0' 'deepwell/src/file with space.rs' ;;
    none) ;;
    docs) printf '%s\\0' docs/contributing.md ;;
    verification) printf '%s\\0' install/local/wikidot-verification/src/example.mjs ;;
    formal_product) printf '%s\\0' deepwell/src/services/page/service.rs ;;
    *) echo "unexpected fake scope: $1" >&2; exit 4 ;;
  esac
}

case "$1" in
  rev-parse)
    if [[ "\${2:-}" == --show-toplevel ]]; then
      printf '%s\\n' "$PREFLIGHT_FAKE_ROOT"
    elif [[ "\${2:-}" == --path-format=absolute && "\${3:-}" == --git-path ]]; then
      printf '%s\\n' "$PREFLIGHT_FAKE_EXCLUDE"
    elif [[ "\${2:-}" == HEAD ]]; then
      printf '%s\\n' "$PREFLIGHT_HEAD_OID"
    else
      exit 0
    fi
    ;;
  merge-base)
    printf '%s\\n' "$3"
    ;;
  diff)
    if [[ "$PREFLIGHT_GIT_DIFF_FAIL" == true ]]; then
      exit 5
    fi
    if [[ "$#" -eq 6 ]]; then
      if [[ "$5" == "$PREFLIGHT_REMOTE_OID" ]]; then
        emit_scope "$PREFLIGHT_REMOTE_SCOPE"
      else
        emit_scope "$PREFLIGHT_FALLBACK_SCOPE"
      fi
    fi
    ;;
  *)
    echo "unexpected fake git invocation: $*" >&2
    exit 4
    ;;
esac
`)

  for (const command of ["cargo", "cargo-nextest", "npm", "pnpm", "python3", "sqlx"]) {
    writeExecutable(path.join(bin, command), `#!/usr/bin/env bash
set -euo pipefail
if [[ "${command}" == python3 && "$1" == -c ]]; then exit 0; fi
# One write per line, so parallel groups cannot interleave entries.
line="${command}$(printf ' %s' "$@")"
if [[ -n "\${PREFLIGHT_DELAY_MATCH:-}" && "$*" == *"$PREFLIGHT_DELAY_MATCH"* ]]; then sleep 1; fi
printf '%s\\n' "$line" >> "$PREFLIGHT_COMMAND_LOG"
if [[ -n "\${PREFLIGHT_FAIL_MATCH:-}" && "$*" == *"$PREFLIGHT_FAIL_MATCH"* ]]; then exit 1; fi
`)
  }

  writeExecutable(path.join(bin, "node"), `#!/usr/bin/env bash
set -euo pipefail
if [[ "\${1:-}" == .github/scripts/classify-changes.mjs ]]; then
  if [[ "$PREFLIGHT_CLASSIFIER_FAIL" == true ]]; then
    cat >/dev/null
    exit 6
  fi
  tee "$PREFLIGHT_PATH_LOG" | "$PREFLIGHT_REAL_NODE" "$@"
elif [[ "\${1:-}" == install/local/wikidot-verification/scripts/plan-nextest-timeout-retry.mjs || "\${1:-}" == -e ]]; then
  exec "$PREFLIGHT_REAL_NODE" "$@"
else
  line="node$(printf ' %s' "$@")"
  if [[ -n "\${PREFLIGHT_DELAY_MATCH:-}" && "$*" == *"$PREFLIGHT_DELAY_MATCH"* ]]; then sleep 1; fi
  printf '%s\n' "$line" >> "$PREFLIGHT_COMMAND_LOG"
  if [[ -n "\${PREFLIGHT_FAIL_MATCH:-}" && "$*" == *"$PREFLIGHT_FAIL_MATCH"* ]]; then exit 1; fi
fi
`)

  const environment = (overrides = {}) => ({
    ...process.env,
    PATH: `${bin}:${process.env.PATH}`,
    PREFLIGHT_CLASSIFIER_FAIL: "false",
    // Serial, so the recorded command order is deterministic.
    PREFLIGHT_JOBS: "1",
    PREFLIGHT_COMMAND_LOG: commandLog,
    PREFLIGHT_FAKE_EXCLUDE: path.join(directory, "info-exclude"),
    PREFLIGHT_FAKE_ROOT: root,
    PREFLIGHT_FALLBACK_SCOPE: "all",
    PREFLIGHT_GIT_DIFF_FAIL: "false",
    PREFLIGHT_HEAD_OID: headOid,
    PREFLIGHT_PATH_LOG: pathLog,
    PREFLIGHT_PNPM_MARKER_ROOT: markerRoot,
    PREFLIGHT_REAL_NODE: process.execPath,
    PREFLIGHT_REMOTE_OID: remoteOid,
    PREFLIGHT_REMOTE_SCOPE: "all",
    WIKIJUMP_BROWSER_TEST_NETNS_ACTIVE: "1",
    ...overrides
  })

  return {
    bin,
    commands() {
      return readFileSync(commandLog, "utf8").trim().split("\n").filter(Boolean)
    },
    receivedPaths() {
      return readFileSync(pathLog, "utf8").split("\0").filter(Boolean)
    },
    runPreflight(args = [], overrides = {}) {
      return spawnSync("bash", ["scripts/preflight.sh", ...args], {
        cwd: root,
        encoding: "utf8",
        env: environment(overrides)
      })
    }
  }
}

test("checkpoint preflight avoids compiled checks for every selected group", (t) => {
  const harness = createHarness(t)
  const result = harness.runPreflight(["--base", remoteOid])

  assert.equal(result.status, 0, result.stderr)
  const commands = harness.commands()
  assert.deepEqual(commands.filter((command) => !isFramerailLintCommand(command)), [
    agentTextCommand,
    "cargo fmt --manifest-path deepwell/Cargo.toml --all --check",
    "cargo fmt --manifest-path wws/Cargo.toml --check",
    "pnpm --dir framerail check",
    "pnpm --dir framerail test:unit",
    "cargo fmt --manifest-path locales/validator/Cargo.toml --all -- --check"
  ])
  // The lint tools run in parallel, so their relative order is not fixed.
  assert.deepEqual(commands.filter(isFramerailLintCommand).sort(), [...framerailLintCommands].sort())
})

test("covered formal product paths run the formal model check in checkpoint preflight", (t) => {
  const harness = createHarness(t)
  const result = harness.runPreflight(["--base", remoteOid], {
    PREFLIGHT_REMOTE_SCOPE: "formal_product"
  })

  assert.equal(result.status, 0, result.stderr)
  const commands = harness.commands()
  assert.equal(commands[0], agentTextCommand)
  assert.ok(commands.some((command) => command.startsWith("node install/local/formal/run-selected.mjs --paths-file ")), commands.join("\n"))
  assert.ok(commands.includes("cargo fmt --manifest-path deepwell/Cargo.toml --all --check"), commands.join("\n"))
  assert.ok(commands.indexOf("cargo fmt --manifest-path deepwell/Cargo.toml --all --check") > commands.findIndex((command) => command.startsWith("node install/local/formal/run-selected.mjs")), commands.join("\n"))
})

test("preflight preserves changed path boundaries", (t) => {
  const harness = createHarness(t)
  const result = harness.runPreflight(["--base", remoteOid], {
    PREFLIGHT_REMOTE_SCOPE: "deepwell_space"
  })

  assert.equal(result.status, 0, result.stderr)
  assert.deepEqual(harness.receivedPaths(), ["deepwell/src/file with space.rs"])
  assert.deepEqual(harness.commands(), [
    agentTextCommand,
    "cargo fmt --manifest-path deepwell/Cargo.toml --all --check"
  ])
})

test("preflight fails closed when changed path collection fails", (t) => {
  const harness = createHarness(t)
  const result = harness.runPreflight(["--base", remoteOid], {
    PREFLIGHT_GIT_DIFF_FAIL: "true"
  })

  assert.equal(result.status, 2)
  assert.match(result.stderr, /failed to collect changed paths/)
  assert.deepEqual(harness.commands(), [])
})

test("preflight fails closed when change classification fails", (t) => {
  const harness = createHarness(t)
  const result = harness.runPreflight(["--base", remoteOid], {
    PREFLIGHT_CLASSIFIER_FAIL: "true"
  })

  assert.equal(result.status, 2)
  assert.match(result.stderr, /failed to classify changed paths/)
  assert.deepEqual(harness.commands(), [])
})

test("final preflight is the single explicit full-check barrier", (t) => {
  const harness = createHarness(t)
  const result = harness.runPreflight(["--base", remoteOid, "--final"])

  assert.equal(result.status, 0, result.stderr)
  const serialCommands = harness.commands()
  assert.deepEqual(serialCommands.filter((command) => !isFramerailLintCommand(command)), [
    agentTextCommand,
    "cargo fmt --manifest-path deepwell/Cargo.toml --all --check",
    "cargo machete deepwell",
    "cargo clippy --manifest-path deepwell/Cargo.toml --workspace --tests --no-deps -- -D warnings",
    "cargo fetch --manifest-path deepwell/Cargo.toml --locked",
    "node install/local/wikidot-verification/scripts/run-deepwell-integration-validation.mjs",
    "cargo fmt --manifest-path wws/Cargo.toml --check",
    "cargo machete wws",
    "cargo clippy --manifest-path wws/Cargo.toml --tests --no-deps -- -D warnings",
    "cargo nextest run --manifest-path wws/Cargo.toml --locked --all-features --profile preflight --no-fail-fast --test-threads 1",
    "node --test wws/tests/resize-iframe.test.mjs",
    "pnpm --dir framerail check",
    "pnpm --dir framerail test:unit",
    "pnpm --dir framerail build",
    "node --test framerail/tests/production-boot.test.ts",
    "cargo fmt --manifest-path locales/validator/Cargo.toml --all -- --check",
    "cargo clippy --manifest-path locales/validator/Cargo.toml --locked --tests --no-deps -- -A unused -D warnings",
    "cargo run --manifest-path locales/validator/Cargo.toml --locked"
  ])
  assert.deepEqual(serialCommands.filter(isFramerailLintCommand).sort(), [...framerailLintCommands].sort())

  const help = harness.runPreflight(["--help"])
  assert.equal(help.status, 0, help.stderr)
  assert.match(help.stdout, /default checkpoint does not compile Cargo targets/)
  assert.match(help.stdout, /--final/)
  assert.doesNotMatch(help.stdout, /--full/)
  assert.doesNotMatch(help.stdout, /set -uo pipefail/)
  assert.equal(harness.runPreflight(["--full"]).status, 2)

  const source = readFileSync(path.join(root, "scripts/preflight.sh"), "utf8")
  assert.match(
    source,
    /run_test "deepwell full tests" env WIKIJUMP_DEEPWELL_TEST_SHARDS="\$\{WIKIJUMP_DEEPWELL_TEST_SHARDS:-12\}" node[\s\\]+install\/local\/wikidot-verification\/scripts\/run-deepwell-integration-validation\.mjs/u
  )
  assert.match(source, /DEEPWELL_CARGO_BUILD_JOBS=\$\(\(TOTAL_CARGO_BUILD_JOBS - SMALL_RUST_CARGO_BUILD_JOBS\)\)/u)
  assert.match(source, /SMALL_RUST_CARGO_BUILD_JOBS=4/u)
  assert.equal((source.match(/export CARGO_BUILD_JOBS="\$\{SMALL_RUST_CARGO_BUILD_JOBS\}"/gu) ?? []).length, 2)
  assert.equal((source.match(/export CARGO_BUILD_JOBS="\$\{DEEPWELL_CARGO_BUILD_JOBS\}"/gu) ?? []).length, 1)
})

test("final preflight runs groups side by side with the same checks, ordered logs, and every failure", (t) => {
  const serial = createHarness(t)
  const serialResult = serial.runPreflight(["--base", remoteOid, "--final"])
  assert.equal(serialResult.status, 0, serialResult.stderr)

  const parallel = createHarness(t)
  const result = parallel.runPreflight(["--base", remoteOid, "--final"], {
    PREFLIGHT_JOBS: "0",
    PREFLIGHT_FAIL_MATCH: "clippy --manifest-path wws/Cargo.toml",
    // Logged late, so a Deepwell shard started beside it would log first.
    PREFLIGHT_DELAY_MATCH: "--dir framerail test:unit"
  })
  assert.equal(result.status, 1, result.stdout)
  assert.deepEqual([...parallel.commands()].sort(), [...serial.commands()].sort())
  const sections = (output) => [...output.matchAll(/^=== (.+)$/gmu)].map((match) => match[1])
  assert.deepEqual(sections(result.stdout), sections(serialResult.stdout))
  assert.match(result.stdout, /^--- wws clippy: FAILED \(\d+s\)$/mu)
  assert.match(result.stdout, /^--- deepwell clippy: ok \(\d+s\)$/mu)
  assert.match(result.stdout, /^preflight: FAILED: wws clippy$/mu)
  assert.match(result.stdout, /^preflight: finished group deepwell$/mu)
  assert.match(result.stdout, /^preflight: finished group deepwell_lint$/mu)

  // Suites with wall-clock deadlines finish before the Deepwell shards start.
  const order = parallel.commands()
  const lastTimed = order.indexOf("pnpm --dir framerail test:unit")
  const firstDeepwell = order.findIndex((command) =>
    command.includes("run-deepwell-integration-validation.mjs"))
  assert.ok(lastTimed >= 0 && firstDeepwell > lastTimed, order.join("\n"))
})

test("checkpoint preflight defaults to parallel groups with the serial checks", (t) => {
  const harness = createHarness(t)
  const result = harness.runPreflight(["--base", remoteOid], { PREFLIGHT_JOBS: "" })

  assert.equal(result.status, 0, result.stdout + result.stderr)
  assert.match(result.stdout, /^preflight: finished group deepwell_lint$/mu)
  assert.match(result.stdout, /^preflight: finished group framerail_lint$/mu)
  assert.match(result.stdout, /^preflight: finished group locales$/mu)
  assert.deepEqual([...harness.commands()].sort(), [
    agentTextCommand,
    "cargo fmt --manifest-path deepwell/Cargo.toml --all --check",
    "cargo fmt --manifest-path wws/Cargo.toml --check",
    ...framerailLintCommands,
    "pnpm --dir framerail check",
    "pnpm --dir framerail test:unit",
    "cargo fmt --manifest-path locales/validator/Cargo.toml --all -- --check"
  ].sort())
})

test("final parallel preflight caps small Rust cargo jobs at 4 and gives Deepwell N-4", (t) => {
  const harness = createHarness(t)
  const jobsDir = mkdtempSync(path.join(tmpdir(), "wikijump-preflight-jobs-"))
  t.after(() => rmSync(jobsDir, { recursive: true, force: true }))
  writeExecutable(path.join(jobsDir, "cargo"), `#!/usr/bin/env bash
set -euo pipefail
printf '%s\\n' "cargo$(printf ' %s' "$@") jobs=\${CARGO_BUILD_JOBS:-unset}" >> "$PREFLIGHT_COMMAND_LOG"
`)

  const result = harness.runPreflight(["--base", remoteOid, "--final"], {
    PATH: `${jobsDir}:${harness.bin}:${process.env.PATH}`,
    PREFLIGHT_JOBS: "0",
    CARGO_BUILD_JOBS: "16"
  })

  assert.equal(result.status, 0, result.stdout + result.stderr)
  assert.match(result.stdout, /cargo build jobs: total=16 deepwell=12 small-rust=4/u)
  const commands = harness.commands()
  assert.ok(commands.includes("cargo fetch --manifest-path deepwell/Cargo.toml --locked jobs=12"), commands.join("\n"))
  assert.ok(commands.includes("cargo clippy --manifest-path wws/Cargo.toml --tests --no-deps -- -D warnings jobs=4"), commands.join("\n"))
  assert.ok(commands.includes("cargo clippy --manifest-path locales/validator/Cargo.toml --locked --tests --no-deps -- -A unused -D warnings jobs=4"), commands.join("\n"))
})

test("final parallel preflight scales small Rust jobs down when total budget is below 8", (t) => {
  const harness = createHarness(t)
  const jobsDir = mkdtempSync(path.join(tmpdir(), "wikijump-preflight-jobs-low-"))
  t.after(() => rmSync(jobsDir, { recursive: true, force: true }))
  writeExecutable(path.join(jobsDir, "cargo"), `#!/usr/bin/env bash
set -euo pipefail
printf '%s\\n' "cargo$(printf ' %s' "$@") jobs=\${CARGO_BUILD_JOBS:-unset}" >> "$PREFLIGHT_COMMAND_LOG"
`)

  const result = harness.runPreflight(["--base", remoteOid, "--final"], {
    PATH: `${jobsDir}:${harness.bin}:${process.env.PATH}`,
    PREFLIGHT_JOBS: "0",
    CARGO_BUILD_JOBS: "4"
  })

  assert.equal(result.status, 0, result.stdout + result.stderr)
  assert.match(result.stdout, /cargo build jobs: total=4 deepwell=3 small-rust=1/u)
  const commands = harness.commands()
  assert.ok(commands.includes("cargo fetch --manifest-path deepwell/Cargo.toml --locked jobs=3"), commands.join("\n"))
  assert.ok(commands.includes("cargo clippy --manifest-path wws/Cargo.toml --tests --no-deps -- -D warnings jobs=1"), commands.join("\n"))
})

test("verification inputs run only the final verification barrier", async (t) => {
  const checkpointExpected = [agentTextCommand]
  const finalExpected = [
    agentTextCommand,
    "pnpm --dir install/local/wikidot-verification test",
    "python3 -m unittest discover -s install/standing/tests -p test_*.py",
    "python3 -m unittest discover -s install/dev/komodo/tests -p test_variables.py",
    "node --test install/dev/komodo/tests/alerters.test.mjs",
    "python3 -m unittest discover -s install/local/tests -p test_deepwell_hot_reload.py",
    "node --test install/prod/caddy/tests/provisional-caddyfile.test.mjs"
  ]

  for (const scope of ["verification"]) {
    await t.test(scope, (t) => {
      const checkpoint = createHarness(t)
      const checkpointResult = checkpoint.runPreflight(["--base", remoteOid], {
        PREFLIGHT_REMOTE_SCOPE: scope
      })
      assert.equal(checkpointResult.status, 0, checkpointResult.stderr)
      for (const command of checkpointExpected) assert.ok(checkpoint.commands().includes(command), command)
      assert.ok(checkpoint.commands().some((command) => command.startsWith("node install/local/wikidot-verification/run-compat-checks.mjs --paths-file ")), checkpoint.commands().join("\n"))

      const final = createHarness(t)
      const finalResult = final.runPreflight(["--base", remoteOid, "--final"], {
        PREFLIGHT_REMOTE_SCOPE: scope
      })
      assert.equal(finalResult.status, 0, finalResult.stderr)
      for (const command of finalExpected) assert.ok(final.commands().includes(command), command)
      assert.ok(final.commands().some((command) => command.startsWith("node install/local/wikidot-verification/run-compat-checks.mjs --paths-file ")), final.commands().join("\n"))
    })
  }
})

test("a docs-only change is a clean pass that says nothing was selected", (t) => {
  const harness = createHarness(t)
  const result = harness.runPreflight(["--base", remoteOid, "--final"], {
    PREFLIGHT_REMOTE_SCOPE: "docs"
  })
  assert.equal(result.status, 0, result.stderr)
  assert.match(result.stdout, /preflight: 1 changed path\(s\)/)
  assert.match(result.stdout, /preflight: groups: .*verification=false/mu)
  assert.match(result.stdout, /no further validation groups selected for these changed paths/)
  assert.doesNotMatch(result.stdout, /all selected checks passed/)
  assert.deepEqual(harness.commands(), [agentTextCommand])
})

test("explicit groups run without a change-set and unknown groups are refused", (t) => {
  const listed = createHarness(t)
  const result = listed.runPreflight(["--base", remoteOid, "--final", "--groups", "theme_lab", "--list"], {
    PREFLIGHT_REMOTE_SCOPE: "none"
  })
  assert.equal(result.status, 0, result.stderr)
  assert.doesNotMatch(result.stdout, /nothing to check/)
  assert.match(result.stdout, /^preflight: groups: .*theme_lab=true/mu)
  const steps = [...result.stdout.matchAll(/^  would run: (.+)$/gmu)].map((match) => match[1])
  assert.ok(steps.includes("Theme Lab tests"), result.stdout)
  assert.ok(steps.includes("Theme Lab Python tests"), result.stdout)

  const unknown = createHarness(t)
  const refused = unknown.runPreflight(["--base", remoteOid, "--final", "--groups", "theme_lba", "--list"], {
    PREFLIGHT_REMOTE_SCOPE: "none"
  })
  assert.equal(refused.status, 2)
  assert.match(refused.stderr, /unknown group in --groups: theme_lba/)
  assert.deepEqual(unknown.commands(), [])

  const idle = createHarness(t)
  const quiet = idle.runPreflight(["--base", remoteOid, "--final"], { PREFLIGHT_REMOTE_SCOPE: "none" })
  assert.equal(quiet.status, 0, quiet.stderr)
  assert.match(quiet.stdout, /nothing to check/)
  assert.deepEqual(idle.commands(), [])
})

test("listing without a change-set still prints the group plan (the nightly shape)", (t) => {
  // A scheduled consolidated-validation run has base == head, so the
  // diff is empty by construction; the workflow plan step reads the
  // group universe from the --list output and applies its own (nightly)
  // selection. The listing must therefore print the plan - every group,
  // nothing selected - instead of the "nothing to check" early return.
  const harness = createHarness(t)
  const result = harness.runPreflight(["--base", remoteOid, "--final", "--list"], {
    PREFLIGHT_REMOTE_SCOPE: "none"
  })
  assert.equal(result.status, 0, result.stderr)
  assert.doesNotMatch(result.stdout, /nothing to check/)
  const groupsLine = result.stdout.match(/^preflight: groups: (.*)$/mu)?.[1] ?? ""
  for (const group of ["deepwell", "wws", "framerail", "locales", "workflow", "theme_lab", "formal", "compat", "verification"]) {
    assert.ok(groupsLine.includes(`${group}=false`), `${group} missing or selected in: ${groupsLine}`)
  }
  assert.doesNotMatch(result.stdout, /would run:/)
  assert.deepEqual(harness.commands(), [])

  // The gate shape is unchanged: without --list the same empty
  // change-set still ends at "nothing to check" and runs nothing.
  const gated = createHarness(t)
  const quiet = gated.runPreflight(["--base", remoteOid, "--final"], { PREFLIGHT_REMOTE_SCOPE: "none" })
  assert.equal(quiet.status, 0, quiet.stderr)
  assert.match(quiet.stdout, /nothing to check/)
  assert.deepEqual(gated.commands(), [])
})

test("missing pnpm node_modules markers trigger ensure-pnpm-dependencies before test steps", (t) => {
  const emptyMarkers = mkdtempSync(path.join(tmpdir(), "wikijump-preflight-empty-markers-"))
  t.after(() => rmSync(emptyMarkers, { recursive: true, force: true }))

  const harness = createHarness(t)
  const result = harness.runPreflight(["--base", remoteOid, "--final", "--groups", "verification,theme_lab"], {
    PREFLIGHT_REMOTE_SCOPE: "none",
    PREFLIGHT_PNPM_MARKER_ROOT: emptyMarkers
  })
  assert.equal(result.status, 0, result.stderr)
  const cmds = harness.commands()
  const ensureTheme = cmds.indexOf(
    "node install/local/wikidot-verification/scripts/ensure-pnpm-dependencies.mjs --dir framerail --require-path node_modules/@playwright/test/package.json"
  )
  const runTheme = cmds.findIndex((cmd) => cmd.includes("install/local/theme-lab test"))
  const ensureVerif = cmds.indexOf(
    "node install/local/wikidot-verification/scripts/ensure-pnpm-dependencies.mjs --dir install/local/wikidot-verification --require-path node_modules/pg/package.json"
  )
  const runVerif = cmds.indexOf("pnpm --dir install/local/wikidot-verification test")
  assert.ok(ensureTheme >= 0 && runTheme > ensureTheme, cmds.join("\n"))
  assert.ok(ensureVerif >= 0 && runVerif > ensureVerif, cmds.join("\n"))
})
test("wws nextest retries once unloaded on TIMEOUT-only failure and fails closed on functional FAIL", (t) => {
  const timeoutRetry = createHarness(t)
  const timeoutDir = mkdtempSync(path.join(tmpdir(), "wikijump-wws-timeout-"))
  const timeoutCountFile = path.join(timeoutDir, "count")
  writeFileSync(timeoutCountFile, "0")
  t.after(() => rmSync(timeoutDir, { recursive: true, force: true }))
  writeExecutable(path.join(timeoutDir, "cargo"), `#!/usr/bin/env bash
set -euo pipefail
printf '%s\\n' "cargo$(printf ' %s' "$@")" >> "$PREFLIGHT_COMMAND_LOG"
if [[ "$*" == *"nextest run"* ]]; then
  n=$(cat "${timeoutCountFile}")
  n=$((n + 1))
  printf '%s' "$n" > "${timeoutCountFile}"
  if [[ "$n" -eq 1 ]]; then
    printf '%s\\n' "        PASS [   0.100s] wws::lib ok_case"
    printf '%s\\n' "     TIMEOUT [  15.002s] wws::integration slow_case"
    printf '%s\\n' "     Summary [  15.102s] 2 tests run: 1 passed, 1 timed out"
    exit 100
  fi
  printf '%s\\n' "        PASS [   1.200s] wws::integration slow_case"
  printf '%s\\n' "     Summary [   1.200s] 1 test run: 1 passed"
fi
`)
  const retryPass = timeoutRetry.runPreflight(["--base", remoteOid, "--final", "--groups", "wws"], {
    PATH: `${timeoutDir}:${timeoutRetry.bin}:${process.env.PATH}`
  })
  assert.equal(retryPass.status, 0, retryPass.stdout + retryPass.stderr)
  assert.match(retryPass.stdout, /TIMEOUT-only failure; running one unloaded retry/u)
  assert.deepEqual(
    timeoutRetry.commands().filter((cmd) => cmd.startsWith("cargo nextest run")),
    [
      "cargo nextest run --manifest-path wws/Cargo.toml --locked --all-features --profile preflight --no-fail-fast --test-threads 1",
      "cargo nextest run --manifest-path wws/Cargo.toml --locked --all-features --profile preflight --no-fail-fast --test-threads 1 --no-tests fail -E (binary_id(=wws::integration) & test(=slow_case))"
    ]
  )

  const functionalFail = createHarness(t)
  const failDir = mkdtempSync(path.join(tmpdir(), "wikijump-wws-fail-"))
  t.after(() => rmSync(failDir, { recursive: true, force: true }))
  writeExecutable(path.join(failDir, "cargo"), `#!/usr/bin/env bash
set -euo pipefail
printf '%s\\n' "cargo$(printf ' %s' "$@")" >> "$PREFLIGHT_COMMAND_LOG"
if [[ "$*" == *"nextest run"* ]]; then
  printf '%s\\n' "     TIMEOUT [  15.002s] wws::integration slow_case"
  printf '%s\\n' "        FAIL [   0.042s] wws::lib broken_case"
  printf '%s\\n' "     Summary [  15.044s] 2 tests run: 0 passed, 1 failed, 1 timed out"
  exit 100
fi
`)
  const failResult = functionalFail.runPreflight(["--base", remoteOid, "--final", "--groups", "wws"], {
    PATH: `${failDir}:${functionalFail.bin}:${process.env.PATH}`
  })
  assert.equal(failResult.status, 1, failResult.stdout + failResult.stderr)
  assert.doesNotMatch(failResult.stdout, /running one unloaded retry/u)
  assert.deepEqual(
    functionalFail.commands().filter((cmd) => cmd.startsWith("cargo nextest run")),
    [
      "cargo nextest run --manifest-path wws/Cargo.toml --locked --all-features --profile preflight --no-fail-fast --test-threads 1"
    ]
  )
})

test("Standing checks fall back when the first Python lacks PyYAML", (t) => {
  const harness = createHarness(t)
  const first = path.join(harness.bin, "shadow")
  mkdirSync(first)
  writeExecutable(path.join(first, "python3"), `#!/bin/sh\nif [ "$1" = "-c" ]; then exit 1; fi\nexec "${harness.bin}/python3" "$@"\n`)
  const result = harness.runPreflight(["--base", remoteOid, "--final", "--groups", "verification"], {
    PATH: `${first}:${harness.bin}:${process.env.PATH}`
  })
  assert.equal(result.status, 0, result.stderr)
  assert.ok(result.stdout.includes(`Standing tests use ${harness.bin}/python3`))
  assert.ok(harness.commands().some((line) => line.includes("discover -s install/standing/tests")))
})
