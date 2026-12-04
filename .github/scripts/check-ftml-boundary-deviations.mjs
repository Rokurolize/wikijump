import { existsSync, readFileSync } from "node:fs"
import path from "node:path"
import { pathToFileURL } from "node:url"

export const DEVIATION_REGISTRY = "docs/ftml-boundary-deviations/deviations.json"
export const DEVIATION_SCHEMA = "wikijump.ftml-boundary-deviations.v1"

const kebab = /^[a-z0-9]+(?:-[a-z0-9]+)*$/u

function readText(root, relative) {
  try {
    return readFileSync(path.join(root, relative), "utf8")
  } catch (error) {
    if (error?.code === "ENOENT") return null
    throw error
  }
}

function validateStringList(value, name, problems, {required = true} = {}) {
  if (!Array.isArray(value) || (required && value.length === 0) || value.some((item) => typeof item !== "string" || item.length === 0)) {
    problems.push(`${name} must be a non-empty string array`)
    return []
  }
  return value
}

export function deviationRegistryProblems(root, registry, noteOverrides = {}) {
  const problems = []
  if (registry?.schema !== DEVIATION_SCHEMA) problems.push(`schema must be ${DEVIATION_SCHEMA}`)
  if (!Array.isArray(registry?.deviations) || registry.deviations.length === 0) {
    problems.push("deviations must be a non-empty array")
    return problems
  }

  const ids = new Set()
  for (const [index, entry] of registry.deviations.entries()) {
    const label = entry?.id ?? `deviation ${index}`
    if (typeof entry?.id !== "string" || !kebab.test(entry.id)) problems.push(`${label}: id must be lowercase kebab-case`)
    if (ids.has(entry?.id)) problems.push(`${label}: duplicate id`)
    ids.add(entry?.id)

    if (typeof entry?.note !== "string" || !entry.note.startsWith("docs/ftml-boundary-deviations/") || !entry.note.endsWith(".md")) {
      problems.push(`${label}: note must be a deviation Markdown path`)
      continue
    }
    const note = Object.hasOwn(noteOverrides, entry.note) ? noteOverrides[entry.note] : readText(root, entry.note)
    if (note === null) {
      problems.push(`${label}: missing note ${entry.note}`)
      continue
    }
    for (const section of ["Migration condition", "Review trigger"]) {
      if (new RegExp(`^## ${section}$`, "mu").test(note)) problems.push(`${label}: note duplicates machine-owned section ${section}`)
    }

    if (typeof entry?.migration_condition !== "string" || entry.migration_condition.length < 40) problems.push(`${label}: migration_condition must be a substantive string`)
    const trigger = entry?.review_trigger
    if (trigger?.ftml_pin !== true) problems.push(`${label}: review_trigger.ftml_pin must be true`)
    for (const field of ["areas", "events"]) {
      const values = validateStringList(trigger?.[field], `${label}: review_trigger.${field}`, problems)
      for (const value of values) if (!kebab.test(value)) problems.push(`${label}: review_trigger.${field} value ${value} must be lowercase kebab-case`)
    }

    const shim = entry?.shim
    const sourcePaths = validateStringList(shim?.source_paths, `${label}: shim.source_paths`, problems)
    const symbols = validateStringList(shim?.symbols ?? [], `${label}: shim.symbols`, problems, {required: false})
    const sources = []
    for (const sourcePath of sourcePaths) {
      if (!sourcePath.startsWith("deepwell/") || !existsSync(path.join(root, sourcePath))) problems.push(`${label}: missing source path ${sourcePath}`)
      else sources.push(readFileSync(path.join(root, sourcePath), "utf8"))
    }
    for (const symbol of symbols) {
      if (!note.includes(symbol)) problems.push(`${label}: note does not name shim symbol ${symbol}`)
      if (!sources.some((source) => source.includes(symbol))) problems.push(`${label}: sources do not contain shim symbol ${symbol}`)
    }
  }
  return problems
}

export function loadDeviationRegistry(root) {
  return JSON.parse(readFileSync(path.join(root, DEVIATION_REGISTRY), "utf8"))
}

export function checkDeviationRegistry(root) {
  const problems = deviationRegistryProblems(root, loadDeviationRegistry(root))
  if (problems.length > 0) throw new Error(problems.join("\n"))
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    checkDeviationRegistry(path.resolve(path.dirname(process.argv[1]), "../.."))
    console.log("ftml boundary deviations: ok")
  } catch (error) {
    console.error(error.message)
    process.exitCode = 1
  }
}
