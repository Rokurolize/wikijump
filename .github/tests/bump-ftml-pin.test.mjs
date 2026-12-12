import assert from "node:assert/strict"
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs"
import { tmpdir } from "node:os"
import { dirname, join } from "node:path"
import test from "node:test"

import {
  ALL_PIN_FILES,
  bumpFtmlPinFiles,
  detectCurrentSha,
  isValidSha,
  parseArgs,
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
    `[dependencies]\nftml = { git = "https://github.com/Rokurolize/ftml", rev = "${OLD_SHA}", version = "1.42.1" }\n[dev-dependencies]\nftml = { git = "https://github.com/Rokurolize/ftml", rev = "${OLD_SHA}", features = ["test-support"] }\n`
  )
  writeFixture(
    dir,
    "deepwell/ftml-wasm/Cargo.toml",
    `[dependencies]\nftml = { git = "https://github.com/Rokurolize/ftml", rev = "${OLD_SHA}", version = "1.42.1" }\n`
  )
  writeFixture(
    dir,
    "deepwell/shell/Cargo.toml",
    `[dependencies]\nftml = { git = "https://github.com/Rokurolize/ftml", rev = "${OLD_SHA}", version = "1.42.1" }\n[dev-dependencies]\nftml = { git = "https://github.com/Rokurolize/ftml", rev = "${OLD_SHA}", features = ["test-support"] }\n`
  )
  writeFixture(
    dir,
    "deepwell/Cargo.lock",
    `[[package]]\nname = "ftml"\nversion = "1.42.1"\nsource = "git+https://github.com/Rokurolize/ftml?rev=${OLD_SHA}#${OLD_SHA}"\n`
  )
  writeFixture(
    dir,
    "framerail/src/lib/wikidot/wikitext-catalog.json",
    `{\n  "ftml": {\n    "revision": "${OLD_SHA}"\n  }\n}\n`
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

test("detectCurrentSha reads the pinned rev from deepwell/Cargo.toml", () => {
  const dir = createFixtureRepo()
  try {
    assert.equal(detectCurrentSha(dir), OLD_SHA)
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
})

test("bumpFtmlPinFiles updates all 5 pin locations and verifyPinConsistency passes", () => {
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
    assert.equal(res.replacements, 8)

    const check = verifyPinConsistency({ repoRoot: dir, oldSha: OLD_SHA, newSha: NEW_SHA })
    assert.equal(check.ok, true)
    assert.deepEqual(check.errors, [])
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
    assert.equal(res.replacements, 8)
    assert.ok(readFileSync(join(dir, "deepwell/Cargo.toml"), "utf8").includes(OLD_SHA))
  } finally {
    rmSync(dir, { recursive: true, force: true })
  }
})

test("parseArgs parses sha and flags", () => {
  assert.deepEqual(parseArgs(["node", "bump-ftml-pin.mjs", NEW_SHA, "--check", "--dry-run"]), {
    help: false,
    newSha: NEW_SHA,
    check: true,
    dryRun: true,
    noLockUpdate: false,
  })
  assert.throws(() => parseArgs(["node", "bump-ftml-pin.mjs"]), /Missing required/u)
  assert.throws(() => parseArgs(["node", "bump-ftml-pin.mjs", NEW_SHA, "--unknown"]), /Unknown flag/u)
})
