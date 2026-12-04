import { spawnSync } from "node:child_process"
import { pathToFileURL } from "node:url"
import { loadManifest, readPathInput, selectFormalChecks } from "./select-checks.mjs"

function parseArguments(argv) {
  const options = { pathsFile: "", printSelection: false }
  for (let index = 0; index < argv.length; index += 1) {
    if (argv[index] === "--paths-file") options.pathsFile = argv[++index]
    else if (argv[index] === "--print-selection") options.printSelection = true
    else throw new Error(`unknown argument: ${argv[index]}`)
  }
  if (!options.pathsFile) throw new Error("--paths-file is required")
  return options
}

export function runSelected(options, cwd = process.cwd()) {
  const manifest = loadManifest()
  const selection = selectFormalChecks(readPathInput(options.pathsFile), manifest)
  if (options.printSelection) {
    console.log(`formal checks: ${selection.checks.join(",") || "none"}`)
    console.log(`formal mutations: ${selection.mutations.join(",") || "none"}`)
    return 0
  }
  if (selection.checks.length === 0 && selection.mutations.length === 0) {
    console.log("formal checks: none selected")
    return 0
  }

  const byId = new Map(manifest.checks.map((check) => [check.id, check]))
  const failures = []
  for (const id of selection.checks) {
    const check = byId.get(id)
    console.log(`=== formal check: ${id}`)
    const result = spawnSync("bash", [check.script], { cwd, stdio: "inherit" })
    if (result.status !== 0) failures.push(`${id} (${result.status ?? result.signal})`)
  }
  for (const id of selection.mutations) {
    const check = byId.get(id)
    console.log(`=== formal mutations: ${id}`)
    const result = spawnSync("bash", [check.script, "mutations"], { cwd, stdio: "inherit" })
    if (result.status !== 0) failures.push(`${id} mutations (${result.status ?? result.signal})`)
  }
  if (failures.length > 0) {
    console.error(`formal checks failed: ${failures.join(", ")}`)
    return 1
  }
  console.log("formal checks: ok")
  return 0
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    process.exitCode = runSelected(parseArguments(process.argv.slice(2)))
  } catch (error) {
    console.error(`formal checks: ${error.message}`)
    process.exitCode = 2
  }
}
