import assert from "node:assert/strict"
import { execFileSync, spawnSync } from "node:child_process"
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import os from "node:os"
import path from "node:path"
import test, { afterEach } from "node:test"
import { fileURLToPath } from "node:url"

import { parseCodecovConfig } from "./check-patch-coverage.mjs"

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

test("parses repository codecov.yml patch paths and ignore entries", () => {
  const config = parseCodecovConfig(readFileSync(path.join(repoRoot, "codecov.yml"), "utf8"))
  assert.ok(config.paths.includes("deepwell/src/"))
  assert.ok(config.paths.includes("framerail/server.ts"))
  assert.ok(config.ignore.includes("framerail/src/**/*.stories.ts"))
  assert.ok(config.ignore.includes("deepwell/shell/src/main.rs"))
})
