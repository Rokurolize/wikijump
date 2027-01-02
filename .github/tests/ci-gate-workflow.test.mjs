import assert from "node:assert/strict"
import { readFileSync, readdirSync } from "node:fs"
import path from "node:path"
import test from "node:test"
import { fileURLToPath } from "node:url"

import { classifyChanges, GROUPS } from "../scripts/classify-changes.mjs"

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..")
const read = (file) => readFileSync(path.join(root, file), "utf8")
const workflow = (name) => read(`.github/workflows/${name}`)
const triggerBlock = (source) =>
  source.slice(source.indexOf("on:\n"), source.indexOf("\npermissions:"))

const validationWorkflows = [
  "full-ci.yaml",
  "wikidot-verification.yaml"
]

const forbiddenCiCommands = [
  /node\s+--test/u,
  /(?:pnpm|npm|yarn)\s+[^\n]*\btest(?::[\w-]+)?\b/u,
  /\bcargo\s+test\b/u,
  /\bcargo\s+clippy\b/u,
  /\bcargo\s+fmt\b/u,
  /\bpytest\b/u,
  /\bplaywright\b[^\n]*(?:test|install)/u,
  /\bactionlint\b/u,
  /(?:pnpm|npm|yarn)\s+[^\n]*\binstall\b/u,
  /\bdocker\s+build\b/u,
  /\bpnpm\s+[^\n]*\blint\b/u
]

test("targeted PR checks are the merge signal; the full suite is informational", () => {
  // The PR workflow runs fast path-scoped targeted checks only.
  const prChecks = workflow("pr-checks.yml")
  const prTrigger = triggerBlock(prChecks)
  assert.match(prTrigger, /pull_request:/u)
  assert.doesNotMatch(prTrigger, /schedule:|merge_group:|push:/u)
  assert.match(prChecks, /cargo test/u)
  assert.match(prChecks, /test:unit/u)
  assert.doesNotMatch(prChecks, /preflight\.sh/u)

  // The full consolidated suite runs nightly and on dispatch only,
  // never on pull requests.
  const full = workflow("consolidated-validation.yml")
  const fullTrigger = triggerBlock(full)
  assert.match(fullTrigger, /workflow_dispatch:/u)
  assert.match(fullTrigger, /schedule:/u)
  assert.doesNotMatch(fullTrigger, /pull_request:|merge_group:|push:/u)
  assert.match(full, /preflight\.sh[^\n]*--final/u)
  assert.doesNotMatch(full, /(?:wikidot\.com|wdfiles)/iu)

  // The retired gate name stays retired.
  const names = readdirSync(path.join(root, ".github/workflows"))
  assert.equal(names.includes("ci-gate.yaml"), false)
  // The manual-only policy stubs keep their triggers.
  for (const name of validationWorkflows) {
    const stubTrigger = triggerBlock(workflow(name))
    assert.doesNotMatch(stubTrigger, /pull_request:|merge_group:|push:/u, name)
  }
})
test("PR checks read the develop compile cache while the warmer writes the matching shape", () => {
  const prChecks = workflow("pr-checks.yml")
  assert.match(prChecks, /SCCACHE_GHA_RW_MODE: READ_ONLY/u)

  const warmer = workflow("pr-check-compile-cache.yml")
  const trigger = triggerBlock(warmer)
  assert.match(trigger, /push:/u)
  assert.match(trigger, /- develop/u)
  assert.match(trigger, /workflow_dispatch:/u)
  assert.doesNotMatch(trigger, /pull_request:|merge_group:|schedule:/u)
  assert.match(trigger, /deepwell\/Cargo\.toml/u)
  assert.match(trigger, /deepwell\/Cargo\.lock/u)
  assert.match(trigger, /rust-toolchain\.toml/u)
  assert.doesNotMatch(trigger, /\.github\/workflows\/codecov\.yml/u)
  assert.match(warmer, /^\s*cargo check --manifest-path deepwell\/Cargo\.toml -p deepwell --bins --locked --profile ci$/mu)
  assert.match(warmer, /cargo test --manifest-path deepwell\/Cargo\.toml --workspace --lib --locked --profile ci --no-run/u)
  assert.match(warmer, /cargo clippy --manifest-path deepwell\/Cargo\.toml --workspace --tests --locked --profile ci --no-deps -- -D warnings/u)
  assert.doesNotMatch(warmer, /path: wikijump/u)
  assert.doesNotMatch(warmer, /SCCACHE_GHA_RW_MODE/u)

  // Deepwell CI deps cache (proc-macros, build scripts, third-party deps) is
  // restored read-only in PR checks and populated by the develop warmer.
  assert.match(prChecks, /actions\/cache\/restore@[0-9a-f]{40}/u)
  assert.match(prChecks, /deepwell-ci-deps-\$\{\{ runner\.os \}\}-\$\{\{ hashFiles\('deepwell\/Cargo\.lock', 'rust-toolchain\.toml'\) \}\}/u)
  assert.match(prChecks, /^\s+target\/ci\/\.fingerprint\n\s+target\/ci\/build\n\s+target\/ci\/deps$/mu)
  assert.doesNotMatch(prChecks, /deepwell\/target\/ci\//u)
  assert.match(warmer, /actions\/cache\/save@[0-9a-f]{40}/u)
  assert.match(warmer, /deepwell-ci-deps-\$\{\{ runner\.os \}\}-\$\{\{ hashFiles\('deepwell\/Cargo\.lock', 'rust-toolchain\.toml'\) \}\}/u)
  assert.match(warmer, /^\s+target\/ci\/\.fingerprint\n\s+target\/ci\/build\n\s+target\/ci\/deps$/mu)
  assert.match(warmer, /target\/ci\/deps\/deepwell_ftml_wasm-\*/u)
  assert.doesNotMatch(warmer, /deepwell\/target\/ci\//u)

  // Framerail lint and unit tests run in parallel jobs; the lint tools
  // carry content-hashed caches restored from the Actions cache, and the
  // unit job relies on test:unit's own svelte-kit sync instead of
  // repeating the lint job's.
  assert.match(prChecks, /^\s{2}framerail-lint:\n\s{4}name: Framerail lint/mu)
  assert.match(prChecks, /^\s{2}framerail-unit:\n\s{4}name: Framerail unit tests/mu)
  assert.match(prChecks, /eslint --cache --cache-strategy content/u)
  assert.match(prChecks, /prettier --cache --cache-strategy content/u)
  assert.match(prChecks, /svelte-check --tsconfig \.\/tsconfig\.json --incremental/u)
  assert.match(prChecks, /FRAMERAIL_TEST_CONCURRENCY: "4"/u)
  assert.doesNotMatch(prChecks, /Framerail lint and unit tests/u)
  assert.equal((prChecks.match(/svelte-kit sync/gu) ?? []).length, 1)
})

test("coverage classification fetches PR history only as far as merge-base resolution needs", () => {
  const classifier = workflow("coverage-classifier.yml")
  assert.match(classifier, /path: head\n\s+fetch-depth: 1/u)
  assert.match(classifier, /git -C head fetch --no-tags --depth=100 origin "\$BASE_SHA" "\$HEAD_SHA"/u)
  assert.match(classifier, /git -C head fetch --no-tags --deepen="\$deepen" origin "\$BASE_SHA" "\$HEAD_SHA"/u)
  assert.match(classifier, /git -C head fetch --no-tags --unshallow origin/u)
  assert.doesNotMatch(classifier, /fetch-depth: 0/u)
})

test("Deepwell validation selects the workspace including the shell and derive packages", () => {
  const manifest = read("deepwell/Cargo.toml")
  assert.match(manifest, /\[workspace\]\nmembers = \["\.", "shell", "relation-impl-derive", "ftml-wasm", "deepwell-render", "deepwell-models"\]/u)
  const manifestChange = classifyChanges(["deepwell/Cargo.toml"])
  assert.equal(manifestChange.deepwell, true)
  assert.equal(manifestChange.workflow, true)

  const prChecks = workflow("pr-checks.yml")
  assert.match(prChecks, /deepwell\/Cargo\.toml\)\s*deepwell=1;\s*policy=1 ;;/u)
  const plainBinCheck = /^\s*cargo check --manifest-path deepwell\/Cargo\.toml -p deepwell --bins --locked --profile ci$/mu
  assert.match(prChecks, /\.github\/scripts\/deepwell-pr-check\.sh\) deepwell=1; policy=1 ;;/u)
  assert.match(prChecks, /if: needs\.paths\.outputs\.deepwell == '1'\s+strategy:\s+fail-fast: false\s+matrix:\s+check: \[static, tests\]/u)
  assert.match(prChecks, /CHECK: \$\{\{ matrix\.check \}\}\s+run: bash \.github\/scripts\/deepwell-pr-check\.sh "\$CHECK"/u)
  assert.match(prChecks, /name: Targeted checks\s+needs: \[paths, deepwell\]\s+if: always\(\)/u)
  assert.match(prChecks, /test "\$PATHS_RESULT" = success/u)
  assert.match(prChecks, /case "\$DEEPWELL_SELECTED\/\$DEEPWELL_RESULT" in\s+0\/skipped\|1\/success\) exit 0 ;;\s+\*\) exit 1 ;;/u)

  const script = read(".github/scripts/deepwell-pr-check.sh")
  const staticChecks = script.match(/\n  static\)\n([\s\S]*?)\n    ;;/u)?.[1] ?? ""
  const tests = script.match(/\n  tests\)\n([\s\S]*?)\n    ;;/u)?.[1] ?? ""
  assert.match(staticChecks, /cargo fmt --manifest-path deepwell\/Cargo\.toml --all --check/u)
  assert.match(staticChecks, plainBinCheck)
  assert.match(staticChecks, /cargo clippy --manifest-path deepwell\/Cargo\.toml --workspace --tests --locked --profile ci --no-deps -- -D warnings/u)
  assert.match(tests, /cargo test --manifest-path deepwell\/Cargo\.toml --workspace --lib --locked --profile ci/u)
  assert.match(tests, /cargo test --manifest-path deepwell\/Cargo\.toml -p deepwell --test page_endpoints --features watch --locked --profile ci/u)

  const warmer = workflow("pr-check-compile-cache.yml")
  assert.match(warmer, /"deepwell\/\*\*\/Cargo\.toml"/u)
  assert.match(warmer, plainBinCheck)
  assert.ok(
    warmer.search(plainBinCheck) < warmer.indexOf("cargo test --manifest-path deepwell/Cargo.toml --workspace --lib --locked --profile ci --no-run"),
    "warmer runs plain deepwell binary check before cargo test --no-run"
  )
})

test("Browser CI is manual-only and runs no browser validation", () => {
  const source = workflow("full-ci.yaml")
  const trigger = triggerBlock(source)

  assert.match(trigger, /^\s*workflow_dispatch:\s*$/mu)
  assert.doesNotMatch(trigger, /pull_request:|push:|merge_group:/u)
  assert.match(source, /Browser tests are intentionally disabled in GitHub Actions/u)
  assert.doesNotMatch(source, /^\s*uses:/mu)
})

test("Wikidot verification is manual-only and runs no verification", () => {
  const source = workflow("wikidot-verification.yaml")
  const trigger = triggerBlock(source)

  assert.match(trigger, /^\s*workflow_dispatch:\s*$/mu)
  assert.doesNotMatch(trigger, /pull_request:|push:|merge_group:/u)
  assert.match(source, /persistent identity-bound response cache/u)
  assert.match(source, /cache hit must perform zero external requests/u)
  assert.doesNotMatch(source, /^\s*uses:/mu)
})

test("GitHub validation workflows execute no tests, installs, lint, builds, or compatibility acquisition", () => {
  for (const name of validationWorkflows) {
    const source = workflow(name)
    for (const pattern of forbiddenCiCommands) {
      assert.doesNotMatch(source, pattern, `${name}: ${pattern}`)
    }
    assert.doesNotMatch(
      source,
      /(?:candidate-cases|live-reference|sandbox-oracle|WIKIDOT_USERNAME|WIKIDOT_PASSWORD|wikidot\.com|wdfiles)/iu,
      `${name}: external compatibility acquisition`
    )
  }
})

test("local classifier still selects complete component validation", () => {
  assert.equal(classifyChanges(["deepwell/Cargo.lock"]).deepwell, true)
  assert.equal(classifyChanges(["wws/Cargo.lock"]).wws, true)
  assert.equal(classifyChanges(["locales/validator/Cargo.lock"]).locales, true)
  assert.equal(classifyChanges(["framerail/pnpm-lock.yaml"]).framerail, true)
  assert.equal(classifyChanges(["install/prod/deepwell/config.toml"]).deepwell, true)

  const toolchain = classifyChanges(["rust-toolchain.toml"])
  assert.equal(toolchain.deepwell, true)
  assert.equal(toolchain.wws, true)
  assert.equal(toolchain.locales, true)
})

test("known local Compose runtime definitions trigger runtime, workflow and verification checks", () => {
  // These compose files instantiate local runtime services, not Theme Lab or
  // locales. Check their service inventories so adding a new kind of service
  // cannot silently inherit this reduced classification.
  const known = new Map([
    ["install/local/docker-compose.yaml", ["database", "files", "cache", "deepwell", "framerail", "wws", "caddy"]],
    ["install/local/docker-compose.dev.yaml", ["deepwell", "framerail", "wws"]],
    ["install/local/docker-compose.postgres-perf.yaml", ["database"]],
  ])
  for (const [file, services] of known) {
    const source = read(file)
    const serviceSection = source.split(/^(?:networks|volumes):\s*$/mu, 1)[0]
    assert.deepEqual(
      [...serviceSection.matchAll(/^  ([\w-]+):\s*$/gmu)].map((match) => match[1]),
      services,
      `${file}: compose service inventory changed; revisit validation ownership`
    )
    const selected = classifyChanges([file])
    for (const group of ["deepwell", "wws", "framerail", "workflow", "verification"]) {
      assert.equal(selected[group], true, `${file}: ${group}`)
    }
    for (const group of ["locales", "theme_lab"]) {
      assert.equal(selected[group], false, `${file}: no ${group} input`)
    }
  }
  for (const file of [
    "install/local/caddy/request.json",
    "install/local/caddy/health-check.sh",
    "install/local/caddy/Caddyfile",
  ]) {
    const selected = classifyChanges([file])
    for (const group of ["deepwell", "wws", "framerail", "workflow", "verification"]) {
      assert.equal(selected[group], true, `${file}: ${group}`)
    }
    for (const group of ["locales", "theme_lab"]) {
      assert.equal(selected[group], false, `${file}: no ${group} input`)
    }
  }
  const unknown = classifyChanges(["install/local/docker-compose.new-service.yaml"])
  for (const group of [...GROUPS, "verification"]) {
    assert.equal(unknown[group], true, `unknown compose: ${group}`)
  }

  // A promotion that changes local publish security, Framerail CSP, and
  // locale messages still checks every affected group. Unrelated historical
  // Theme Lab evidence is outside those change inputs.
  const promotion = classifyChanges([
    "install/local/docker-compose.yaml",
    ".github/tests/local-publish-loopback.test.mjs",
    "framerail/sveltekit-options.ts",
    "framerail/tests/wikidot-csp-config.test.js",
    "locales/fluent/wiki-page/zh_Hans.ftl",
  ])
  for (const group of ["deepwell", "wws", "framerail", "locales", "workflow", "verification"]) {
    assert.equal(promotion[group], true, `promotion: ${group}`)
  }
  assert.equal(promotion.theme_lab, false, "unrelated Theme Lab inputs are not part of this promotion")
})

test("formal ownership is path-selected without losing component validation", () => {
  const page = classifyChanges(["deepwell/src/services/page/service.rs"])
  assert.equal(page.deepwell, true)
  assert.equal(page.formal, true)

  const formalOnly = classifyChanges(["install/local/formal/page-lifecycle/extract.py"])
  assert.equal(formalOnly.formal, true)
  assert.equal(formalOnly.workflow, true)
  for (const group of ["deepwell", "wws", "framerail", "locales", "theme_lab"]) {
    assert.equal(formalOnly[group], false, group)
  }

  const infrastructure = classifyChanges(["install/local/formal/checks.json"])
  assert.equal(infrastructure.formal, true)
  assert.equal(infrastructure.workflow, true)

  const skill = classifyChanges([".claude/skills/verify-page-lifecycle/SKILL.md"])
  assert.equal(skill.formal, true)
  assert.equal(skill.workflow, true)
  for (const group of ["deepwell", "wws", "framerail", "locales", "theme_lab"]) {
    assert.equal(skill[group], false, `skill ${group}`)
  }
})

test("consolidated validation carries the formal group through its plan", () => {
  const source = workflow("consolidated-validation.yml")
  assert.match(source, /deepwell,wws,framerail,locales,workflow,verification,formal/u)
  assert.match(source, /for g in deepwell wws framerail locales workflow theme_lab verification formal compat; do/u)
  assert.match(source, /name: Cache sqlx-cli and cargo-machete\n\s+id: cargo-tools-cache\n\s+uses: actions\/cache@[0-9a-f]{40}/u)
  assert.match(source, /~\/\.cargo\/bin\/sqlx/u)
  assert.match(source, /~\/\.cargo\/bin\/cargo-machete/u)
  assert.match(source, /~\/\.cargo\/bin\/cargo-nextest/u)
  assert.match(source, /~\/\.cache\/tlaplus/u)
  assert.match(source, /bubblewrap/u)
  assert.match(source, /apparmor_restrict_unprivileged_userns=0/u)
})

test("PR checks run formal model checks in a parallel job", () => {
  const source = workflow("pr-checks.yml")
  assert.match(source, /^\s{2}formal:\n\s{4}name: Formal model checks/mu)
  assert.match(source, /install\/local\/formal\/\*\) policy=1 ;;/u)
  const formalJobStart = source.indexOf("\n  formal:\n")
  const framerailJobStart = source.indexOf("\n  framerail-lint:\n")
  assert.ok(formalJobStart !== -1 && framerailJobStart > formalJobStart, "formal job precedes framerail jobs")
  const formalJob = source.slice(formalJobStart, framerailJobStart)
  assert.match(formalJob, /install\/local\/formal\/select-checks\.mjs --paths-file \/tmp\/pr-changed-files\.txt/u)
  assert.match(formalJob, /echo "formal=\$formal"/u)
  assert.match(formalJob, /install\/local\/formal\/run-selected\.mjs --paths-file \/tmp\/pr-changed-files\.txt/u)
  assert.match(formalJob, /bubblewrap/u)
  assert.match(formalJob, /apparmor_restrict_unprivileged_userns=0/u)
  assert.ok(formalJob.indexOf("name: Set up Node") < formalJob.indexOf("name: Plan formal checks"), "formal selection needs the pinned Node runtime")
})


test("compatibility ownership is path-selected without losing component validation", () => {
  const render = classifyChanges(["deepwell/src/services/render/html_text.rs"])
  assert.equal(render.deepwell, true)
  assert.equal(render.compat, true)

  const infrastructure = classifyChanges(["install/local/wikidot-verification/compat-checks.json"])
  assert.equal(infrastructure.compat, true)
  assert.equal(infrastructure.workflow, true)

  const browser = classifyChanges(["framerail/src/lib/css/components/page.css"])
  assert.equal(browser.framerail, true)
  assert.equal(browser.compat, true)
})

test("PR checks wire compatibility selection into the targeted gate", () => {
  const source = workflow("pr-checks.yml")
  assert.match(source, /install\/local\/wikidot-verification\/select-compat-checks\.mjs --paths-file \/tmp\/pr-changed-files\.txt/u)
  assert.match(source, /echo "compat=\$compat"/u)
  assert.match(source, /name: Compatibility checks/u)
  assert.match(source, /install\/local\/wikidot-verification\/run-compat-checks\.mjs --paths-file \/tmp\/pr-changed-files\.txt --mode checkpoint/u)
})

test("PR checks target local install tooling tests", () => {
  const source = workflow("pr-checks.yml")
  assert.match(source, /install\/local\/\.env\.example\|install\/local\/deploy\.py\|install\/local\/deepwell_hot_reload\.py\|install\/local\/tests\/\*\) install=1 ;;/u)
  assert.match(source, /echo "install=\$install"/u)
  assert.match(source, /name: Local install tooling tests\n\s+if: steps\.plan\.outputs\.install == '1'\n\s+run: python3 -m unittest discover -s install\/local\/tests -p 'test_\*\.py'/u)
})

test("verification-only targeted checks do not install the Rust toolchain", () => {
  const prChecks = workflow("pr-checks.yml")
  assert.match(prChecks, /echo "rust=\$\(\( wws \|\| locales \)\)"/u)
  assert.doesNotMatch(prChecks, /rust=\$\(\( deepwell \|\| wws \|\| locales \|\| verification \)\)/u)

  const verificationPackage = JSON.parse(read("install/local/wikidot-verification/package.json"))
  assert.equal(
    verificationPackage.scripts.test,
    "../../../scripts/run-test-no-external-network.sh node --test tests/*.test.mjs"
  )
})

test("PR checks run path-scoped Clippy while release boundaries keep full validation", () => {
  const prChecks = workflow("pr-checks.yml")
  assert.match(prChecks, /--component clippy,rustfmt,rust-src/u)
  assert.match(read(".github/scripts/deepwell-pr-check.sh"), /cargo clippy --manifest-path deepwell\/Cargo\.toml --workspace --tests --locked --profile ci --no-deps -- -D warnings/u)
  assert.match(prChecks, /cargo clippy --manifest-path wws\/Cargo\.toml --locked --tests --no-deps -- -D warnings/u)
  assert.match(prChecks, /cargo clippy --manifest-path locales\/validator\/Cargo\.toml --locked --tests --no-deps -- -A unused -D warnings/u)

  const warmer = workflow("pr-check-compile-cache.yml")
  assert.match(warmer, /--component clippy,rustfmt,rust-src,llvm-tools-preview/u)
  assert.match(warmer, /cargo clippy --manifest-path deepwell\/Cargo\.toml --workspace --tests --locked --profile ci --no-deps -- -D warnings/u)

  const pinBump = workflow("ftml-pin-bump-validation.yml")
  const pinTrigger = triggerBlock(pinBump)
  assert.match(pinTrigger, /pull_request:/u)
  assert.match(pinTrigger, /deepwell\/Cargo\.toml/u)
  assert.match(pinTrigger, /deepwell\/Cargo\.lock/u)
  assert.match(pinBump, /Detect an FTML pin change/u)
  assert.match(pinBump, /name = "ftml"/u)
  assert.match(pinBump, /head_rev=/u)
  assert.match(pinBump, /cargo clippy --all-targets -- -D warnings/u)
  assert.match(pinBump, /FTML Clippy at pinned revision/u)
  assert.match(pinBump, /cargo clippy --manifest-path deepwell\/Cargo\.toml --workspace --tests --locked --profile ci/u)

  const preflight = read("scripts/preflight.sh")
  assert.match(preflight, /deepwell clippy/u)
  assert.match(preflight, /wws clippy/u)
  assert.match(preflight, /locales clippy/u)

  const promote = read("install/standing/promote.py")
  assert.match(promote, /release-validation/u)
  assert.match(promote, /scripts\/preflight\.sh/u)
  assert.match(promote, /--final/u)

  const readme = workflow("README.md")
  assert.match(readme, /PR checks run path-scoped Clippy/u)
  assert.match(readme, /release boundaries/u)
})

test("local classifier keeps workflow and verification ownership", () => {
  for (const file of [
    ".github/workflows/README.md",
    ".github/workflows/codecov.yml",
    ".github/scripts/classify-changes.mjs",
    ".github/tests/ci-gate-workflow.test.mjs",
    "scripts/check-agent-text.mjs",
    "scripts/retrigger-pr-checks.mjs",
    "install/local/formal/checks.json",
    "install/local/formal/select-checks.mjs",
    "install/local/formal/run-selected.mjs"
  ]) {
    const selected = classifyChanges([file])
    assert.equal(selected.workflow, true, `${file}: workflow`)
  }

  const browser = classifyChanges([".github/workflows/full-ci.yaml"])
  assert.equal(browser.workflow, true)
  assert.equal(browser.framerail, true)

  const verification = classifyChanges([".github/workflows/wikidot-verification.yaml"])
  assert.equal(verification.workflow, true)
  assert.equal(verification.verification, true)

  const manual = classifyChanges([], true)
  for (const group of GROUPS) assert.equal(manual[group], true, group)
  assert.equal(manual.verification, true, "verification")
})

test("documentation stays cheap and unknown local-preflight paths fail closed", () => {
  const docs = classifyChanges([
    "README.md",
    "AGENTS.md",
    "docs/contributing.md",
    "install/local/README.md",
  ])
  for (const group of GROUPS) assert.equal(docs[group], false, group)

  for (const file of [
    "new-service/config.toml",
    "unexpected-root.json",
    "install/new-tier/config.toml",
    "scripts/data/wikidot-unknown-output.json"
  ]) {
    const selected = classifyChanges([file])
    for (const group of GROUPS) assert.equal(selected[group], true, `${file}: ${group}`)
    assert.equal(selected.verification, true, `${file}: verification`)
  }
})

test("verification inputs remain selected by the local preflight classifier", () => {
  for (const file of [
    "install/local/wikidot-verification/artifacts/example.json",
    "install/local/wikidot-verification/src/syntax-differential.mjs",
    "install/local/wikidot-verification/tests/syntax-differential.test.mjs",
    "install/standing/tests/test_promote.py",
    "install/local/.env.example",
    "install/local/deploy.py",
    "install/local/deepwell_hot_reload.py",
    "install/local/tests/test_deploy.py"
  ]) {
    const selected = classifyChanges([file])
    for (const group of GROUPS) {
      const expected = group === "compat" && /install\/local\/wikidot-verification\/(?:src|tests)\//u.test(file)
      assert.equal(selected[group], expected, `${file}: ${group}`)
    }
    assert.equal(selected.verification, true, `${file}: verification`)
  }
})

test("Framerail unit and browser scripts remain available for local validation", () => {
  const pkg = JSON.parse(read("framerail/package.json"))
  const playwright = read("framerail/playwright.config.ts")
  const unitRunner = read("scripts/run-framerail-unit-tests.sh")
  const unitRunnerScript = read("framerail/tests/unit-test-runner.ts")

  assert.equal(pkg.scripts["test:unit"], "../scripts/run-framerail-unit-tests.sh")
  assert.match(unitRunner, /run-test-no-external-network\.sh/u)
  assert.match(unitRunner, /svelte-kit sync/u)
  assert.match(unitRunner, /exec node tests\/unit-test-runner\.ts/u)
  assert.match(unitRunnerScript, /from "node:test"/u)
  assert.doesNotMatch(pkg.scripts["test:unit"], /\.spec\.(?:js|ts)/u)
  assert.equal(
    pkg.scripts.test,
    "../scripts/run-browser-test-no-external-network.sh node tests/playwright-runner.ts"
  )
  assert.doesNotMatch(pkg.scripts.test, /test:unit/u)
  assert.doesNotMatch(playwright, /\.test\.(?:js|ts)/u)
})

test("external actions in every remaining workflow are immutable pins", () => {
  const workflowRoot = path.join(root, ".github/workflows")
  for (const name of readdirSync(workflowRoot).filter((entry) => entry.endsWith(".yml") || entry.endsWith(".yaml"))) {
    const source = read(`.github/workflows/${name}`)
    for (const [, action] of source.matchAll(/^\s*uses:\s*([^\s#]+)(?:\s+#\s*\S+)?$/gmu)) {
      if (action.startsWith("./")) continue
      assert.match(action, /^[^@]+@[0-9a-f]{40}$/u, `${name}: ${action}`)
    }
  }
})

test("validation workflows contain no Wikidot or WDFiles origin literals", () => {
  for (const name of validationWorkflows) {
    assert.doesNotMatch(workflow(name), /(?:wikidot\.com|wdfiles)/iu, name)
  }
})

test("Theme Lab inputs select their own acceptance gates without selecting runtime components", () => {
  for (const file of ["install/local/theme-lab/src/verdict.mjs", "install/local/theme-lab/ports/adaptation-authority.json", "install/local/theme-lab/.gitattributes"]) {
    const selected = classifyChanges([file])
    assert.equal(selected.theme_lab, true, file)
    for (const group of ["deepwell", "wws", "framerail", "locales"]) assert.equal(selected[group], false, `${file}: ${group}`)
    assert.equal(selected.verification, false, file)
  }
  const mixed = classifyChanges(["install/local/theme-lab/src/verdict.mjs", "deepwell/shell/src/api.rs"])
  assert.equal(mixed.theme_lab, true)
  assert.equal(mixed.deepwell, true)
})


test("Deepwell production artifact prepay is present but cannot gate the PR", () => {
  const source = workflow("pr-checks.yml")
  assert.match(source, /Prepay the production Deepwell leaf artifact/u)
  assert.match(source, /continue-on-error: true/u)
  assert.match(source, /heavy-build\.sh/u)
  assert.match(source, /guard="\$HOME\/\.local\/state\/orchestrator\/tools\/heavy-build\.sh"/u)
  assert.match(source, /guard="\$HOME\/\.local\/state\/wikijump\/muse-bhl\/tools\/heavy-build\.sh"/u)
  assert.ok(
    source.indexOf("orchestrator/tools/heavy-build.sh") < source.indexOf("wikijump/muse-bhl/tools/heavy-build.sh"),
    "prepay checks orchestrator heavy-build guard before muse-bhl fallback"
  )
  assert.match(source, /--prepay-deepwell-artifact/u)
})

test("Codecov restores the warmed llvm-cov CI deps cache and produces both Deepwell lane populations on every event", () => {
  const warmer = workflow("pr-check-compile-cache.yml")
  assert.match(warmer, /--component clippy,rustfmt,rust-src,llvm-tools-preview/u)
  assert.match(warmer, /tool: cargo-llvm-cov/u)
  assert.match(warmer, /CARGO_TARGET_DIR: \$\{\{ github\.workspace \}\}\/target\/llvm-cov-target/u)
  assert.match(warmer, /cargo llvm-cov --manifest-path deepwell\/Cargo\.toml show-env --sh/u)
  assert.match(warmer, /cargo test --manifest-path deepwell\/Cargo\.toml -p deepwell-core -p deepwell-render --lib --locked --profile ci --no-run/u)
  assert.match(warmer, /deepwell-llvm-cov-ci-deps-\$\{\{ runner\.os \}\}-\$\{\{ hashFiles\('deepwell\/Cargo\.lock', 'rust-toolchain\.toml'\) \}\}/u)
  assert.match(warmer, /^\s+target\/llvm-cov-target\/ci\/\.fingerprint\n\s+target\/llvm-cov-target\/ci\/build\n\s+target\/llvm-cov-target\/ci\/deps$/mu)
  assert.match(warmer, /target\/llvm-cov-target\/ci\/deps\/deepwell_render-\*/u)
  assert.doesNotMatch(warmer, /deepwell\/target\/llvm-cov-target\/ci\//u)

  const codecov = workflow("codecov.yml")
  assert.match(codecov, /actions\/cache\/restore@[0-9a-f]{40}/u)
  assert.match(codecov, /deepwell-llvm-cov-ci-deps-\$\{\{ runner\.os \}\}-\$\{\{ hashFiles\('deepwell\/Cargo\.lock', 'rust-toolchain\.toml'\) \}\}/u)
  assert.match(codecov, /^\s+target\/llvm-cov-target\/ci\/\.fingerprint\n\s+target\/llvm-cov-target\/ci\/build\n\s+target\/llvm-cov-target\/ci\/deps$/mu)
  assert.doesNotMatch(codecov, /deepwell\/target\/llvm-cov-target\/ci\//u)
  assert.match(codecov, /deepwell-render-coverage:\n    needs: detect\n    if: needs\.detect\.outputs\.deepwell-render == 'true'/u)
  assert.match(codecov, /cargo llvm-cov --manifest-path deepwell\/Cargo\.toml -p deepwell-render --lib --locked --profile ci --features ftml\/test-support --cobertura --output-path deepwell\/cobertura-render\.xml/u)
  assert.match(codecov, /files: deepwell\/cobertura-render\.xml\n          flags: deepwell-render,patch-deepwell-render/u)
  assert.match(codecov, /files: framerail\/coverage\/lcov\.info\n          flags: framerail,patch-framerail/u)
  assert.match(codecov, /deepwell-core-coverage:\n    needs: detect\n    if: needs\.detect\.outputs\.deepwell-core == 'true'/u)
  assert.match(codecov, /cargo llvm-cov --manifest-path deepwell\/Cargo\.toml -p deepwell-core --lib --locked --profile ci --cobertura --output-path deepwell\/cobertura-core\.xml -- services::render::/u)
  assert.match(codecov, /files: deepwell\/cobertura-core\.xml\n          flags: deepwell-core/u)
  assert.match(codecov, /deepwell-core-unit-coverage:\n    needs: detect\n    if: needs\.detect\.outputs\.deepwell-core == 'true'/u)
  assert.match(codecov, /flags: deepwell-core-unit,patch-deepwell-core/u)
  assert.match(codecov, /deepwell-shell-unit-coverage:\n    needs: detect\n    if: needs\.detect\.outputs\.deepwell-shell == 'true'/u)
  assert.match(codecov, /cargo llvm-cov --manifest-path deepwell\/Cargo\.toml -p deepwell --lib --bins --test page_endpoints --features watch --locked --profile ci --cobertura --output-path deepwell\/cobertura-shell\.xml/u)
  assert.match(codecov, /files: deepwell\/cobertura-shell\.xml\n          flags: deepwell-shell-unit,patch-deepwell-shell/u)
  assert.match(codecov, /--lane deepwell-shell/u)
  assert.match(codecov, /deepwell-models-unit-coverage:\n    needs: detect\n    if: needs\.detect\.outputs\.deepwell-models == 'true'/u)
  assert.match(codecov, /cargo llvm-cov --manifest-path deepwell\/Cargo\.toml -p deepwell-models --lib --locked --profile ci --cobertura --output-path deepwell\/cobertura-models\.xml/u)
  assert.match(codecov, /files: deepwell\/cobertura-models\.xml\n          flags: deepwell-models-unit,patch-deepwell-models/u)
  assert.match(codecov, /--lane deepwell-models/u)
  assert.doesNotMatch(codecov, /if \[ "\$\{\{ github\.event_name \}\}" = "pull_request" \]; then/u)
  assert.doesNotMatch(codecov, /deepwell\/cobertura\.xml/u)
  assert.match(codecov, /wws-coverage:\n    needs: detect\n    if: needs\.detect\.outputs\.wws == 'true'/u)
  assert.match(codecov, /cargo llvm-cov --manifest-path wws\/Cargo\.toml --all-features --locked --cobertura --output-path wws\/cobertura\.xml/u)
  assert.match(codecov, /files: wws\/cobertura\.xml\n          flags: wws,patch-wws/u)

  const prTrigger = codecov.slice(codecov.indexOf("  pull_request:\n"), codecov.indexOf("  workflow_dispatch:"))
  assert.doesNotMatch(prTrigger, /paths:/u)
  assert.match(codecov, /git merge-base/u)
  assert.doesNotMatch(codecov, /gh api/u)
  const detectStart = codecov.indexOf('      - name: Detect changed coverage targets')
  const detectEnd = codecov.indexOf('      - name: Classify the no-op coverage decision', detectStart)
  const detect = codecov.slice(detectStart, detectEnd)
  const selftestStart = detect.indexOf('case "$file" in\n              .github/workflows/codecov.yml|codecov.yml)')
  assert.ok(selftestStart >= 0, "Codecov workflow and configuration changes must remain selftest inputs")
  assert.doesNotMatch(detect.slice(0, selftestStart), /\.github\/workflows\/codecov\.yml/u)
  assert.match(detect.slice(selftestStart), /\.github\/workflows\/codecov\.yml\|codecov\.yml\)\n\s+selftest=true/u)
  const noopStart = codecov.indexOf("      - name: Classify the no-op coverage decision")
  assert.ok(noopStart >= 0, "conditional no-op coverage steps are missing")
  const noop = codecov.slice(noopStart, codecov.indexOf("\n  framerail-coverage:", noopStart))
  assert.match(noop, /if: github\.event_name == 'pull_request' && steps\.changes\.outputs\.deepwell-render == 'false' && steps\.changes\.outputs\.deepwell-core == 'false' && steps\.changes\.outputs\.deepwell-shell == 'false' && steps\.changes\.outputs\.deepwell-models == 'false' && steps\.changes\.outputs\.framerail == 'false' && steps\.changes\.outputs\.wws == 'false'/u)
  assert.match(noop, /uses: codecov\/codecov-action@[0-9a-f]{40}/u)
  assert.match(noop, /run_command: empty-upload/u)
  assert.match(noop, /force: true/u)
  assert.match(noop, /coverage_receipt\.py --lane wikijump-noop/u)
  assert.match(noop, /uses: actions\/upload-artifact@[0-9a-f]{40}/u)
  assert.match(noop, /name: coverage-receipt-codecov-noop/u)
  assert.match(noop, /overwrite: true/u)
  assert.doesNotMatch(codecov, /^  codecov-noop:/mu)
  assert.doesNotMatch(noop, /TN:not-applicable/u)
  assert.doesNotMatch(noop, /files: \/tmp\/empty\.lcov/u)
  const codecovConfig = read("codecov.yml")
  const patchStart = codecovConfig.indexOf("    patch:\n")
  assert.ok(patchStart >= 0, "codecov patch status is missing")
  const patchBlock = codecovConfig.slice(patchStart, codecovConfig.indexOf("\nflags:\n", patchStart))
  assert.match(patchBlock, /target: 100%/u)
  assert.match(patchBlock, /if_not_found: success/u)
  assert.match(patchBlock, /flags:\n          - patch-deepwell-core\n          - patch-deepwell-render\n          - patch-framerail\n          - patch-wws\n          - patch-deepwell-shell\n          - patch-deepwell-models/u)
  assert.match(patchBlock, /paths:\n          - deepwell\/src\/\n          - deepwell\/deepwell-render\/src\/\n          - framerail\/src\//u)
  assert.match(patchBlock, /flag_coverage_not_uploaded_behavior: pass/u)
  const patchDeepwellCoreFlag = codecovConfig.slice(codecovConfig.indexOf("  patch-deepwell-core:\n"), codecovConfig.indexOf("  patch-deepwell-render:\n"))
  const patchDeepwellFlag = codecovConfig.slice(codecovConfig.indexOf("  patch-deepwell-render:\n"), codecovConfig.indexOf("  patch-framerail:\n"))
  const patchFramerailFlag = codecovConfig.slice(codecovConfig.indexOf("  patch-framerail:\n"), codecovConfig.indexOf("  patch-wws:\n"))
  const patchWwsFlag = codecovConfig.slice(codecovConfig.indexOf("  patch-wws:\n"), codecovConfig.indexOf("  patch-deepwell-shell:\n"))
  const patchDeepwellShellFlag = codecovConfig.slice(codecovConfig.indexOf("  patch-deepwell-shell:\n"), codecovConfig.indexOf("  patch-deepwell-models:\n"))
  const patchDeepwellModelsFlag = codecovConfig.slice(codecovConfig.indexOf("  patch-deepwell-models:\n"), codecovConfig.indexOf("\nignore:\n"))
  assert.match(patchDeepwellCoreFlag, /paths:\n      - deepwell\/src\/\n/u)
  assert.match(patchDeepwellFlag, /paths:\n      - deepwell\/deepwell-render\/src\/\n/u)
  assert.match(patchFramerailFlag, /paths:\n      - framerail\/src\/\n/u)
  assert.match(patchBlock, /          - wws\/src\/\n/u)
  assert.match(patchWwsFlag, /paths:\n      - wws\/src\/\n/u)
  assert.match(patchBlock, /          - deepwell\/shell\/src\/\n/u)
  assert.match(patchDeepwellShellFlag, /paths:\n      - deepwell\/shell\/src\/\n/u)
  assert.match(patchBlock, /          - deepwell\/deepwell-models\/src\/\n/u)
  assert.match(patchDeepwellModelsFlag, /paths:\n      - deepwell\/deepwell-models\/src\/\n/u)
  assert.match(codecovConfig, /ignore:\n  - framerail\/src\/\*\*\/\*\.stories\.ts\n  - deepwell\/shell\/src\/main\.rs/u)
})
