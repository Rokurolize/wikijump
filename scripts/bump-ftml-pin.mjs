#!/usr/bin/env node
/**
 * Bump the pinned `ftml` revision in `[workspace.dependencies]` and,
 * unless `--no-lock-update` is set, in `deepwell/Cargo.lock` via cargo.
 * Member manifests inherit the pin with `workspace = true`, and the
 * Framerail wikitext catalog records no revision, so neither is a pin
 * location. Optionally run the fast `--profile ci` validation pipeline.
 *
 * Usage:
 *   node scripts/bump-ftml-pin.mjs <40-char-hex-sha>|--latest [--check] [--dry-run] [--no-lock-update]
 *
 * `--latest` resolves the current HEAD of Rokurolize/ftml via
 * `git ls-remote`.
 */

import { execFileSync } from "node:child_process"
import { readFileSync, writeFileSync } from "node:fs"
import { dirname, resolve } from "node:path"
import { fileURLToPath } from "node:url"

export const FTML_GIT_URL = "https://github.com/Rokurolize/ftml"

export const MANIFEST_FILES = ["deepwell/Cargo.toml"]

export const LOCK_FILE = "deepwell/Cargo.lock"

export const ALL_PIN_FILES = [...MANIFEST_FILES, LOCK_FILE]

// Backwards-compatible alias for MANIFEST_FILES.
export const MANIFEST_AND_CATALOG_FILES = MANIFEST_FILES

const SHA_RE = /^[0-9a-f]{40}$/u
const CARGO_TOML_FTML_REV_RE =
  /ftml\s*=\s*\{[^}]*git\s*=\s*"https:\/\/github\.com\/Rokurolize\/ftml"[^}]*rev\s*=\s*"([0-9a-f]{40})"/u

export function isValidSha(sha) {
  return typeof sha === "string" && SHA_RE.test(sha)
}

export function detectCurrentSha(repoRoot) {
  const cargoTomlPath = resolve(repoRoot, "deepwell/Cargo.toml")
  const text = readFileSync(cargoTomlPath, "utf8")
  const match = text.match(CARGO_TOML_FTML_REV_RE)
  if (!match) {
    throw new Error(`Could not detect current ftml rev pin in ${cargoTomlPath}`)
  }
  return match[1]
}

export function parseLsRemoteHeadSha(output) {
  const sha = String(output).trim().split(/\s+/u)[0] ?? ""
  if (!isValidSha(sha)) {
    throw new Error(
      `Could not parse an ftml HEAD SHA from git ls-remote output: ${JSON.stringify(String(output).slice(0, 120))}`
    )
  }
  return sha
}

export function resolveLatestFtmlSha() {
  const output = execFileSync("git", ["ls-remote", `${FTML_GIT_URL}.git`, "HEAD"], {
    encoding: "utf8",
  })
  return parseLsRemoteHeadSha(output)
}

export function bumpFtmlPinFiles({
  repoRoot,
  newSha,
  oldSha = detectCurrentSha(repoRoot),
  dryRun = false,
  updateLockDirectly = false,
}) {
  if (!isValidSha(newSha)) {
    throw new Error(`Invalid target SHA: expected 40 lowercase hex chars, got "${newSha}"`)
  }
  if (!isValidSha(oldSha)) {
    throw new Error(`Invalid current SHA: expected 40 lowercase hex chars, got "${oldSha}"`)
  }
  if (newSha === oldSha) {
    return { oldSha, newSha, changedFiles: [], replacements: 0 }
  }

  const targetFiles = updateLockDirectly ? ALL_PIN_FILES : MANIFEST_FILES
  const changedFiles = []
  let replacements = 0

  for (const relPath of targetFiles) {
    const absPath = resolve(repoRoot, relPath)
    const content = readFileSync(absPath, "utf8")
    const parts = content.split(oldSha)
    const count = parts.length - 1
    if (count === 0) {
      throw new Error(`Expected current ftml SHA ${oldSha} in ${relPath}, found 0 occurrences`)
    }
    const updated = parts.join(newSha)
    if (!dryRun) {
      writeFileSync(absPath, updated, "utf8")
    }
    changedFiles.push({ path: relPath, count })
    replacements += count
  }

  return { oldSha, newSha, changedFiles, replacements }
}

export function verifyPinConsistency({ repoRoot, oldSha, newSha }) {
  const errors = []
  for (const relPath of ALL_PIN_FILES) {
    const absPath = resolve(repoRoot, relPath)
    const content = readFileSync(absPath, "utf8")
    if (content.includes(oldSha)) {
      errors.push(`${relPath} still contains old SHA ${oldSha}`)
    }
    if (!content.includes(newSha)) {
      errors.push(`${relPath} does not contain new SHA ${newSha}`)
    }
  }
  return { ok: errors.length === 0, errors }
}

function runCommand(cmd, args, cwd) {
  console.log(`$ ${cmd} ${args.join(" ")}`)
  execFileSync(cmd, args, { cwd, stdio: "inherit" })
}

export function parseArgs(argv) {
  const args = argv.slice(2)
  let newSha = null
  let latest = false
  let check = false
  let dryRun = false
  let noLockUpdate = false

  for (const arg of args) {
    if (arg === "--check") {
      check = true
    } else if (arg === "--dry-run") {
      dryRun = true
    } else if (arg === "--latest") {
      latest = true
    } else if (arg === "--no-lock-update") {
      noLockUpdate = true
    } else if (arg === "-h" || arg === "--help") {
      return { help: true }
    } else if (arg.startsWith("-")) {
      throw new Error(`Unknown flag: ${arg}`)
    } else if (newSha === null) {
      newSha = arg
    } else {
      throw new Error(`Unexpected extra argument: ${arg}`)
    }
  }

  if (latest && newSha !== null) {
    throw new Error("Pass either a <40-char-hex-sha> argument or --latest, not both")
  }
  if (!latest && !newSha) {
    throw new Error("Missing required <40-char-hex-sha> argument (or pass --latest)")
  }

  return { help: false, newSha, latest, check, dryRun, noLockUpdate }
}

function main() {
  const parsed = parseArgs(process.argv)
  if (parsed.help) {
    console.log(
      "Usage: node scripts/bump-ftml-pin.mjs <40-char-hex-sha>|--latest [--check] [--dry-run] [--no-lock-update]"
    )
    process.exit(0)
  }

  const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..")
  const newSha = parsed.latest ? resolveLatestFtmlSha() : parsed.newSha
  if (parsed.latest) {
    console.log(`Resolved latest ftml HEAD ${newSha}.`)
  }
  const result = bumpFtmlPinFiles({
    repoRoot,
    newSha,
    dryRun: parsed.dryRun,
    updateLockDirectly: parsed.noLockUpdate,
  })

  if (result.replacements === 0) {
    console.log(`ftml pin is already at ${result.newSha}.`)
    return
  }

  const verb = parsed.dryRun ? "Would update" : "Updated"
  console.log(
    `${verb} ftml pin ${result.oldSha.slice(0, 10)} -> ${result.newSha.slice(0, 10)} (${result.replacements} occurrences across ${result.changedFiles.length} files).`
  )

  if (parsed.dryRun) {
    return
  }

  if (!parsed.noLockUpdate) {
    runCommand("cargo", ["update", "--manifest-path", "deepwell/Cargo.toml", "-p", "ftml"], repoRoot)
  }

  const verification = verifyPinConsistency({
    repoRoot,
    oldSha: result.oldSha,
    newSha: result.newSha,
  })
  if (!verification.ok) {
    for (const err of verification.errors) {
      console.error(`ERROR: ${err}`)
    }
    process.exit(1)
  }

  console.log(
    `Verified all ${ALL_PIN_FILES.length} pin locations match new SHA with zero leftover old SHA references.`
  )

  if (parsed.check) {
    runCommand("cargo", ["fmt", "--manifest-path", "deepwell/Cargo.toml", "--all", "--check"], repoRoot)
    runCommand(
      "cargo",
      [
        "clippy",
        "--manifest-path",
        "deepwell/Cargo.toml",
        "--workspace",
        "--tests",
        "--locked",
        "--profile",
        "ci",
        "--",
        "-D",
        "warnings",
      ],
      repoRoot
    )
    runCommand(
      "cargo",
      [
        "test",
        "--manifest-path",
        "deepwell/Cargo.toml",
        "-p",
        "deepwell-core",
        "--lib",
        "--locked",
        "--profile",
        "ci",
      ],
      repoRoot
    )
    runCommand("node", ["--test", ".github/tests/ftml-boundary-deviations.test.mjs"], repoRoot)
    runCommand("node", ["scripts/check-agent-text.mjs", "--base", "origin/develop"], repoRoot)
  }
}

const isDirectRun =
  process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)

if (isDirectRun) {
  try {
    main()
  } catch (err) {
    console.error(err instanceof Error ? err.message : String(err))
    process.exit(1)
  }
}
