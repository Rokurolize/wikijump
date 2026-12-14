import { spawn } from "node:child_process"
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { run } from "node:test"
import { fileURLToPath } from "node:url"

import { closeSharedTestViteServer } from "./vite-test-server.ts"

interface Counts {
  tests: number
  suites: number
  passed: number
  failed: number
  cancelled: number
  skipped: number
  todo: number
}

interface FailureReport {
  file: string
  name: string
  error: string
}

interface WorkerResult {
  counts: Counts
  failures: FailureReport[]
}

const emptyCounts = (): Counts => ({
  tests: 0,
  suites: 0,
  passed: 0,
  failed: 0,
  cancelled: 0,
  skipped: 0,
  todo: 0
})

const addCounts = (target: Counts, delta: Partial<Counts>) => {
  target.tests += delta.tests ?? 0
  target.suites += delta.suites ?? 0
  target.passed += delta.passed ?? 0
  target.failed += delta.failed ?? 0
  target.cancelled += delta.cancelled ?? 0
  target.skipped += delta.skipped ?? 0
  target.todo += delta.todo ?? 0
}

const formatError = (error: unknown): string => {
  if (error instanceof Error) {
    const cause =
      "cause" in error && error.cause ? `\nCause: ${formatError(error.cause)}` : ""
    return `${error.stack ?? error.message}${cause}`
  }
  return String(error)
}

const runWorker = async () => {
  const filesPath = process.env.FRAMERAIL_WORKER_FILES_PATH
  const resultPath = process.env.FRAMERAIL_WORKER_RESULT_PATH
  if (!filesPath || !resultPath) {
    throw new Error("Missing FRAMERAIL_WORKER_FILES_PATH or FRAMERAIL_WORKER_RESULT_PATH")
  }
  const files = JSON.parse(await readFile(filesPath, "utf8")) as string[]

  const counts = emptyCounts()
  const failures: FailureReport[] = []

  for (const file of files) {
    const stream = run({ files: [file], isolation: "none" })
    for await (const event of stream) {
      if (event.type === "test:fail") {
        const isLeafFailure = event.data.details?.error?.failureType !== "subtestsFailed"
        if (isLeafFailure) {
          failures.push({
            file,
            name: event.data.name,
            error: formatError(event.data.details?.error)
          })
        }
      } else if (event.type === "test:summary") {
        if (event.data.file === undefined) {
          addCounts(counts, event.data.counts)
        }
      }
    }
    await new Promise<void>((resolve) => setImmediate(resolve))
  }

  await closeSharedTestViteServer()

  const result: WorkerResult = { counts, failures }
  await writeFile(resultPath, JSON.stringify(result), "utf8")
  process.exit(counts.failed > 0 || failures.length > 0 ? 1 : 0)
}

const usesSharedViteServer = async (file: string): Promise<boolean> => {
  try {
    const source = await readFile(file, "utf8")
    return (
      source.includes("vite-test-server") || source.includes("page-action-test-harness")
    )
  } catch {
    return false
  }
}

const runCoordinator = async (args: string[]) => {
  let concurrency = Number.parseInt(process.env.FRAMERAIL_TEST_CONCURRENCY ?? "8", 10)
  const files: string[] = []

  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i]
    if (arg.startsWith("--concurrency=")) {
      concurrency = Number.parseInt(arg.slice("--concurrency=".length), 10)
    } else if (arg.startsWith("--test-concurrency=")) {
      concurrency = Number.parseInt(arg.slice("--test-concurrency=".length), 10)
    } else if ((arg === "--concurrency" || arg === "--test-concurrency") && args[i + 1]) {
      concurrency = Number.parseInt(args[i + 1], 10)
      i += 1
    } else {
      files.push(arg)
    }
  }

  if (!Number.isFinite(concurrency) || concurrency < 1) {
    concurrency = 8
  }

  const start = performance.now()
  const viteFiles: string[] = []
  const plainFiles: string[] = []

  const classified = await Promise.all(
    files.map(async (file) => ({ file, vite: await usesSharedViteServer(file) }))
  )
  for (const entry of classified) {
    if (entry.vite) viteFiles.push(entry.file)
    else plainFiles.push(entry.file)
  }

  const scriptPath = fileURLToPath(import.meta.url)
  const totalCounts = emptyCounts()
  const allFailures: FailureReport[] = []
  let workerFailure = false
  const workDir =
    viteFiles.length > 0
      ? await mkdtemp(join(tmpdir(), "wikijump-framerail-unit-runner-"))
      : null

  const runPlainFiles = async () => {
    if (plainFiles.length === 0) return
    // One shared process, run sequentially: interleaving files in one
    // process races on shared singletons plain tests stub (e.g. the
    // Deepwell client's request method).
    const stream = run({
      files: plainFiles,
      isolation: "none",
      concurrency: 1
    })
    for await (const event of stream) {
      if (event.type === "test:fail") {
        const isLeafFailure = event.data.details?.error?.failureType !== "subtestsFailed"
        if (isLeafFailure) {
          allFailures.push({
            file: event.data.file ?? "(unknown)",
            name: event.data.name,
            error: formatError(event.data.details?.error)
          })
        }
      } else if (event.type === "test:summary") {
        if (event.data.file === undefined) {
          addCounts(totalCounts, event.data.counts)
        }
      }
    }
  }

  const runViteFiles = async () => {
    if (viteFiles.length === 0 || !workDir) return
    const workerCount = Math.max(1, Math.min(concurrency, viteFiles.length))
    const buckets: string[][] = Array.from({ length: workerCount }, () => [])
    viteFiles.forEach((file, index) => {
      buckets[index % workerCount].push(file)
    })

    await Promise.all(
      buckets
        .filter((bucket) => bucket.length > 0)
        .map(async (bucket, workerIndex) => {
          const filesPath = join(workDir, `worker-${workerIndex}-files.json`)
          const resultPath = join(workDir, `worker-${workerIndex}-result.json`)
          await writeFile(filesPath, JSON.stringify(bucket), "utf8")

          await new Promise<void>((resolve) => {
            const child = spawn(process.execPath, [scriptPath, "--worker"], {
              stdio: ["ignore", "pipe", "pipe"],
              env: {
                ...process.env,
                FRAMERAIL_SHARED_VITE_SERVER: "1",
                FRAMERAIL_WORKER_FILES_PATH: filesPath,
                FRAMERAIL_WORKER_RESULT_PATH: resultPath
              }
            })

            let stdoutOutput = ""
            let stderrOutput = ""

            child.stdout?.on("data", (chunk: Buffer) => {
              stdoutOutput += chunk.toString("utf8")
            })
            child.stderr?.on("data", (chunk: Buffer) => {
              stderrOutput += chunk.toString("utf8")
            })

            const childPid = child.pid
            child.on("exit", async (code, signal) => {
              if (childPid) {
                await Promise.all([
                  rm(join(tmpdir(), `wikijump-framerail-vite-test-${childPid}`), {
                    recursive: true,
                    force: true
                  }),
                  rm(join(tmpdir(), `wikijump-framerail-svelte-kit-test-${childPid}`), {
                    recursive: true,
                    force: true
                  })
                ])
              }
              let receivedResult = false
              try {
                const raw = await readFile(resultPath, "utf8")
                const result = JSON.parse(raw) as WorkerResult
                receivedResult = true
                addCounts(totalCounts, result.counts)
                allFailures.push(...result.failures)
              } catch {
                // Handled below via !receivedResult.
              }

              if (code !== 0 || signal !== null || !receivedResult) {
                workerFailure = true
                if (!receivedResult) {
                  allFailures.push({
                    file: bucket.join(", "),
                    name: `worker exited abnormally (code=${code}, signal=${signal})`,
                    error:
                      stderrOutput.trim() ||
                      stdoutOutput.trim() ||
                      "No worker result received"
                  })
                }
              }
              resolve()
            })
          })
        })
    )
  }

  try {
    await Promise.all([runPlainFiles(), runViteFiles()])
  } finally {
    if (workDir) await rm(workDir, { recursive: true, force: true })
  }

  const durationMs = performance.now() - start

  for (const failure of allFailures) {
    process.stderr.write(`\n✖ ${failure.file} :: ${failure.name}\n${failure.error}\n`)
  }

  process.stdout.write(
    [
      `ℹ tests ${totalCounts.tests}`,
      `ℹ suites ${totalCounts.suites}`,
      `ℹ pass ${totalCounts.passed}`,
      `ℹ fail ${totalCounts.failed}`,
      `ℹ cancelled ${totalCounts.cancelled}`,
      `ℹ skipped ${totalCounts.skipped}`,
      `ℹ todo ${totalCounts.todo}`,
      `ℹ duration_ms ${durationMs.toFixed(6)}`,
      ""
    ].join("\n")
  )

  process.exit(workerFailure || totalCounts.failed > 0 || allFailures.length > 0 ? 1 : 0)
}

const args = process.argv.slice(2)
const main = args.includes("--worker") ? runWorker() : runCoordinator(args)
main.catch((error: unknown) => {
  process.stderr.write(`${formatError(error)}\n`)
  process.exit(1)
})
