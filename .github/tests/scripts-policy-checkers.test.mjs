import assert from "node:assert/strict"
import { spawnSync } from "node:child_process"
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import os from "node:os"
import path from "node:path"
import test, { afterEach } from "node:test"
import { fileURLToPath, pathToFileURL } from "node:url"

import { loadIssuePolicy, validateIssuePolicy } from "../../scripts/check-issue-policy.mjs"
import { auditRegexSource } from "../../scripts/check-regex-standards.mjs"
import { auditUiLocalization } from "../../scripts/check-ui-localization.mjs"
import { validateSpecificationCorpus } from "../../scripts/check-wikidot-spec-corpus.mjs"

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..")
const temporaryDirectories = []

afterEach(() => {
  for (const directory of temporaryDirectories.splice(0)) rmSync(directory, { recursive: true, force: true })
})

function temporaryDirectory(prefix = "wikijump-script-checkers-") {
  const directory = mkdtempSync(path.join(os.tmpdir(), prefix))
  temporaryDirectories.push(directory)
  return directory
}

function writeFixture(root, relativePath, content = "fixture") {
  const fullPath = path.join(root, relativePath)
  mkdirSync(path.dirname(fullPath), { recursive: true })
  writeFileSync(fullPath, content)
}

function writeJson(root, relativePath, value) {
  writeFixture(root, relativePath, `${JSON.stringify(value, null, 2)}\n`)
}

function readJson(root, relativePath) {
  return JSON.parse(readFileSync(path.join(root, relativePath), "utf8"))
}

function updateJson(root, relativePath, mutate) {
  const value = readJson(root, relativePath)
  mutate(value)
  writeJson(root, relativePath, value)
}

function copyScript(root, scriptName) {
  const scriptPath = path.join(root, "scripts", scriptName)
  mkdirSync(path.dirname(scriptPath), { recursive: true })
  copyFileSync(path.join(repoRoot, "scripts", scriptName), scriptPath)
  return scriptPath
}

function runScript(scriptPath, args = []) {
  return spawnSync(process.execPath, [scriptPath, ...args], { encoding: "utf8" })
}

const specPrefix = "docs/wikidot-specifications/"
const corpusPrefix = "~/src/Rokurolize/scp-wiki-translation/corpus/www/pages/"
const defaultHash = "a".repeat(64)
const templateByCategory = new Map([
  ["wiki-syntax", "wikidot-syntax"],
  ["data-forms", "data-forms"],
  ["module", "wikidot-module"],
  ["api", "wikidot-api"],
  ["platform", "wikidot-platform"],
  ["site-structure", "wikidot-site-structure"],
  ["layout", "wikidot-layout"]
])

function corpusSourcePath(id) {
  return `${corpusPrefix}${id}/source.wikidot.txt`
}

function catalogFeatureFixture(entry) {
  return {
    id: entry.id,
    category: entry.category,
    specification: `conformance/${entry.artifact}#${entry.id}`,
    live_observation_ids: ["live-1"],
    sources: [
      {
        path: corpusSourcePath(entry.id),
        start_line: 1,
        end_line: 2,
        role: "canonical",
        source_sha256: defaultHash
      }
    ]
  }
}

function artifactFeatureFixture(entry) {
  return {
    id: entry.id,
    category: entry.category,
    contract_template: templateByCategory.get(entry.category),
    specification_source: `specification for ${entry.id}`,
    behavioral_authority: "Wikidot live observations",
    implementation_notes: [`note for ${entry.id}`],
    additional_live_notes: [{ title: "Live note", text: "Observed behavior" }],
    evidence: [
      {
        label: "source-evidence",
        role: "canonical",
        source_path: corpusSourcePath(entry.id),
        start_line: 1,
        end_line: 2,
        source_sha256: defaultHash,
        lines: ["first source line", "second source line"]
      }
    ]
  }
}

function defaultSpecEntries() {
  return [{ id: "syntax-example", category: "wiki-syntax", artifact: "syntax.json" }]
}

function writeSpecCorpus(root, entries = defaultSpecEntries(), { sortFeatures = true } = {}) {
  const normalized = entries.map((entry) => ({
    id: entry.id,
    category: entry.category,
    artifact: entry.artifact ?? "syntax.json"
  }))
  const artifacts = new Map()
  for (const entry of normalized) {
    if (!artifacts.has(entry.artifact)) artifacts.set(entry.artifact, [])
    artifacts.get(entry.artifact).push(artifactFeatureFixture(entry))
  }
  writeJson(root, `${specPrefix}catalog.json`, {
    schema_version: 1,
    features: normalized.map(catalogFeatureFixture)
  })
  writeJson(root, `${specPrefix}live-observations.json`, {
    schema: "wikijump.wikidot_live_observations.v1",
    observations: [{ id: "live-1" }]
  })
  writeJson(root, `${specPrefix}detailed-feature-contracts.json`, {
    schema: "wikijump.wikidot_detailed_feature_contracts.v1",
    features: Object.fromEntries(normalized.map((entry) => [entry.id, {}]))
  })
  for (const [artifactName, features] of artifacts) {
    const rows = sortFeatures
      ? [...features].sort((left, right) => (left.id < right.id ? -1 : left.id > right.id ? 1 : 0))
      : features
    writeJson(root, `${specPrefix}conformance/${artifactName}`, {
      schema: "wikijump.wikidot_spec_corpus_evidence.v1",
      batch: artifactName.replace(/\.json$/u, ""),
      features: rows
    })
  }
  return pathToFileURL(`${root}/`)
}

function updateSpecCatalog(root, mutate) {
  updateJson(root, `${specPrefix}catalog.json`, mutate)
}

function updateSpecArtifact(root, mutate, name = "syntax.json") {
  updateJson(root, `${specPrefix}conformance/${name}`, mutate)
}

function corpusErrors(root) {
  return validateSpecificationCorpus(pathToFileURL(`${root}/`))
}

function assertCorpusErrors(root, expected) {
  assert.deepEqual([...corpusErrors(root)].sort(), [...expected].sort())
}

function sortedViolations(violations) {
  return [...violations].sort(
    (left, right) =>
      left.file.localeCompare(right.file) ||
      left.line - right.line ||
      left.reason.localeCompare(right.reason)
  )
}

test("regex standards audit reports every forbidden construct and ignores safe syntax", () => {
  const source = [
    'const plain = Regex::new(r"plain")',
    'const safe = Regex::new(r#"safe\\d+(?:group)"#)',
    'const boundary = Regex::new(r"nul\\0byte")',
    'const lookbehind = Regex::new(r"(?<=prefix)suffix")',
    'const nonRaw = Regex::new("(?>not a raw literal)")',
    'const atomic = Regex::new(r"(?>atomic)")',
    'const possessive = Regex::new(r##"word++"##)',
    'const star = Regex::new(r#"star*+"#)',
    'const backreference = Regex::new(r#"capture\\1"#)',
    'const combo = Regex::new(r#"(?>combo\\2)++"#)'
  ].join("\n")

  assert.deepEqual(auditRegexSource(source), [
    { rule: "pcre-atomic-group", pattern: "(?>atomic)" },
    { rule: "pcre-possessive-quantifier", pattern: "word++" },
    { rule: "pcre-possessive-quantifier", pattern: "star*+" },
    { rule: "pcre-backreference", pattern: "capture\\1" },
    { rule: "pcre-atomic-group", pattern: "(?>combo\\2)++" },
    { rule: "pcre-possessive-quantifier", pattern: "(?>combo\\2)++" },
    { rule: "pcre-backreference", pattern: "(?>combo\\2)++" }
  ])
})

test("regex standards audit returns no findings for files without forbidden raw regex literals", () => {
  assert.deepEqual(auditRegexSource("fn main() { let x = 1; }"), [])
  assert.deepEqual(
    auditRegexSource([
      'Regex::new(r"allowed")',
      'Regex::new(r#"digits\\d{2,4}"#)',
      'Regex::new("(?>ignored ordinary string)")'
    ].join("\n")),
    []
  )
})

test("regex standards command reports findings across files and exits by result", () => {
  const directory = temporaryDirectory()
  const clean = path.join(directory, "clean.rs")
  const firstBad = path.join(directory, "first.rs")
  const secondBad = path.join(directory, "second.rs")
  writeFileSync(clean, 'Regex::new(r#"safe"#)')
  writeFileSync(firstBad, [
    'Regex::new(r#"(?>atomic)"#)',
    'Regex::new(r"word++")',
    'Regex::new(r"capture\\7")'
  ].join("\n"))
  writeFileSync(secondBad, 'Regex::new(r#"star*+"#)')

  const script = path.join(repoRoot, "scripts/check-regex-standards.mjs")
  const cleanRun = runScript(script, [clean])
  assert.equal(cleanRun.status, 0, cleanRun.stderr)
  assert.equal(cleanRun.stdout, "")
  assert.equal(cleanRun.stderr, "")

  const noArgsRun = runScript(script)
  assert.equal(noArgsRun.status, 0, noArgsRun.stderr)

  const badRun = runScript(script, [clean, firstBad, secondBad])
  assert.equal(badRun.status, 1)
  assert.equal(badRun.stdout, "")
  assert.equal(badRun.stderr, [
    `${firstBad}: pcre-atomic-group in (?>atomic)`,
    `${firstBad}: pcre-possessive-quantifier in word++`,
    `${firstBad}: pcre-backreference in capture\\7`,
    `${secondBad}: pcre-possessive-quantifier in star*+`
  ].join("\n") + "\n")
})

test("UI localization audit reports markers in every scanned extension and missing domain catalogs", () => {
  const root = temporaryDirectory()
  writeFixture(root, "framerail/src/clean.svelte", "<p>Translated</p>")
  writeFixture(root, "framerail/src/marked.ts", [
    "const clean = true",
    "const first = 'UT: translate me'",
    "const second = 'UNTRANSLATED: translate me too'",
    "const boundary = 'OUT: not a marker'",
    "const spaced = 'UT : not a marker'",
    "const lower = 'ut: not a marker'"
  ].join("\n"))
  writeFixture(root, "framerail/src/nested/marked.js", "// UNTRANSLATED: js marker")
  writeFixture(root, "framerail/src/locale.ftl", "key = UT: fluent marker")
  writeFixture(root, "framerail/src/ignored.md", "UT: markdown is not scanned")
  writeFixture(root, "framerail/src/unified-l10n.ts", "UT: intentionally ignored")
  writeFixture(root, "framerail/src/node_modules/dependency/index.ts", "UT: ignored dependency")
  writeFixture(root, "framerail/src/.svelte-kit/output.ts", "UT: ignored build output")
  writeFixture(root, "framerail/src/target/generated.ts", "UT: ignored target")
  writeFixture(root, "locales/fluent/base/en.ftl", "base = Base\nbrand = UNTRANSLATED: marker")
  writeFixture(root, "locales/fluent/base/ja.ftl", "base = Japanese")
  writeFixture(root, "locales/fluent/missing/ja.ftl", "missing = Japanese")
  writeFixture(root, "locales/fluent/readme.md", "UT: root file is not a domain")
  mkdirSync(path.join(root, "locales/fluent/empty"), { recursive: true })

  assert.deepEqual(sortedViolations(auditUiLocalization(root)), sortedViolations([
    {
      file: "framerail/src/locale.ftl",
      line: 1,
      reason: "Found UT:/UNTRANSLATED: marker in UI/localization source"
    },
    {
      file: "framerail/src/marked.ts",
      line: 2,
      reason: "Found UT:/UNTRANSLATED: marker in UI/localization source"
    },
    {
      file: "framerail/src/marked.ts",
      line: 3,
      reason: "Found UT:/UNTRANSLATED: marker in UI/localization source"
    },
    {
      file: "framerail/src/nested/marked.js",
      line: 1,
      reason: "Found UT:/UNTRANSLATED: marker in UI/localization source"
    },
    {
      file: "locales/fluent/base/en.ftl",
      line: 2,
      reason: "Found UT:/UNTRANSLATED: marker in UI/localization source"
    },
    {
      file: "locales/fluent/empty",
      line: 1,
      reason: "Missing baseline en.ftl catalog for domain"
    },
    {
      file: "locales/fluent/missing",
      line: 1,
      reason: "Missing baseline en.ftl catalog for domain"
    }
  ]))
})

test("UI localization audit accepts clean sources and ignores markers in skipped directories", () => {
  const root = temporaryDirectory()
  writeFixture(root, "framerail/src/app.svelte", "<p>Translated</p>")
  writeFixture(root, "framerail/src/lib/helper.ts", "export const label = 'Translated'")
  writeFixture(root, "framerail/src/lib/script.js", "export const value = 1")
  writeFixture(root, "locales/fluent/base/en.ftl", "base = Base")
  writeFixture(root, "framerail/src/node_modules/pkg/index.ts", "UT: ignored")
  writeFixture(root, "framerail/src/.svelte-kit/output.ts", "UNTRANSLATED: ignored")
  writeFixture(root, "framerail/src/target/generated.ts", "UT: ignored")

  assert.deepEqual(auditUiLocalization(root), [])
})

test("UI localization command prints a success summary and reports violations with exit 1", () => {
  const root = temporaryDirectory()
  const script = copyScript(root, "check-ui-localization.mjs")
  writeFixture(root, "framerail/src/app.svelte", "<p>Translated</p>")
  writeFixture(root, "locales/fluent/base/en.ftl", "base = Base")

  const cleanRun = runScript(script)
  assert.equal(cleanRun.status, 0, cleanRun.stderr)
  assert.equal(cleanRun.stdout, "UI localization check passed: 0 UT:/UNTRANSLATED: markers, all Fluent domains have en.ftl.\n")
  assert.equal(cleanRun.stderr, "")

  writeFixture(root, "framerail/src/bad.ts", "const clean = true\n// UT: pending")
  mkdirSync(path.join(root, "locales/fluent/empty"), { recursive: true })
  const badRun = runScript(script)
  assert.equal(badRun.status, 1)
  assert.equal(badRun.stdout, "")
  assert.equal(badRun.stderr, [
    "framerail/src/bad.ts:2: Found UT:/UNTRANSLATED: marker in UI/localization source",
    "locales/fluent/empty:1: Missing baseline en.ftl catalog for domain"
  ].join("\n") + "\n")
})

test("issue policy loads and validates the repository policy", () => {
  const policy = loadIssuePolicy()
  assert.deepEqual(validateIssuePolicy(policy), [])
  assert.equal(policy.repository.fork, "Rokurolize/wikijump")
  assert.equal(policy.repository.upstreamReference, "scpwiki/wikijump")
  assert.deepEqual(policy.triageRoles.map((entry) => entry.label), [
    "needs-triage",
    "needs-info",
    "ready-for-agent",
    "ready-for-human",
    "wontfix"
  ])
})

test("issue policy validator rejects non-object policies", () => {
  for (const value of [null, undefined, [], "policy", 7, true]) {
    assert.deepEqual(validateIssuePolicy(value), ["policy must be an object"])
  }
})

test("issue policy validator reports scalar and role drift with exact diagnostics", () => {
  const base = loadIssuePolicy()
  const driftCases = [
    {
      mutate: (policy) => { policy.version = 2 },
      expected: ["version must be 1"]
    },
    {
      mutate: (policy) => { delete policy.version },
      expected: ["version must be 1"]
    },
    {
      mutate: (policy) => { policy.repository.fork = "scpwiki/wikijump" },
      expected: ["repository.fork must be Rokurolize/wikijump"]
    },
    {
      mutate: (policy) => { policy.repository.upstreamReference = "Rokurolize/wikijump" },
      expected: ["repository.upstreamReference must be scpwiki/wikijump"]
    },
    {
      mutate: (policy) => { delete policy.repository },
      expected: [
        "repository.fork must be Rokurolize/wikijump",
        "repository.upstreamReference must be scpwiki/wikijump"
      ]
    },
    {
      mutate: (policy) => { policy.pullRequests.externalTriage = true },
      expected: ["pullRequests.externalTriage must be false"]
    },
    {
      mutate: (policy) => { delete policy.pullRequests },
      expected: ["pullRequests.externalTriage must be false"]
    },
    {
      mutate: (policy) => { policy.shellPolicy.requireExplicitRepository = false },
      expected: ["shellPolicy.requireExplicitRepository must be true"]
    },
    {
      mutate: (policy) => { policy.shellPolicy.forbidViewLoops = false },
      expected: ["shellPolicy.forbidViewLoops must be true"]
    },
    {
      mutate: (policy) => { policy.shellPolicy.maximumUnbatchedViews = 2 },
      expected: ["shellPolicy.maximumUnbatchedViews must be 1"]
    },
    {
      mutate: (policy) => { delete policy.shellPolicy },
      expected: [
        "shellPolicy.requireExplicitRepository must be true",
        "shellPolicy.forbidViewLoops must be true",
        "shellPolicy.maximumUnbatchedViews must be 1"
      ]
    },
    {
      mutate: (policy) => { policy.triageRoles = null },
      expected: ["triageRoles must be an array"]
    },
    {
      mutate: (policy) => { policy.triageRoles = {} },
      expected: ["triageRoles must be an array"]
    },
    {
      mutate: (policy) => { policy.triageRoles.pop() },
      expected: [
        "triageRoles must contain the five canonical roles",
        "triageRoles[4].role must be wontfix",
        "triageRoles[4].label must be wontfix",
        "triageRoles[4].meaning does not match the canonical meaning"
      ]
    },
    {
      mutate: (policy) => { policy.triageRoles[0].role = "triage" },
      expected: ["triageRoles[0].role must be needs-triage"]
    },
    {
      mutate: (policy) => { policy.triageRoles[2].label = "afk-ready" },
      expected: ["triageRoles[2].label must be ready-for-agent"]
    },
    {
      mutate: (policy) => { policy.triageRoles[0].meaning = "Something else" },
      expected: ["triageRoles[0].meaning does not match the canonical meaning"]
    },
    {
      mutate: (policy) => { policy.triageRoles[1].label = "needs-triage" },
      expected: [
        "triageRoles[1].label must be needs-info",
        "triage role labels must be unique"
      ]
    }
  ]

  for (const { mutate, expected } of driftCases) {
    const policy = structuredClone(base)
    mutate(policy)
    assert.deepEqual(validateIssuePolicy(policy), expected)
  }
})

test("issue policy validator reports wayfinding drift with exact diagnostics", () => {
  const base = loadIssuePolicy()
  const driftCases = [
    {
      mutate: (policy) => { policy.wayfinding.mapLabel = "wayfinder:index" },
      expected: ["wayfinding.mapLabel must be wayfinder:map"]
    },
    {
      mutate: (policy) => { policy.wayfinding.ticketLabels.reverse() },
      expected: ["wayfinding.ticketLabels must be the four canonical ticket labels in order"]
    },
    {
      mutate: (policy) => { policy.wayfinding.dependency = "task-list-only" },
      expected: ["wayfinding.dependency must be github-blocked-by"]
    },
    {
      mutate: (policy) => { policy.wayfinding.claim = "assign:someone" },
      expected: ["wayfinding.claim must be assign:@me"]
    },
    {
      mutate: (policy) => { policy.wayfinding.mapBodySections.reverse() },
      expected: ["wayfinding.mapBodySections must be Notes, Decisions-so-far, and Fog"]
    },
    {
      mutate: (policy) => { policy.wayfinding.dependencyAdd = "gh issue edit" },
      expected: ["wayfinding.dependencyAdd does not match the native blocked-by command template"]
    },
    {
      mutate: (policy) => { policy.wayfinding.blockerDatabaseId = "gh issue view" },
      expected: ["wayfinding.blockerDatabaseId does not match the database-id command template"]
    },
    {
      mutate: (policy) => { policy.wayfinding.frontier = "first ticket wins" },
      expected: ["wayfinding.frontier does not match the frontier rule"]
    },
    {
      mutate: (policy) => { policy.wayfinding.resolve.reverse() },
      expected: ["wayfinding.resolve must be the three-step resolution sequence"]
    },
    {
      mutate: (policy) => { delete policy.wayfinding },
      expected: [
        "wayfinding.mapLabel must be wayfinder:map",
        "wayfinding.ticketLabels must be the four canonical ticket labels in order",
        "wayfinding.dependency must be github-blocked-by",
        "wayfinding.claim must be assign:@me",
        "wayfinding.mapBodySections must be Notes, Decisions-so-far, and Fog",
        "wayfinding.dependencyAdd does not match the native blocked-by command template",
        "wayfinding.blockerDatabaseId does not match the database-id command template",
        "wayfinding.frontier does not match the frontier rule",
        "wayfinding.resolve must be the three-step resolution sequence"
      ]
    }
  ]

  for (const { mutate, expected } of driftCases) {
    const policy = structuredClone(base)
    mutate(policy)
    assert.deepEqual(validateIssuePolicy(policy), expected)
  }
})

test("issue policy validator requires fork-qualified templates for every issue and PR command", () => {
  const base = loadIssuePolicy()
  const issueCommands = ["create", "read", "listBatched", "comment", "addLabel", "removeLabel", "close"]
  const pullRequestCommands = ["read", "diff", "listExternal", "comment", "addLabel", "removeLabel", "close"]

  for (const key of issueCommands) {
    const expected = `operations.issueCommands.${key} must be a fork-qualified command template`
    for (const replacement of [undefined, "gh issue", 42]) {
      const policy = structuredClone(base)
      if (replacement === undefined) delete policy.operations.issueCommands[key]
      else policy.operations.issueCommands[key] = replacement
      assert.deepEqual(validateIssuePolicy(policy), [expected])
    }
  }

  for (const key of pullRequestCommands) {
    const expected = `operations.pullRequestCommands.${key} must be a fork-qualified command template`
    for (const replacement of [undefined, "gh pr", 42]) {
      const policy = structuredClone(base)
      if (replacement === undefined) delete policy.operations.pullRequestCommands[key]
      else policy.operations.pullRequestCommands[key] = replacement
      assert.deepEqual(validateIssuePolicy(policy), [expected])
    }
  }
})

test("issue policy validator requires the batched-read rules", () => {
  const base = loadIssuePolicy()
  const driftCases = [
    {
      mutate: (policy) => { policy.operations.batchedReads.preferred = "loop over gh issue view" },
      expected: ["operations.batchedReads.preferred does not match the batched-read rule"]
    },
    {
      mutate: (policy) => { policy.operations.batchedReads.freezeAcceptanceInputs = false },
      expected: ["operations.batchedReads.freezeAcceptanceInputs must be true"]
    },
    {
      mutate: (policy) => { delete policy.operations.batchedReads },
      expected: [
        "operations.batchedReads.preferred does not match the batched-read rule",
        "operations.batchedReads.freezeAcceptanceInputs must be true"
      ]
    }
  ]

  for (const { mutate, expected } of driftCases) {
    const policy = structuredClone(base)
    mutate(policy)
    assert.deepEqual(validateIssuePolicy(policy), expected)
  }
})

test("issue policy command prints success and reports drift with exit 1", () => {
  const root = temporaryDirectory()
  const script = copyScript(root, "check-issue-policy.mjs")
  writeJson(root, ".github/issue-policy.json", loadIssuePolicy())

  const cleanRun = runScript(script)
  assert.equal(cleanRun.status, 0, cleanRun.stderr)
  assert.equal(cleanRun.stdout, "issue policy: ok\n")
  assert.equal(cleanRun.stderr, "")

  const badPolicy = loadIssuePolicy()
  badPolicy.version = 2
  badPolicy.repository.fork = "scpwiki/wikijump"
  badPolicy.operations.issueCommands.create = "gh issue create"
  writeJson(root, ".github/issue-policy.json", badPolicy)

  const badRun = runScript(script)
  assert.equal(badRun.status, 1)
  assert.equal(badRun.stdout, "")
  assert.equal(badRun.stderr, [
    "issue policy: version must be 1",
    "issue policy: repository.fork must be Rokurolize/wikijump",
    "issue policy: operations.issueCommands.create must be a fork-qualified command template"
  ].join("\n") + "\n")
})

test("specification corpus validator accepts a complete offline fixture across categories and artifacts", () => {
  const root = temporaryDirectory()
  writeSpecCorpus(root, [
    { id: "syntax-alpha", category: "wiki-syntax" },
    { id: "data-forms-alpha", category: "data-forms" },
    { id: "module-alpha", category: "module" },
    { id: "api-alpha", category: "api" },
    { id: "platform-alpha", category: "platform" },
    { id: "site-structure-alpha", category: "site-structure" },
    { id: "layout-alpha", category: "layout" }
  ])
  writeFixture(root, `${specPrefix}conformance/README.md`, "ignored non-json artifact")
  writeFixture(root, `${specPrefix}conformance/notes.txt`, "ignored non-json artifact")

  assertCorpusErrors(root, [])
})

test("specification corpus validator reports top-level schema drift", () => {
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecCatalog(root, (catalog) => { catalog.schema_version = 2 })
    assertCorpusErrors(root, ["catalog.json: invalid schema document"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecCatalog(root, (catalog) => { catalog.features = null })
    assertCorpusErrors(root, [
      "catalog.json: invalid schema document",
      "detailed-feature-contracts.json: unknown feature syntax-example",
      "syntax.json:syntax-example: unknown catalog feature"
    ])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecCatalog(root, (catalog) => { catalog.features = { id: "not-an-array" } })
    assertCorpusErrors(root, [
      "catalog.json: invalid schema document",
      "detailed-feature-contracts.json: unknown feature syntax-example",
      "syntax.json:syntax-example: unknown catalog feature"
    ])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecCatalog(root, (catalog) => { catalog.features[0] = null })
    assertCorpusErrors(root, [
      "catalog.json: feature row must be an object",
      "detailed-feature-contracts.json: unknown feature syntax-example",
      "syntax.json:syntax-example: unknown catalog feature"
    ])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateJson(root, `${specPrefix}live-observations.json`, (live) => { live.schema = "wrong.schema" })
    assertCorpusErrors(root, ["live-observations.json: invalid schema document"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateJson(root, `${specPrefix}live-observations.json`, (live) => { live.observations = null })
    assertCorpusErrors(root, [
      "live-observations.json: invalid schema document",
      "syntax-example: unknown live observation live-1"
    ])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateJson(root, `${specPrefix}live-observations.json`, (live) => { live.observations = { id: "not-an-array" } })
    assertCorpusErrors(root, [
      "live-observations.json: invalid schema document",
      "syntax-example: unknown live observation live-1"
    ])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateJson(root, `${specPrefix}live-observations.json`, (live) => { live.observations[0] = null })
    assertCorpusErrors(root, [
      "live-observations.json: observation row must be an object",
      "syntax-example: unknown live observation live-1"
    ])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateJson(root, `${specPrefix}detailed-feature-contracts.json`, (detailed) => { detailed.schema = "wrong.schema" })
    assertCorpusErrors(root, ["detailed-feature-contracts.json: invalid schema document"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateJson(root, `${specPrefix}detailed-feature-contracts.json`, (detailed) => { detailed.features = [] })
    assertCorpusErrors(root, ["detailed-feature-contracts.json: invalid schema document"])
  }
})

test("specification corpus validator reports unknown cross-references", () => {
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecCatalog(root, (catalog) => { catalog.features[0].live_observation_ids = ["missing-observation"] })
    assertCorpusErrors(root, ["syntax-example: unknown live observation missing-observation"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateJson(root, `${specPrefix}detailed-feature-contracts.json`, (detailed) => {
      detailed.features["syntax-ghost"] = {}
    })
    assertCorpusErrors(root, ["detailed-feature-contracts.json: unknown feature syntax-ghost"])
  }
})

test("specification corpus validator reports missing or empty conformance evidence directories", () => {
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    rmSync(path.join(root, `${specPrefix}conformance`), { recursive: true, force: true })
    assertCorpusErrors(root, ["conformance evidence directory is missing"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    rmSync(path.join(root, `${specPrefix}conformance`), { recursive: true, force: true })
    mkdirSync(path.join(root, `${specPrefix}conformance`), { recursive: true })
    assertCorpusErrors(root, ["conformance evidence directory has no JSON artifacts"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    rmSync(path.join(root, `${specPrefix}conformance`), { recursive: true, force: true })
    writeFixture(root, `${specPrefix}conformance/README.md`, "no json artifacts")
    assertCorpusErrors(root, ["conformance evidence directory has no JSON artifacts"])
  }
})

test("specification corpus validator reports artifact envelope and ordering drift", () => {
  for (const mutate of [
    (artifact) => { artifact.schema = "wrong.schema" },
  ]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, mutate)
    assertCorpusErrors(root, ["syntax.json: invalid schema"])
  }
  for (const mutate of [
    (artifact) => { artifact.batch = "" },
    (artifact) => { artifact.batch = 5 },
    (artifact) => { delete artifact.batch }
  ]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, mutate)
    assertCorpusErrors(root, ["syntax.json: invalid batch"])
  }
  for (const features of [[], null, "features"]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features = features })
    assertCorpusErrors(root, ["syntax.json: features must be a non-empty array"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features.push(structuredClone(artifact.features[0])) })
    assertCorpusErrors(root, [
      "syntax.json: duplicate feature id",
      "syntax.json:syntax-example: already covered by syntax.json"
    ])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root, [
      { id: "syntax-zulu", category: "wiki-syntax" },
      { id: "syntax-alpha", category: "wiki-syntax" }
    ], { sortFeatures: false })
    assertCorpusErrors(root, ["syntax.json: features must be sorted by id"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features = ["not-a-feature-object"] })
    assertCorpusErrors(root, ["syntax.json:<invalid>: feature row must be an object"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0] = null })
    assertCorpusErrors(root, ["syntax.json:<invalid>: feature row must be an object"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].evidence[0] = null })
    assertCorpusErrors(root, [
      "syntax.json:syntax-example:<invalid>: evidence row must be an object",
      "syntax.json:syntax-example: evidence sources do not exactly cover the catalog source inventory"
    ])
  }
})

test("specification corpus validator reports catalog membership and template drift", () => {
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => {
      artifact.features.push({ id: "syntax-unknown", category: "wiki-syntax" })
    })
    assertCorpusErrors(root, ["syntax.json:syntax-unknown: unknown catalog feature"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => {
      artifact.features[0].category = "platform"
      artifact.features[0].contract_template = "wikidot-platform"
    })
    assertCorpusErrors(root, ["syntax.json:syntax-example: category does not match catalog"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].contract_template = "wrong-template" })
    assertCorpusErrors(root, ["syntax.json:syntax-example: invalid contract template"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root, [{ id: "wrong-id", category: "wiki-syntax", artifact: "syntax.json" }])
    assertCorpusErrors(root, ["syntax.json:wrong-id: id does not match category prefix"])
  }
})

test("specification corpus validator reports invalid feature metadata fields", () => {
  for (const value of [null, "", 42, undefined]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].specification_source = value })
    assertCorpusErrors(root, ["syntax.json:syntax-example: invalid specification source"])
  }
  for (const value of [null, "", 42, undefined]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].behavioral_authority = value })
    assertCorpusErrors(root, ["syntax.json:syntax-example: invalid behavioral authority"])
  }
  for (const value of [null, "note", [""], [3], [null]]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].implementation_notes = value })
    assertCorpusErrors(root, ["syntax.json:syntax-example: invalid implementation notes"])
  }
  for (const value of [
    null,
    "note",
    [null],
    [{ title: "", text: "body" }],
    [{ title: "title", text: "" }],
    [{ title: 3, text: "body" }],
    [{ title: "title", text: 2 }],
    [{ title: "title" }]
  ]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].additional_live_notes = value })
    assertCorpusErrors(root, ["syntax.json:syntax-example: invalid additional live notes"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => {
      artifact.features[0].implementation_notes = []
      artifact.features[0].additional_live_notes = []
    })
    assertCorpusErrors(root, [])
  }
})

test("specification corpus validator reports missing evidence elements and empty-source features", () => {
  for (const value of [null, {}, "evidence", undefined]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].evidence = value })
    assertCorpusErrors(root, ["syntax.json:syntax-example: evidence must be an array"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].evidence = [] })
    assertCorpusErrors(root, [
      "syntax.json:syntax-example: catalog-sourced feature is missing evidence",
      "syntax.json:syntax-example: evidence sources do not exactly cover the catalog source inventory"
    ])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecCatalog(root, (catalog) => { catalog.features[0].sources = [] })
    updateSpecArtifact(root, (artifact) => { artifact.features[0].evidence = [] })
    assertCorpusErrors(root, [])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].evidence = ["not-an-evidence-row"] })
    assertCorpusErrors(root, [
      "syntax.json:syntax-example:<invalid>: evidence row must be an object",
      "syntax.json:syntax-example: evidence sources do not exactly cover the catalog source inventory"
    ])
  }
})

test("specification corpus validator reports invalid evidence labels and roles", () => {
  for (const label of ["", null, 42, undefined]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].evidence[0].label = label })
    assertCorpusErrors(root, ["syntax.json:syntax-example: invalid evidence label"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].evidence[0].role = "invalid-role" })
    updateSpecCatalog(root, (catalog) => { catalog.features[0].sources[0].role = "invalid-role" })
    assertCorpusErrors(root, ["syntax.json:syntax-example:source-evidence: invalid role"])
  }
})

test("specification corpus validator reports invalid evidence source paths and hashes", () => {
  for (const sourcePath of [
    "relative/source.wikidot.txt",
    `${corpusPrefix}example/source.txt`,
    42,
    null
  ]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].evidence[0].source_path = sourcePath })
    updateSpecCatalog(root, (catalog) => { catalog.features[0].sources[0].path = sourcePath })
    assertCorpusErrors(root, ["syntax.json:syntax-example:source-evidence: invalid source path"])
  }
  for (const sourceHash of ["short", "A".repeat(64), "a".repeat(63), 123, null]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].evidence[0].source_sha256 = sourceHash })
    updateSpecCatalog(root, (catalog) => { catalog.features[0].sources[0].source_sha256 = sourceHash })
    assertCorpusErrors(root, ["syntax.json:syntax-example:source-evidence: invalid source hash"])
  }
})

test("specification corpus validator reports invalid evidence line ranges and line payloads", () => {
  for (const range of [
    { start: 0, end: 2, lines: ["a", "b", "c"], errors: ["syntax.json:syntax-example:source-evidence: invalid line range"] },
    { start: 2, end: 1, lines: [], errors: ["syntax.json:syntax-example:source-evidence: invalid line range"] },
    { start: 1.5, end: 2.5, lines: ["a", "b"], errors: ["syntax.json:syntax-example:source-evidence: invalid line range"] },
    {
      start: 1,
      end: 2.5,
      lines: ["a", "b"],
      errors: [
        "syntax.json:syntax-example:source-evidence: invalid line range",
        "syntax.json:syntax-example:source-evidence: lines do not match the source range"
      ]
    }
  ]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => {
      const evidence = artifact.features[0].evidence[0]
      evidence.start_line = range.start
      evidence.end_line = range.end
      evidence.lines = range.lines
    })
    updateSpecCatalog(root, (catalog) => {
      const source = catalog.features[0].sources[0]
      source.start_line = range.start
      source.end_line = range.end
    })
    assertCorpusErrors(root, range.errors)
  }
  for (const lines of [undefined, "single line", ["only-one"], ["a", 2], null]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => { artifact.features[0].evidence[0].lines = lines })
    assertCorpusErrors(root, ["syntax.json:syntax-example:source-evidence: lines do not match the source range"])
  }
})

test("specification corpus validator reports catalog specification pointer drift", () => {
  for (const specification of [null, 42, undefined]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecCatalog(root, (catalog) => { catalog.features[0].specification = specification })
    assertCorpusErrors(root, ["syntax.json:syntax-example: catalog specification must be a string"])
  }
  for (const specification of [
    "conformance/other.json#syntax-example",
    "conformance/syntax.json#different-feature"
  ]) {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecCatalog(root, (catalog) => { catalog.features[0].specification = specification })
    assertCorpusErrors(root, ["syntax.json:syntax-example: catalog specification does not point at its evidence artifact row"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    writeFixture(root, `${specPrefix}legacy-syntax.md`, "# legacy")
    updateSpecCatalog(root, (catalog) => { catalog.features[0].specification = "legacy-syntax.md" })
    assertCorpusErrors(root, ["syntax.json:syntax-example: converted Markdown specification still exists"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecCatalog(root, (catalog) => { catalog.features[0].specification = "removed-syntax.md" })
    assertCorpusErrors(root, [])
  }
})

test("specification corpus validator matches source inventories as multisets", () => {
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => {
      artifact.features[0].evidence[0].source_sha256 = "b".repeat(64)
    })
    assertCorpusErrors(root, [
      "syntax.json:syntax-example: evidence sources do not exactly cover the catalog source inventory"
    ])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    const secondPath = `${corpusPrefix}syntax-second/source.wikidot.txt`
    updateSpecCatalog(root, (catalog) => {
      const sources = catalog.features[0].sources
      sources.push({
        path: secondPath,
        start_line: 1,
        end_line: 1,
        role: "supporting",
        source_sha256: "b".repeat(64)
      })
    })
    updateSpecArtifact(root, (artifact) => {
      const first = artifact.features[0].evidence[0]
      artifact.features[0].evidence = [
        {
          label: "second-evidence",
          role: "supporting",
          source_path: secondPath,
          start_line: 1,
          end_line: 1,
          source_sha256: "b".repeat(64),
          lines: ["second source"]
        },
        first
      ]
    })
    assertCorpusErrors(root, [])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecArtifact(root, (artifact) => {
      const first = artifact.features[0].evidence[0]
      artifact.features[0].evidence = [
        first,
        {
          ...structuredClone(first),
          label: "other-evidence",
          source_path: `${corpusPrefix}syntax-other/source.wikidot.txt`
        }
      ]
    })
    assertCorpusErrors(root, [
      "syntax.json:syntax-example: evidence sources do not exactly cover the catalog source inventory"
    ])
  }
})

test("specification corpus validator reports missing category coverage and cross-artifact duplicates", () => {
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecCatalog(root, (catalog) => {
      catalog.features.push({
        id: "syntax-missing",
        category: "wiki-syntax",
        specification: "conformance/syntax.json#syntax-missing",
        live_observation_ids: ["live-1"],
        sources: []
      })
    })
    assertCorpusErrors(root, ["syntax.json: missing wiki-syntax catalog feature syntax-missing"])
  }
  {
    const root = temporaryDirectory()
    writeSpecCorpus(root)
    updateSpecCatalog(root, (catalog) => {
      catalog.features[0].specification = "removed-syntax.md"
    })
    copyFileSync(
      path.join(root, `${specPrefix}conformance/syntax.json`),
      path.join(root, `${specPrefix}conformance/extra.json`)
    )
    assertCorpusErrors(root, ["syntax.json:syntax-example: already covered by extra.json"])
  }
})

test("specification corpus command prints success and reports validation failures", () => {
  const root = temporaryDirectory()
  const script = copyScript(root, "check-wikidot-spec-corpus.mjs")
  writeSpecCorpus(root)

  const cleanRun = runScript(script)
  assert.equal(cleanRun.status, 0, cleanRun.stderr)
  assert.equal(cleanRun.stdout, "wikidot spec corpus: ok\n")
  assert.equal(cleanRun.stderr, "")

  updateSpecCatalog(root, (catalog) => { catalog.schema_version = 2 })
  const badRun = runScript(script)
  assert.equal(badRun.status, 1)
  assert.equal(badRun.stdout, "")
  assert.equal(badRun.stderr, "wikidot spec corpus: catalog.json: invalid schema document\n")
})
