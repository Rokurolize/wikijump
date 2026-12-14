import assert from "node:assert/strict"
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import test from "node:test"

import {
  ALL_PIN_FILES,
  MANIFEST_FILES,
  bumpFtmlPinFiles,
  detectCurrentSha,
  isValidSha,
  parseArgs,
  parseLsRemoteHeadSha,
  verifyPinConsistency,
} from "../../scripts/bump-ftml-pin.mjs"

const OLD_SHA = "1111111111111111111111111111111111111111"
const NEW_SHA = "2222222222222222222222222222222222222222"

function writeFixture(root, relPath, content) {
  const abs = join(root, relPath)
  mkdirSync(dirname(abs), { recursive: true })
  writeFileSync(abs, content, "utf8")
}

function createFixtureRepo() {
  const dir = mkdtempSync(join(tmpdir(), "bump-ftml-pin-test-"))
  writeFixture(
    dir,
    "deepwell/Cargo.toml",
    `[workspace]\nmembers = [".", "shell", "ftml-wasm"]\n\n[workspace.dependencies]\nftml = { git = "https://github.com/Rokurolize/ftml", rev = "${OLD_SHA}", version = "1.42.1" }\n\n[dependencies]\nftml = { workspace = true }\n\n[dev-dependencies]\nftml = { workspace = true, features = ["test-support"] }\n`
  )
  writeFixture(
    dir,
    "deepwell/ftml-wasm/Cargo.toml",
    `[dependencies]\nftml = { workspace = true }\n`
  )
  writeFixture(
    dir,
    "deepwell/shell/Cargo.toml",
    `[dependencies]\nftml = { workspace = true }\n\n[dev-dependencies]\nftml = { workspace = true, features = ["test-support"] }\n`
  )
  writeFixture(
    dir,
    "deepwell/Cargo.lock",
    `[[package]]\nname = "ftml"\nversion = "1.42.1"\nsource = "git+https://github.com/Rokurolize/ftml?rev=${OLD_SHA}#${OLD_SHA}"\n`
  )
  writeFixture(
    dir,
    "framerail/src/lib/wikidot/wikitext-catalog.json",
    `{\n  "source": {\n    "repository": "https://github.com/Rokurolize/ftml",\n    "files": []\n  }\n}\n`
  )
  return dir
}

test("isValidSha accepts 40-char lowercase hex and rejects invalid inputs", () => {
  assert.equal(isValidSha(OLD_SHA), true)
  assert.equal(isValidSha("deadbeef".repeat(5)), true)
  assert.equal(isValidSha("DEADBEEF".repeat(5)), false)
  assert.equal(isValidSha("1234567890"), false)
  assert.equal(isValidSha("g".repeat(40)), false)
})

test("pin locations are only the workspace manifest and the lockfile", () => {
  assert.deepEqual(MANIFEST_FILES, ["deepwell/Cargo.toml"])
  assert.deepEqual(ALL_PIN_FILES, ["deepwell/Cargo.toml", "deepwell/Cargo.lock"])
})

test("detectCurrentSha reads the pinned rev from workspace.dependencies", () => {
  const dir = createFixtureRepo()
  try {
    assert.equal(detectCurrentSha(dir), OLD_SHA)
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
})

test("bumpFtmlPinFiles updates all pin locations and verifyPinConsistency passes", () => {
  const dir = createFixtureRepo()
  try {
    const res = bumpFtmlPinFiles({
      repoRoot: dir,
      newSha: NEW_SHA,
      updateLockDirectly: true,
    })
    assert.equal(res.oldSha, OLD_SHA)
    assert.equal(res.newSha, NEW_SHA)
    assert.equal(res.changedFiles.length, ALL_PIN_FILES.length)
    assert.equal(res.replacements, 3)

    const check = verifyPinConsistency({ repoRoot: dir, oldSha: OLD_SHA, newSha: NEW_SHA })
    assert.equal(check.ok, true)
    assert.deepEqual(check.errors, [])

    for (const relPath of [
      "deepwell/ftml-wasm/Cargo.toml",
      "deepwell/shell/Cargo.toml",
      "framerail/src/lib/wikidot/wikitext-catalog.json",
    ]) {
      const content = readFileSync(join(dir, relPath), "utf8")
      assert.equal(content.includes(OLD_SHA), false, relPath)
      assert.equal(content.includes(NEW_SHA), false, relPath)
    }
    assert.match(
      readFileSync(join(dir, "deepwell/shell/Cargo.toml"), "utf8"),
      /ftml\s*=\s*\{\s*workspace\s*=\s*true\s*\}/u
    )
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
})

test("bumpFtmlPinFiles without a direct lock update touches only the workspace manifest", () => {
  const dir = createFixtureRepo()
  try {
    const res = bumpFtmlPinFiles({ repoRoot: dir, newSha: NEW_SHA })
    assert.equal(res.replacements, 1)
    assert.deepEqual(
      res.changedFiles.map((file) => file.path),
      ["deepwell/Cargo.toml"]
    )
    assert.ok(readFileSync(join(dir, "deepwell/Cargo.toml"), "utf8").includes(NEW_SHA))
    assert.ok(readFileSync(join(dir, "deepwell/Cargo.lock"), "utf8").includes(OLD_SHA))
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
})

test("bumpFtmlPinFiles dryRun leaves files untouched", () => {
  const dir = createFixtureRepo()
  try {
    const res = bumpFtmlPinFiles({
      repoRoot: dir,
      newSha: NEW_SHA,
      dryRun: true,
      updateLockDirectly: true,
    })
    assert.equal(res.replacements, 3)
    assert.ok(readFileSync(join(dir, "deepwell/Cargo.toml"), "utf8").includes(OLD_SHA))
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
})

test("parseLsRemoteHeadSha reads the HEAD SHA and rejects invalid output", () => {
  assert.equal(parseLsRemoteHeadSha(`${NEW_SHA}\tHEAD\n`), NEW_SHA)
  assert.equal(parseLsRemoteHeadSha(`  ${NEW_SHA} HEAD\r\n`), NEW_SHA)
  assert.throws(() => parseLsRemoteHeadSha(""), /Could not parse/u)
  assert.throws(() => parseLsRemoteHeadSha("not-a-sha\tHEAD\n"), /Could not parse/u)
  assert.throws(() => parseLsRemoteHeadSha("abc123\tHEAD\n"), /Could not parse/u)
})

test("parseArgs parses sha and flags", () => {
  assert.deepEqual(parseArgs(["node", "bump-ftml-pin.mjs", NEW_SHA, "--check", "--dry-run"]), {
    help: false,
    newSha: NEW_SHA,
    latest: false,
    check: true,
    dryRun: true,
    noLockUpdate: false,
  })
  assert.throws(() => parseArgs(["node", "bump-ftml-pin.mjs"]), /Missing required/u)
  assert.throws(() => parseArgs(["node", "bump-ftml-pin.mjs", NEW_SHA, "--unknown"]), /Unknown flag/u)
})

test("parseArgs parses --latest and rejects combining it with a SHA", () => {
  assert.deepEqual(parseArgs(["node", "bump-ftml-pin.mjs", "--latest"]), {
    help: false,
    newSha: null,
    latest: true,
    check: false,
    dryRun: false,
    noLockUpdate: false,
  })
  assert.throws(
    () => parseArgs(["node", "bump-ftml-pin.mjs", NEW_SHA, "--latest"]),
    /not both/u
  )
  assert.throws(
    () => parseArgs(["node", "bump-ftml-pin.mjs", "--latest", NEW_SHA]),
    /not both/u
  )
})
