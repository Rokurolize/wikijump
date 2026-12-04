import { readFileSync } from "node:fs"
import { pathToFileURL } from "node:url"

export const formalInfrastructure = new Set([
  "install/local/formal/checks.json",
  "install/local/formal/select-checks.mjs",
  "install/local/formal/run-selected.mjs",
])

export function loadManifest(path = new URL("checks.json", import.meta.url)) {
  return JSON.parse(readFileSync(path, "utf8"))
}

export function readPathInput(file) {
  const text = readFileSync(file, "utf8")
  const separator = text.includes("\0") ? "\0" : "\n"
  return text.split(separator).map((path) => path.endsWith("\r") ? path.slice(0, -1) : path).filter(Boolean)
}

export function selectFormalChecks(changedPaths, manifest) {
  if (manifest?.schema !== "wikijump.formal-checks.v1" || !Array.isArray(manifest.checks)) {
    throw new Error("invalid formal check manifest schema")
  }
  const order = manifest.checks.map((check) => check.id)
  const normal = new Set()
  const mutations = new Set()
  let allNormal = false

  for (const path of changedPaths) {
    if (!path) continue
    if (formalInfrastructure.has(path)) {
      allNormal = true
      continue
    }

    let formalOwned = false
    for (const check of manifest.checks) {
      if (check.formalDirs?.some((directory) => path.startsWith(directory))) {
        normal.add(check.id)
        mutations.add(check.id)
        formalOwned = true
      }
    }
    if (path.startsWith("install/local/formal/") && !formalOwned) {
      allNormal = true
    }

    for (const check of manifest.checks) {
      if (check.paths?.includes(path)) normal.add(check.id)
      if (check.skill === path) {
        normal.add(check.id)
        mutations.add(check.id)
      }
    }
  }

  if (allNormal) for (const id of order) normal.add(id)
  return {
    checks: order.filter((id) => normal.has(id)),
    mutations: order.filter((id) => mutations.has(id)),
  }
}

export function runCli(argv) {
  let pathsFile = ""
  for (let index = 0; index < argv.length; index += 1) {
    if (argv[index] === "--paths-file") pathsFile = argv[++index]
    else throw new Error(`unknown argument: ${argv[index]}`)
  }
  if (!pathsFile) throw new Error("--paths-file is required")
  const selection = selectFormalChecks(readPathInput(pathsFile), loadManifest())
  process.stdout.write(`${JSON.stringify(selection)}\n`)
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    runCli(process.argv.slice(2))
  } catch (error) {
    console.error(`formal check selection: ${error.message}`)
    process.exitCode = 2
  }
}
