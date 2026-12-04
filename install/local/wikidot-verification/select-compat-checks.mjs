import {readFileSync} from "node:fs"

export function loadManifest(path = new URL("compat-checks.json", import.meta.url)) {
  return JSON.parse(readFileSync(path, "utf8"))
}

export function selectChecks(paths, manifest = loadManifest()) {
  const selected = []
  const infrastructure = paths.some((path) => [
    "install/local/wikidot-verification/compat-checks.json",
    "install/local/wikidot-verification/select-compat-checks.mjs",
    "install/local/wikidot-verification/run-compat-checks.mjs",
  ].includes(path))
  for (const check of manifest.checks) {
    if (infrastructure || paths.some((path) => check.prefixes.some((prefix) => path.startsWith(prefix)))) selected.push(check.id)
  }
  return {checks: selected}
}

if (process.argv[1] === new URL(import.meta.url).pathname) {
  const fs = await import("node:fs")
  const args = process.argv.slice(2)
  const pathsFile = args[args.indexOf("--paths-file") + 1]
  if (!pathsFile) throw new Error("--paths-file is required")
  const data = fs.readFileSync(pathsFile, "utf8")
  const paths = data.split(data.includes("\0") ? "\0" : "\n").filter(Boolean)
  console.log(JSON.stringify(selectChecks(paths)))
}
