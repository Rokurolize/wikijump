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
const validationStatus = validateReport(lcovPath, { smoke })
process.exit(testStatus !== 0 ? testStatus : validationStatus)
