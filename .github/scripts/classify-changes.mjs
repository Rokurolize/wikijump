import { readFileSync } from "node:fs"
import { pathToFileURL } from "node:url"

export const GROUPS = ["deepwell", "wws", "framerail", "locales", "workflow", "theme_lab", "formal", "compat"]

/// Files outside `.github/` that workflow policy tests make assertions
/// about. Keep in step with their `read(...)` calls.
const WORKFLOW_POLICY_SUBJECTS = new Set([
  "deepwell/Cargo.toml",
  "framerail/package.json",
  "framerail/playwright.config.ts",
  "scripts/check-agent-text.mjs",
  "scripts/retrigger-pr-checks.mjs",
  "install/local/formal/checks.json",
  "install/local/formal/select-checks.mjs",
  "install/local/formal/run-selected.mjs",
  "install/local/wikidot-verification/compat-checks.json",
  "install/local/wikidot-verification/select-compat-checks.mjs",
  "install/local/wikidot-verification/run-compat-checks.mjs",
])

// All services in these reviewed local Compose manifests are supplied by the
// Deepwell, Framerail and WWS runtimes. Their dependencies (Postgres, object
// storage, cache and Caddy) affect those runtimes and their local security
// checks, but do not provide Theme Lab or Fluent locale inputs. Unknown
// Compose filenames still take the fail-closed selectAll path.
const LOCAL_COMPOSE_RUNTIME_FILES = new Set([
  "install/local/docker-compose.yaml",
  "install/local/docker-compose.dev.yaml",
  "install/local/docker-compose.postgres-perf.yaml",
])

// The local Caddy edge serves the Deepwell-generated routes in front of the
// same Deepwell, Framerail and WWS runtimes, so it takes the same checks as
// the Compose manifests that start it.
const LOCAL_CADDY_RUNTIME_PREFIX = "install/local/caddy/"

const selectAll = (selected) => {
  for (const group of GROUPS) selected[group] = true
  selected.verification = true
}

const selectWorkflow = (selected) => {
  selected.workflow = true
}

const metadataOnly = (file) =>
  file.startsWith("docs/") ||
  [
    "AGENTS.md",
    "CLAUDE.md",
    "CODEOWNERS",
    "LICENSE.md",
    "README.md",
    "SECURITY.md",
    "install/local/README.md"
  ].includes(file)

const formalManifest = JSON.parse(readFileSync(new URL("../../install/local/formal/checks.json", import.meta.url), "utf8"))
const formalProductPaths = new Map()
const formalSkillPaths = new Set()
for (const check of formalManifest.checks) {
  for (const path of check.paths ?? []) {
    if (!formalProductPaths.has(path)) formalProductPaths.set(path, [])
    formalProductPaths.get(path).push(check.id)
  }
  if (check.skill) formalSkillPaths.add(check.skill)
}

const compatManifest = JSON.parse(readFileSync(new URL("../../install/local/wikidot-verification/compat-checks.json", import.meta.url), "utf8"))
const compatPrefixes = compatManifest.checks.flatMap((check) => check.prefixes)

const verificationInput = (file) =>
  file.startsWith("install/local/wikidot-verification/") ||
  file.startsWith("install/standing/") ||
  file === "install/local/.env.example" ||
  file === "install/local/deploy.py" ||
  file === "install/local/deepwell_hot_reload.py" ||
  file.startsWith("install/local/tests/") ||
  file === ".github/workflows/wikidot-verification.yaml"

const verificationOnly = (file) =>
  verificationInput(file) && file !== ".github/workflows/wikidot-verification.yaml"

export function classifyChanges(paths, all = false) {
  const selected = {
    ...Object.fromEntries(GROUPS.map((group) => [group, false])),
    verification: false
  }

  if (all) {
    selectAll(selected)
    return selected
  }

  for (const file of paths) {
    if (!file) continue

    if (verificationInput(file)) selected.verification = true
    if (formalProductPaths.has(file)) selected.formal = true
    if (compatPrefixes.some((prefix) => file.startsWith(prefix)) || [
      "install/local/wikidot-verification/compat-checks.json",
      "install/local/wikidot-verification/select-compat-checks.mjs",
      "install/local/wikidot-verification/run-compat-checks.mjs",
    ].includes(file)) selected.compat = true

    if (file.startsWith("install/local/formal/") || formalSkillPaths.has(file)) {
      selected.formal = true
      selected.workflow = true
      continue
    }

    if (
      file === ".github/scripts/classify-changes.mjs" ||
      file === ".github/tests/ci-gate-workflow.test.mjs" ||
      file === "scripts/preflight.sh" ||
      file === "scripts/check-agent-text.mjs" ||
      file === "scripts/retrigger-pr-checks.mjs"
    ) {
      selectWorkflow(selected)
      continue
    }

    if ([
      "install/local/wikidot-verification/compat-checks.json",
      "install/local/wikidot-verification/select-compat-checks.mjs",
      "install/local/wikidot-verification/run-compat-checks.mjs",
    ].includes(file)) selected.workflow = true

    if (file.startsWith("docs/wikidot-specifications/")) selected.workflow = true

    if (metadataOnly(file) || verificationOnly(file)) continue

    if (LOCAL_COMPOSE_RUNTIME_FILES.has(file) || file.startsWith(LOCAL_CADDY_RUNTIME_PREFIX)) {
      for (const group of ["deepwell", "wws", "framerail"]) selected[group] = true
      selected.workflow = true
      selected.verification = true
      continue
    }

    let matched = false

    if (file.startsWith("install/local/theme-lab/")) {
      selected.theme_lab = true
      matched = true
    }

    if (file.startsWith(".github/")) {
      selected.workflow = true
      matched = true
    }
    // The workflow policy tests assert about these files, so a change to one
    // has to run them. Without this the guard reads files whose changes cannot
    // trigger it, and a violation lands on develop and surfaces on some later
    // unrelated PR instead.
    if (WORKFLOW_POLICY_SUBJECTS.has(file)) {
      selected.workflow = true
    }
    if (file === ".github/workflows/full-ci.yaml") {
      selected.framerail = true
    }

    if (file === "rust-toolchain.toml") {
      selected.deepwell = true
      selected.wws = true
      selected.locales = true
      matched = true
    }
    for (const group of ["deepwell", "wws", "framerail", "locales"]) {
      if (file.startsWith(`${group}/`)) {
        selected[group] = true
        matched = true
      }
    }
    for (const group of ["deepwell", "wws", "framerail"]) {
      if (new RegExp(`^install/(?:local|dev|prod)/${group}/`, "u").test(file)) {
        selected[group] = true
        matched = true
      }
    }

    if (!matched) selectAll(selected)
  }

  return selected
}

function emitOutputs(selected) {
  for (const group of GROUPS) console.log(`${group}=${selected[group]}`)
  console.log(`verification=${selected.verification}`)
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const all = process.argv.includes("--all")
  const paths = all ? [] : readFileSync(0, "utf8").split("\0")
  emitOutputs(classifyChanges(paths, all))
}
