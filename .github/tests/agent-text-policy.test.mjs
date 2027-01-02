import assert from "node:assert/strict"
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import path from "node:path"
import { execFileSync, spawnSync } from "node:child_process"
import test from "node:test"
import { fileURLToPath } from "node:url"
import { lintChangeSet, parseDiff, parseNameStatus, proseWrapViolations, pullRequestBodyInputs } from "../../scripts/check-agent-text.mjs"

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..")
const script = path.join(root, "scripts/check-agent-text.mjs")
const letThenMessage = "do not rewrite an `if` into `let _ = (...).then(...)` to hide its false-branch coverage; write a real test or remove the redundant branch"
const letThenSomeMessage = "do not rewrite an `if` into `let _ = (...).then_some(...)` to hide its false-branch coverage; write a real test or remove the redundant branch"
const letOrElseMessage = "do not rewrite an `if` into `let _ = (...).or_else(...)` to hide its false-branch coverage; write a real test or remove the redundant branch"
const intoIterMessage = "do not rewrite `if let` or loops into `.into_iter().for_each(...)` to hide branch coverage; use `for ... in` or `if let Some(...)`"
const rustfmtDirectMessage = "do not add `#[rustfmt::skip]` or `#![rustfmt::skip]`; format the code instead"
const rustfmtCfgAttrMessage = "do not add `#[cfg_attr(..., rustfmt::skip)]`; format the code instead"

function addedFile(filePath, lines) {
  return {
    path: filePath,
    hunks: [lines.map((line, index) => ({ kind: "added", line, number: index + 1 }))]
  }
}

function lint({ rows = [], files = [], prose = [] }) {
  return lintChangeSet(rows, files, prose)
}

test("new documentation and ADR files are rejected while legal, attribution, and skill manifests are allowed", () => {
  const rows = [
    { status: "A", path: "docs/new-guide.md" },
    { status: "A", path: "docs/adr/0001-choice.md" },
    { status: "A", path: "deepwell/README-new.md" },
    { status: "A", path: "deepwell/seeder/ATTRIBUTION.md" },
    { status: "A", path: "LICENSES/New-License.md" },
    { status: "A", path: ".claude/skills/verify-example/SKILL.md" },
  ]
  const violations = lint({ rows })
  assert.deepEqual(violations.map((violation) => violation.path), [
    "docs/new-guide.md",
    "docs/adr/0001-choice.md",
    "deepwell/README-new.md",
  ])
})

test("adjacent added Markdown prose lines are rejected and single-line paragraphs pass", () => {
  const wrapped = addedFile("docs/contributing.md", [
    "This paragraph starts here",
    "and continues on the next line.",
  ])
  assert.equal(lint({ files: [wrapped] }).length, 1)

  const separate = addedFile("docs/contributing.md", [
    "This paragraph is one line.",
    "",
    "This is another paragraph.",
  ])
  assert.equal(lint({ files: [separate] }).length, 0)
})

test("prose input scanning ignores lists and code fences", () => {
  const bad = proseWrapViolations("A paragraph starts\nand continues here.\n", "pull request body")
  assert.equal(bad.length, 1)
  const good = proseWrapViolations("- item line\n- next item\n```\ncode\ncode\n```\nOne paragraph.\n\nNext paragraph.\n", "pull request body")
  assert.equal(good.length, 0)
})

test("dependabot pull request bodies are exempt from hard-wrap checks", () => {
  const body = "A paragraph starts\nand continues here.\n"
  for (const login of ["dependabot[bot]", "app/dependabot"]) {
    const inputs = pullRequestBodyInputs({ pull_request: { body, user: { login } } })
    assert.deepEqual(inputs, [])
    assert.equal(lint({ prose: inputs }).length, 0)
  }
  const human = pullRequestBodyInputs({ pull_request: { body, user: { login: "Rokurolize" } } })
  assert.equal(human.length, 1)
  assert.equal(lint({ prose: human }).length, 1)
})

test("the dependabot body exemption does not loosen source-file checks", () => {
  const wrapped = addedFile("docs/contributing.md", [
    "This paragraph starts here",
    "and continues on the next line.",
  ])
  const inputs = pullRequestBodyInputs({
    pull_request: { body: "A paragraph starts\nand continues here.\n", user: { login: "dependabot[bot]" } },
  })
  const violations = lint({ files: [wrapped], prose: inputs })
  assert.equal(violations.length, 1)
  assert.equal(violations[0].path, "docs/contributing.md")
})

test("machine-generated Devin session footers are exempt from hard-wrap checks", () => {
  const footer = "Link to Devin session: https://app.devin.ai/sessions/example\nOpen in Devin Desktop: https://app.devin.ai/desktop/session/example\nRequested by: @Rokurolize"
  const clean = pullRequestBodyInputs({ pull_request: { body: `- One complete item.\n\n${footer}\n`, user: { login: "Rokurolize" } } })
  assert.equal(lint({ prose: clean }).length, 0)
  const wrapped = pullRequestBodyInputs({ pull_request: { body: `A paragraph starts\nand continues here.\n\n${footer}\n`, user: { login: "Rokurolize" } } })
  assert.equal(lint({ prose: wrapped }).length, 1)
  const crlf = pullRequestBodyInputs({ pull_request: { body: `- One complete item.\r\n\r\n${footer.replaceAll("\n", "\r\n")}\r\n`, user: { login: "Rokurolize" } } })
  assert.equal(lint({ prose: crlf }).length, 0)

  const banner = [
    "<!-- devin-bot-banner-begin -->",
    "---",
    "",
    "<p><picture><source srcset=\"https://app.devin.ai/assets/email/devin-mark.png\"><img height=\"63\" alt=\"\" align=\"left\"></picture><strong><a href=\"https://app.devin.ai\">Devin</a> opened this PR for @Rokurolize</strong><br>",
    "Implemented in session <a href=\"https://app.devin.ai/sessions/example\">Example session</a><br>",
    "<a href=\"https://app.devin.ai/review/Rokurolize/wikijump/pull/1\">Review&nbsp;with&nbsp;Devin</a> · <a href=\"https://app.devin.ai/desktop/session/example\">Open&nbsp;in&nbsp;Devin&nbsp;Desktop</a></p>",
    "<!-- devin-bot-banner-end -->",
  ].join("\n")
  const bannerBody = pullRequestBodyInputs({ pull_request: { body: `- One complete item.\n\n${banner}\n`, user: { login: "Rokurolize" } } })
  assert.equal(lint({ prose: bannerBody }).length, 0)
  const wrappedBeforeBanner = pullRequestBodyInputs({ pull_request: { body: `A paragraph starts\nand continues here.\n\n${banner}\n`, user: { login: "Rokurolize" } } })
  assert.equal(lint({ prose: wrappedBeforeBanner }).length, 1)
})

test("coverage-dodge Rust idioms are rejected while idiomatic control flow passes", () => {
  const bad = addedFile("deepwell/src/example.rs", [
    "let _ = (a == b).then(|| step());",
    "let _ = (a == b).then(|| step()).transpose()?.map(|_| ());",
    "rows.last_mut().into_iter().for_each(|row| row.clear());",
  ])
  assert.equal(lint({ files: [bad] }).length, 4)

  const good = addedFile("deepwell/src/example.rs", [
    "if a == b { let _ = step(); }",
    "if let Some(row) = rows.last_mut() { row.clear(); }",
  ])
  assert.equal(lint({ files: [good] }).length, 0)
})

test("multiline coverage-dodge Rust chains are rejected with added-line attribution", () => {
  const bad = addedFile("deepwell/src/example.rs", [
    "let _ = (a == b)",
    "    .then(|| step());",
    "let _ = (a == b)",
    "    .then(|| step())",
    "    .transpose()?",
    "    .map(|_| ());",
    "rows.last_mut()",
    "    // keep going",
    "    .into_iter()",
    "    .for_each(|row| row.retain(|value| !value.trim().is_empty()));",
    "let _ = ((a == b).then(|| step()));",
  ])
  const violations = lint({ files: [bad] })
  assert.deepEqual(violations.map((v) => [v.line, v.message.split(" to ")[0]]), [
    [1, "do not rewrite an `if` into `let _ = (...).then(...)`"],
    [3, "do not rewrite an `if` into `let _ = (...).then(...)`"],
    [11, "do not rewrite an `if` into `let _ = (...).then(...)`"],
    [5, "do not chain `.transpose()?.map(|_| ())`"],
    [9, "do not rewrite `if let` or loops into `.into_iter().for_each(...)`"],
  ])

  const partial = {
    path: "deepwell/src/example.rs",
    hunks: [[
      { kind: "context", line: "rows.last_mut()", number: 10 },
      { kind: "added", line: "    .into_iter()", number: 11 },
      { kind: "context", line: "    .for_each(|row| row.clear());", number: 12 },
    ]],
  }
  assert.deepEqual(lint({ files: [partial] }).map((v) => v.line), [11])

  const contextOnly = {
    path: "deepwell/src/example.rs",
    hunks: [[
      { kind: "context", line: "rows.last_mut()", number: 10 },
      { kind: "context", line: "    .into_iter()", number: 11 },
      { kind: "context", line: "    .for_each(|row| row.clear());", number: 12 },
    ]],
  }
  assert.equal(lint({ files: [contextOnly] }).length, 0)

  const clean = addedFile("deepwell/src/example.rs", [
    "let _ = a;",
    "if b.then(|| step()).is_some() {}",
    "let _ = std::thread::spawn(move || ready.then(|| work()));",
    "let s = \"rows.last_mut().into_iter().for_each(|r| r.clear());\";",
    "let raw = r#\"let _ = (a == b).then(|| step());\"#;",
    "let _ = a",
    "}",
    "fn other() {",
    "    b.then(|| step());",
    "}",
  ])
  assert.equal(lint({ files: [clean] }).length, 0)

  const directory = mkdtempSync(path.join(tmpdir(), "agent-text-raw-string-"))
  try {
    const fixture = path.join(directory, "deepwell/src/fixture.rs")
    mkdirSync(path.dirname(fixture), { recursive: true })
    writeFileSync(fixture, [
      "fn sample() {",
      "    let text = r#\"",
      "line 1",
      "line 2",
      "line 3",
      "rows.last_mut().into_iter().for_each(|r| r.clear());",
      "\"#;",
      "}",
      "",
    ].join("\n"))
    const interior = {
      path: "deepwell/src/fixture.rs",
      hunks: [[
        { kind: "context", line: "line 3", number: 5 },
        { kind: "added", line: "rows.last_mut().into_iter().for_each(|r| r.clear());", number: 6 },
        { kind: "context", line: "\"#;", number: 7 },
      ]],
    }
    assert.equal(lintChangeSet([], [interior], [], directory).length, 0)

    const ordinary = path.join(directory, "deepwell/src/ordinary.rs")
    writeFileSync(ordinary, [
      "fn sample() {",
      "    let text = \"line 0",
      "line 1",
      "line 2",
      "line 3",
      "rows.last_mut().into_iter().for_each(|r| r.clear());",
      "\";",
      "}",
      "",
    ].join("\n"))
    const ordinaryInterior = {
      path: "deepwell/src/ordinary.rs",
      hunks: [[
        { kind: "context", line: "line 3", number: 5 },
        { kind: "added", line: "rows.last_mut().into_iter().for_each(|r| r.clear());", number: 6 },
        { kind: "context", line: "\";", number: 7 },
      ]],
    }
    assert.equal(lintChangeSet([], [ordinaryInterior], [], directory).length, 0)

    const nested = path.join(directory, "deepwell/src/nested.rs")
    writeFileSync(nested, [
      "/* outer",
      "/* inner */",
      "rows.last_mut().into_iter().for_each(|r| r.clear());",
      "*/",
      "",
    ].join("\n"))
    const nestedInterior = {
      path: "deepwell/src/nested.rs",
      hunks: [[
        { kind: "context", line: "/* inner */", number: 2 },
        { kind: "added", line: "rows.last_mut().into_iter().for_each(|r| r.clear());", number: 3 },
        { kind: "context", line: "*/", number: 4 },
      ]],
    }
    assert.equal(lintChangeSet([], [nestedInterior], [], directory).length, 0)
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
})

test("let _ discard detection rejects then, then_some, and or_else while allowing named and ordinary bindings", () => {
  const bad = addedFile("deepwell/src/example.rs", [
    "let _ = (a == b).then(|| step());",
    "let _ = (a == b).then_some(step());",
    "let _ = opt.or_else(|| fallback());",
    "let _ = ((a == b).then_some(step()));",
    "let _ = ((opt).or_else(|| fallback()));",
    "let _ = opt",
    "    .or_else(|| fallback());",
    "let _ = (a == b)",
    "    .then_some(step());",
  ])
  assert.deepEqual(lint({ files: [bad] }).map((v) => [v.line, v.message]), [
    [1, letThenMessage],
    [2, letThenSomeMessage],
    [3, letOrElseMessage],
    [4, letThenSomeMessage],
    [5, letOrElseMessage],
    [6, letOrElseMessage],
    [8, letThenSomeMessage],
  ])

  const good = addedFile("deepwell/src/example.rs", [
    "let _guard = cond.then(|| guard());",
    "let _guard = cond.then_some(guard());",
    "let _guard = opt.or_else(|| fallback());",
    "let value = cond.then(|| step());",
    "let value = cond.then_some(step());",
    "let value = opt.or_else(|| fallback());",
    "if let Some(value) = opt.or_else(|| fallback()) { use_value(value); }",
    "let _ = a;",
    "let s = \"let _ = (a == b).then_some(1);\";",
    "let s = \"let _ = opt.or_else(|| None);\";",
    "/// let _ = opt.or_else(|| None);",
    "let value = 1; /* let _ = (a == b).then_some(1); */",
  ])
  assert.equal(lint({ files: [good] }).length, 0)
})

test("any into_iter().for_each() on added Rust lines is rejected with for-in and if-let guidance", () => {
  const bad = addedFile("deepwell/src/example.rs", [
    "rows.last_mut().into_iter().for_each(|row| row.clear());",
    "rows.into_iter().for_each(|row| row.clear());",
    "values",
    "    .into_iter()",
    "    .for_each(|value| drop(value));",
    "opt.into_iter().for_each(drop);",
    "values . into_iter ( ) . for_each ( |value| drop(value) );",
  ])
  assert.deepEqual(lint({ files: [bad] }).map((v) => [v.line, v.message]), [
    [1, intoIterMessage],
    [2, intoIterMessage],
    [4, intoIterMessage],
    [6, intoIterMessage],
    [7, intoIterMessage],
  ])

  const good = addedFile("deepwell/src/example.rs", [
    "for row in rows { row.clear(); }",
    "if let Some(row) = rows.last_mut() { row.clear(); }",
    "let s = \"rows.into_iter().for_each(|r| r.clear());\";",
    "// rows.into_iter().for_each(|r| r.clear());",
    "/* rows.into_iter().for_each(|r| r.clear()); */",
  ])
  assert.equal(lint({ files: [good] }).length, 0)
})

test("rustfmt::skip attributes on added Rust lines are rejected across whitespace and multiline variants", () => {
  const bad = addedFile("deepwell/src/example.rs", [
    "#[rustfmt::skip]",
    "#![rustfmt::skip]",
    "#[cfg_attr(test, rustfmt::skip)]",
    "# [ rustfmt :: skip ]",
    "#![ rustfmt :: skip ]",
    "#[ cfg_attr ( test , rustfmt :: skip ) ]",
    "#[cfg_attr(all(feature = \"x\"), rustfmt::skip)]",
    "#[cfg_attr(",
    "    test,",
    "    rustfmt::skip",
    ")]",
    "#[",
    "rustfmt::skip",
    "]",
  ])
  const violations = lint({ files: [bad] }).map((v) => [v.line, v.message]).sort((a, b) => a[0] - b[0])
  assert.deepEqual(violations, [
    [1, rustfmtDirectMessage],
    [2, rustfmtDirectMessage],
    [3, rustfmtCfgAttrMessage],
    [4, rustfmtDirectMessage],
    [5, rustfmtDirectMessage],
    [6, rustfmtCfgAttrMessage],
    [7, rustfmtCfgAttrMessage],
    [8, rustfmtCfgAttrMessage],
    [12, rustfmtDirectMessage],
  ])

  const good = addedFile("deepwell/src/example.rs", [
    "let s = \"#[rustfmt::skip]\";",
    "let s = r#\"#[rustfmt::skip]\"#;",
    "// #[rustfmt::skip]",
    "/// #[rustfmt::skip]",
    "/* #[rustfmt::skip] */",
    "/*",
    "    #[rustfmt::skip]",
    "*/",
    "#[allow(unused)]",
    "let path = rustfmt::skip;",
    "let s = \"#[cfg_attr(test, rustfmt::skip)]\";",
    "// #![rustfmt::skip]",
  ])
  assert.equal(lint({ files: [good] }).length, 0)

  const contextual = {
    path: "deepwell/src/example.rs",
    hunks: [[
      { kind: "context", line: "#[rustfmt::skip]", number: 10 },
      { kind: "context", line: "fn sample() {}", number: 11 },
      { kind: "added", line: "#[cfg_attr(test, rustfmt::skip)]", number: 12 },
      { kind: "added", line: "fn other() {}", number: 13 },
    ]],
  }
  assert.deepEqual(lint({ files: [contextual] }).map((v) => [v.line, v.message]), [
    [12, rustfmtCfgAttrMessage],
  ])
})

test("coverage-dodge patterns ignore non-Rust files", () => {
  const file = addedFile("framerail/src/example.ts", [
    "let _ = (a == b).then(|| step());",
    "let _ = (a == b).then_some(step());",
    "let _ = opt.or_else(|| fallback());",
    "rows.into_iter().for_each((row) => row.clear());",
    "#[rustfmt::skip]",
    "#![rustfmt::skip]",
    "#[cfg_attr(test, rustfmt::skip)]",
  ])
  assert.equal(lint({ files: [file] }).length, 0)
})

test("forbidden added comment shapes are rejected and externally constrained comments pass", () => {
  const file = addedFile("deepwell/src/example.rs", [
    "// Step 1: load the page",
    "// ===== Render handling =====",
    "// This function returns the page",
    "// let output = render(page);",
    "// Wikidot requires this malformed shape: https://example.test/evidence",
  ])
  const violations = lint({ files: [file] })
  assert.equal(violations.length, 4)
  assert.ok(violations.every((violation) => violation.path === "deepwell/src/example.rs"))
})

test("bulk Wikidot-shaped additions are rejected", () => {
  const lines = ["# seed"]
  for (let index = 0; index < 900; index += 1) lines.push(`[[module Rate]] [[include component:x]] [[div]] ${"x".repeat(40)}`)
  const violations = lint({ files: [addedFile("deepwell/seeder/scp-new.ftml", lines)] })
  assert.ok(violations.some((violation) => violation.message.includes("bulk Wikidot")))
})

test("attributed specification conformance extracts may carry bulk documentation evidence", () => {
  const lines = ["{\"features\":[]}"]
  for (let index = 0; index < 900; index += 1) lines.push(`[[module Rate]] [[include component:x]] [[div]] ${"x".repeat(40)}`)
  const rows = [
    { status: "A", path: "docs/wikidot-specifications/conformance/example.json" },
    { status: "A", path: "docs/wikidot-specifications/ATTRIBUTION.md" },
  ]
  assert.equal(lint({ rows, files: [addedFile("docs/wikidot-specifications/conformance/example.json", lines)] }).length, 0)
})

test("new wiki-derived material requires the owning attribution file", () => {
  const rows = [{ status: "A", path: "install/local/wikidot-verification/artifacts/example.json" }]
  assert.equal(lint({ rows }).length, 1)
  rows.push({ status: "M", path: "install/local/wikidot-verification/ATTRIBUTION.md" })
  assert.equal(lint({ rows }).length, 0)
})

test("diff and name-status parsers preserve added lines and paths", () => {
  const rows = parseNameStatus("M\0docs/contributing.md\0A\0scripts/example.mjs\0")
  assert.deepEqual(rows, [
    { status: "M", path: "docs/contributing.md" },
    { status: "A", path: "scripts/example.mjs" },
  ])
  const files = parseDiff([
    "diff --git a/docs/contributing.md b/docs/contributing.md",
    "--- a/docs/contributing.md",
    "+++ b/docs/contributing.md",
    "@@ -1,2 +1,3 @@",
    " existing",
    "+added one",
    "+added two",
    "-removed",
    "",
  ].join("\n"))
  assert.equal(files.length, 1)
  assert.equal(files[0].path, "docs/contributing.md")
  assert.deepEqual(files[0].hunks[0].map((row) => row.line), ["existing", "added one", "added two"])
})

test("CLI reads a git diff and reports a violation", (t) => {
  const directory = mkdtempSync(path.join(tmpdir(), "agent-text-policy-"))
  t.after(() => rmSync(directory, { recursive: true, force: true }))
  execFileSync("git", ["init", "-q"], { cwd: directory })
  writeFileSync(path.join(directory, "seed.txt"), "seed\n")
  execFileSync("git", ["add", "seed.txt"], { cwd: directory })
  execFileSync("git", ["commit", "-q", "-m", "seed"], { cwd: directory })
  const base = execFileSync("git", ["rev-parse", "HEAD"], { cwd: directory, encoding: "utf8" }).trim()
  writeFileSync(path.join(directory, "new.md"), "New documentation.\n")
  execFileSync("git", ["add", "new.md"], { cwd: directory })
  execFileSync("git", ["commit", "-q", "-m", "add documentation"], { cwd: directory })
  const result = spawnSync(process.execPath, [script, "--base", base], { cwd: directory, encoding: "utf8" })
  assert.equal(result.status, 1, result.stderr)
  assert.match(result.stderr, /new\.md:1: new architecture decision records and documentation files/u)
})

test("CLI passes a clean source change", (t) => {
  const directory = mkdtempSync(path.join(tmpdir(), "agent-text-policy-clean-"))
  t.after(() => rmSync(directory, { recursive: true, force: true }))
  execFileSync("git", ["init", "-q"], { cwd: directory })
  writeFileSync(path.join(directory, "seed.txt"), "seed\n")
  execFileSync("git", ["add", "seed.txt"], { cwd: directory })
  execFileSync("git", ["commit", "-q", "-m", "seed"], { cwd: directory })
  const base = execFileSync("git", ["rev-parse", "HEAD"], { cwd: directory, encoding: "utf8" }).trim()
  writeFileSync(path.join(directory, "example.rs"), "fn example() {}\n")
  execFileSync("git", ["add", "example.rs"], { cwd: directory })
  execFileSync("git", ["commit", "-q", "-m", "add source"], { cwd: directory })
  const result = spawnSync(process.execPath, [script, "--base", base], { cwd: directory, encoding: "utf8" })
  assert.equal(result.status, 0, result.stderr)
  assert.match(result.stdout, /agent text policy: ok/u)
})

test("CLI exempts a dependabot pull request body but not a human one", (t) => {
  const directory = mkdtempSync(path.join(tmpdir(), "agent-text-policy-dependabot-"))
  t.after(() => rmSync(directory, { recursive: true, force: true }))
  execFileSync("git", ["init", "-q"], { cwd: directory })
  writeFileSync(path.join(directory, "seed.txt"), "seed\n")
  execFileSync("git", ["add", "seed.txt"], { cwd: directory })
  execFileSync("git", ["commit", "-q", "-m", "seed"], { cwd: directory })
  const base = execFileSync("git", ["rev-parse", "HEAD"], { cwd: directory, encoding: "utf8" }).trim()
  writeFileSync(path.join(directory, "example.rs"), "fn example() {}\n")
  execFileSync("git", ["add", "example.rs"], { cwd: directory })
  execFileSync("git", ["commit", "-q", "-m", "add source"], { cwd: directory })
  const eventPath = path.join(directory, "event.json")
  const body = "A paragraph starts\nand continues here.\n"
  const runWithAuthor = (login) => {
    writeFileSync(eventPath, JSON.stringify({ pull_request: { body, user: { login } } }))
    return spawnSync(process.execPath, [script, "--base", base, "--github-event", eventPath], { cwd: directory, encoding: "utf8" })
  }
  const human = runWithAuthor("Rokurolize")
  assert.equal(human.status, 1, human.stderr)
  assert.match(human.stderr, /pull request body:1: adjacent prose lines hard-wrap/u)
  const dependabot = runWithAuthor("dependabot[bot]")
  assert.equal(dependabot.status, 0, dependabot.stderr)
  assert.match(dependabot.stdout, /agent text policy: ok/u)
})

function bulkWikidotLines() {
  const lines = ["# seed"]
  for (let index = 0; index < 900; index += 1) lines.push(`[[module Rate]] [[include component:x]] [[div]] ${"x".repeat(40)}`)
  return lines
}

function commitAll(directory, message) {
  execFileSync("git", ["add", "-A"], { cwd: directory })
  execFileSync("git", ["commit", "-q", "-m", message], { cwd: directory })
}

test("name-status parser consumes both paths of rename rows", () => {
  const rows = parseNameStatus("R100\0old/name.rs\0new/name.rs\0M\0docs/contributing.md\0")
  assert.deepEqual(rows, [
    { status: "R", path: "new/name.rs" },
    { status: "M", path: "docs/contributing.md" },
  ])
})

test("CLI passes a pure rename of a file with bulk Wikidot-shaped content", (t) => {
  const directory = mkdtempSync(path.join(tmpdir(), "agent-text-policy-rename-"))
  t.after(() => rmSync(directory, { recursive: true, force: true }))
  execFileSync("git", ["init", "-q"], { cwd: directory })
  writeFileSync(path.join(directory, "seed.txt"), "seed\n")
  writeFileSync(path.join(directory, "fixture.rs"), `${bulkWikidotLines().join("\n")}\n`)
  commitAll(directory, "seed")
  const base = execFileSync("git", ["rev-parse", "HEAD"], { cwd: directory, encoding: "utf8" }).trim()
  execFileSync("git", ["mv", "fixture.rs", "relocated.rs"], { cwd: directory })
  commitAll(directory, "relocate fixture")
  const result = spawnSync(process.execPath, [script, "--base", base], { cwd: directory, encoding: "utf8" })
  assert.equal(result.status, 0, result.stderr)
  assert.match(result.stdout, /agent text policy: ok/u)
})

test("CLI scans added delta lines of a renamed and edited file", (t) => {
  const directory = mkdtempSync(path.join(tmpdir(), "agent-text-policy-rename-edit-"))
  t.after(() => rmSync(directory, { recursive: true, force: true }))
  execFileSync("git", ["init", "-q"], { cwd: directory })
  writeFileSync(path.join(directory, "seed.txt"), "seed\n")
  writeFileSync(path.join(directory, "fixture.rs"), `${bulkWikidotLines().join("\n")}\n`)
  commitAll(directory, "seed")
  const base = execFileSync("git", ["rev-parse", "HEAD"], { cwd: directory, encoding: "utf8" }).trim()
  execFileSync("git", ["mv", "fixture.rs", "relocated.rs"], { cwd: directory })
  execFileSync("git", ["commit", "-q", "-m", "relocate fixture"], { cwd: directory })
  const relocated = path.join(directory, "relocated.rs")
  writeFileSync(relocated, `${readFileSync(relocated, "utf8")}// Step 1: freshly added narration\n`)
  commitAll(directory, "edit relocated fixture")
  const result = spawnSync(process.execPath, [script, "--base", base], { cwd: directory, encoding: "utf8" })
  assert.equal(result.status, 1, result.stderr)
  assert.match(result.stderr, /relocated\.rs:\d+: step or phase narration is not kept/u)
})

test("CLI diff parser does not treat added wikidot heading lines as file headers", () => {
  const files = parseDiff([
    "diff --git a/fixture.rs b/fixture.rs",
    "--- a/fixture.rs",
    "+++ b/fixture.rs",
    "@@ -1,1 +1,3 @@",
    " existing",
    "+++ タブビューのリセット",
    "++ レベル2見出し",
    "",
  ].join("\n"))
  assert.equal(files.length, 1)
  assert.equal(files[0].path, "fixture.rs")
  assert.deepEqual(files[0].hunks[0].map((row) => row.line), ["existing", "++ タブビューのリセット", "+ レベル2見出し"])
})

test("dependabot ignores typescript 7.0.x in framerail only", () => {
  const config = readFileSync(path.join(root, ".github/dependabot.yaml"), "utf8")
  const framerail = config.slice(config.indexOf("# Frontend"), config.indexOf("# DEEPWELL"))
  assert.match(framerail, /directory: "\/framerail"/u)
  assert.match(framerail, /dependency-name: "typescript"\n\s+versions: \["7\.0\.x"\]/u)
  assert.doesNotMatch(config.slice(config.indexOf("# DEEPWELL")), /dependency-name: "typescript"/u)
})

test("the policy is wired into preflight and every pull request", () => {
  const preflight = readFileSync(path.join(root, "scripts/preflight.sh"), "utf8")
  assert.match(preflight, /check-agent-text\.mjs --base "\$\{MERGE_BASE\}" --worktree/u)
  const workflow = readFileSync(path.join(root, ".github/workflows/pr-checks.yml"), "utf8")
  assert.match(workflow, /refs\/remotes\/ci\/pr-base/u)
  assert.match(workflow, /--github-event "\$GITHUB_EVENT_PATH"/u)
  assert.match(workflow, /--prose-file \/tmp\/pr-commit-messages\.txt/u)
  assert.match(workflow, /- name: Set up Node\n        uses:/u)
})

test("CLI worktree mode sees an untracked documentation file", (t) => {
  const directory = mkdtempSync(path.join(tmpdir(), "agent-text-policy-untracked-"))
  t.after(() => rmSync(directory, { recursive: true, force: true }))
  execFileSync("git", ["init", "-q"], { cwd: directory })
  writeFileSync(path.join(directory, "seed.txt"), "seed\n")
  execFileSync("git", ["add", "seed.txt"], { cwd: directory })
  execFileSync("git", ["commit", "-q", "-m", "seed"], { cwd: directory })
  const base = execFileSync("git", ["rev-parse", "HEAD"], { cwd: directory, encoding: "utf8" }).trim()
  writeFileSync(path.join(directory, "untracked.md"), "documentation\n")
  const result = spawnSync(process.execPath, [script, "--base", base, "--worktree"], { cwd: directory, encoding: "utf8" })
  assert.equal(result.status, 1, result.stderr)
  assert.match(result.stderr, /untracked\.md:1: new architecture decision records and documentation files/u)
})
