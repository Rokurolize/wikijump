#!/usr/bin/env node
import { spawnSync } from "node:child_process"
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs"
import { dirname, join, relative, resolve, sep } from "node:path"
import { fileURLToPath } from "node:url"

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..")
const framerailDir = resolve(root, "framerail")
const coverageDir = resolve(framerailDir, "coverage")
mkdirSync(coverageDir, { recursive: true })

const entryPoints = [
  "server.ts",
  "startup-readiness.ts",
  "article-response-fast-path.ts",
  "sveltekit-options.ts"
]

const coverageInclude = [
  "src/**/*.ts",
  "src/**/*.svelte",
  ...entryPoints,
  "packages/ftml-components/src/**/*.ts"
]

const coverageExclude = [
  "src/**/*.stories.ts",
  "tests/**",
  "**/*.test.ts",
  "**/*.test.js",
  "**/*.spec.ts",
  "cache-scaling-bench.ts",
  "xmlrpc-scaling-bench.ts",
  ".svelte-kit/**",
  "node_modules/**"
]

const toPosix = (path) => path.split(sep).join("/")

const listUnitTestFiles = () =>
  readdirSync(resolve(framerailDir, "tests"))
    .filter((name) => /\.test\.(ts|js)$/.test(name))
    .sort()
    .map((name) => `tests/${name}`)

const productionInventory = () => {
  const files = []
  const walk = (dir) => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = join(dir, entry.name)
      if (entry.isDirectory()) {
        if (entry.name === "node_modules" || entry.name === ".svelte-kit") continue
        walk(full)
      } else if (/\.(ts|svelte)$/.test(entry.name) && !/\.stories\.ts$/.test(entry.name)) {
        files.push(toPosix(relative(framerailDir, full)))
      }
    }
  }
  walk(resolve(framerailDir, "src"))
  walk(resolve(framerailDir, "packages/ftml-components/src"))
  for (const entryPoint of entryPoints) {
    if (existsSync(resolve(framerailDir, entryPoint))) files.push(entryPoint)
  }
  return files.sort()
}

const classify = (sf) => {
  if (sf.includes("node_modules/")) return "dependency"
  if (sf.startsWith(".svelte-kit/") || sf.startsWith("build/")) return "generated"
  if (/\.stories\.[^/]+$/.test(sf) || sf.startsWith(".storybook/")) return "storybook"
  if (sf.startsWith("tests/") || /\.test\.[^/]+$/.test(sf) || /\.spec\.[^/]+$/.test(sf))
    return "test"
  if (/(^|\/)[^/]*-bench\.ts$/.test(sf)) return "bench"
  if (
    sf.startsWith("src/") ||
    sf.startsWith("packages/ftml-components/src/") ||
    entryPoints.includes(sf)
  )
    return "production"
  return "foreign"
}

const normalizeSf = (raw) => {
  let sf = raw.trim()
  if (sf.startsWith("file://")) sf = sf.slice("file://".length)
  const queryIndex = sf.indexOf("?")
  if (queryIndex !== -1) sf = sf.slice(0, queryIndex)
  if (sf.startsWith(framerailDir + sep)) sf = sf.slice(framerailDir.length + 1)
  return toPosix(sf)
}

const parseLcovRecords = (text) => {
  const records = []
  let current = null
  for (const line of text.split("\n")) {
    if (line.startsWith("SF:")) {
      current = { sf: line.slice(3), fn: [], fnda: [], brda: [], da: new Map() }
      records.push(current)
    } else if (!current) {
      continue
    } else if (line.startsWith("FNDA:")) {
      const comma = line.indexOf(",", 5)
      current.fnda.push({
        hits: Number.parseInt(line.slice(5, comma), 10) || 0,
        name: line.slice(comma + 1)
      })
    } else if (line.startsWith("FN:")) {
      const comma = line.indexOf(",", 3)
      current.fn.push({ line: line.slice(3, comma), name: line.slice(comma + 1) })
    } else if (line.startsWith("BRDA:")) {
      const parts = line.slice(5).split(",")
      current.brda.push({ line: parts[0], block: parts[1], branch: parts[2], hits: parts[3] })
    } else if (line.startsWith("DA:")) {
      const parts = line.slice(3).split(",")
      const lineNumber = Number.parseInt(parts[0], 10)
      const hits = Number.parseInt(parts[1], 10) || 0
      if (Number.isInteger(lineNumber)) {
        current.da.set(lineNumber, Math.max(current.da.get(lineNumber) ?? 0, hits))
      }
    } else if (line === "end_of_record") {
      current = null
    }
  }
  return records
}

const splitFnLoads = (fn) => {
  const loads = []
  let current = []
  let seen = new Set()
  for (const entry of fn) {
    let boundary = false
    if (current.length > 0) {
      if (seen.has(entry.name)) boundary = true
      else if (
        entry.line === "1" &&
        current.some((e) => e.line === "1" && e.name.startsWith("anonymous"))
      )
        boundary = true
    }
    if (boundary) {
      loads.push(current)
      current = []
      seen = new Set()
    }
    current.push(entry)
    seen.add(entry.name)
  }
  if (current.length > 0) loads.push(current)
  return loads
}

const loadSpans = (load) => {
  const items = load
    .map((entry) => ({
      start: entry.line === "undefined" ? Infinity : Number.parseInt(entry.line, 10),
      name: entry.name
    }))
    .sort((a, b) => a.start - b.start)
  return items.map((item, index) => ({
    start: index === 0 && item.start !== Infinity ? 1 : item.start,
    end: index + 1 < items.length ? items[index + 1].start : Infinity,
    name: item.name
  }))
}

const spanIndex = (spans, line) => {
  if (spans.length === 0) return 0
  if (line === "undefined") {
    const idx = spans.findIndex((span) => span.start === Infinity)
    return idx === -1 ? spans.length - 1 : idx
  }
  const lineNumber = Number.parseInt(line, 10)
  const idx = spans.findIndex((span) => span.start <= lineNumber && lineNumber < span.end)
  return idx === -1 ? spans.length - 1 : idx
}

const segmentCost = (entries, spans) => {
  let cost = 0
  let last = -1
  for (const entry of entries) {
    const idx = spanIndex(spans, entry.line)
    if (idx < last) cost++
    last = idx
  }
  return cost
}

const segmentBrda = (brda, spanSets) => {
  const count = brda.length
  if (count === 0) return []
  if (spanSets.length === 0) return [{ start: 0, end: count }]
  const prefix = spanSets.map((spans) => {
    const idx = brda.map((entry) => spanIndex(spans, entry.line))
    const pref = [0]
    for (let t = 0; t < count; t++) {
      pref.push(pref[t] + (t > 0 && idx[t] < idx[t - 1] ? 1 : 0))
    }
    return pref
  })
  const cost = (i, j, l) => (j > i + 1 ? prefix[l][j] - prefix[l][i + 1] : 0)
  const penalty = 0.25
  const dp = new Array(count + 1).fill(Infinity)
  const back = new Array(count + 1).fill(null)
  dp[0] = 0
  for (let j = 1; j <= count; j++) {
    for (let i = 0; i < j; i++) {
      if (dp[i] === Infinity) continue
      for (let l = 0; l < spanSets.length; l++) {
        const c = dp[i] + cost(i, j, l) + penalty
        if (c < dp[j]) {
          dp[j] = c
          back[j] = { start: i, load: l }
        }
      }
    }
  }
  const segments = []
  let j = count
  while (j > 0) {
    const step = back[j]
    segments.push({ start: step.start, end: j })
    j = step.start
  }
  return segments.reverse()
}

const escapeRegExp = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")

const definitionPattern = (name) => {
  const n = escapeRegExp(name)
  return new RegExp(`(function\\s+${n}\\b|${n}\\s*[:=]\\s*|${n}\\s*\\(|(const|let|var)\\s+${n}\\b)`)
}

const verifyLoad = (sourceLines, load) => {
  const mapping = new Map()
  let score = 0
  let scoreable = 0
  for (const entry of load) {
    if (entry.name.startsWith("anonymous")) continue
    mapping.set(entry.name, entry.line)
    if (entry.line === "undefined" || !sourceLines) continue
    const lineNumber = Number.parseInt(entry.line, 10)
    scoreable++
    if (!Number.isInteger(lineNumber) || lineNumber < 1 || lineNumber > sourceLines.length) continue
    const text = sourceLines[lineNumber - 1]
    if (text.includes(entry.name) && definitionPattern(entry.name).test(text)) score++
  }
  return { mapping, score, scoreable }
}

const collectLoads = (records, sourceLines) => {
  const byKey = new Map()
  for (const record of records) {
    for (const load of splitFnLoads(record.fn)) {
      const { mapping, score, scoreable } = verifyLoad(sourceLines, load)
      if (mapping.size === 0) continue
      const key = JSON.stringify([...mapping.entries()].sort())
      if (!byKey.has(key)) {
        byKey.set(key, { mapping, score, scoreable, spans: loadSpans(load), fn: load })
      }
    }
  }
  return [...byKey.values()]
}

const mappingAgrees = (candidate, winner) => {
  for (const [name, line] of winner.mapping) {
    if (candidate.mapping.has(name) && candidate.mapping.get(name) !== line) return false
  }
  return true
}

const hitValue = (hits) => (hits === "-" ? null : Number.parseInt(hits, 10) || 0)

const mergeHitValues = (current, next) => {
  if (current === null) return next
  if (next === null) return current
  return Math.max(current, next)
}

const mergeSegmentsOrdinal = (segments) => {
  const byLine = new Map()
  for (const segment of segments) {
    const perLine = new Map()
    for (const entry of segment) {
      if (entry.line === "undefined") continue
      if (!perLine.has(entry.line)) perLine.set(entry.line, [])
      perLine.get(entry.line).push(hitValue(entry.hits))
    }
    for (const [line, values] of perLine) {
      if (!byLine.has(line)) byLine.set(line, [])
      const target = byLine.get(line)
      values.forEach((value, i) => {
        target[i] = i < target.length ? mergeHitValues(target[i], value) : value
      })
    }
  }
  return [...byLine.entries()]
    .sort((a, b) => Number.parseInt(a[0], 10) - Number.parseInt(b[0], 10))
    .map(([line, values]) => [line, values.map((v) => (v === null ? "-" : v))])
}

const mergeSegmentsKeyed = (segments) => {
  const byKey = new Map()
  for (const segment of segments) {
    for (const entry of segment) {
      const key = `${entry.line},${entry.block},${entry.branch}`
      const value = hitValue(entry.hits)
      byKey.set(key, byKey.has(key) ? mergeHitValues(byKey.get(key), value) : value)
    }
  }
  const lineSort = (line) => (line === "undefined" ? Infinity : Number.parseInt(line, 10))
  const entries = [...byKey.entries()]
    .map(([key, value]) => {
      const [line, block, branch] = key.split(",")
      return { line, block: Number.parseInt(block, 10) || 0, branch: Number.parseInt(branch, 10) || 0, value }
    })
    .sort((a, b) => lineSort(a.line) - lineSort(b.line) || a.block - b.block || a.branch - b.branch)
  const byLine = new Map()
  for (const entry of entries) {
    if (!byLine.has(entry.line)) byLine.set(entry.line, [])
    byLine.get(entry.line).push(entry.value === null ? "-" : entry.value)
  }
  return [...byLine.entries()]
}

const mergeRecordGroup = (sf, records, stats) => {
  const sourcePath = resolve(framerailDir, sf)
  const sourceLines = existsSync(sourcePath)
    ? readFileSync(sourcePath, "utf8").split("\n")
    : null
  const loads = collectLoads(records, sourceLines)
  let winner = null
  for (const load of loads) {
    if (!winner) {
      winner = load
      continue
    }
    const ratio = load.scoreable ? load.score / load.scoreable : 0
    const winnerRatio = winner.scoreable ? winner.score / winner.scoreable : 0
    if (ratio > winnerRatio || (ratio === winnerRatio && load.scoreable > winner.scoreable)) {
      winner = load
    }
  }
  const winnerRatio = winner && winner.scoreable ? winner.score / winner.scoreable : 0
  const verified = winner !== null && winnerRatio > 0
  const da = new Map()
  for (const record of records) {
    for (const [line, hits] of record.da) {
      da.set(line, Math.max(da.get(line) ?? 0, hits))
    }
  }
  const fnda = new Map()
  for (const record of records) {
    for (const entry of record.fnda) {
      fnda.set(entry.name, Math.max(fnda.get(entry.name) ?? 0, entry.hits))
    }
  }
  let brdaLines
  if (verified) {
    const agreeing = loads.filter((load) => mappingAgrees(load, winner))
    const other = loads.filter((load) => !mappingAgrees(load, winner))
    const spanSets = loads.map((load) => load.spans)
    const segments = []
    for (const record of records) {
      if (record.brda.length === 0) continue
      for (const seg of segmentBrda(record.brda, spanSets)) {
        segments.push(record.brda.slice(seg.start, seg.end))
      }
    }
    const fitsZero = (segment, load) => segmentCost(segment, load.spans) === 0
    const candidates = segments.filter((segment) =>
      agreeing.some((load) => fitsZero(segment, load))
    )
    const biggest = candidates.reduce((max, segment) => Math.max(max, segment.length), 0)
    const biggestCount = candidates.filter((segment) => segment.length === biggest).length
    const pool = []
    for (const segment of segments) {
      if (!agreeing.some((load) => fitsZero(segment, load))) continue
      const fitsOther = other.some((load) => fitsZero(segment, load))
      if (fitsOther && !(segment.length === biggest && biggestCount === 1)) continue
      pool.push(segment)
    }
    if (pool.length === 0 && segments.length > 0) {
      pool.push(segments.reduce((a, b) => (b.length > a.length ? b : a)))
    }
    stats.segmentsPooled += pool.length
    stats.segmentsTotal += segments.length
    brdaLines = mergeSegmentsOrdinal(pool)
  } else {
    stats.fallbackFiles++
    brdaLines = mergeSegmentsKeyed(records.map((record) => record.brda))
  }
  stats.brdaOut += brdaLines.reduce((sum, [, values]) => sum + values.length, 0)
  let fnBase
  if (verified) {
    fnBase = winner.fn
  } else {
    fnBase = records.reduce((best, record) => (record.fn.length > (best?.fn.length ?? -1) ? record : best), null)?.fn ?? []
  }
  const fn = [...fnBase]
  const fnNames = new Set(fn.map((entry) => entry.name))
  for (const record of records) {
    for (const load of splitFnLoads(record.fn)) {
      for (const entry of load) {
        if (entry.name.startsWith("anonymous")) continue
        if (!fnNames.has(entry.name)) {
          fn.push(entry)
          fnNames.add(entry.name)
        }
      }
    }
  }
  return { sf, fn, fnda, brdaLines, da }
}

const renderMergedRecord = ({ sf, fn, fnda, brdaLines, da }) => {
  const lines = [`SF:${sf}`]
  for (const entry of fn) lines.push(`FN:${entry.line},${entry.name}`)
  let fnh = 0
  for (const entry of fn) {
    const hits = fnda.get(entry.name) ?? 0
    if (hits > 0) fnh++
    lines.push(`FNDA:${hits},${entry.name}`)
  }
  lines.push(`FNF:${fn.length}`)
  lines.push(`FNH:${fnh}`)
  let brh = 0
  let block = 0
  const brdaEntries = []
  for (const [line, values] of brdaLines) {
    for (const hits of values) {
      brdaEntries.push(`BRDA:${line},${block},0,${hits}`)
      block++
      if (hits !== "-" && hits > 0) brh++
    }
  }
  lines.push(...brdaEntries)
  lines.push(`BRF:${brdaEntries.length}`)
  lines.push(`BRH:${brh}`)
  let lh = 0
  for (const line of [...da.keys()].sort((a, b) => a - b)) {
    const hits = da.get(line)
    if (hits > 0) lh++
    lines.push(`DA:${line},${hits}`)
  }
  lines.push(`LH:${lh}`)
  lines.push(`LF:${da.size}`)
  lines.push("end_of_record")
  return lines.join("\n")
}

const mergeCoverageReport = (lcovPath) => {
  if (!existsSync(lcovPath)) return
  const records = parseLcovRecords(readFileSync(lcovPath, "utf8"))
  if (records.length === 0) return
  const groups = new Map()
  for (const record of records) {
    const sf = normalizeSf(record.sf)
    if (!groups.has(sf)) groups.set(sf, [])
    groups.get(sf).push(record)
  }
  const stats = { segmentsPooled: 0, segmentsTotal: 0, fallbackFiles: 0, brdaOut: 0 }
  const merged = []
  for (const [sf, group] of groups) {
    merged.push(renderMergedRecord(mergeRecordGroup(sf, group, stats)))
  }
  writeFileSync(lcovPath, `TN:\n${merged.join("\n")}\n`)
  const brdaIn = records.reduce((sum, record) => sum + record.brda.length, 0)
  console.log(
    `Coverage merge: ${records.length} records -> ${groups.size} files; branch entries ${brdaIn} -> ${stats.brdaOut}; segments pooled ${stats.segmentsPooled}/${stats.segmentsTotal}; files without a source-verified load ${stats.fallbackFiles}`
  )
}

const validateReport = (lcovPath, { smoke }) => {
  const inventoryPath = resolve(
    coverageDir,
    smoke ? "coverage-inventory-smoke.json" : "coverage-inventory.json"
  )
  if (!existsSync(lcovPath)) {
    console.error(`Coverage validation failed: report not found at ${lcovPath}`)
    return 3
  }
  const records = []
  let current = null
  for (const line of readFileSync(lcovPath, "utf8").split("\n")) {
    if (line.startsWith("SF:")) {
      current = { sf: normalizeSf(line.slice(3)), linesFound: 0, linesHit: 0 }
    } else if (line.startsWith("LF:") && current) {
      current.linesFound = Number.parseInt(line.slice(3), 10) || 0
    } else if (line.startsWith("LH:") && current) {
      current.linesHit = Number.parseInt(line.slice(3), 10) || 0
    } else if (line === "end_of_record" && current) {
      records.push(current)
      current = null
    }
  }
  const classes = {}
  const unmapped = []
  const reportedProduction = []
  for (const record of records) {
    const kind = classify(record.sf)
    classes[kind] = (classes[kind] ?? 0) + 1
    const onDisk = existsSync(resolve(framerailDir, record.sf))
    if (!onDisk || kind === "foreign") unmapped.push(record.sf)
    if (kind === "production") reportedProduction.push(record.sf)
  }
  const inventory = productionInventory()
  const reportedSet = new Set(reportedProduction)
  const missing = inventory.filter((file) => !reportedSet.has(file))
  const missingSvelte = missing.filter((file) => file.endsWith(".svelte"))
  const missingNotLoaded = missing.filter((file) => !file.endsWith(".svelte"))
  const summary = {
    lane: smoke ? "framerail-unit-smoke" : "framerail-unit",
    lcov: toPosix(relative(root, lcovPath)),
    reportFiles: records.length,
    reportLinesFound: records.reduce((sum, record) => sum + record.linesFound, 0),
    reportLinesHit: records.reduce((sum, record) => sum + record.linesHit, 0),
    classes,
    unmappedCount: unmapped.length,
    unmapped,
    productionInventory: inventory.length,
    productionReported: reportedProduction.length,
    productionMissingSvelte: missingSvelte,
    productionMissingNotLoaded: missingNotLoaded
  }
  writeFileSync(inventoryPath, `${JSON.stringify(summary, null, 2)}\n`)
  console.log(
    `Coverage population: ${records.length} files (${summary.reportLinesHit}/${summary.reportLinesFound} lines hit); classes ${JSON.stringify(classes)}; unmapped ${unmapped.length}; production reported ${reportedProduction.length}/${inventory.length}; missing from report: ${missingSvelte.length} Svelte files the Node V8 reporter cannot instrument, ${missingNotLoaded.length} files no selected test loads`
  )
  if (records.length === 0) {
    console.error("Coverage validation failed: report contains no source files")
    return 3
  }
  if (unmapped.length > 0) {
    console.error(
      `Coverage validation failed: ${unmapped.length} reported files do not map back to a source file in this checkout`
    )
    return 3
  }
  return 0
}

const args = process.argv.slice(2)

if (args[0] === "--validate-only") {
  const lcovPath = resolve(args[1] ?? resolve(coverageDir, "lcov.info"))
  process.exit(validateReport(lcovPath, { smoke: args.includes("--smoke") }))
}

const smoke = args[0] === "--smoke"
const positional = smoke ? [] : args
const targets =
  positional.length > 0
    ? positional
    : smoke
      ? ["tests/wave28-core-sweep.test.ts"]
      : listUnitTestFiles()
const lcovPath = resolve(coverageDir, smoke ? "lcov-smoke.info" : "lcov.info")

const env = { ...process.env }
if (!env.WIKIJUMP_GIT_COMMIT) {
  const commit = spawnSync("git", ["-C", root, "rev-parse", "HEAD"], {
    encoding: "utf8"
  })
  if (commit.status === 0 && commit.stdout.trim()) {
    env.WIKIJUMP_GIT_COMMIT = commit.stdout.trim()
  }
}

const svelteKitBin = resolve(framerailDir, "node_modules/.bin/svelte-kit")
if (existsSync(svelteKitBin)) {
  const sync = spawnSync(svelteKitBin, ["sync"], {
    cwd: framerailDir,
    stdio: "inherit",
    env
  })
  if (sync.status !== 0) process.exit(sync.status ?? 1)
} else {
  console.error(
    "Framerail dependencies are not installed; run pnpm --dir framerail install --frozen-lockfile first"
  )
  process.exit(2)
}

console.log(
  smoke
    ? `Framerail coverage lane: smoke (single file, ${targets[0]})`
    : `Framerail coverage lane: full unit selection (${targets.length} test files)`
)

const coverageFlags = [
  ...coverageInclude.flatMap((pattern) => [`--test-coverage-include=${pattern}`]),
  ...coverageExclude.flatMap((pattern) => [`--test-coverage-exclude=${pattern}`])
]

const result = spawnSync(
  process.execPath,
  [
    "--experimental-test-coverage",
    "--test",
    ...coverageFlags,
    "--test-reporter=lcov",
    `--test-reporter-destination=${lcovPath}`,
    "--test-reporter=spec",
    "--test-reporter-destination=stdout",
    ...targets
  ],
  { cwd: framerailDir, stdio: "inherit", env }
)

const testStatus = result.status ?? 1
mergeCoverageReport(lcovPath)
const validationStatus = validateReport(lcovPath, { smoke })
process.exit(testStatus !== 0 ? testStatus : validationStatus)
