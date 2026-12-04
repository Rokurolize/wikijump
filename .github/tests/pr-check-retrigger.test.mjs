import assert from "node:assert/strict"
import {mkdtempSync, readFileSync, readdirSync} from "node:fs"
import os from "node:os"
import path from "node:path"
import test from "node:test"
import {fileURLToPath} from "node:url"

import {
  DEFAULT_WAIT_SECONDS,
  hasActionsSuite,
  parseArgs,
  retriggerPrChecks,
  stateKey
} from "../../scripts/retrigger-pr-checks.mjs"

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..")
const read = (file) => readFileSync(path.join(root, file), "utf8")
const sha = "0123456789abcdef0123456789abcdef01234567"
const actionsSuite = {id: 1, head_sha: sha, app: {slug: "github-actions"}}
const codecovSuite = {id: 2, head_sha: sha, app: {slug: "codecov"}}

const baseOptions = (stateDir, extra = {}) => ({
  repo: "octo/wiki",
  prNumber: 7,
  waitSeconds: 2,
  postWaitSeconds: 2,
  pollSeconds: 1,
  stateDir,
  ...extra
})

function harness({suites = [], pr = {}, user = "octocat", failOn = null, advanceAfterFirstCheck = false} = {}) {
  const calls = []
  let clock = 0
  const pullRequest = {
    state: "open",
    user: {login: "octocat"},
    head: {sha},
    ...pr
  }
  const gh = async (args) => {
    calls.push([...args])
    if (failOn && args.slice(0, 2).join(" ") === failOn) {
      const error = new Error(`${failOn} failed`)
      error.stderr = `${failOn} failed`
      throw error
    }
    if (args[0] === "api" && args[1] === "user") return JSON.stringify({login: user})
    if (args[0] === "api" && args[1] === "repos/octo/wiki/pulls/7") return JSON.stringify(pullRequest)
    if (args[0] === "api" && args[1] === `repos/octo/wiki/commits/${sha}/check-suites`) {
      const next = suites.length > 1 ? suites.shift() : suites[0] ?? []
      if (advanceAfterFirstCheck) pullRequest.head = {sha: "ffffffffffffffffffffffffffffffffffffffff"}
      return JSON.stringify({total_count: next.length, check_suites: next})
    }
    if (args[0] === "pr") return ""
    throw new Error(`unexpected gh call: ${args.join(" ")}`)
  }
  return {
    calls,
    io: {
      gh,
      sleep: async (milliseconds) => {
        clock += milliseconds
      },
      now: () => clock
    }
  }
}

const mutationCalls = (calls) => calls.filter((args) => args[0] === "pr").map((args) => args.slice(0, 2).join(" "))

test("arguments are explicit and bounded", () => {
  const options = parseArgs(["--repo", "octo/wiki", "--pr", "7"])
  assert.equal(options.repo, "octo/wiki")
  assert.equal(options.prNumber, 7)
  assert.equal(options.waitSeconds, DEFAULT_WAIT_SECONDS)
  assert.equal(parseArgs(["--repo", "octo/wiki", "--pr", "7", "--wait-seconds", "1"]).waitSeconds, 1)
  for (const argv of [
    ["--pr", "7"],
    ["--repo", "octo/wiki"],
    ["--repo", "octo/wiki", "--pr", "7", "--wait-seconds", "0"],
    ["--repo", "octo/wiki", "--pr", "7", "--wait-seconds", "901"],
    ["--repo", "octo/wiki", "--pr", "7", "--unknown"]
  ]) assert.throws(() => parseArgs(argv), /./u)
})

test("state keys and suite detection use exact repository, PR, and head identity", () => {
  assert.equal(stateKey({repo: "octo/wiki", prNumber: 7, headSha: sha}), `octo--wiki-pr-7-${sha}`)
  assert.equal(hasActionsSuite({check_suites: [codecovSuite]}), false)
  assert.equal(hasActionsSuite({check_suites: [codecovSuite, actionsSuite]}), true)
})

test("an existing GitHub Actions suite causes no mutation", async () => {
  const stateDir = mkdtempSync(path.join(os.tmpdir(), "pr-retrigger-"))
  const {calls, io} = harness({suites: [[codecovSuite, actionsSuite]]})
  const outcome = await retriggerPrChecks(baseOptions(stateDir), io)
  assert.equal(outcome.exitCode, 0)
  assert.equal(outcome.outcome, "suite-present")
  assert.deepEqual(mutationCalls(calls), [])
  assert.equal(readdirSync(stateDir).length, 0)
})

test("a missing suite produces exactly one close/reopen pair", async () => {
  const stateDir = mkdtempSync(path.join(os.tmpdir(), "pr-retrigger-"))
  const {calls, io} = harness({suites: [[], [], [], [actionsSuite]]})
  const outcome = await retriggerPrChecks(baseOptions(stateDir), io)
  assert.equal(outcome.exitCode, 0)
  assert.equal(outcome.outcome, "retriggered-suite-present")
  assert.deepEqual(mutationCalls(calls), ["pr close", "pr reopen"])
  assert.equal(calls.filter((args) => args.includes("cancel")).length, 0)
  const marker = JSON.parse(readFileSync(path.join(outcome.markerDir, "state.json"), "utf8"))
  assert.equal(marker.phase, "suite-present")
  assert.equal(marker.headSha, sha)
})

test("a head change during the bounded wait prevents mutation", async () => {
  const stateDir = mkdtempSync(path.join(os.tmpdir(), "pr-retrigger-"))
  const {calls, io} = harness({suites: [[]], advanceAfterFirstCheck: true})
  const outcome = await retriggerPrChecks(baseOptions(stateDir), io)
  assert.equal(outcome.exitCode, 2)
  assert.equal(outcome.outcome, "head-changed")
  assert.deepEqual(mutationCalls(calls), [])
  assert.equal(readdirSync(stateDir).length, 0)
})

test("the same head cannot consume a second retrigger", async () => {
  const stateDir = mkdtempSync(path.join(os.tmpdir(), "pr-retrigger-"))
  const first = harness({suites: [[]]})
  const stalled = await retriggerPrChecks(baseOptions(stateDir), first.io)
  assert.equal(stalled.outcome, "stalled-after-retrigger")
  assert.deepEqual(mutationCalls(first.calls), ["pr close", "pr reopen"])

  const second = harness({suites: [[]]})
  const refused = await retriggerPrChecks(baseOptions(stateDir), second.io)
  assert.equal(refused.exitCode, 2)
  assert.equal(refused.outcome, "already-retriggered")
  assert.deepEqual(mutationCalls(second.calls), [])
  assert.match(refused.message, /escalating instead of close\/reopening again/u)
})

test("other authors are refused by default before polling or mutation", async () => {
  const stateDir = mkdtempSync(path.join(os.tmpdir(), "pr-retrigger-"))
  const {calls, io} = harness({pr: {user: {login: "somebody-else"}}, suites: [[actionsSuite]]})
  const outcome = await retriggerPrChecks(baseOptions(stateDir), io)
  assert.equal(outcome.exitCode, 2)
  assert.equal(outcome.outcome, "other-author")
  assert.deepEqual(mutationCalls(calls), [])
  assert.equal(calls.some((args) => args[1]?.includes("/check-suites")), false)
})

test("a mutation failure is conservative and consumes the single attempt", async () => {
  const stateDir = mkdtempSync(path.join(os.tmpdir(), "pr-retrigger-"))
  const first = harness({suites: [[]], failOn: "pr close"})
  const failed = await retriggerPrChecks(baseOptions(stateDir), first.io)
  assert.equal(failed.outcome, "retrigger-error")
  assert.deepEqual(mutationCalls(first.calls), ["pr close"])

  const second = harness({suites: [[]]})
  const refused = await retriggerPrChecks(baseOptions(stateDir), second.io)
  assert.equal(refused.outcome, "already-retriggered")
  assert.deepEqual(mutationCalls(second.calls), [])
})

test("workflow concurrency is PR-scoped cancellation and the documentation names the controlled path", () => {
  const workflow = read(".github/workflows/pr-checks.yml")
  const concurrency = workflow.slice(workflow.indexOf("concurrency:"), workflow.indexOf("\njobs:"))
  assert.match(concurrency, /group: pr-checks-\$\{\{ github\.event\.pull_request\.number \}\}/u)
  assert.match(concurrency, /cancel-in-progress: true/u)
  assert.doesNotMatch(concurrency, /head\.sha/u)
  assert.match(concurrency, /Do not cancel superseded runs by hand/u)
  assert.match(concurrency, /scripts\/retrigger-pr-checks\.mjs/u)

  const readme = read(".github/workflows/README.md")
  assert.match(readme, /scripts\/retrigger-pr-checks\.mjs --repo Rokurolize\/wikijump --pr/u)
  assert.match(readme, /at most once for that exact head/u)
  assert.match(readme, /never cancels runs/u)

  const script = read("scripts/retrigger-pr-checks.mjs")
  assert.doesNotMatch(script, /gh\s+run\s+cancel|actions\/runs\/[^`'\s]+\/cancel/u)
  assert.match(script, /pr", "close/u)
  assert.match(script, /pr", "reopen/u)
})
