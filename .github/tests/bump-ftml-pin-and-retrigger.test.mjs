import assert from "node:assert/strict"
import { spawnSync } from "node:child_process"
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs"
import os from "node:os"
import path from "node:path"
import test, { afterEach } from "node:test"
import { fileURLToPath } from "node:url"

import {
  ALL_PIN_FILES,
  FTML_GIT_URL,
  LOCK_FILE,
  MANIFEST_AND_CATALOG_FILES,
  MANIFEST_FILES,
  bumpFtmlPinFiles,
  detectCurrentSha,
  isValidSha,
  parseArgs as parseBumpArgs,
  parseLsRemoteHeadSha,
  verifyPinConsistency,
} from "../../scripts/bump-ftml-pin.mjs"
import {
  DEFAULT_POLL_SECONDS,
  DEFAULT_WAIT_SECONDS,
  MAX_WAIT_SECONDS,
  defaultStateDir,
  hasActionsSuite,
  parseArgs as parseRetriggerArgs,
  retriggerPrChecks,
  stateKey,
  waitForActionsSuite,
} from "../../scripts/retrigger-pr-checks.mjs"

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..")
const bumpScript = path.join(repoRoot, "scripts/bump-ftml-pin.mjs")
const retriggerScript = path.join(repoRoot, "scripts/retrigger-pr-checks.mjs")

const OLD_SHA = "a".repeat(40)
const NEW_SHA = "b".repeat(40)
const OTHER_SHA = "c".repeat(40)
const HEAD_SHA = "0123456789abcdef0123456789abcdef01234567"
const ADVANCED_SHA = "fedcba9876543210fedcba9876543210fedcba98"

const temporaryDirectories = []

afterEach(() => {
  for (const directory of temporaryDirectories.splice(0)) {
    rmSync(directory, { recursive: true, force: true })
  }
})

function temporaryDirectory(prefix = "ds-script-tests-") {
  const directory = mkdtempSync(path.join(os.tmpdir(), prefix))
  temporaryDirectories.push(directory)
  return directory
}

function writeFixture(root, relativePath, content) {
  const fullPath = path.join(root, relativePath)
  mkdirSync(path.dirname(fullPath), { recursive: true })
  writeFileSync(fullPath, content, "utf8")
}

function manifestText(rev = OLD_SHA) {
  return [
    "[workspace]",
    'members = [".", "shell", "ftml-wasm"]',
    "",
    "[workspace.dependencies]",
    `ftml = { git = "${FTML_GIT_URL}", rev = "${rev}", version = "1.42.1" }`,
    "",
    "[dependencies]",
    "ftml = { workspace = true }",
    "",
    "[dev-dependencies]",
    'ftml = { workspace = true, features = ["test-support"] }',
    "",
  ].join("\n")
}

function lockText(rev = OLD_SHA) {
  return [
    "[[package]]",
    'name = "ftml"',
    'version = "1.42.1"',
    `source = "git+${FTML_GIT_URL}?rev=${rev}#${rev}"`,
    "",
  ].join("\n")
}

function createFixtureRepo() {
  const directory = temporaryDirectory("bump-ftml-pin-fixture-")
  writeFixture(directory, "deepwell/Cargo.toml", manifestText(OLD_SHA))
  writeFixture(directory, "deepwell/Cargo.lock", lockText(OLD_SHA))
  writeFixture(directory, "deepwell/ftml-wasm/Cargo.toml", '[dependencies]\nftml = { workspace = true }\n')
  writeFixture(
    directory,
    "deepwell/shell/Cargo.toml",
    '[dependencies]\nftml = { workspace = true }\n\n[dev-dependencies]\nftml = { workspace = true, features = ["test-support"] }\n'
  )
  writeFixture(
    directory,
    "framerail/src/lib/wikidot/wikitext-catalog.json",
    `{\n  "source": {\n    "repository": "${FTML_GIT_URL}",\n    "files": []\n  }\n}\n`
  )
  return directory
}

const ACTIONS_SUITE = { id: 1, head_sha: HEAD_SHA, app: { slug: "github-actions" } }
const CODECOV_SUITE = { id: 2, head_sha: HEAD_SHA, app: { slug: "codecov" } }

function retriggerOptions(stateDir, extra = {}) {
  return {
    repo: "octo/wiki",
    prNumber: 7,
    waitSeconds: 2,
    postWaitSeconds: 2,
    pollSeconds: 1,
    stateDir,
    ...extra,
  }
}

function createHarness({
  repo = "octo/wiki",
  prNumber = 7,
  pr = {},
  prResponses = null,
  viewer = { login: "octocat" },
  suites = [[]],
  failOn = null,
  onPullFetch = null,
} = {}) {
  const calls = []
  const sleeps = []
  let clock = 0
  let pullFetches = 0
  let suiteFetches = 0
  const pullRequest = {
    state: "open",
    user: { login: "octocat" },
    head: { sha: HEAD_SHA },
    ...pr,
  }
  const gh = async (args) => {
    calls.push([...args])
    if (failOn) {
      const failure = failOn(args)
      if (failure) throw failure
    }
    if (args[0] === "api" && args[1] === "user") return JSON.stringify(viewer)
    if (args[0] === "api" && args[1] === `repos/${repo}/pulls/${prNumber}`) {
      pullFetches += 1
      if (onPullFetch) await onPullFetch(pullFetches)
      if (prResponses) return JSON.stringify(prResponses(pullFetches, pullRequest))
      return JSON.stringify(pullRequest)
    }
    if (args[0] === "api" && args[1] === `repos/${repo}/commits/${HEAD_SHA}/check-suites`) {
      suiteFetches += 1
      const next = suites[Math.min(suiteFetches - 1, suites.length - 1)] ?? []
      return JSON.stringify({ total_count: next.length, check_suites: next })
    }
    if (args[0] === "pr") return ""
    throw new Error(`unexpected gh call: ${args.join(" ")}`)
  }
  return {
    calls,
    sleeps,
    get clock() {
      return clock
    },
    io: {
      gh,
      sleep: async (milliseconds) => {
        sleeps.push(milliseconds)
        clock += milliseconds
      },
      now: () => clock,
    },
  }
}

const mutationCalls = (calls) =>
  calls.filter((args) => args[0] === "pr").map((args) => args.slice(0, 2).join(" "))
const checkSuiteCalls = (calls) =>
  calls.filter((args) => args[0] === "api" && String(args[1]).endsWith("/check-suites"))
const pullCalls = (calls) =>
  calls.filter((args) => args[0] === "api" && /\/pulls\/\d+$/u.test(String(args[1])))

function readMarker(markerDir) {
  return JSON.parse(readFileSync(path.join(markerDir, "state.json"), "utf8"))
}

test("bump script exports the documented pin locations and repository URL", () => {
  assert.equal(FTML_GIT_URL, "https://github.com/Rokurolize/ftml")
  assert.equal(LOCK_FILE, "deepwell/Cargo.lock")
  assert.deepEqual(MANIFEST_FILES, ["deepwell/Cargo.toml"])
  assert.deepEqual(ALL_PIN_FILES, ["deepwell/Cargo.toml", "deepwell/Cargo.lock"])
  assert.equal(MANIFEST_AND_CATALOG_FILES, MANIFEST_FILES)
})

test("isValidSha accepts only forty lowercase hexadecimal characters", () => {
  assert.equal(isValidSha(OLD_SHA), true)
  assert.equal(isValidSha("0123456789abcdef0123456789abcdef01234567"), true)
  assert.equal(isValidSha("A".repeat(40)), false)
  assert.equal(isValidSha("a".repeat(41)), false)
  assert.equal(isValidSha("a".repeat(39)), false)
  assert.equal(isValidSha("a".repeat(40).replace("a", "g")), false)
  assert.equal(isValidSha(""), false)
  assert.equal(isValidSha("HEAD"), false)
  assert.equal(isValidSha(null), false)
  assert.equal(isValidSha(undefined), false)
  assert.equal(isValidSha(12345), false)
  assert.equal(isValidSha({ sha: OLD_SHA }), false)
})

test("detectCurrentSha reads the workspace dependency pin", () => {
  const directory = createFixtureRepo()
  assert.equal(detectCurrentSha(directory), OLD_SHA)
})

test("detectCurrentSha rejects manifests without a recognizable pin", () => {
  const directory = temporaryDirectory()
  writeFixture(directory, "deepwell/Cargo.toml", "[dependencies]\nftml = { workspace = true }\n")
  assert.throws(
    () => detectCurrentSha(directory),
    /Could not detect current ftml rev pin/u
  )

  writeFixture(
    directory,
    "deepwell/Cargo.toml",
    `ftml = { git = "https://github.com/example/ftml", rev = "${OLD_SHA}" }\n`
  )
  assert.throws(() => detectCurrentSha(directory), /Could not detect current ftml rev pin/u)

  writeFixture(directory, "deepwell/Cargo.toml", manifestText("A".repeat(40)))
  assert.throws(() => detectCurrentSha(directory), /Could not detect current ftml rev pin/u)
})

test("detectCurrentSha propagates a missing manifest error", () => {
  const directory = temporaryDirectory()
  assert.throws(() => detectCurrentSha(directory), /ENOENT/u)
})

test("parseLsRemoteHeadSha parses valid ls-remote output with varied whitespace", () => {
  assert.equal(parseLsRemoteHeadSha(`${NEW_SHA}\tHEAD\n`), NEW_SHA)
  assert.equal(parseLsRemoteHeadSha(`  ${NEW_SHA} HEAD\r\n`), NEW_SHA)
  assert.equal(parseLsRemoteHeadSha(`${NEW_SHA}\n`), NEW_SHA)
  assert.equal(parseLsRemoteHeadSha(`${OLD_SHA} refs/heads/develop\n`), OLD_SHA)
})

test("parseLsRemoteHeadSha rejects malformed, empty, and invalid SHA output", () => {
  assert.throws(() => parseLsRemoteHeadSha(""), /Could not parse an ftml HEAD SHA/u)
  assert.throws(() => parseLsRemoteHeadSha("   \n"), /Could not parse an ftml HEAD SHA/u)
  assert.throws(() => parseLsRemoteHeadSha("not-a-sha\tHEAD\n"), /Could not parse/u)
  assert.throws(() => parseLsRemoteHeadSha("abc123\tHEAD\n"), /Could not parse/u)
  assert.throws(() => parseLsRemoteHeadSha(`${"A".repeat(40)}\tHEAD\n`), /Could not parse/u)
  assert.throws(() => parseLsRemoteHeadSha("g".repeat(40)), /Could not parse/u)
})

test("bumpFtmlPinFiles returns a no-op when the new SHA matches the current SHA", () => {
  const directory = createFixtureRepo()
  const manifestBefore = readFileSync(path.join(directory, "deepwell/Cargo.toml"), "utf8")
  const lockBefore = readFileSync(path.join(directory, "deepwell/Cargo.lock"), "utf8")
  const result = bumpFtmlPinFiles({
    repoRoot: directory,
    newSha: OLD_SHA,
    updateLockDirectly: true,
  })
  assert.deepEqual(result, {
    oldSha: OLD_SHA,
    newSha: OLD_SHA,
    changedFiles: [],
    replacements: 0,
  })
  assert.equal(readFileSync(path.join(directory, "deepwell/Cargo.toml"), "utf8"), manifestBefore)
  assert.equal(readFileSync(path.join(directory, "deepwell/Cargo.lock"), "utf8"), lockBefore)
})

test("bumpFtmlPinFiles updates only the manifest when lock updates are delegated to cargo", () => {
  const directory = createFixtureRepo()
  const result = bumpFtmlPinFiles({ repoRoot: directory, newSha: NEW_SHA })
  assert.equal(result.oldSha, OLD_SHA)
  assert.equal(result.newSha, NEW_SHA)
  assert.equal(result.replacements, 1)
  assert.deepEqual(result.changedFiles, [{ path: "deepwell/Cargo.toml", count: 1 }])
  const manifest = readFileSync(path.join(directory, "deepwell/Cargo.toml"), "utf8")
  assert.match(manifest, new RegExp(`rev = "${NEW_SHA}"`, "u"))
  assert.match(manifest, /version = "1\.42\.1"/u)
  assert.match(manifest, /ftml = \{ workspace = true \}/u)
  assert.equal(manifest.includes(OLD_SHA), false)
  assert.equal(readFileSync(path.join(directory, "deepwell/Cargo.lock"), "utf8"), lockText(OLD_SHA))
})

test("bumpFtmlPinFiles updates both pin files directly with every occurrence counted", () => {
  const directory = createFixtureRepo()
  const result = bumpFtmlPinFiles({
    repoRoot: directory,
    newSha: NEW_SHA,
    updateLockDirectly: true,
  })
  assert.equal(result.replacements, 3)
  assert.deepEqual(result.changedFiles, [
    { path: "deepwell/Cargo.toml", count: 1 },
    { path: "deepwell/Cargo.lock", count: 2 },
  ])
  assert.equal(readFileSync(path.join(directory, "deepwell/Cargo.lock"), "utf8"), lockText(NEW_SHA))
  assert.equal(verifyPinConsistency({ repoRoot: directory, oldSha: OLD_SHA, newSha: NEW_SHA }).ok, true)
  for (const relPath of [
    "deepwell/ftml-wasm/Cargo.toml",
    "deepwell/shell/Cargo.toml",
    "framerail/src/lib/wikidot/wikitext-catalog.json",
  ]) {
    const content = readFileSync(path.join(directory, relPath), "utf8")
    assert.equal(content.includes(OLD_SHA), false, relPath)
    assert.equal(content.includes(NEW_SHA), false, relPath)
  }
})

test("bumpFtmlPinFiles can be applied repeatedly with the updated pin", () => {
  const directory = createFixtureRepo()
  bumpFtmlPinFiles({ repoRoot: directory, newSha: NEW_SHA, updateLockDirectly: true })
  const second = bumpFtmlPinFiles({
    repoRoot: directory,
    newSha: OTHER_SHA,
    updateLockDirectly: true,
  })
  assert.equal(second.oldSha, NEW_SHA)
  assert.equal(second.newSha, OTHER_SHA)
  assert.equal(second.replacements, 3)
  assert.equal(verifyPinConsistency({ repoRoot: directory, oldSha: NEW_SHA, newSha: OTHER_SHA }).ok, true)
})

test("bumpFtmlPinFiles honors an explicitly supplied current SHA", () => {
  const directory = createFixtureRepo()
  const result = bumpFtmlPinFiles({
    repoRoot: directory,
    newSha: NEW_SHA,
    oldSha: OLD_SHA,
    dryRun: true,
  })
  assert.equal(result.oldSha, OLD_SHA)
  assert.equal(result.replacements, 1)
  assert.throws(
    () =>
      bumpFtmlPinFiles({
        repoRoot: directory,
        newSha: NEW_SHA,
        oldSha: OTHER_SHA,
        dryRun: true,
      }),
    /Expected current ftml SHA/u
  )
})

test("bumpFtmlPinFiles dryRun reports replacements without modifying either file", () => {
  const directory = createFixtureRepo()
  const result = bumpFtmlPinFiles({
    repoRoot: directory,
    newSha: NEW_SHA,
    dryRun: true,
    updateLockDirectly: true,
  })
  assert.equal(result.replacements, 3)
  assert.equal(result.changedFiles.length, 2)
  assert.equal(readFileSync(path.join(directory, "deepwell/Cargo.toml"), "utf8"), manifestText(OLD_SHA))
  assert.equal(readFileSync(path.join(directory, "deepwell/Cargo.lock"), "utf8"), lockText(OLD_SHA))
})

test("bumpFtmlPinFiles rejects invalid new SHAs before touching any file", () => {
  const directory = createFixtureRepo()
  for (const newSha of [
    "A".repeat(40),
    "a".repeat(39),
    "a".repeat(41),
    "g".repeat(40),
    "HEAD",
    "",
    null,
    undefined,
    123,
  ]) {
    assert.throws(
      () =>
        bumpFtmlPinFiles({
          repoRoot: directory,
          newSha,
          updateLockDirectly: true,
        }),
      /Invalid target SHA/u
    )
    assert.equal(readFileSync(path.join(directory, "deepwell/Cargo.toml"), "utf8"), manifestText(OLD_SHA))
    assert.equal(readFileSync(path.join(directory, "deepwell/Cargo.lock"), "utf8"), lockText(OLD_SHA))
  }
})

test("bumpFtmlPinFiles rejects invalid current SHAs", () => {
  const directory = createFixtureRepo()
  for (const oldSha of ["A".repeat(40), "a".repeat(39), "not-a-sha", "", null]) {
    assert.throws(
      () =>
        bumpFtmlPinFiles({
          repoRoot: directory,
          newSha: NEW_SHA,
          oldSha,
          dryRun: true,
        }),
      /Invalid current SHA/u
    )
  }
})

test("bumpFtmlPinFiles fails when the current SHA is absent from a target file", () => {
  const directory = createFixtureRepo()
  writeFixture(directory, "deepwell/Cargo.toml", manifestText(OTHER_SHA))
  assert.throws(
    () => bumpFtmlPinFiles({ repoRoot: directory, newSha: NEW_SHA, oldSha: OLD_SHA, dryRun: true }),
    /Expected current ftml SHA .* in deepwell\/Cargo\.toml, found 0 occurrences/u
  )
  assert.equal(readFileSync(path.join(directory, "deepwell/Cargo.toml"), "utf8"), manifestText(OTHER_SHA))

  writeFixture(directory, "deepwell/Cargo.toml", manifestText(OLD_SHA))
  writeFixture(directory, "deepwell/Cargo.lock", lockText(OTHER_SHA))
  assert.throws(
    () =>
      bumpFtmlPinFiles({
        repoRoot: directory,
        newSha: NEW_SHA,
        dryRun: true,
        updateLockDirectly: true,
      }),
    /Expected current ftml SHA .* in deepwell\/Cargo\.lock, found 0 occurrences/u
  )
})

test("verifyPinConsistency reports leftover old references and missing new references", () => {
  const directory = createFixtureRepo()
  const before = verifyPinConsistency({ repoRoot: directory, oldSha: OLD_SHA, newSha: NEW_SHA })
  assert.equal(before.ok, false)
  assert.equal(before.errors.length, 4)
  assert.match(before.errors.join("\n"), /deepwell\/Cargo\.toml still contains old SHA/u)
  assert.match(before.errors.join("\n"), /deepwell\/Cargo\.toml does not contain new SHA/u)
  assert.match(before.errors.join("\n"), /deepwell\/Cargo\.lock still contains old SHA/u)
  assert.match(before.errors.join("\n"), /deepwell\/Cargo\.lock does not contain new SHA/u)

  bumpFtmlPinFiles({ repoRoot: directory, newSha: NEW_SHA })
  const partial = verifyPinConsistency({ repoRoot: directory, oldSha: OLD_SHA, newSha: NEW_SHA })
  assert.equal(partial.ok, false)
  assert.deepEqual(partial.errors, [
    `deepwell/Cargo.lock still contains old SHA ${OLD_SHA}`,
    `deepwell/Cargo.lock does not contain new SHA ${NEW_SHA}`,
  ])
})

test("verifyPinConsistency reports files that contain neither SHA", () => {
  const directory = temporaryDirectory()
  writeFixture(directory, "deepwell/Cargo.toml", "ftml = { workspace = true }\n")
  writeFixture(directory, "deepwell/Cargo.lock", lockText(NEW_SHA))
  const result = verifyPinConsistency({ repoRoot: directory, oldSha: OLD_SHA, newSha: NEW_SHA })
  assert.equal(result.ok, false)
  assert.deepEqual(result.errors, [`deepwell/Cargo.toml does not contain new SHA ${NEW_SHA}`])
})

test("verifyPinConsistency throws when a pin file is missing", () => {
  const directory = temporaryDirectory()
  writeFixture(directory, "deepwell/Cargo.toml", manifestText(NEW_SHA))
  assert.throws(
    () => verifyPinConsistency({ repoRoot: directory, oldSha: OLD_SHA, newSha: NEW_SHA }),
    /ENOENT/u
  )
})

test("bump parseArgs parses every supported flag in any order", () => {
  assert.deepEqual(parseBumpArgs(["node", "bump-ftml-pin.mjs", NEW_SHA]), {
    help: false,
    newSha: NEW_SHA,
    latest: false,
    check: false,
    dryRun: false,
    noLockUpdate: false,
  })
  assert.deepEqual(
    parseBumpArgs([
      "node",
      "bump-ftml-pin.mjs",
      "--no-lock-update",
      "--dry-run",
      NEW_SHA,
      "--check",
    ]),
    {
      help: false,
      newSha: NEW_SHA,
      latest: false,
      check: true,
      dryRun: true,
      noLockUpdate: true,
    }
  )
  assert.deepEqual(parseBumpArgs(["node", "bump-ftml-pin.mjs", "--check", "--check", NEW_SHA]), {
    help: false,
    newSha: NEW_SHA,
    latest: false,
    check: true,
    dryRun: false,
    noLockUpdate: false,
  })
})

test("bump parseArgs handles --latest and rejects combining it with a SHA", () => {
  assert.deepEqual(parseBumpArgs(["node", "bump-ftml-pin.mjs", "--latest"]), {
    help: false,
    newSha: null,
    latest: true,
    check: false,
    dryRun: false,
    noLockUpdate: false,
  })
  assert.throws(
    () => parseBumpArgs(["node", "bump-ftml-pin.mjs", NEW_SHA, "--latest"]),
    /not both/u
  )
  assert.throws(
    () => parseBumpArgs(["node", "bump-ftml-pin.mjs", "--latest", NEW_SHA]),
    /not both/u
  )
})

test("bump parseArgs handles help and rejects malformed invocations", () => {
  assert.deepEqual(parseBumpArgs(["node", "bump-ftml-pin.mjs", "--help"]), { help: true })
  assert.deepEqual(parseBumpArgs(["node", "bump-ftml-pin.mjs", "-h"]), { help: true })
  assert.deepEqual(parseBumpArgs(["node", "bump-ftml-pin.mjs", NEW_SHA, "--help"]), { help: true })
  assert.throws(() => parseBumpArgs(["node", "bump-ftml-pin.mjs"]), /Missing required/u)
  assert.throws(() => parseBumpArgs(["node", "bump-ftml-pin.mjs", NEW_SHA, OTHER_SHA]), /Unexpected extra argument/u)
  assert.throws(() => parseBumpArgs(["node", "bump-ftml-pin.mjs", NEW_SHA, "--unknown"]), /Unknown flag/u)
  assert.throws(() => parseBumpArgs(["node", "bump-ftml-pin.mjs", "--", NEW_SHA]), /Unknown flag/u)
})

test("bump CLI prints usage for help flags without touching the repository", () => {
  for (const flag of ["--help", "-h"]) {
    const result = spawnSync(process.execPath, [bumpScript, flag], { cwd: repoRoot, encoding: "utf8" })
    assert.equal(result.status, 0, result.stderr)
    assert.equal(result.stderr, "")
    assert.match(result.stdout, /^Usage: node scripts\/bump-ftml-pin\.mjs <40-char-hex-sha>\|--latest/u)
  }
  assert.equal(readFileSync(path.join(repoRoot, "deepwell/Cargo.toml"), "utf8").includes(OLD_SHA), false)
})

test("bump CLI reports argument validation failures with exit code 1", () => {
  const missing = spawnSync(process.execPath, [bumpScript], { cwd: repoRoot, encoding: "utf8" })
  assert.equal(missing.status, 1)
  assert.match(missing.stderr, /Missing required <40-char-hex-sha> argument/u)

  const badSha = spawnSync(process.execPath, [bumpScript, "not-a-sha", "--dry-run"], {
    cwd: repoRoot,
    encoding: "utf8",
  })
  assert.equal(badSha.status, 1)
  assert.match(badSha.stderr, /Invalid target SHA/u)

  const unknown = spawnSync(process.execPath, [bumpScript, NEW_SHA, "--bogus"], {
    cwd: repoRoot,
    encoding: "utf8",
  })
  assert.equal(unknown.status, 1)
  assert.match(unknown.stderr, /Unknown flag/u)

  const both = spawnSync(process.execPath, [bumpScript, NEW_SHA, "--latest"], {
    cwd: repoRoot,
    encoding: "utf8",
  })
  assert.equal(both.status, 1)
  assert.match(both.stderr, /not both/u)
})

test("bump CLI dry-run reports the planned manifest update and leaves the manifest unchanged", () => {
  const currentSha = detectCurrentSha(repoRoot)
  const targetSha = currentSha === NEW_SHA ? OLD_SHA : NEW_SHA
  const manifestPath = path.join(repoRoot, "deepwell/Cargo.toml")
  const before = readFileSync(manifestPath, "utf8")
  const result = spawnSync(process.execPath, [bumpScript, targetSha, "--dry-run"], {
    cwd: repoRoot,
    encoding: "utf8",
  })
  assert.equal(result.status, 0, result.stderr)
  assert.equal(result.stderr, "")
  assert.match(result.stdout, /Would update ftml pin/u)
  assert.match(result.stdout, /1 occurrences across 1 files/u)
  assert.equal(readFileSync(manifestPath, "utf8"), before)
})

test("retrigger exports the documented wait and poll defaults", () => {
  assert.equal(DEFAULT_WAIT_SECONDS, 180)
  assert.equal(MAX_WAIT_SECONDS, 900)
  assert.equal(DEFAULT_POLL_SECONDS, 15)
})

test("retrigger parseArgs parses defaults and every supported option", () => {
  assert.deepEqual(parseRetriggerArgs(["--repo", "octo/wiki", "--pr", "7"]), {
    waitSeconds: DEFAULT_WAIT_SECONDS,
    postWaitSeconds: DEFAULT_WAIT_SECONDS,
    pollSeconds: DEFAULT_POLL_SECONDS,
    allowOtherAuthor: false,
    repo: "octo/wiki",
    prNumber: 7,
  })
  assert.deepEqual(
    parseRetriggerArgs([
      "--state-dir",
      "/tmp/state",
      "--poll-seconds",
      "60",
      "--repo",
      "octo/wiki",
      "--allow-other-author",
      "--wait-seconds",
      "1",
      "--pr",
      "999999",
      "--post-wait-seconds",
      "900",
    ]),
    {
      waitSeconds: 1,
      postWaitSeconds: 900,
      pollSeconds: 60,
      allowOtherAuthor: true,
      repo: "octo/wiki",
      prNumber: 999999,
      stateDir: "/tmp/state",
    }
  )
  assert.equal(
    parseRetriggerArgs(["--repo", "octo/wiki", "--pr", "7", "--wait-seconds", "1", "--wait-seconds", "2"])
      .waitSeconds,
    2
  )
})

test("retrigger parseArgs handles help without requiring repository or PR", () => {
  assert.deepEqual(parseRetriggerArgs(["--help"]), {
    waitSeconds: DEFAULT_WAIT_SECONDS,
    postWaitSeconds: DEFAULT_WAIT_SECONDS,
    pollSeconds: DEFAULT_POLL_SECONDS,
    allowOtherAuthor: false,
    help: true,
  })
  assert.deepEqual(parseRetriggerArgs(["--repo", "octo/wiki", "--help"]), {
    waitSeconds: DEFAULT_WAIT_SECONDS,
    postWaitSeconds: DEFAULT_WAIT_SECONDS,
    pollSeconds: DEFAULT_POLL_SECONDS,
    allowOtherAuthor: false,
    help: true,
    repo: "octo/wiki",
  })
})

test("retrigger parseArgs validates repository shape and required flags", () => {
  assert.throws(() => parseRetriggerArgs([]), /--repo must be OWNER\/REPO/u)
  assert.throws(() => parseRetriggerArgs(["--repo", "octo/wiki"]), /--pr is required/u)
  for (const repo of ["octo", "octo/", "/wiki", "octo/wiki/extra", "octo wi/ki", "octo//wiki"]) {
    assert.throws(
      () => parseRetriggerArgs(["--repo", repo, "--pr", "7"]),
      /--repo must be OWNER\/REPO/u,
      repo
    )
  }
  assert.equal(parseRetriggerArgs(["--repo", "a-b.c_1/d-e.f_2", "--pr", "1"]).repo, "a-b.c_1/d-e.f_2")
})

test("retrigger parseArgs enforces numeric ranges and positive integer syntax", () => {
  for (const option of ["--wait-seconds", "--post-wait-seconds", "--poll-seconds", "--pr"]) {
    for (const value of ["0", "-1", "1.5", "abc", "01", " 7", "", "+1"]) {
      assert.throws(
        () => parseRetriggerArgs(["--repo", "octo/wiki", "--pr", "7", option, value]),
        new RegExp(`${option} must be a positive integer`, "u"),
        `${option}=${value}`
      )
    }
  }
  for (const value of ["901", "1000"]) {
    assert.throws(
      () => parseRetriggerArgs(["--repo", "octo/wiki", "--pr", "7", "--wait-seconds", value]),
      /--wait-seconds must be in 1\.\.900/u
    )
    assert.throws(
      () => parseRetriggerArgs(["--repo", "octo/wiki", "--pr", "7", "--post-wait-seconds", value]),
      /--post-wait-seconds must be in 1\.\.900/u
    )
  }
  assert.throws(
    () => parseRetriggerArgs(["--repo", "octo/wiki", "--pr", "7", "--poll-seconds", "61"]),
    /--poll-seconds must be in 1\.\.60/u
  )
  assert.throws(
    () => parseRetriggerArgs(["--repo", "octo/wiki", "--pr", "1000000"]),
    /--pr must be in 1\.\.999999/u
  )
})

test("retrigger parseArgs rejects missing option values and unknown options", () => {
  for (const option of [
    "--repo",
    "--pr",
    "--wait-seconds",
    "--post-wait-seconds",
    "--poll-seconds",
    "--state-dir",
  ]) {
    assert.throws(() => parseRetriggerArgs([option]), /needs a value/u, option)
  }
  assert.throws(
    () => parseRetriggerArgs(["--repo", "octo/wiki", "--pr", "7", "--bogus"]),
    /unknown option: --bogus/u
  )
  assert.throws(() => parseRetriggerArgs(["positional"]), /unknown option: positional/u)
  assert.throws(() => parseRetriggerArgs(["-h"]), /unknown option: -h/u)
})

test("defaultStateDir honors XDG_STATE_HOME and falls back to the home directory", () => {
  assert.equal(
    defaultStateDir({ XDG_STATE_HOME: "/var/state" }, "/home/user"),
    "/var/state/wikijump/pr-check-retrigger"
  )
  assert.equal(
    defaultStateDir({}, "/home/user"),
    "/home/user/.local/state/wikijump/pr-check-retrigger"
  )
  assert.equal(
    defaultStateDir({ XDG_STATE_HOME: "" }, "/home/user"),
    "/home/user/.local/state/wikijump/pr-check-retrigger"
  )
})

test("stateKey combines repository, PR number, and head identity", () => {
  assert.equal(stateKey({ repo: "octo/wiki", prNumber: 7, headSha: HEAD_SHA }), `octo--wiki-pr-7-${HEAD_SHA}`)
  assert.notEqual(
    stateKey({ repo: "octo/wiki", prNumber: 7, headSha: HEAD_SHA }),
    stateKey({ repo: "octo/wiki", prNumber: 8, headSha: HEAD_SHA })
  )
  assert.notEqual(
    stateKey({ repo: "octo/wiki", prNumber: 7, headSha: HEAD_SHA }),
    stateKey({ repo: "octo/wiki", prNumber: 7, headSha: ADVANCED_SHA })
  )
  assert.notEqual(
    stateKey({ repo: "octo/wiki", prNumber: 7, headSha: HEAD_SHA }),
    stateKey({ repo: "octo/other", prNumber: 7, headSha: HEAD_SHA })
  )
})

test("hasActionsSuite detects only GitHub Actions app suites", () => {
  assert.equal(hasActionsSuite({}), false)
  assert.equal(hasActionsSuite({ check_suites: [] }), false)
  assert.equal(hasActionsSuite({ check_suites: null }), false)
  assert.equal(hasActionsSuite({ check_suites: [CODECOV_SUITE] }), false)
  assert.equal(hasActionsSuite({ check_suites: [{ id: 3 }] }), false)
  assert.equal(hasActionsSuite({ check_suites: [{ id: 4, app: null }] }), false)
  assert.equal(hasActionsSuite({ check_suites: [{ id: 5, app: { slug: "GitHub-Actions" } }] }), false)
  assert.equal(hasActionsSuite({ check_suites: [CODECOV_SUITE, ACTIONS_SUITE] }), true)
  assert.equal(hasActionsSuite({ check_suites: [{ app: { slug: "github-actions" } }] }), true)
})

test("waitForActionsSuite returns immediately when an Actions suite is present", async () => {
  const calls = []
  const sleeps = []
  const payload = { total_count: 1, check_suites: [ACTIONS_SUITE] }
  const outcome = await waitForActionsSuite({
    repo: "octo/wiki",
    headSha: HEAD_SHA,
    waitSeconds: 5,
    pollSeconds: 1,
    gh: async (args) => {
      calls.push(args)
      return JSON.stringify(payload)
    },
    sleep: async (milliseconds) => {
      sleeps.push(milliseconds)
    },
    now: () => 0,
  })
  assert.deepEqual(outcome, { found: true, payload })
  assert.deepEqual(calls, [["api", `repos/octo/wiki/commits/${HEAD_SHA}/check-suites`]])
  assert.deepEqual(sleeps, [])
})

test("waitForActionsSuite polls until Actions appears and caps sleeps at the deadline", async () => {
  const responses = [
    { total_count: 0, check_suites: [] },
    { total_count: 1, check_suites: [CODECOV_SUITE] },
    { total_count: 1, check_suites: [ACTIONS_SUITE] },
  ]
  const sleeps = []
  let clock = 0
  let calls = 0
  const outcome = await waitForActionsSuite({
    repo: "octo/wiki",
    headSha: HEAD_SHA,
    waitSeconds: 5,
    pollSeconds: 2,
    gh: async () => {
      const next = responses[Math.min(calls, responses.length - 1)]
      calls += 1
      return JSON.stringify(next)
    },
    sleep: async (milliseconds) => {
      sleeps.push(milliseconds)
      clock += milliseconds
    },
    now: () => clock,
  })
  assert.equal(outcome.found, true)
  assert.deepEqual(outcome.payload, responses[2])
  assert.equal(calls, 3)
  assert.deepEqual(sleeps, [2000, 2000])
})

test("waitForActionsSuite stops at the deadline with a final check", async () => {
  const sleeps = []
  let clock = 0
  let calls = 0
  const outcome = await waitForActionsSuite({
    repo: "octo/wiki",
    headSha: HEAD_SHA,
    waitSeconds: 5,
    pollSeconds: 2,
    gh: async () => {
      calls += 1
      return JSON.stringify({ total_count: 0, check_suites: [] })
    },
    sleep: async (milliseconds) => {
      sleeps.push(milliseconds)
      clock += milliseconds
    },
    now: () => clock,
  })
  assert.equal(outcome.found, false)
  assert.deepEqual(outcome.payload, { total_count: 0, check_suites: [] })
  assert.equal(calls, 4)
  assert.deepEqual(sleeps, [2000, 2000, 1000])
  assert.equal(clock, 5000)
})

test("waitForActionsSuite caps a single poll sleep to the remaining wait", async () => {
  const sleeps = []
  let clock = 0
  let calls = 0
  const outcome = await waitForActionsSuite({
    repo: "octo/wiki",
    headSha: HEAD_SHA,
    waitSeconds: 3,
    pollSeconds: 10,
    gh: async () => {
      calls += 1
      return JSON.stringify({ check_suites: [] })
    },
    sleep: async (milliseconds) => {
      sleeps.push(milliseconds)
      clock += milliseconds
    },
    now: () => clock,
  })
  assert.equal(outcome.found, false)
  assert.equal(calls, 2)
  assert.deepEqual(sleeps, [3000])
})

test("waitForActionsSuite with a zero wait still performs one check and no sleep", async () => {
  const sleeps = []
  let calls = 0
  const outcome = await waitForActionsSuite({
    repo: "octo/wiki",
    headSha: HEAD_SHA,
    waitSeconds: 0,
    pollSeconds: 1,
    gh: async () => {
      calls += 1
      return JSON.stringify({ check_suites: [] })
    },
    sleep: async (milliseconds) => {
      sleeps.push(milliseconds)
    },
    now: () => 0,
  })
  assert.equal(outcome.found, false)
  assert.equal(calls, 1)
  assert.deepEqual(sleeps, [])
})

test("waitForActionsSuite accepts an Actions suite on the final deadline check", async () => {
  const responses = [{ check_suites: [] }, { check_suites: [ACTIONS_SUITE] }]
  const sleeps = []
  let clock = 0
  let calls = 0
  const outcome = await waitForActionsSuite({
    repo: "octo/wiki",
    headSha: HEAD_SHA,
    waitSeconds: 2,
    pollSeconds: 2,
    gh: async () => {
      const next = responses[Math.min(calls, responses.length - 1)]
      calls += 1
      return JSON.stringify(next)
    },
    sleep: async (milliseconds) => {
      sleeps.push(milliseconds)
      clock += milliseconds
    },
    now: () => clock,
  })
  assert.equal(outcome.found, true)
  assert.deepEqual(outcome.payload, responses[1])
  assert.equal(calls, 2)
  assert.deepEqual(sleeps, [2000])
})

test("waitForActionsSuite propagates gh failures", async () => {
  await assert.rejects(
    () =>
      waitForActionsSuite({
        repo: "octo/wiki",
        headSha: HEAD_SHA,
        waitSeconds: 2,
        pollSeconds: 1,
        gh: async () => {
          throw new Error("api unavailable")
        },
        sleep: async () => {},
        now: () => 0,
      }),
    /api unavailable/u
  )
})

test("retrigger refuses a PR that is not open without polling or mutating", async () => {
  const stateDir = temporaryDirectory()
  const harness = createHarness({ pr: { state: "closed" } })
  const outcome = await retriggerPrChecks(retriggerOptions(stateDir), harness.io)
  assert.equal(outcome.exitCode, 2)
  assert.equal(outcome.outcome, "not-open")
  assert.equal(outcome.message, "PR #7 is closed; no retrigger was issued")
  assert.deepEqual(checkSuiteCalls(harness.calls), [])
  assert.deepEqual(mutationCalls(harness.calls), [])
  assert.deepEqual(readdirSync(stateDir), [])
})

test("retrigger refuses PRs without a valid head SHA", async () => {
  const stateDir = temporaryDirectory()
  for (const head of [
    undefined,
    {},
    { sha: null },
    { sha: "" },
    { sha: "0123456789ABCDEF0123456789abcdef01234567" },
    { sha: "0123456789abcdef0123456789abcdef0123456" },
    { sha: `${HEAD_SHA}0` },
    { sha: "z".repeat(40) },
    { sha: 12345 },
  ]) {
    const harness = createHarness({ pr: { head } })
    const outcome = await retriggerPrChecks(retriggerOptions(stateDir), harness.io)
    assert.equal(outcome.exitCode, 2)
    assert.equal(outcome.outcome, "invalid-head")
    assert.match(outcome.message, /does not expose a valid head SHA; no retrigger was issued/u)
    assert.deepEqual(checkSuiteCalls(harness.calls), [])
    assert.deepEqual(mutationCalls(harness.calls), [])
    assert.deepEqual(readdirSync(stateDir), [])
  }
})

test("retrigger refuses other authors before polling unless explicitly allowed", async () => {
  const stateDir = temporaryDirectory()
  const refused = createHarness({
    pr: { user: { login: "someone-else" } },
    suites: [[ACTIONS_SUITE]],
  })
  const refusal = await retriggerPrChecks(retriggerOptions(stateDir), refused.io)
  assert.equal(refusal.exitCode, 2)
  assert.equal(refusal.outcome, "other-author")
  assert.match(refusal.message, /authored by someone-else, not octocat; use --allow-other-author/u)
  assert.deepEqual(checkSuiteCalls(refused.calls), [])
  assert.deepEqual(mutationCalls(refused.calls), [])
  assert.deepEqual(readdirSync(stateDir), [])

  const unknownAuthor = createHarness({
    pr: { user: null },
    suites: [[ACTIONS_SUITE]],
  })
  const unknownOutcome = await retriggerPrChecks(retriggerOptions(stateDir), unknownAuthor.io)
  assert.equal(unknownOutcome.outcome, "other-author")
  assert.match(unknownOutcome.message, /authored by unknown, not octocat/u)
  assert.deepEqual(checkSuiteCalls(unknownAuthor.calls), [])

  const allowed = createHarness({
    pr: { user: { login: "someone-else" } },
    suites: [[ACTIONS_SUITE]],
  })
  const allowedOutcome = await retriggerPrChecks(
    retriggerOptions(stateDir, { allowOtherAuthor: true }),
    allowed.io
  )
  assert.equal(allowedOutcome.exitCode, 0)
  assert.equal(allowedOutcome.outcome, "suite-present")
  assert.deepEqual(mutationCalls(allowed.calls), [])
  assert.equal(checkSuiteCalls(allowed.calls).length, 1)
})

test("retrigger refuses an already consumed head before polling or mutating", async () => {
  const stateDir = temporaryDirectory()
  const markerDir = path.join(stateDir, stateKey({ repo: "octo/wiki", prNumber: 7, headSha: HEAD_SHA }))
  mkdirSync(markerDir, { recursive: true })
  const originalMarker = '{\n  "phase": "claimed",\n  "custom": true\n}\n'
  writeFileSync(path.join(markerDir, "state.json"), originalMarker, "utf8")
  const harness = createHarness({ suites: [[ACTIONS_SUITE]] })
  const outcome = await retriggerPrChecks(retriggerOptions(stateDir), harness.io)
  assert.equal(outcome.exitCode, 2)
  assert.equal(outcome.outcome, "already-retriggered")
  assert.equal(outcome.markerDir, markerDir)
  assert.match(outcome.message, /escalating instead of close\/reopening again/u)
  assert.deepEqual(checkSuiteCalls(harness.calls), [])
  assert.deepEqual(mutationCalls(harness.calls), [])
  assert.equal(readFileSync(path.join(markerDir, "state.json"), "utf8"), originalMarker)
})

test("retrigger leaves an absent state directory uncreated when a suite is present", async () => {
  const parent = temporaryDirectory()
  const stateDir = path.join(parent, "nested", "state")
  const harness = createHarness({ suites: [[CODECOV_SUITE, ACTIONS_SUITE]] })
  const outcome = await retriggerPrChecks(retriggerOptions(stateDir), harness.io)
  assert.equal(outcome.exitCode, 0)
  assert.equal(outcome.outcome, "suite-present")
  assert.match(outcome.message, /already has a GitHub Actions check suite; no retrigger was issued/u)
  assert.equal(existsSync(stateDir), false)
  assert.deepEqual(mutationCalls(harness.calls), [])
  assert.deepEqual(harness.sleeps, [])
})

test("retrigger waits for a late Actions suite without mutating", async () => {
  const stateDir = temporaryDirectory()
  const harness = createHarness({
    suites: [[], [CODECOV_SUITE], [ACTIONS_SUITE]],
  })
  const outcome = await retriggerPrChecks(
    retriggerOptions(stateDir, { waitSeconds: 5, pollSeconds: 2 }),
    harness.io
  )
  assert.equal(outcome.exitCode, 0)
  assert.equal(outcome.outcome, "suite-present")
  assert.equal(checkSuiteCalls(harness.calls).length, 3)
  assert.deepEqual(harness.sleeps, [2000, 2000])
  assert.deepEqual(mutationCalls(harness.calls), [])
  assert.deepEqual(readdirSync(stateDir), [])
})

test("retrigger refuses when the PR head advances during the bounded wait", async () => {
  const stateDir = temporaryDirectory()
  const harness = createHarness({
    suites: [[]],
    prResponses: (fetchCount, pr) =>
      fetchCount === 1 ? pr : { ...pr, head: { sha: ADVANCED_SHA } },
  })
  const outcome = await retriggerPrChecks(
    retriggerOptions(stateDir, { waitSeconds: 2, pollSeconds: 1 }),
    harness.io
  )
  assert.equal(outcome.exitCode, 2)
  assert.equal(outcome.outcome, "head-changed")
  assert.equal(
    outcome.message,
    `PR #7 advanced from ${HEAD_SHA} to ${ADVANCED_SHA} during the bounded wait; no retrigger was issued for the old head`
  )
  assert.equal(checkSuiteCalls(harness.calls).length, 3)
  assert.equal(pullCalls(harness.calls).length, 2)
  assert.deepEqual(harness.sleeps, [1000, 1000])
  assert.deepEqual(mutationCalls(harness.calls), [])
  assert.deepEqual(readdirSync(stateDir), [])
})

test("retrigger reports an unknown advanced head when the PR head disappears", async () => {
  const stateDir = temporaryDirectory()
  const harness = createHarness({
    suites: [[]],
    prResponses: (fetchCount, pr) => (fetchCount === 1 ? pr : { ...pr, head: null }),
  })
  const outcome = await retriggerPrChecks(
    retriggerOptions(stateDir, { waitSeconds: 1, pollSeconds: 1 }),
    harness.io
  )
  assert.equal(outcome.outcome, "head-changed")
  assert.match(outcome.message, /to an unknown head during the bounded wait/u)
  assert.deepEqual(mutationCalls(harness.calls), [])
  assert.deepEqual(readdirSync(stateDir), [])
})

test("retrigger refuses when the PR closes during the bounded wait", async () => {
  const stateDir = temporaryDirectory()
  const harness = createHarness({
    suites: [[]],
    prResponses: (fetchCount, pr) => (fetchCount === 1 ? pr : { ...pr, state: "closed" }),
  })
  const outcome = await retriggerPrChecks(
    retriggerOptions(stateDir, { waitSeconds: 1, pollSeconds: 1 }),
    harness.io
  )
  assert.equal(outcome.exitCode, 2)
  assert.equal(outcome.outcome, "not-open")
  assert.equal(outcome.message, "PR #7 became closed before the retrigger; no retrigger was issued")
  assert.deepEqual(mutationCalls(harness.calls), [])
  assert.deepEqual(readdirSync(stateDir), [])
})

test("retrigger issues one close/reopen pair and records the suite-present marker", async () => {
  const stateDir = temporaryDirectory()
  const harness = createHarness({
    suites: [[], [], [], [], [ACTIONS_SUITE]],
  })
  const outcome = await retriggerPrChecks(
    retriggerOptions(stateDir, { waitSeconds: 2, postWaitSeconds: 3, pollSeconds: 1 }),
    harness.io
  )
  assert.equal(outcome.exitCode, 0)
  assert.equal(outcome.outcome, "retriggered-suite-present")
  assert.equal(
    outcome.message,
    `issued one close/reopen retrigger for PR #7 head ${HEAD_SHA}; a GitHub Actions check suite is now present`
  )
  assert.equal(checkSuiteCalls(harness.calls).length, 5)
  assert.equal(pullCalls(harness.calls).length, 2)
  assert.deepEqual(harness.sleeps, [1000, 1000, 1000])
  assert.equal(harness.clock, 3000)

  const prCalls = harness.calls.filter((args) => args[0] === "pr")
  assert.deepEqual(prCalls, [
    ["pr", "close", "7", "--repo", "octo/wiki"],
    ["pr", "reopen", "7", "--repo", "octo/wiki"],
  ])
  assert.equal(harness.calls.some((args) => args.includes("cancel")), false)

  const markerDir = path.join(stateDir, stateKey({ repo: "octo/wiki", prNumber: 7, headSha: HEAD_SHA }))
  assert.equal(outcome.markerDir, markerDir)
  assert.deepEqual(readdirSync(stateDir), [path.basename(markerDir)])
  const raw = readFileSync(path.join(markerDir, "state.json"), "utf8")
  assert.equal(raw.endsWith("\n"), true)
  assert.deepEqual(readMarker(markerDir), {
    repo: "octo/wiki",
    prNumber: 7,
    headSha: HEAD_SHA,
    phase: "suite-present",
    claimedAt: new Date(2000).toISOString(),
    closedAt: new Date(2000).toISOString(),
    retriggeredAt: new Date(2000).toISOString(),
    suiteSeenAt: new Date(3000).toISOString(),
  })
})

test("retrigger marks a stalled retrigger and refuses a second attempt", async () => {
  const stateDir = temporaryDirectory()
  const first = createHarness({ suites: [[]] })
  const stalled = await retriggerPrChecks(
    retriggerOptions(stateDir, { waitSeconds: 1, postWaitSeconds: 2, pollSeconds: 1 }),
    first.io
  )
  assert.equal(stalled.exitCode, 2)
  assert.equal(stalled.outcome, "stalled-after-retrigger")
  assert.equal(
    stalled.message,
    `issued one close/reopen retrigger for PR #7 head ${HEAD_SHA}, but no GitHub Actions check suite appeared within 2 seconds; escalating instead of retriggering again`
  )
  assert.equal(checkSuiteCalls(first.calls).length, 5)
  assert.deepEqual(first.sleeps, [1000, 1000, 1000])
  assert.deepEqual(mutationCalls(first.calls), ["pr close", "pr reopen"])
  assert.deepEqual(readMarker(stalled.markerDir), {
    repo: "octo/wiki",
    prNumber: 7,
    headSha: HEAD_SHA,
    phase: "stalled-after-retrigger",
    claimedAt: new Date(1000).toISOString(),
    closedAt: new Date(1000).toISOString(),
    retriggeredAt: new Date(1000).toISOString(),
    stalledAt: new Date(3000).toISOString(),
  })

  const second = createHarness({ suites: [[ACTIONS_SUITE]] })
  const refused = await retriggerPrChecks(retriggerOptions(stateDir), second.io)
  assert.equal(refused.exitCode, 2)
  assert.equal(refused.outcome, "already-retriggered")
  assert.equal(refused.markerDir, stalled.markerDir)
  assert.deepEqual(checkSuiteCalls(second.calls), [])
  assert.deepEqual(mutationCalls(second.calls), [])
})

test("retrigger records and consumes the attempt when closing fails", async () => {
  const stateDir = temporaryDirectory()
  const failure = new Error("outer")
  failure.stderr = "first line\nsecond line\nthird line\nfourth line"
  const first = createHarness({
    suites: [[]],
    failOn: (args) => (args[0] === "pr" && args[1] === "close" ? failure : null),
  })
  const failed = await retriggerPrChecks(
    retriggerOptions(stateDir, { waitSeconds: 1, postWaitSeconds: 1 }),
    first.io
  )
  assert.equal(failed.exitCode, 2)
  assert.equal(failed.outcome, "retrigger-error")
  assert.equal(
    failed.message,
    "the single controlled retrigger failed during close: first line second line third line; inspect and repair the PR state manually instead of retrying in a loop"
  )
  assert.deepEqual(mutationCalls(first.calls), ["pr close"])
  assert.equal(checkSuiteCalls(first.calls).length, 2)
  assert.deepEqual(readMarker(failed.markerDir), {
    repo: "octo/wiki",
    prNumber: 7,
    headSha: HEAD_SHA,
    phase: "close-failed",
    claimedAt: new Date(1000).toISOString(),
    error: "first line second line third line",
    failedAt: new Date(1000).toISOString(),
  })

  const second = createHarness({ suites: [[]] })
  const refused = await retriggerPrChecks(retriggerOptions(stateDir), second.io)
  assert.equal(refused.outcome, "already-retriggered")
  assert.deepEqual(checkSuiteCalls(second.calls), [])
  assert.deepEqual(mutationCalls(second.calls), [])
})

test("retrigger records reopen failures while preserving the closed marker", async () => {
  const stateDir = temporaryDirectory()
  const first = createHarness({
    suites: [[]],
    failOn: (args) => (args[0] === "pr" && args[1] === "reopen" ? new Error("reopen exploded\nsecond detail") : null),
  })
  const failed = await retriggerPrChecks(
    retriggerOptions(stateDir, { waitSeconds: 1, postWaitSeconds: 5 }),
    first.io
  )
  assert.equal(failed.exitCode, 2)
  assert.equal(failed.outcome, "retrigger-error")
  assert.match(failed.message, /failed during reopen: reopen exploded second detail; inspect and repair/u)
  assert.deepEqual(mutationCalls(first.calls), ["pr close", "pr reopen"])
  assert.equal(checkSuiteCalls(first.calls).length, 2)
  assert.deepEqual(readMarker(failed.markerDir), {
    repo: "octo/wiki",
    prNumber: 7,
    headSha: HEAD_SHA,
    phase: "reopen-failed",
    claimedAt: new Date(1000).toISOString(),
    closedAt: new Date(1000).toISOString(),
    error: "reopen exploded second detail",
    failedAt: new Date(1000).toISOString(),
  })

  const second = createHarness({ suites: [[]] })
  const refused = await retriggerPrChecks(retriggerOptions(stateDir), second.io)
  assert.equal(refused.outcome, "already-retriggered")
  assert.deepEqual(mutationCalls(second.calls), [])
})

test("retrigger formats thrown string failures without losing the phase", async () => {
  const stateDir = temporaryDirectory()
  const harness = createHarness({
    suites: [[]],
    failOn: (args) => (args[0] === "pr" && args[1] === "close" ? "plain string failure" : null),
  })
  const failed = await retriggerPrChecks(
    retriggerOptions(stateDir, { waitSeconds: 1, postWaitSeconds: 1 }),
    harness.io
  )
  assert.equal(failed.outcome, "retrigger-error")
  assert.match(failed.message, /failed during close: plain string failure;/u)
  assert.equal(readMarker(failed.markerDir).error, "plain string failure")
})

test("retrigger claims the marker atomically when two invocations race", async () => {
  const stateDir = temporaryDirectory()
  const gate = []
  const barrier = () =>
    new Promise((resolve) => {
      gate.push(resolve)
      if (gate.length === 2) {
        for (const release of gate.splice(0)) release()
      }
    })
  const options = retriggerOptions(stateDir, { waitSeconds: 1, postWaitSeconds: 1, pollSeconds: 1 })
  const first = createHarness({
    suites: [[]],
    onPullFetch: (count) => (count === 2 ? barrier() : undefined),
  })
  const second = createHarness({
    suites: [[]],
    onPullFetch: (count) => (count === 2 ? barrier() : undefined),
  })
  const [firstOutcome, secondOutcome] = await Promise.all([
    retriggerPrChecks(options, first.io),
    retriggerPrChecks(options, second.io),
  ])
  const outcomes = [firstOutcome.outcome, secondOutcome.outcome].sort()
  assert.deepEqual(outcomes, ["already-retriggered", "stalled-after-retrigger"])
  assert.deepEqual(
    [...mutationCalls(first.calls), ...mutationCalls(second.calls)],
    ["pr close", "pr reopen"]
  )
  const key = stateKey({ repo: "octo/wiki", prNumber: 7, headSha: HEAD_SHA })
  assert.deepEqual(readdirSync(stateDir), [key])
  assert.equal(readMarker(path.join(stateDir, key)).phase, "stalled-after-retrigger")
})

test("retrigger creates nested state directories when claiming a marker", async () => {
  const parent = temporaryDirectory()
  const stateDir = path.join(parent, "nested", "state")
  const harness = createHarness({ suites: [[], [], [ACTIONS_SUITE]] })
  const outcome = await retriggerPrChecks(
    retriggerOptions(stateDir, { waitSeconds: 1, postWaitSeconds: 1, pollSeconds: 1 }),
    harness.io
  )
  assert.equal(outcome.outcome, "retriggered-suite-present")
  assert.equal(existsSync(stateDir), true)
  assert.deepEqual(
    readdirSync(stateDir),
    [stateKey({ repo: "octo/wiki", prNumber: 7, headSha: HEAD_SHA })]
  )
  assert.equal(readMarker(outcome.markerDir).phase, "suite-present")
})

test("retrigger CLI prints usage for --help without calling gh", () => {
  const result = spawnSync(process.execPath, [retriggerScript, "--help"], {
    cwd: repoRoot,
    encoding: "utf8",
  })
  assert.equal(result.status, 0, result.stderr)
  assert.equal(result.stderr, "")
  assert.match(result.stdout, /^Usage: node scripts\/retrigger-pr-checks\.mjs --repo OWNER\/REPO --pr NUMBER/u)
  assert.match(result.stdout, /--allow-other-author/u)
})

test("retrigger CLI exits 64 and prints usage for invalid arguments", () => {
  const missingRepo = spawnSync(process.execPath, [retriggerScript], {
    cwd: repoRoot,
    encoding: "utf8",
  })
  assert.equal(missingRepo.status, 64)
  assert.match(missingRepo.stderr, /--repo must be OWNER\/REPO/u)
  assert.match(missingRepo.stderr, /Usage: node scripts\/retrigger-pr-checks\.mjs/u)

  const unknown = spawnSync(process.execPath, [retriggerScript, "--bogus"], {
    cwd: repoRoot,
    encoding: "utf8",
  })
  assert.equal(unknown.status, 64)
  assert.match(unknown.stderr, /unknown option: --bogus/u)

  const outOfRange = spawnSync(
    process.execPath,
    [retriggerScript, "--repo", "octo/wiki", "--pr", "7", "--wait-seconds", "901"],
    { cwd: repoRoot, encoding: "utf8" }
  )
  assert.equal(outOfRange.status, 64)
  assert.match(outOfRange.stderr, /--wait-seconds must be in 1\.\.900/u)

  const missingValue = spawnSync(
    process.execPath,
    [retriggerScript, "--repo", "octo/wiki", "--pr"],
    { cwd: repoRoot, encoding: "utf8" }
  )
  assert.equal(missingValue.status, 64)
  assert.match(missingValue.stderr, /--pr needs a value/u)
})
