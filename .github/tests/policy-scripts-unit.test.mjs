import assert from "node:assert/strict"
import { spawnSync } from "node:child_process"
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs"
import os from "node:os"
import path from "node:path"
import test, { afterEach } from "node:test"
import { fileURLToPath } from "node:url"

import { auditRegexSource } from "../../scripts/check-regex-standards.mjs"
import {
  STAGE_1_LOCALE_DOMAINS,
  STAGE_1_REQUIRED_FILES,
  STAGE_2_LOCALE_DOMAINS,
  STAGE_2_REQUIRED_FILES,
  auditFramerailUnitTestAssertions,
  verifyReleaseReadiness
} from "../../scripts/check-release-readiness.mjs"
import { auditUiLocalization } from "../../scripts/check-ui-localization.mjs"
import { lintTsdocSource, tsdocPlugin, validateTsdocComment } from "../../scripts/tsdoc-lint.mjs"

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..")
const temporaryDirectories = []

afterEach(() => {
  for (const directory of temporaryDirectories.splice(0)) rmSync(directory, { recursive: true, force: true })
})

function temporaryDirectory() {
  const directory = mkdtempSync(path.join(os.tmpdir(), "wikijump-policy-tests-"))
  temporaryDirectories.push(directory)
  return directory
}

function writeFixture(root, relativePath, content = "fixture") {
  const fullPath = path.join(root, relativePath)
  mkdirSync(path.dirname(fullPath), { recursive: true })
  writeFileSync(fullPath, content)
}

test("regex standards audit reports each forbidden Rust regex construct and ignores valid syntax", () => {
  const source = [
    'Regex::new(r"plain")',
    'Regex::new(r#"(?>atomic)"#)',
    'Regex::new(r##"word++"##)',
    'Regex::new(r#"capture\\1"#)',
    'Regex::new(r#"safe\\d+"#)',
    'Regex::new("(?>not a raw literal)")'
  ].join("\n")

  assert.deepEqual(auditRegexSource(source), [
    { rule: "pcre-atomic-group", pattern: "(?>atomic)" },
    { rule: "pcre-possessive-quantifier", pattern: "word++" },
    { rule: "pcre-backreference", pattern: "capture\\1" }
  ])
})

test("regex standards command exits successfully for clean input and fails for findings", () => {
  const directory = temporaryDirectory()
  const clean = path.join(directory, "clean.rs")
  const bad = path.join(directory, "bad.rs")
  writeFileSync(clean, 'Regex::new(r#"safe"#)')
  writeFileSync(bad, 'Regex::new(r#"(?>unsafe)"#)')

  const script = path.join(repoRoot, "scripts/check-regex-standards.mjs")
  const cleanRun = spawnSync(process.execPath, [script, clean], { encoding: "utf8" })
  assert.equal(cleanRun.status, 0, cleanRun.stderr)
  const badRun = spawnSync(process.execPath, [script, bad], { encoding: "utf8" })
  assert.equal(badRun.status, 1)
  assert.match(badRun.stderr, /bad\.rs: pcre-atomic-group in \(\?>unsafe\)/u)
})

function createReleaseFixture({ assertionFree = false } = {}) {
  const root = temporaryDirectory()
  for (const relativePath of [...STAGE_1_REQUIRED_FILES, ...STAGE_2_REQUIRED_FILES]) writeFixture(root, relativePath)
  for (const domain of [...STAGE_1_LOCALE_DOMAINS, ...STAGE_2_LOCALE_DOMAINS]) {
    writeFixture(root, `locales/fluent/${domain}/en.ftl`, `${domain} = English`)
  }
  writeFixture(root, "framerail/src/hooks.server.ts", "applyStaticSecurityHeaders(event)")
  writeFixture(
    root,
    "framerail/src/lib/server/security-headers.ts",
    [
      "cross-origin-opener-policy",
      "referrer-policy",
      "x-content-type-options",
      "x-frame-options",
      "strict-transport-security"
    ].join("\n")
  )
  writeFixture(root, "framerail/src/routes/(native)/[x+2d]/status/+page.server.ts", "return status()")
  writeFixture(
    root,
    "framerail/tests/basic.test.ts",
    assertionFree ? "export const fixture = true" : "import assert from 'node:assert'; assert.equal(1, 1)"
  )
  return root
}

test("release readiness passes a complete repository fixture", () => {
  const root = createReleaseFixture()
  assert.deepEqual(verifyReleaseReadiness(root), {
    ok: true,
    stage1Ok: true,
    stage2Ok: true,
    qualityOk: true,
    scannedUnitTests: 1,
    failures: []
  })
})

test("release readiness reports missing files, empty locales, wiring gaps, and assertion-free tests", () => {
  const root = createReleaseFixture({ assertionFree: true })
  rmSync(path.join(root, STAGE_1_REQUIRED_FILES[0]))
  writeFileSync(path.join(root, "locales/fluent/base/en.ftl"), "   ")
  writeFileSync(path.join(root, "framerail/src/hooks.server.ts"), "export const handle = () => undefined")
  writeFileSync(path.join(root, "framerail/src/lib/server/security-headers.ts"), "x-frame-options")
  writeFileSync(path.join(root, "framerail/src/routes/(native)/[x+2d]/status/+page.server.ts"), "return null")

  const report = verifyReleaseReadiness(root)
  assert.equal(report.ok, false)
  assert.equal(report.stage1Ok, false)
  assert.equal(report.stage2Ok, true)
  assert.equal(report.qualityOk, false)
  assert.ok(report.failures.some((failure) => failure.check === "file" && failure.path === STAGE_1_REQUIRED_FILES[0]))
  assert.ok(report.failures.some((failure) => failure.check === "locale" && failure.path === "locales/fluent/base/en.ftl"))
  assert.ok(report.failures.some((failure) => failure.check === "security" && failure.path.endsWith("hooks.server.ts")))
  assert.ok(report.failures.some((failure) => failure.check === "health"))
  assert.ok(report.failures.some((failure) => failure.check === "test-assertions"))
})

test("unit assertion audit follows a test barrel and reports missing delegated targets", () => {
  const root = temporaryDirectory()
  writeFixture(root, "framerail/tests/entry.test.ts", 'import "./child.test.ts"')
  writeFixture(root, "framerail/tests/child.test.ts", "export const noAssertions = true")
  writeFixture(root, "framerail/tests/missing.test.js", 'import "./does-not-exist.test.js"')

  assert.deepEqual(auditFramerailUnitTestAssertions(root), {
    scanned: 3,
    assertionFree: ["framerail/tests/child.test.ts", "framerail/tests/does-not-exist.test.js"]
  })
})

test("UI localization audit finds markers in source and Fluent files plus missing catalogs", () => {
  const root = temporaryDirectory()
  writeFixture(root, "framerail/src/clean.svelte", "<p>Translated</p>")
  writeFixture(root, "framerail/src/marked.ts", "const label = 'UT: translate me'\nUNTRANSLATED: text")
  writeFixture(root, "framerail/src/unified-l10n.ts", "UT: intentionally ignored")
  writeFixture(root, "framerail/src/node_modules/dependency.ts", "UT: ignored dependency")
  writeFixture(root, "locales/fluent/base/en.ftl", "base = Base")
  writeFixture(root, "locales/fluent/base/ja.ftl", "base = Japanese")
  writeFixture(root, "locales/fluent/missing/ja.ftl", "missing = Japanese")

  assert.deepEqual(auditUiLocalization(root), [
    {
      file: "framerail/src/marked.ts",
      line: 1,
      reason: "Found UT:/UNTRANSLATED: marker in UI/localization source"
    },
    {
      file: "framerail/src/marked.ts",
      line: 2,
      reason: "Found UT:/UNTRANSLATED: marker in UI/localization source"
    },
    {
      file: "locales/fluent/missing",
      line: 1,
      reason: "Missing baseline en.ftl catalog for domain"
    }
  ])
})

test("UI localization audit returns no violations for translated sources and complete catalogs", () => {
  const root = temporaryDirectory()
  writeFixture(root, "framerail/src/app.svelte", "<p>Translated</p>")
  writeFixture(root, "locales/fluent/base/en.ftl", "base = Base")
  assert.deepEqual(auditUiLocalization(root), [])
})

test("TSDoc comment validation enforces tags, returns, types, param hyphens, links, and code fences", () => {
  assert.deepEqual(validateTsdocComment([
    "@return a value",
    "@param value description without a hyphen",
    "@returns {string} typed",
    "@throws {Error} typed",
    "@unknown unsupported",
    "{@link Missing target"
  ].join("\n")), [
    "Use TSDoc '@returns' instead of JSDoc '@return'.",
    "Unsupported TSDoc tag '@return'.",
    "TSDoc '@param value' must separate the description with a hyphen ('-').",
    "Omit JSDoc '{Type}' annotations in TSDoc tags; rely on TypeScript types instead.",
    "Omit JSDoc '{Type}' annotations in TSDoc tags; rely on TypeScript types instead.",
    "Unsupported TSDoc tag '@unknown'.",
    "Unclosed inline '{@link ...}' TSDoc tag."
  ])

  assert.deepEqual(validateTsdocComment([
    "@param value - documented",
    "@returns documented",
    "```",
    "@return ignored inside a fence",
    "```",
    "@remarks allowed"
  ].join("\n")), [])
})

test("TSDoc source lint reports diagnostics at the doc comment line", () => {
  const source = [
    "const first = 1",
    "/**",
    " * @return wrong",
    " */",
    "const second = 2",
    "/** @unknown bad */"
  ].join("\n")

  assert.deepEqual(lintTsdocSource(source), [
    { line: 2, message: "Use TSDoc '@returns' instead of JSDoc '@return'." },
    { line: 2, message: "Unsupported TSDoc tag '@return'." },
    { line: 6, message: "Unsupported TSDoc tag '@unknown'." }
  ])
})

test("TSDoc ESLint rule reports violations from block comments", () => {
  const reported = []
  const rule = tsdocPlugin.rules.syntax.create({
    sourceCode: {
      getAllComments: () => [
        { type: "Line", value: " @return ignored", loc: { start: { line: 1 }, end: { line: 1 } } },
        { type: "Block", value: "* @return wrong", loc: { start: { line: 2 }, end: { line: 2 } } }
      ]
    },
    report(diagnostic) {
      reported.push(diagnostic)
    }
  })

  rule.Program()
  assert.equal(reported.length, 2)
  assert.equal(reported[0].message, "Use TSDoc '@returns' instead of JSDoc '@return'.")
  assert.equal(reported[1].message, "Unsupported TSDoc tag '@return'.")
})
