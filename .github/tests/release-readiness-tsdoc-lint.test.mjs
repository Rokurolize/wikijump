import assert from "node:assert/strict"
import { spawnSync } from "node:child_process"
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs"
import os from "node:os"
import path from "node:path"
import test, { afterEach } from "node:test"
import { fileURLToPath } from "node:url"

import {
  STAGE_1_LOCALE_DOMAINS,
  STAGE_1_REQUIRED_FILES,
  STAGE_2_LOCALE_DOMAINS,
  STAGE_2_REQUIRED_FILES,
  auditFramerailUnitTestAssertions,
  verifyReleaseReadiness
} from "../../scripts/check-release-readiness.mjs"
import {
  ALLOWED_TSDOC_TAGS,
  lintTsdocSource,
  tsdocPlugin,
  validateTsdocComment
} from "../../scripts/tsdoc-lint.mjs"

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..")
const readinessScript = path.join(repoRoot, "scripts/check-release-readiness.mjs")
const tsdocScript = path.join(repoRoot, "scripts/tsdoc-lint.mjs")
const temporaryDirectories = []

afterEach(() => {
  for (const directory of temporaryDirectories.splice(0)) {
    rmSync(directory, { recursive: true, force: true })
  }
})

function temporaryDirectory() {
  const directory = mkdtempSync(path.join(os.tmpdir(), "wikijump-release-tsdoc-tests-"))
  temporaryDirectories.push(directory)
  return directory
}

function writeFixture(root, relativePath, content = "fixture") {
  const fullPath = path.join(root, relativePath)
  mkdirSync(path.dirname(fullPath), { recursive: true })
  writeFileSync(fullPath, content)
}

function populateReleaseFixture(root, { assertionFree = false } = {}) {
  for (const relativePath of [...STAGE_1_REQUIRED_FILES, ...STAGE_2_REQUIRED_FILES]) {
    writeFixture(root, relativePath)
  }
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

function createReleaseFixture(options) {
  return populateReleaseFixture(temporaryDirectory(), options)
}

function runReadinessCli(root) {
  mkdirSync(path.join(root, "scripts"), { recursive: true })
  copyFileSync(readinessScript, path.join(root, "scripts/check-release-readiness.mjs"))
  return spawnSync(process.execPath, [path.join(root, "scripts/check-release-readiness.mjs")], {
    cwd: root,
    encoding: "utf8"
  })
}

function runTsdocCli(args, cwd = repoRoot) {
  return spawnSync(process.execPath, [tsdocScript, ...args], { cwd, encoding: "utf8" })
}

test("release readiness exports unique required file manifests and locale domain lists", () => {
  assert.ok(STAGE_1_REQUIRED_FILES.length > 0)
  assert.ok(STAGE_2_REQUIRED_FILES.length > 0)
  assert.ok(STAGE_1_LOCALE_DOMAINS.length > 0)
  assert.ok(STAGE_2_LOCALE_DOMAINS.length > 0)

  assert.equal(new Set(STAGE_1_REQUIRED_FILES).size, STAGE_1_REQUIRED_FILES.length)
  assert.equal(new Set(STAGE_2_REQUIRED_FILES).size, STAGE_2_REQUIRED_FILES.length)
  assert.equal(new Set(STAGE_1_LOCALE_DOMAINS).size, STAGE_1_LOCALE_DOMAINS.length)
  assert.equal(new Set(STAGE_2_LOCALE_DOMAINS).size, STAGE_2_LOCALE_DOMAINS.length)

  for (const relativePath of [...STAGE_1_REQUIRED_FILES, ...STAGE_2_REQUIRED_FILES]) {
    assert.equal(path.isAbsolute(relativePath), false, relativePath)
    assert.notEqual(relativePath.length, 0)
  }
  for (const domain of [...STAGE_1_LOCALE_DOMAINS, ...STAGE_2_LOCALE_DOMAINS]) {
    assert.notEqual(domain.length, 0)
  }
  assert.equal(STAGE_1_REQUIRED_FILES.some((item) => STAGE_2_REQUIRED_FILES.includes(item)), false)
  assert.equal(STAGE_1_LOCALE_DOMAINS.some((item) => STAGE_2_LOCALE_DOMAINS.includes(item)), false)
})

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

test("release readiness reports a missing stage-one required file without flagging stage two", () => {
  const root = createReleaseFixture()
  const missingPath = STAGE_1_REQUIRED_FILES[0]
  rmSync(path.join(root, missingPath))

  const report = verifyReleaseReadiness(root)
  assert.equal(report.ok, false)
  assert.equal(report.stage1Ok, false)
  assert.equal(report.stage2Ok, true)
  assert.equal(report.qualityOk, true)
  assert.equal(report.scannedUnitTests, 1)
  assert.deepEqual(report.failures, [
    {
      stage: "stage1",
      check: "file",
      path: missingPath,
      message: `missing required file: ${missingPath}`
    }
  ])
})

test("release readiness reports a missing stage-two required file without flagging stage one", () => {
  const root = createReleaseFixture()
  const missingPath = STAGE_2_REQUIRED_FILES[0]
  rmSync(path.join(root, missingPath))

  const report = verifyReleaseReadiness(root)
  assert.equal(report.ok, false)
  assert.equal(report.stage1Ok, true)
  assert.equal(report.stage2Ok, false)
  assert.equal(report.qualityOk, true)
  assert.deepEqual(report.failures, [
    {
      stage: "stage2",
      check: "file",
      path: missingPath,
      message: `missing required file: ${missingPath}`
    }
  ])
})

test("release readiness reports missing stage-one and stage-two locale catalogs", () => {
  const root = createReleaseFixture()
  const stage1Locale = `locales/fluent/${STAGE_1_LOCALE_DOMAINS[0]}/en.ftl`
  const stage2Locale = `locales/fluent/${STAGE_2_LOCALE_DOMAINS[0]}/en.ftl`
  rmSync(path.join(root, stage1Locale))
  rmSync(path.join(root, stage2Locale))

  const report = verifyReleaseReadiness(root)
  assert.equal(report.ok, false)
  assert.equal(report.stage1Ok, false)
  assert.equal(report.stage2Ok, false)
  assert.equal(report.qualityOk, true)
  assert.deepEqual(report.failures, [
    {
      stage: "stage1",
      check: "locale",
      path: stage1Locale,
      message: `missing English Fluent catalog: ${stage1Locale}`
    },
    {
      stage: "stage2",
      check: "locale",
      path: stage2Locale,
      message: `missing English Fluent catalog: ${stage2Locale}`
    }
  ])
})

test("release readiness reports whitespace-only locale catalogs as empty", () => {
  const root = createReleaseFixture()
  const localePath = `locales/fluent/${STAGE_1_LOCALE_DOMAINS[0]}/en.ftl`
  writeFixture(root, localePath, " \n\t\n")

  const report = verifyReleaseReadiness(root)
  assert.equal(report.ok, false)
  assert.equal(report.stage1Ok, false)
  assert.equal(report.stage2Ok, true)
  assert.deepEqual(report.failures, [
    {
      stage: "stage1",
      check: "locale",
      path: localePath,
      message: `empty English Fluent catalog: ${localePath}`
    }
  ])
})

test("release readiness reports missing hooks security header wiring", () => {
  const root = createReleaseFixture()
  writeFixture(root, "framerail/src/hooks.server.ts", "export const handle = () => undefined")

  const report = verifyReleaseReadiness(root)
  assert.equal(report.ok, false)
  assert.equal(report.stage1Ok, false)
  assert.equal(report.stage2Ok, true)
  assert.deepEqual(report.failures, [
    {
      stage: "stage1",
      check: "security",
      path: "framerail/src/hooks.server.ts",
      message: "hooks.server.ts must apply static security headers"
    }
  ])
})

test("release readiness reports every missing required security header in order", () => {
  const root = createReleaseFixture()
  writeFixture(
    root,
    "framerail/src/lib/server/security-headers.ts",
    "x-frame-options\nreferrer-policy"
  )

  const report = verifyReleaseReadiness(root)
  assert.equal(report.ok, false)
  assert.equal(report.stage1Ok, false)
  assert.deepEqual(
    report.failures.map((failure) => failure.message),
    [
      "security-headers.ts missing required header: cross-origin-opener-policy",
      "security-headers.ts missing required header: x-content-type-options",
      "security-headers.ts missing required header: strict-transport-security"
    ]
  )
  assert.ok(report.failures.every((failure) => failure.stage === "stage1" && failure.check === "security"))
})

test("release readiness reports status route health query wiring gaps", () => {
  const root = createReleaseFixture()
  const statusPath = "framerail/src/routes/(native)/[x+2d]/status/+page.server.ts"
  writeFixture(root, statusPath, "return null")

  const report = verifyReleaseReadiness(root)
  assert.equal(report.ok, false)
  assert.equal(report.stage1Ok, false)
  assert.deepEqual(report.failures, [
    {
      stage: "stage1",
      check: "health",
      path: statusPath,
      message: "status route must query Deepwell status RPC"
    }
  ])
})

test("release readiness reports absent wiring files only as missing required files", () => {
  const root = createReleaseFixture()
  const absentPaths = [
    "framerail/src/routes/(native)/[x+2d]/status/+page.server.ts",
    "framerail/src/hooks.server.ts",
    "framerail/src/lib/server/security-headers.ts"
  ]
  for (const relativePath of absentPaths) {
    rmSync(path.join(root, relativePath))
  }

  const report = verifyReleaseReadiness(root)
  assert.equal(report.ok, false)
  assert.equal(report.stage1Ok, false)
  assert.deepEqual(
    report.failures.map((failure) => ({ check: failure.check, path: failure.path })),
    absentPaths.map((relativePath) => ({ check: "file", path: relativePath }))
  )
})

test("unit assertion audit returns an empty result when framerail tests are absent", () => {
  const root = createReleaseFixture()
  rmSync(path.join(root, "framerail/tests"), { recursive: true, force: true })

  assert.deepEqual(auditFramerailUnitTestAssertions(root), { scanned: 0, assertionFree: [] })
  const report = verifyReleaseReadiness(root)
  assert.equal(report.ok, true)
  assert.equal(report.scannedUnitTests, 0)
})

test("unit assertion audit scans only top-level .test.ts and .test.js files in sorted order", () => {
  const root = temporaryDirectory()
  writeFixture(root, "framerail/tests/a.test.js", "expect(1).toBe(1)")
  writeFixture(root, "framerail/tests/m.test.ts", "export const noAssertions = true")
  writeFixture(root, "framerail/tests/z.test.ts", "export const alsoNoAssertions = true")
  writeFixture(root, "framerail/tests/notes.md", "assert.equal(1, 1)")
  writeFixture(root, "framerail/tests/helper.ts", "export const helper = true")
  writeFixture(root, "framerail/tests/suite.test.mjs", "export const suite = true")
  writeFixture(root, "framerail/tests/component.test.tsx", "export const component = true")
  writeFixture(root, "framerail/tests/nested/inside.test.ts", "export const nested = true")

  assert.deepEqual(auditFramerailUnitTestAssertions(root), {
    scanned: 3,
    assertionFree: ["framerail/tests/m.test.ts", "framerail/tests/z.test.ts"]
  })
})

test("unit assertion audit accepts assert and expect call forms and flags assertion-free sources", () => {
  const root = temporaryDirectory()
  writeFixture(root, "framerail/tests/bare.test.ts", "const value = assert\nconst other = expect")
  writeFixture(root, "framerail/tests/call.test.ts", "assert(1)")
  writeFixture(root, "framerail/tests/expect-call.test.ts", "expect (1)")
  writeFixture(root, "framerail/tests/expect-member.test.ts", "expect(1).toEqual(1)")
  writeFixture(root, "framerail/tests/member.test.ts", "assert.equal(1, 1)")
  writeFixture(root, "framerail/tests/nested.test.ts", "obj.expect(1)")
  writeFixture(root, "framerail/tests/none.test.ts", "assertEqual(1, 1)")
  writeFixture(root, "framerail/tests/string.test.ts", 'const message = "assert.equal"')
  writeFixture(root, "framerail/tests/word.test.ts", "myassert.equal(1, 1)")

  assert.deepEqual(auditFramerailUnitTestAssertions(root), {
    scanned: 9,
    assertionFree: [
      "framerail/tests/bare.test.ts",
      "framerail/tests/none.test.ts",
      "framerail/tests/word.test.ts"
    ]
  })
})

test("unit assertion audit follows test barrel imports and reports missing delegated targets", () => {
  const root = temporaryDirectory()
  writeFixture(root, "framerail/tests/child.test.ts", "import assert from 'node:assert'; assert.equal(1, 1)")
  writeFixture(root, "framerail/tests/entry.test.ts", 'import "./child.test.ts"\n')
  writeFixture(root, "framerail/tests/missing-entry.test.ts", "import './missing-child.test.js';\n")
  writeFixture(root, "framerail/tests/nested-entry.test.ts", 'import "./sub/child.test.ts"')
  writeFixture(root, "framerail/tests/sub/child.test.ts", "expect(true).toBe(true)")

  assert.deepEqual(auditFramerailUnitTestAssertions(root), {
    scanned: 5,
    assertionFree: ["framerail/tests/missing-child.test.js"]
  })
})

test("unit assertion audit deduplicates shared delegated test targets", () => {
  const root = temporaryDirectory()
  writeFixture(root, "framerail/tests/first.test.ts", 'import "./shared.test.ts"')
  writeFixture(root, "framerail/tests/second.test.ts", 'import "./shared.test.ts"')
  writeFixture(root, "framerail/tests/shared.test.ts", "export const noAssertions = true")

  assert.deepEqual(auditFramerailUnitTestAssertions(root), {
    scanned: 3,
    assertionFree: ["framerail/tests/shared.test.ts"]
  })
})

test("unit assertion audit ignores delegated imports when the importer has its own assertions", () => {
  const root = temporaryDirectory()
  writeFixture(root, "framerail/tests/entry.test.ts", 'import "./missing.test.ts"\nassert.ok(true)')

  assert.deepEqual(auditFramerailUnitTestAssertions(root), { scanned: 1, assertionFree: [] })
})

test("unit assertion audit only follows full-line side-effect import statements", () => {
  const root = temporaryDirectory()
  writeFixture(root, "framerail/tests/child.test.ts", "assert.equal(1, 1)")
  writeFixture(root, "framerail/tests/inline.test.ts", 'const loaded = import("./child.test.ts")')
  writeFixture(root, "framerail/tests/named.test.ts", 'import { value } from "./child.test.ts"')
  writeFixture(root, "framerail/tests/trailing.test.ts", 'import "./child.test.ts" // trailing')

  assert.deepEqual(auditFramerailUnitTestAssertions(root), {
    scanned: 4,
    assertionFree: [
      "framerail/tests/inline.test.ts",
      "framerail/tests/named.test.ts",
      "framerail/tests/trailing.test.ts"
    ]
  })
})

test("release readiness aggregates stage-one, stage-two, and quality failures", () => {
  const root = createReleaseFixture({ assertionFree: true })
  const missingPath = STAGE_1_REQUIRED_FILES[0]
  const stage2Locale = `locales/fluent/${STAGE_2_LOCALE_DOMAINS[0]}/en.ftl`
  rmSync(path.join(root, missingPath))
  writeFixture(root, stage2Locale, " ")

  const report = verifyReleaseReadiness(root)
  assert.equal(report.ok, false)
  assert.equal(report.stage1Ok, false)
  assert.equal(report.stage2Ok, false)
  assert.equal(report.qualityOk, false)
  assert.equal(report.scannedUnitTests, 1)
  assert.deepEqual(report.failures, [
    {
      stage: "stage1",
      check: "file",
      path: missingPath,
      message: `missing required file: ${missingPath}`
    },
    {
      stage: "stage2",
      check: "locale",
      path: stage2Locale,
      message: `empty English Fluent catalog: ${stage2Locale}`
    },
    {
      stage: "quality",
      check: "test-assertions",
      path: "framerail/tests/basic.test.ts",
      message: "unit test file has no assert/expect calls: framerail/tests/basic.test.ts"
    }
  ])
})

test("release readiness CLI exits successfully on a complete fake repository", () => {
  const root = populateReleaseFixture(temporaryDirectory())
  const result = runReadinessCli(root)
  assert.equal(result.status, 0, result.stderr)
  assert.equal(result.stderr, "")
  assert.equal(
    result.stdout,
    "release readiness: ok (stage1=pass, stage2=pass, quality=pass, unit_tests_audited=1)\n"
  )
})

test("release readiness CLI reports failures and exits failed on a broken fake repository", () => {
  const root = populateReleaseFixture(temporaryDirectory(), { assertionFree: true })
  const missingPath = STAGE_1_REQUIRED_FILES[0]
  rmSync(path.join(root, missingPath))
  writeFixture(root, "locales/fluent/base/en.ftl", "   ")

  const result = runReadinessCli(root)
  assert.equal(result.status, 1)
  assert.equal(result.stdout, "")
  assert.equal(
    result.stderr,
    [
      `[stage1:file] missing required file: ${missingPath}`,
      "[stage1:locale] empty English Fluent catalog: locales/fluent/base/en.ftl",
      "[quality:test-assertions] unit test file has no assert/expect calls: framerail/tests/basic.test.ts",
      "release readiness: 3 failure(s)",
      ""
    ].join("\n")
  )
})

test("TSDoc lint exports the allowed tag set", () => {
  assert.ok(ALLOWED_TSDOC_TAGS instanceof Set)
  assert.ok(ALLOWED_TSDOC_TAGS.size > 0)
  for (const tag of ["@param", "@returns", "@throws", "@typeParam", "@remarks", "@svelte", "@wikidot"]) {
    assert.equal(ALLOWED_TSDOC_TAGS.has(tag), true, tag)
  }
  assert.equal(ALLOWED_TSDOC_TAGS.has("@return"), false)
  assert.equal(ALLOWED_TSDOC_TAGS.has("@Param"), false)
})

test("TSDoc validation accepts every allowed tag without violations", () => {
  for (const tag of ALLOWED_TSDOC_TAGS) {
    let line = `${tag} description`
    if (tag === "@param") line = "@param value - description"
    else if (tag === "@typeParam") line = "@typeParam T - description"
    else if (tag === "@returns") line = "@returns description"
    else if (tag === "@throws") line = "@throws Error description"
    else if (tag === "@see") line = "@see Other"
    else if (tag === "@link") line = "@link Other"
    assert.deepEqual(validateTsdocComment(line), [], tag)
  }
})

test("TSDoc validation accepts empty comments, plain prose, and inline tag mentions", () => {
  assert.deepEqual(validateTsdocComment(""), [])
  assert.deepEqual(validateTsdocComment("   \n\t\n"), [])
  assert.deepEqual(validateTsdocComment("Plain description"), [])
  assert.deepEqual(validateTsdocComment("See @return and @param {string} x in prose"), [])
})

test("TSDoc validation strips CRLF line endings and block comment star prefixes", () => {
  assert.deepEqual(
    validateTsdocComment("* @return crlf\r\n * prose line\r\n\t* @param value description\r\n"),
    [
      "Use TSDoc '@returns' instead of JSDoc '@return'.",
      "Unsupported TSDoc tag '@return'.",
      "TSDoc '@param value' must separate the description with a hyphen ('-')."
    ]
  )
  assert.deepEqual(validateTsdocComment("\n * @unknown bad\n"), ["Unsupported TSDoc tag '@unknown'."])
})

test("TSDoc validation enforces @returns over @return and rejects unsupported return tags", () => {
  assert.deepEqual(validateTsdocComment("@return value"), [
    "Use TSDoc '@returns' instead of JSDoc '@return'.",
    "Unsupported TSDoc tag '@return'."
  ])
  assert.deepEqual(validateTsdocComment("@returns value"), [])
  assert.deepEqual(validateTsdocComment("@returns"), [])
  assert.deepEqual(validateTsdocComment("@returnType value"), ["Unsupported TSDoc tag '@returnType'."])
  assert.deepEqual(validateTsdocComment("@returnsFoo value"), ["Unsupported TSDoc tag '@returnsFoo'."])
  assert.deepEqual(validateTsdocComment("@returnValue value"), ["Unsupported TSDoc tag '@returnValue'."])
})

test("TSDoc validation rejects JSDoc type annotations on typed tags", () => {
  const message = "Omit JSDoc '{Type}' annotations in TSDoc tags; rely on TypeScript types instead."
  assert.deepEqual(
    validateTsdocComment(
      [
        "@param {string} value",
        "@returns {string}",
        "@throws {Error} boom",
        "@typeParam {T}",
        "@param {string} value - described"
      ].join("\n")
    ),
    [message, message, message, message, message]
  )
  assert.deepEqual(validateTsdocComment("@returns {}"), [])
})

test("TSDoc validation enforces hyphen separation for @param descriptions", () => {
  for (const line of [
    "@param value",
    "@param value - description",
    "@param value -description",
    "@param value -",
    "@param $name - description",
    "@param _name - description"
  ]) {
    assert.deepEqual(validateTsdocComment(line), [], line)
  }
  assert.deepEqual(validateTsdocComment("@param value description"), [
    "TSDoc '@param value' must separate the description with a hyphen ('-')."
  ])
  assert.deepEqual(validateTsdocComment("@param value — description"), [
    "TSDoc '@param value' must separate the description with a hyphen ('-')."
  ])
  assert.deepEqual(validateTsdocComment("@param camelCase desc"), [
    "TSDoc '@param camelCase' must separate the description with a hyphen ('-')."
  ])
})

test("TSDoc validation rejects unsupported and case-sensitive tags", () => {
  assert.deepEqual(validateTsdocComment("@unknown value"), ["Unsupported TSDoc tag '@unknown'."])
  assert.deepEqual(validateTsdocComment("@Param value"), ["Unsupported TSDoc tag '@Param'."])
  assert.deepEqual(validateTsdocComment("@foo-bar value"), ["Unsupported TSDoc tag '@foo'."])
  assert.deepEqual(validateTsdocComment("@123 value"), [])
  assert.deepEqual(validateTsdocComment("@ value"), [])
})

test("TSDoc validation detects unclosed inline links while accepting closed links", () => {
  assert.deepEqual(validateTsdocComment("{@link Foo}"), [])
  assert.deepEqual(validateTsdocComment("{@link Foo | label}"), [])
  assert.deepEqual(validateTsdocComment("Use {@link Foo} and {@link Bar} safely"), [])
  assert.deepEqual(validateTsdocComment("{@link}"), [])
  assert.deepEqual(validateTsdocComment("{@linkFoo}"), [])
  assert.deepEqual(validateTsdocComment("{@link Foo"), ["Unclosed inline '{@link ...}' TSDoc tag."])
  assert.deepEqual(validateTsdocComment("{@link"), ["Unclosed inline '{@link ...}' TSDoc tag."])
  assert.deepEqual(
    validateTsdocComment("See {@link Foo} then {@link Bar\n{@link Baz"),
    ["Unclosed inline '{@link ...}' TSDoc tag.", "Unclosed inline '{@link ...}' TSDoc tag."]
  )
})

test("TSDoc validation ignores violations inside fenced code blocks", () => {
  assert.deepEqual(
    validateTsdocComment(
      [
        "@unknown before",
        "```ts",
        "@return bad",
        "@param value description",
        "{@link broken",
        "```",
        "@unknown after",
        "~~~",
        "```",
        "@return hidden"
      ].join("\n")
    ),
    ["Unsupported TSDoc tag '@unknown'.", "Unsupported TSDoc tag '@unknown'."]
  )
})

test("TSDoc source lint collects every doc comment diagnostic at its start line", () => {
  const source = [
    "// @return in a line comment",
    "/* @return in a regular block comment */",
    "const first = 1",
    "/**",
    " * @return wrong",
    " * @param value description",
    " */",
    "const second = 2",
    "/** @returns {string} typed */",
    "/** @unknown bad */"
  ].join("\n")

  assert.deepEqual(lintTsdocSource(source), [
    { line: 4, message: "Use TSDoc '@returns' instead of JSDoc '@return'." },
    { line: 4, message: "Unsupported TSDoc tag '@return'." },
    { line: 4, message: "TSDoc '@param value' must separate the description with a hyphen ('-')." },
    { line: 9, message: "Omit JSDoc '{Type}' annotations in TSDoc tags; rely on TypeScript types instead." },
    { line: 10, message: "Unsupported TSDoc tag '@unknown'." }
  ])
  assert.deepEqual(lintTsdocSource("const a = 1\r\n/** @unknown bad */"), [
    { line: 2, message: "Unsupported TSDoc tag '@unknown'." }
  ])
})

test("TSDoc ESLint rule exposes metadata and reports only TSDoc block comments", () => {
  const rule = tsdocPlugin.rules.syntax
  assert.deepEqual(rule.meta, {
    type: "suggestion",
    docs: {
      description: "Enforce TSDoc comment syntax on TypeScript doc comments"
    },
    schema: []
  })
  assert.equal(typeof rule.create, "function")

  const reported = []
  const loc = (line) => ({ start: { line, column: 1 }, end: { line, column: 1 } })
  const visitor = rule.create({
    sourceCode: {
      getAllComments: () => [
        { type: "Line", value: "* @return line", loc: loc(1) },
        { type: "Block", value: " regular block @return", loc: loc(2) },
        { type: "Block", value: "* @return wrong", loc: loc(3) },
        { type: "Block", value: "*\n * @unknown bad", loc: loc(4) }
      ]
    },
    report(diagnostic) {
      reported.push(diagnostic)
    }
  })
  assert.equal(typeof visitor.Program, "function")
  visitor.Program()

  assert.deepEqual(reported, [
    {
      loc: loc(3),
      message: "Use TSDoc '@returns' instead of JSDoc '@return'."
    },
    {
      loc: loc(3),
      message: "Unsupported TSDoc tag '@return'."
    },
    {
      loc: loc(4),
      message: "Unsupported TSDoc tag '@unknown'."
    }
  ])
})

test("TSDoc ESLint rule accepts clean TSDoc block comments without reporting", () => {
  const reported = []
  const visitor = tsdocPlugin.rules.syntax.create({
    sourceCode: {
      getAllComments: () => [
        {
          type: "Block",
          value: "* @param value - described\n * @returns value",
          loc: { start: { line: 1 }, end: { line: 2 } }
        }
      ]
    },
    report(diagnostic) {
      reported.push(diagnostic)
    }
  })
  visitor.Program()
  assert.deepEqual(reported, [])
})

test("TSDoc CLI lints explicit files and returns success for clean files", () => {
  const root = temporaryDirectory()
  const badFile = path.join(root, "bad.ts")
  const cleanFile = path.join(root, "clean.ts")
  writeFileSync(badFile, "/**\n * @return wrong\n */\nexport const x = 1\n")
  writeFileSync(cleanFile, "/** @param value - described */\nexport const y = 2\n")

  const badRun = runTsdocCli([badFile, cleanFile])
  assert.equal(badRun.status, 1)
  assert.equal(badRun.stdout, "")
  assert.equal(
    badRun.stderr,
    [
      `${badFile}:1: Use TSDoc '@returns' instead of JSDoc '@return'.`,
      `${badFile}:1: Unsupported TSDoc tag '@return'.`,
      ""
    ].join("\n")
  )

  const cleanRun = runTsdocCli([cleanFile])
  assert.equal(cleanRun.status, 0, cleanRun.stderr)
  assert.equal(cleanRun.stdout, "")
  assert.equal(cleanRun.stderr, "")
})

test("TSDoc CLI defaults to src and skips excluded directories, declarations, and non-TypeScript files", () => {
  const root = temporaryDirectory()
  writeFixture(root, "src/clean.ts", "/** @param value - ok */\nexport const ok = true\n")
  writeFixture(root, "src/nested/bad.ts", "/** @unknown nope */\nexport const bad = true\n")
  writeFixture(root, "src/nested/deep/bad2.ts", "/** @return wrong */\nexport const bad2 = true\n")
  writeFixture(root, "src/nested/also-clean.js", "/** @unknown ignored */")
  writeFixture(root, "src/types.d.ts", "/** @unknown declaration */")
  writeFixture(root, "src/node_modules/dep.ts", "/** @unknown dependency */")
  writeFixture(root, "src/.svelte-kit/generated.ts", "/** @unknown generated */")
  writeFixture(root, "src/build/out.ts", "/** @unknown build */")
  writeFixture(root, "src/readme.md", "@unknown markdown")

  const dirtyRun = runTsdocCli([], root)
  assert.equal(dirtyRun.status, 1)
  assert.equal(dirtyRun.stdout, "")
  const expectedLines = [
    `${path.join(root, "src/nested/bad.ts")}:1: Unsupported TSDoc tag '@unknown'.`,
    `${path.join(root, "src/nested/deep/bad2.ts")}:1: Use TSDoc '@returns' instead of JSDoc '@return'.`,
    `${path.join(root, "src/nested/deep/bad2.ts")}:1: Unsupported TSDoc tag '@return'.`
  ]
  assert.deepEqual(dirtyRun.stderr.trimEnd().split("\n").sort(), [...expectedLines].sort())

  rmSync(path.join(root, "src/nested"), { recursive: true, force: true })
  const cleanRun = runTsdocCli([], root)
  assert.equal(cleanRun.status, 0, cleanRun.stderr)
  assert.equal(cleanRun.stdout, "")
  assert.equal(cleanRun.stderr, "")
})

test("TSDoc CLI accepts multiple root targets and reports diagnostics from each", () => {
  const root = temporaryDirectory()
  writeFixture(root, "dirA/badA.ts", "/** @unknown first */")
  writeFixture(root, "dirB/badB.ts", "/** @return second */")
  writeFileSync(path.join(root, "fileC.ts"), "/** @throws {Error} third */")

  const result = runTsdocCli(["dirA", "dirB", "fileC.ts"], root)
  assert.equal(result.status, 1)
  assert.equal(result.stdout, "")
  assert.equal(
    result.stderr,
    [
      `${path.join(root, "dirA/badA.ts")}:1: Unsupported TSDoc tag '@unknown'.`,
      `${path.join(root, "dirB/badB.ts")}:1: Use TSDoc '@returns' instead of JSDoc '@return'.`,
      `${path.join(root, "dirB/badB.ts")}:1: Unsupported TSDoc tag '@return'.`,
      `${path.join(root, "fileC.ts")}:1: Omit JSDoc '{Type}' annotations in TSDoc tags; rely on TypeScript types instead.`,
      ""
    ].join("\n")
  )
})
