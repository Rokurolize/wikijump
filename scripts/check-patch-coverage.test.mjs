import assert from "node:assert/strict"
import { execFileSync, spawnSync } from "node:child_process"
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import os from "node:os"
import path from "node:path"
import test, { afterEach } from "node:test"
import { fileURLToPath } from "node:url"

import { parseCodecovConfig, parseDiffLines } from "./check-patch-coverage.mjs"

const scriptsDirectory = path.dirname(fileURLToPath(import.meta.url))
const scriptPath = path.join(scriptsDirectory, "check-patch-coverage.mjs")
const repoRoot = path.resolve(scriptsDirectory, "..")
const temporaryDirectories = []

afterEach(() => {
  for (const directory of temporaryDirectories.splice(0)) rmSync(directory, { recursive: true, force: true })
})

function writeFixture(root, relativePath, content) {
  const fullPath = path.join(root, relativePath)
  mkdirSync(path.dirname(fullPath), { recursive: true })
  writeFileSync(fullPath, content)
}

function git(cwd, args) {
  return execFileSync("git", args, { cwd, encoding: "utf8" }).trim()
}

function commit(cwd, message) {
  git(cwd, ["add", "-A"])
  git(cwd, ["commit", "-q", "-m", message])
  return git(cwd, ["rev-parse", "HEAD"])
}

function makeRepo() {
  const directory = mkdtempSync(path.join(os.tmpdir(), "wikijump-patch-coverage-"))
  temporaryDirectories.push(directory)
  execFileSync("git", ["init", "-q"], { cwd: directory })
  writeFixture(directory, ".gitignore", "reports/\n")
  return directory
}

function codecovConfig(paths = ["src/"], ignore = []) {
  const lines = ["coverage:", "  status:", "    patch:", "      default:"]
  if (paths.length > 0) {
    lines.push("        paths:")
    for (const entry of paths) lines.push(`          - ${entry}`)
  }
  if (ignore.length > 0) {
    lines.push("ignore:")
    for (const entry of ignore) lines.push(`  - ${entry}`)
  }
  return `${lines.join("\n")}\n`
}

function createChangedRepo({ configPaths = ["src/"], ignore = [], extraFiles = [] } = {}) {
  const directory = makeRepo()
  writeFixture(directory, "codecov.yml", codecovConfig(configPaths, ignore))
  writeFixture(directory, "src/app.ts", "export const first = 1\nexport const second = 2\n")
  const base = commit(directory, "base")
  writeFixture(directory, "src/app.ts", "export const first = 1\nexport const second = 2\nexport const third = 3\nexport const fourth = 4\n")
  for (const [filePath, content] of extraFiles) writeFixture(directory, filePath, content)
  commit(directory, "change")
  return { directory, base }
}

function coberturaReport({ source, filename, lines }) {
  const lineEntries = lines.map(([number, hits]) => `        <line number="${number}" hits="${hits}"/>`).join("\n")
  return [
    '<?xml version="1.0" ?>',
    "<coverage>",
    "  <sources>",
    `    <source>${source}</source>`,
    "  </sources>",
    "  <packages>",
    '    <package name="app">',
    "      <classes>",
    `        <class name="app" filename="${filename}">`,
    "          <lines>",
    lineEntries,
    "          </lines>",
    "        </class>",
    "      </classes>",
    "    </package>",
    "  </packages>",
    "</coverage>",
    "",
  ].join("\n")
}

function runChecker(cwd, args) {
  return spawnSync(process.execPath, [scriptPath, ...args], { cwd, encoding: "utf8" })
}

test("LCOV reports pass on all hits and fail on zero hits with source lines", () => {
  const { directory, base } = createChangedRepo()
  writeFixture(directory, "reports/lcov.info", "TN:\nSF:src/app.ts\nDA:3,1\nDA:4,1\nend_of_record\n")
  const passing = runChecker(directory, ["--base", base, "--lcov", "reports/lcov.info"])
  assert.equal(passing.status, 0, passing.stderr)
  assert.match(passing.stdout, /1 file\(s\) checked, 2\/2 changed executable lines hit/u)

  writeFixture(directory, "reports/lcov.info", "TN:\nSF:src/app.ts\nDA:3,1\nDA:4,0\nend_of_record\n")
  const failing = runChecker(directory, ["--base", base, "--lcov", "reports/lcov.info"])
  assert.equal(failing.status, 1, failing.stderr)
  assert.match(failing.stderr, /src\/app\.ts:4: export const fourth = 4/u)
  assert.match(failing.stderr, /1\/2 changed executable lines hit/u)
})

test("Cobertura XML reports resolve sources and pass or fail on zero hits", () => {
  const { directory, base } = createChangedRepo()
  const source = path.join(directory, "src")
  writeFixture(directory, "reports/cobertura.xml", coberturaReport({ source, filename: "app.ts", lines: [[3, 1], [4, 1]] }))
  const passing = runChecker(directory, ["--base", base, "--cobertura", "reports/cobertura.xml"])
  assert.equal(passing.status, 0, passing.stderr)
  assert.match(passing.stdout, /2\/2 changed executable lines hit/u)

  writeFixture(directory, "reports/cobertura.xml", coberturaReport({ source, filename: "app.ts", lines: [[3, 1], [4, 0]] }))
  const failing = runChecker(directory, ["--base", base, "--cobertura", "reports/cobertura.xml"])
  assert.equal(failing.status, 1, failing.stderr)
  assert.match(failing.stderr, /src\/app\.ts:4: export const fourth = 4/u)
})

test("multiple LCOV and Cobertura reports merge hits per file and line", () => {
  const { directory, base } = createChangedRepo()
  writeFixture(directory, "reports/a.info", "TN:\nSF:src/app.ts\nDA:3,0\nDA:4,0\nend_of_record\n")
  writeFixture(directory, "reports/cov.xml", coberturaReport({ source: "src", filename: "app.ts", lines: [[3, 1], [4, 0]] }))
  writeFixture(directory, "reports/b.info", "TN:\nSF:src/app.ts\nDA:4,2\nend_of_record\n")
  const result = runChecker(directory, [
    "--base", base,
    "--lcov", "reports/a.info",
    "--cobertura", "reports/cov.xml",
    "--lcov", "reports/b.info",
  ])
  assert.equal(result.status, 0, result.stderr)
  assert.match(result.stdout, /2\/2 changed executable lines hit/u)
})

test("codecov.yml patch paths and ignore entries scope checked files", () => {
  const { directory, base } = createChangedRepo({
    configPaths: ["src/"],
    ignore: ["src/**/*.stories.ts"],
    extraFiles: [
      ["other/tool.ts", "export const outOfScope = 1\n"],
      ["src/ignored.stories.ts", "export const story = 1\n"],
    ],
  })
  writeFixture(directory, "reports/lcov.info", [
    "TN:",
    "SF:src/app.ts",
    "DA:3,1",
    "DA:4,1",
    "end_of_record",
    "SF:other/tool.ts",
    "DA:1,0",
    "end_of_record",
    "SF:src/ignored.stories.ts",
    "DA:1,0",
    "end_of_record",
    "",
  ].join("\n"))
  const result = runChecker(directory, ["--base", base, "--lcov", "reports/lcov.info"])
  assert.equal(result.status, 0, result.stderr)
  assert.match(result.stdout, /1 file\(s\) checked, 2\/2 changed executable lines hit/u)
})

test("--worktree includes staged and unstaged working-tree changes", () => {
  const directory = makeRepo()
  writeFixture(directory, "codecov.yml", codecovConfig(["src/"]))
  writeFixture(directory, "src/app.ts", "export const first = 1\nexport const second = 2\n")
  const base = commit(directory, "base")
  writeFixture(directory, "src/app.ts", "export const first = 1\nexport const second = 2\nexport const third = 3\n")
  execFileSync("git", ["add", "src/app.ts"], { cwd: directory })
  writeFixture(directory, "src/app.ts", "export const first = 1\nexport const second = 2\nexport const third = 3\nexport const fourth = 4\n")
  writeFixture(directory, "reports/lcov.info", "TN:\nSF:src/app.ts\nDA:3,1\nDA:4,1\nend_of_record\n")

  const withoutWorktree = runChecker(directory, ["--base", base, "--lcov", "reports/lcov.info"])
  assert.equal(withoutWorktree.status, 0, withoutWorktree.stderr)
  assert.match(withoutWorktree.stdout, /0\/0 changed executable lines hit/u)

  const withWorktree = runChecker(directory, ["--base", base, "--worktree", "--lcov", "reports/lcov.info"])
  assert.equal(withWorktree.status, 0, withWorktree.stderr)
  assert.match(withWorktree.stdout, /2\/2 changed executable lines hit/u)

  writeFixture(directory, "reports/lcov.info", "TN:\nSF:src/app.ts\nDA:3,1\nDA:4,0\nend_of_record\n")
  const failing = runChecker(directory, ["--base", base, "--worktree", "--lcov", "reports/lcov.info"])
  assert.equal(failing.status, 1, failing.stderr)
  assert.match(failing.stderr, /src\/app\.ts:4: export const fourth = 4/u)
})

test("empty and out-of-scope diffs exit 0", () => {
  const directory = makeRepo()
  writeFixture(directory, "codecov.yml", codecovConfig(["src/"]))
  writeFixture(directory, "src/app.ts", "export const first = 1\n")
  const base = commit(directory, "base")
  writeFixture(directory, "reports/lcov.info", "TN:\nSF:src/app.ts\nDA:1,0\nend_of_record\n")
  const empty = runChecker(directory, ["--base", base, "--lcov", "reports/lcov.info"])
  assert.equal(empty.status, 0, empty.stderr)
  assert.match(empty.stdout, /0\/0 changed executable lines hit/u)

  writeFixture(directory, "other/tool.ts", "export const outOfScope = 1\n")
  commit(directory, "out of scope")
  writeFixture(directory, "reports/lcov.info", "TN:\nSF:other/tool.ts\nDA:1,0\nend_of_record\n")
  const outOfScope = runChecker(directory, ["--base", base, "--lcov", "reports/lcov.info"])
  assert.equal(outOfScope.status, 0, outOfScope.stderr)
  assert.match(outOfScope.stdout, /0 file\(s\) checked, 0\/0 changed executable lines hit/u)
})

test("diff parser decodes Git quoted paths with octal UTF-8 escapes", () => {
  const diff = [
    "diff --git a/src/caf\\303\\251.ts b/src/caf\\303\\251.ts",
    "--- /dev/null",
    '+++ "b/src/caf\\303\\251.ts"',
    "@@ -0,0 +1 @@",
    "+export const value = 1",
    "",
  ].join("\n")
  const files = parseDiffLines(diff)
  assert.deepEqual([...files.keys()], ["src/café.ts"])
  assert.equal(files.get("src/café.ts").get(1), "export const value = 1")
})

test("non-ASCII changed paths work with Git path quoting enabled", () => {
  const directory = makeRepo()
  writeFixture(directory, "codecov.yml", codecovConfig(["src/"]))
  writeFixture(directory, "src/app.ts", "export const first = 1\n")
  const base = commit(directory, "base")
  execFileSync("git", ["config", "core.quotePath", "true"], { cwd: directory })
  writeFixture(directory, "src/café.ts", "export const value = 1\n")
  commit(directory, "add unicode file")
  writeFixture(directory, "reports/lcov.info", "TN:\nSF:src/café.ts\nDA:1,1\nend_of_record\n")
  const result = runChecker(directory, ["--base", base, "--lcov", "reports/lcov.info"])
  assert.equal(result.status, 0, result.stderr)
  assert.match(result.stdout, /1 file\(s\) checked, 1\/1 changed executable lines hit/u)
})

test("changed paths resolve when diff.mnemonicPrefix is enabled", () => {
  const directory = makeRepo()
  writeFixture(directory, "codecov.yml", codecovConfig(["src/"]))
  writeFixture(directory, "src/app.ts", "export const first = 1\n")
  const base = commit(directory, "base")
  execFileSync("git", ["config", "diff.mnemonicPrefix", "true"], { cwd: directory })
  writeFixture(directory, "src/app.ts", "export const first = 1\nexport const second = 2\n")
  commit(directory, "change")
  writeFixture(directory, "reports/lcov.info", "TN:\nSF:src/app.ts\nDA:2,1\nend_of_record\n")
  const passing = runChecker(directory, ["--base", base, "--lcov", "reports/lcov.info"])
  assert.equal(passing.status, 0, passing.stderr)
  assert.match(passing.stdout, /1 file\(s\) checked, 1\/1 changed executable lines hit/u)

  writeFixture(directory, "reports/lcov.info", "TN:\nSF:src/app.ts\nDA:2,0\nend_of_record\n")
  const failing = runChecker(directory, ["--base", base, "--lcov", "reports/lcov.info"])
  assert.equal(failing.status, 1, failing.stderr)
  assert.match(failing.stderr, /src\/app\.ts:2: export const second = 2/u)
})

test("changed in-scope executable files missing from all coverage reports fail", () => {
  const { directory, base } = createChangedRepo()
  writeFixture(directory, "src/other.ts", "export const missing = 1\n")
  commit(directory, "add uncovered file")
  writeFixture(directory, "reports/lcov.info", "TN:\nSF:src/app.ts\nDA:3,1\nDA:4,1\nend_of_record\nSF:other/tool.ts\nDA:1,1\nend_of_record\n")
  const result = runChecker(directory, ["--base", base, "--lcov", "reports/lcov.info"])
  assert.equal(result.status, 1, result.stderr)
  assert.match(result.stderr, /missing coverage: src\/other\.ts/u)

  writeFixture(directory, "reports/lcov.info", "TN:\n")
  const emptyReport = runChecker(directory, ["--base", base, "--lcov", "reports/lcov.info"])
  assert.equal(emptyReport.status, 1, emptyReport.stderr)
  assert.match(emptyReport.stderr, /missing coverage: src\/app\.ts/u)
})

test("comment-only changes in an uncovered executable file are not missing coverage", () => {
  const directory = makeRepo()
  writeFixture(directory, "codecov.yml", codecovConfig(["src/"]))
  writeFixture(directory, "src/notes.ts", "// one\n")
  const base = commit(directory, "base")
  writeFixture(directory, "src/notes.ts", "// one\n// two\n")
  commit(directory, "comment change")
  writeFixture(directory, "reports/lcov.info", "TN:\n")
  const result = runChecker(directory, ["--base", base, "--lcov", "reports/lcov.info"])
  assert.equal(result.status, 0, result.stderr)
})

test("preflight --patch-cov checks untracked in-scope files before the no-tracked-changes exit", () => {
  const directory = makeRepo()
  writeFixture(directory, "scripts/preflight.sh", readFileSync(path.join(repoRoot, "scripts/preflight.sh"), "utf8"))
  writeFixture(directory, "scripts/check-patch-coverage.mjs", readFileSync(path.join(repoRoot, "scripts/check-patch-coverage.mjs"), "utf8"))
  writeFixture(directory, ".github/scripts/classify-changes.mjs", readFileSync(path.join(repoRoot, ".github/scripts/classify-changes.mjs"), "utf8"))
  writeFixture(directory, "install/local/formal/checks.json", '{"checks":[]}\n')
  writeFixture(directory, "install/local/wikidot-verification/compat-checks.json", '{"checks":[]}\n')
  writeFixture(directory, "codecov.yml", codecovConfig(["src/"]))
  writeFixture(directory, "src/app.ts", "export const first = 1\n")
  const base = commit(directory, "base")
  writeFixture(directory, "src/untracked.ts", "export const value = 1\n")
  writeFixture(directory, "reports/lcov.info", "TN:\nSF:src/untracked.ts\nDA:1,0\nend_of_record\n")
  const result = spawnSync(
    "bash",
    [path.join(directory, "scripts/preflight.sh"), "--base", base, "--patch-cov", "--coverage-report", "reports/lcov.info"],
    { cwd: directory, encoding: "utf8" }
  )
  assert.equal(result.status, 1, result.stdout + result.stderr)
  assert.match(result.stderr, /src\/untracked\.ts:1: export const value = 1/u)
  assert.match(result.stdout, /preflight: FAILED: patch coverage/u)
})

test("parses repository codecov.yml patch paths and ignore entries", () => {
  const config = parseCodecovConfig(readFileSync(path.join(repoRoot, "codecov.yml"), "utf8"))
  assert.ok(config.paths.includes("deepwell/src/"))
  assert.ok(config.paths.includes("framerail/server.ts"))
  assert.ok(config.ignore.includes("framerail/src/**/*.stories.ts"))
  assert.ok(config.ignore.includes("deepwell/shell/src/main.rs"))
})
