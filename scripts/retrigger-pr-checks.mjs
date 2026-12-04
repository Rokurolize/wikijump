import {execFile} from "node:child_process"
import {existsSync, mkdirSync, readFileSync, writeFileSync} from "node:fs"
import os from "node:os"
import path from "node:path"
import {pathToFileURL} from "node:url"
import {promisify} from "node:util"

const execFileAsync = promisify(execFile)

export const DEFAULT_WAIT_SECONDS = 180
export const MAX_WAIT_SECONDS = 900
export const DEFAULT_POLL_SECONDS = 15

const usage = `Usage: node scripts/retrigger-pr-checks.mjs --repo OWNER/REPO --pr NUMBER [options]

Options:
  --wait-seconds N       initial missing-suite wait, 1..${MAX_WAIT_SECONDS} (default ${DEFAULT_WAIT_SECONDS})
  --post-wait-seconds N  post-retrigger wait, 1..${MAX_WAIT_SECONDS} (default ${DEFAULT_WAIT_SECONDS})
  --poll-seconds N       polling interval, 1..60 (default ${DEFAULT_POLL_SECONDS})
  --state-dir PATH       retrigger marker root (default XDG state)
  --allow-other-author   permit a pull request not authored by the gh user
`

export function parseArgs(argv) {
  const options = {
    waitSeconds: DEFAULT_WAIT_SECONDS,
    postWaitSeconds: DEFAULT_WAIT_SECONDS,
    pollSeconds: DEFAULT_POLL_SECONDS,
    allowOtherAuthor: false
  }
  const numberOption = (name, value, minimum, maximum) => {
    if (!/^[1-9][0-9]*$/u.test(value)) throw new Error(`${name} must be a positive integer`)
    const parsed = Number(value)
    if (parsed < minimum || parsed > maximum) throw new Error(`${name} must be in ${minimum}..${maximum}`)
    return parsed
  }
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index]
    const takeValue = () => {
      index += 1
      if (index >= argv.length) throw new Error(`${arg} needs a value`)
      return argv[index]
    }
    if (arg === "--help") options.help = true
    else if (arg === "--repo") options.repo = takeValue()
    else if (arg === "--pr") options.prNumber = numberOption("--pr", takeValue(), 1, 999999)
    else if (arg === "--wait-seconds") options.waitSeconds = numberOption("--wait-seconds", takeValue(), 1, MAX_WAIT_SECONDS)
    else if (arg === "--post-wait-seconds") options.postWaitSeconds = numberOption("--post-wait-seconds", takeValue(), 1, MAX_WAIT_SECONDS)
    else if (arg === "--poll-seconds") options.pollSeconds = numberOption("--poll-seconds", takeValue(), 1, 60)
    else if (arg === "--state-dir") options.stateDir = takeValue()
    else if (arg === "--allow-other-author") options.allowOtherAuthor = true
    else throw new Error(`unknown option: ${arg}`)
  }
  if (options.help) return options
  if (!/^[\w.-]+\/[\w.-]+$/u.test(options.repo ?? "")) throw new Error("--repo must be OWNER/REPO")
  if (!options.prNumber) throw new Error("--pr is required")
  return options
}

export function defaultStateDir(env = process.env, home = os.homedir()) {
  return path.join(env.XDG_STATE_HOME || path.join(home, ".local", "state"), "wikijump", "pr-check-retrigger")
}

export function stateKey({repo, prNumber, headSha}) {
  return `${repo.replace("/", "--")}-pr-${prNumber}-${headSha}`
}

export function hasActionsSuite(payload) {
  return (payload.check_suites ?? []).some((suite) => suite.app?.slug === "github-actions")
}

async function ghStdout(args) {
  const {stdout} = await execFileAsync("gh", args, {encoding: "utf8", maxBuffer: 16 * 1024 * 1024, timeout: 30000})
  return stdout
}

async function ghJson(gh, args) {
  return JSON.parse(await gh(args))
}

function errorText(error) {
  return String(error.stderr || error.message || error).trim().split("\n").slice(0, 3).join(" ")
}

function writeMarker(markerDir, record) {
  let prior = {}
  const file = path.join(markerDir, "state.json")
  if (existsSync(file)) prior = JSON.parse(readFileSync(file, "utf8"))
  writeFileSync(file, `${JSON.stringify({...prior, ...record}, null, 2)}\n`)
}

function claimMarker(stateDir, key, record) {
  mkdirSync(stateDir, {recursive: true})
  const markerDir = path.join(stateDir, key)
  try {
    mkdirSync(markerDir)
  } catch (error) {
    if (error.code === "EEXIST") return {claimed: false, markerDir}
    throw error
  }
  writeMarker(markerDir, record)
  return {claimed: true, markerDir}
}

export async function waitForActionsSuite({repo, headSha, waitSeconds, pollSeconds, gh, sleep, now}) {
  const deadline = now() + waitSeconds * 1000
  for (;;) {
    const payload = await ghJson(gh, ["api", `repos/${repo}/commits/${headSha}/check-suites`])
    if (hasActionsSuite(payload)) return {found: true, payload}
    const remaining = deadline - now()
    if (remaining <= 0) return {found: false, payload}
    await sleep(Math.min(pollSeconds * 1000, remaining))
  }
}

const result = (outcome, exitCode, message, extra = {}) => ({outcome, exitCode, message, ...extra})

export async function retriggerPrChecks(options, io = {}) {
  const gh = io.gh ?? ghStdout
  const sleep = io.sleep ?? ((milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds)))
  const now = io.now ?? (() => Date.now())
  const stateDir = options.stateDir ?? defaultStateDir()
  const {repo, prNumber} = options

  const [pr, viewer] = await Promise.all([
    ghJson(gh, ["api", `repos/${repo}/pulls/${prNumber}`]),
    ghJson(gh, ["api", "user"])
  ])
  if (pr.state !== "open") return result("not-open", 2, `PR #${prNumber} is ${pr.state}; no retrigger was issued`)
  const headSha = pr.head?.sha
  if (!/^[0-9a-f]{40}$/u.test(headSha ?? "")) return result("invalid-head", 2, `PR #${prNumber} does not expose a valid head SHA; no retrigger was issued`)
  if (!options.allowOtherAuthor && pr.user?.login !== viewer.login) {
    return result("other-author", 2, `PR #${prNumber} is authored by ${pr.user?.login ?? "unknown"}, not ${viewer.login}; use --allow-other-author only after verifying ownership`)
  }

  const key = stateKey({repo, prNumber, headSha})
  const markerDir = path.join(stateDir, key)
  if (existsSync(markerDir)) {
    return result("already-retriggered", 2, `the controlled retrigger for PR #${prNumber} head ${headSha} was already consumed; escalating instead of close/reopening again`, {markerDir})
  }

  const initial = await waitForActionsSuite({repo, headSha, waitSeconds: options.waitSeconds, pollSeconds: options.pollSeconds, gh, sleep, now})
  if (initial.found) return result("suite-present", 0, `PR #${prNumber} head ${headSha} already has a GitHub Actions check suite; no retrigger was issued`)

  const beforeMutation = await ghJson(gh, ["api", `repos/${repo}/pulls/${prNumber}`])
  if (beforeMutation.state !== "open") return result("not-open", 2, `PR #${prNumber} became ${beforeMutation.state} before the retrigger; no retrigger was issued`)
  if (beforeMutation.head?.sha !== headSha) {
    return result("head-changed", 2, `PR #${prNumber} advanced from ${headSha} to ${beforeMutation.head?.sha ?? "an unknown head"} during the bounded wait; no retrigger was issued for the old head`)
  }

  const claim = claimMarker(stateDir, key, {repo, prNumber, headSha, phase: "claimed", claimedAt: new Date(now()).toISOString()})
  if (!claim.claimed) {
    return result("already-retriggered", 2, `the controlled retrigger for PR #${prNumber} head ${headSha} was already consumed; escalating instead of close/reopening again`, {markerDir: claim.markerDir})
  }

  let phase = "close"
  try {
    await gh(["pr", "close", String(prNumber), "--repo", repo])
    phase = "reopen"
    writeMarker(claim.markerDir, {phase: "closed", closedAt: new Date(now()).toISOString()})
    await gh(["pr", "reopen", String(prNumber), "--repo", repo])
  } catch (error) {
    const detail = errorText(error)
    writeMarker(claim.markerDir, {phase: `${phase}-failed`, error: detail, failedAt: new Date(now()).toISOString()})
    return result("retrigger-error", 2, `the single controlled retrigger failed during ${phase}: ${detail}; inspect and repair the PR state manually instead of retrying in a loop`, {markerDir: claim.markerDir})
  }

  writeMarker(claim.markerDir, {phase: "retriggered", retriggeredAt: new Date(now()).toISOString()})
  const after = await waitForActionsSuite({repo, headSha, waitSeconds: options.postWaitSeconds, pollSeconds: options.pollSeconds, gh, sleep, now})
  if (after.found) {
    writeMarker(claim.markerDir, {phase: "suite-present", suiteSeenAt: new Date(now()).toISOString()})
    return result("retriggered-suite-present", 0, `issued one close/reopen retrigger for PR #${prNumber} head ${headSha}; a GitHub Actions check suite is now present`, {markerDir: claim.markerDir})
  }

  writeMarker(claim.markerDir, {phase: "stalled-after-retrigger", stalledAt: new Date(now()).toISOString()})
  return result("stalled-after-retrigger", 2, `issued one close/reopen retrigger for PR #${prNumber} head ${headSha}, but no GitHub Actions check suite appeared within ${options.postWaitSeconds} seconds; escalating instead of retriggering again`, {markerDir: claim.markerDir})
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    const options = parseArgs(process.argv.slice(2))
    if (options.help) {
      process.stdout.write(usage)
    } else {
      const outcome = await retriggerPrChecks(options)
      const output = outcome.exitCode === 0 ? process.stdout : process.stderr
      output.write(`${outcome.message}\n`)
      process.exitCode = outcome.exitCode
    }
  } catch (error) {
    process.stderr.write(`${error.message || error}\n${usage}`)
    process.exitCode = 64
  }
}
