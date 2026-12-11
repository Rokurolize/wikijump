import { spawn } from "node:child_process"
import { existsSync, mkdtempSync, rmSync } from "node:fs"
import { availableParallelism, homedir, tmpdir } from "node:os"
import path from "node:path"
import { pathToFileURL } from "node:url"
import { loadManifest, readPathInput, selectFormalChecks } from "./select-checks.mjs"

const DEFAULT_TLA_VERSION = "1.7.4"

function defaultConcurrency() {
  return Math.max(1, Math.min(4, availableParallelism()))
}

function parsePositiveInt(value, label) {
  const parsed = Number.parseInt(String(value), 10)
  if (!Number.isInteger(parsed) || parsed < 1 || String(parsed) !== String(value).trim()) {
    throw new Error(`${label} must be a positive integer`)
  }
  return parsed
}

function parseArguments(argv) {
  const options = { pathsFile: "", printSelection: false, jobs: undefined }
  for (let index = 0; index < argv.length; index += 1) {
    if (argv[index] === "--paths-file") options.pathsFile = argv[++index]
    else if (argv[index] === "--print-selection") options.printSelection = true
    else if (argv[index] === "--jobs") options.jobs = parsePositiveInt(argv[++index], "--jobs")
    else throw new Error(`unknown argument: ${argv[index]}`)
  }
  if (!options.pathsFile) throw new Error("--paths-file is required")
  return options
}

function resolveConcurrency(jobs) {
  if (jobs !== undefined) return jobs
  const envValue = process.env.WIKIJUMP_FORMAL_JOBS
  if (envValue && envValue.trim() !== "") return parsePositiveInt(envValue, "WIKIJUMP_FORMAL_JOBS")
  return defaultConcurrency()
}

function formatJavaToolOptions(existing, taskTmpDir) {
  const prop = /\s/.test(taskTmpDir)
    ? `"-Djava.io.tmpdir=${taskTmpDir}"`
    : `-Djava.io.tmpdir=${taskTmpDir}`
  return existing && existing.trim() !== "" ? `${existing.trim()} ${prop}` : prop
}

function runCommand(script, args, cwd, env = process.env) {
  const baseTmpDir = env.TMPDIR && env.TMPDIR.trim() !== "" ? env.TMPDIR : tmpdir()
  const taskTmpDir = mkdtempSync(path.join(baseTmpDir, "wikijump-formal-"))
  const taskEnv = {
    ...env,
    TMPDIR: taskTmpDir,
    JAVA_TOOL_OPTIONS: formatJavaToolOptions(env.JAVA_TOOL_OPTIONS, taskTmpDir),
  }
  const cleanup = () => {
    rmSync(taskTmpDir, { recursive: true, force: true })
  }
  return new Promise((resolve) => {
    let settled = false
    const finish = (result) => {
      if (settled) return
      settled = true
      cleanup()
      resolve(result)
    }
    const child = spawn("bash", [script, ...args], {
      cwd,
      env: taskEnv,
      stdio: ["ignore", "pipe", "pipe"],
    })
    const chunks = []
    child.stdout.on("data", (chunk) => chunks.push({ stream: "stdout", chunk }))
    child.stderr.on("data", (chunk) => chunks.push({ stream: "stderr", chunk }))
    child.on("error", (error) => {
      chunks.push({ stream: "stderr", chunk: Buffer.from(`${error.message}\n`) })
      finish({ status: 1, signal: null, chunks })
    })
    child.on("close", (status, signal) => {
      finish({ status, signal, chunks })
    })
  })
}

export async function runTasks(
  tasks,
  {
    cwd = process.cwd(),
    concurrency = defaultConcurrency(),
    env = process.env,
    warmFirst = false,
    stdout = process.stdout,
    stderr = process.stderr,
  } = {},
) {
  if (tasks.length === 0) return { results: [], failures: [] }
  const results = new Array(tasks.length)
  let nextToEmit = 0

  const flushReady = () => {
    while (nextToEmit < tasks.length && results[nextToEmit] !== undefined) {
      const task = tasks[nextToEmit]
      const result = results[nextToEmit]
      stdout.write(`=== ${task.label}\n`)
      for (const { stream, chunk } of result.chunks) {
        if (stream === "stdout") stdout.write(chunk)
        else stderr.write(chunk)
      }
      nextToEmit += 1
    }
  }

  let nextIndex = 0
  if (warmFirst && tasks.length > 1 && concurrency > 1) {
    results[0] = await runCommand(tasks[0].script, tasks[0].args, cwd, env)
    flushReady()
    nextIndex = 1
  }

  const workerCount = Math.min(Math.max(1, concurrency), tasks.length - nextIndex)
  const worker = async () => {
    while (true) {
      const index = nextIndex
      if (index >= tasks.length) return
      nextIndex += 1
      const task = tasks[index]
      results[index] = await runCommand(task.script, task.args, cwd, env)
      flushReady()
    }
  }

  await Promise.all(Array.from({ length: workerCount }, () => worker()))
  flushReady()

  const failures = []
  for (let index = 0; index < tasks.length; index += 1) {
    const result = results[index]
    if (result.status !== 0) {
      failures.push(`${tasks[index].failureName} (${result.status ?? result.signal})`)
    }
  }
  return { results, failures }
}

export async function runSelected(options, cwd = process.cwd()) {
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
  const tasks = [
    ...selection.checks.map((id) => ({
      label: `formal check: ${id}`,
      failureName: id,
      script: byId.get(id).script,
      args: [],
    })),
    ...selection.mutations.map((id) => ({
      label: `formal mutations: ${id}`,
      failureName: `${id} mutations`,
      script: byId.get(id).script,
      args: ["mutations"],
    })),
  ]

  const concurrency = resolveConcurrency(options.jobs)
  const jarPath = process.env.TLA2TOOLS_JAR || path.join(homedir(), ".cache", "tlaplus", DEFAULT_TLA_VERSION, "tla2tools.jar")
  const { failures } = await runTasks(tasks, {
    cwd,
    concurrency,
    warmFirst: !existsSync(jarPath),
  })
  if (failures.length > 0) {
    console.error(`formal checks failed: ${failures.join(", ")}`)
    return 1
  }
  console.log("formal checks: ok")
  return 0
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    process.exitCode = await runSelected(parseArguments(process.argv.slice(2)))
  } catch (error) {
    console.error(`formal checks: ${error.message}`)
    process.exitCode = 2
  }
}
