import assert from "node:assert/strict"
import { execFileSync } from "node:child_process"
import { mkdtempSync, rmSync, writeFileSync } from "node:fs"
import { join } from "node:path"
import { performance } from "node:perf_hooks"
import { fileURLToPath, pathToFileURL } from "node:url"

const repoRoot = fileURLToPath(new URL("../../", import.meta.url))
const baselineRef =
  process.env.SITEMAP_BENCH_BASELINE_REF ?? "1337b4d3f9394862dd6ee4342c976547c7ff412d"
const baselineDir = mkdtempSync(join(repoRoot, "framerail/tests/.sitemap-baseline-"))
writeFileSync(
  join(baselineDir, "sitemap.ts"),
  execFileSync("git", ["show", `${baselineRef}:framerail/src/lib/server/sitemap.ts`], {
    cwd: repoRoot,
    encoding: "utf8"
  })
)
const baseline = await import(pathToFileURL(join(baselineDir, "sitemap.ts")).href)
const current = await import("../src/lib/server/sitemap.ts")
rmSync(baselineDir, { recursive: true, force: true })

const entries = Array.from({ length: 1000 }, (_, index) => ({
  slug: `scp-${index}-long-ish-title${index % 97 === 0 ? "&amp" : ""}`,
  last_modified: "2026-07-22T14:03:10+00:00"
}))
const oracleCases: [string, typeof entries][] = [
  ["https://scp-wiki.example", entries],
  [
    "https://example&<>\"'",
    [
      { slug: "a&b'c", last_modified: "2026-07-22T14:03:10+00:00" },
      { slug: "unicode-é-中", last_modified: "2026-05-22T00:00:00+00:00" }
    ]
  ]
]
for (const [origin, oracleEntries] of oracleCases) {
  assert.equal(
    current.buildSitemapUrlsetXml(origin, oracleEntries),
    baseline.buildSitemapUrlsetXml(origin, oracleEntries)
  )
}
assert.equal(
  current.buildSitemapIndexXml("https://example&<>\"'", 7),
  baseline.buildSitemapIndexXml("https://example&<>\"'", 7)
)

const measureBatch = (implementation: typeof baseline, batchSize: number) => {
  let sink = 0
  const wallStart = performance.now()
  const cpuStart = process.cpuUsage()
  for (let iteration = 0; iteration < batchSize; iteration += 1) {
    sink += implementation.buildSitemapUrlsetXml(
      "https://scp-wiki.example",
      entries
    ).length
  }
  const elapsedCpu = process.cpuUsage(cpuStart)
  assert.ok(sink > 0)
  return {
    wallMicroseconds: ((performance.now() - wallStart) * 1000) / batchSize,
    cpuMicroseconds: (elapsedCpu.user + elapsedCpu.system) / batchSize
  }
}
const median = (values: number[]) =>
  [...values].sort((a, b) => a - b)[Math.floor(values.length / 2)]

for (let warm = 0; warm < 20; warm += 1) {
  baseline.buildSitemapUrlsetXml("https://scp-wiki.example", entries)
  current.buildSitemapUrlsetXml("https://scp-wiki.example", entries)
}
const batchSize = 10
const baselineWall: number[] = []
const baselineCpu: number[] = []
const currentWall: number[] = []
const currentCpu: number[] = []
const wallRatios: number[] = []
const cpuRatios: number[] = []
for (let sample = 0; sample < 35; sample += 1) {
  const measurements =
    sample % 2 === 0
      ? {
          baseline: measureBatch(baseline, batchSize),
          current: measureBatch(current, batchSize)
        }
      : {
          current: measureBatch(current, batchSize),
          baseline: measureBatch(baseline, batchSize)
        }
  baselineWall.push(measurements.baseline.wallMicroseconds)
  baselineCpu.push(measurements.baseline.cpuMicroseconds)
  currentWall.push(measurements.current.wallMicroseconds)
  currentCpu.push(measurements.current.cpuMicroseconds)
  wallRatios.push(
    measurements.current.wallMicroseconds / measurements.baseline.wallMicroseconds
  )
  cpuRatios.push(
    measurements.current.cpuMicroseconds / measurements.baseline.cpuMicroseconds
  )
}

console.log(
  JSON.stringify(
    {
      oracle: "identical",
      baseline: {
        wallMicroseconds: Number(median(baselineWall).toFixed(2)),
        cpuMicroseconds: Number(median(baselineCpu).toFixed(2))
      },
      current: {
        wallMicroseconds: Number(median(currentWall).toFixed(2)),
        cpuMicroseconds: Number(median(currentCpu).toFixed(2))
      },
      pairedWallChangePercent: Number(((median(wallRatios) - 1) * 100).toFixed(1)),
      pairedCpuChangePercent: Number(((median(cpuRatios) - 1) * 100).toFixed(1))
    },
    null,
    2
  )
)
