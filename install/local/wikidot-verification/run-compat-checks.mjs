import {spawnSync} from "node:child_process"
import {readFileSync} from "node:fs"
import {loadManifest, selectChecks} from "./select-compat-checks.mjs"

const args = process.argv.slice(2)
const readArg = (name) => {
  const index = args.indexOf(name)
  return index === -1 ? null : args[index + 1]
}
const pathsFile = readArg("--paths-file")
if (!pathsFile) throw new Error("--paths-file is required")
const mode = readArg("--mode") ?? "checkpoint"
const printOnly = args.includes("--print-selection")
const data = readFileSync(pathsFile, "utf8")
const paths = data.split(data.includes("\0") ? "\0" : "\n").filter(Boolean)
const selection = selectChecks(paths)
console.log(`compat checks: ${selection.checks.join(",") || "(none)"}`)
if (printOnly) process.exit(0)
const manifest = loadManifest()
const failures = []
for (const id of selection.checks) {
  const check = manifest.checks.find((entry) => entry.id === id)
  if (!check.modes.includes(mode)) continue
  console.log(`=== compat check: ${id}`)
  const [command, ...commandArgs] = check.command
  const result = spawnSync(command, commandArgs, {stdio: "inherit", cwd: process.cwd()})
  if (result.status !== 0) failures.push(`${id} (${result.status ?? "signal"})`)
}
if (failures.length > 0) {
  console.error(`compat checks failed: ${failures.join(", ")}`)
  process.exit(1)
}
console.log("compat checks: ok")
