import assert from "node:assert/strict"
import {readFileSync} from "node:fs"
import path from "node:path"
import test from "node:test"
import {fileURLToPath} from "node:url"

import {evaluateShellCommand} from "../../scripts/check-agent-shell-command.mjs"
import {loadIssuePolicy, validateIssuePolicy} from "../../scripts/check-issue-policy.mjs"

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..")

test("the issue policy is schema-valid and owns the canonical workflow facts", () => {
  const policy = loadIssuePolicy()
  assert.deepEqual(validateIssuePolicy(policy), [])
  assert.equal(policy.repository.fork, "Rokurolize/wikijump")
  assert.equal(policy.repository.upstreamReference, "scpwiki/wikijump")
  assert.equal(policy.pullRequests.externalTriage, false)
  assert.deepEqual(policy.triageRoles.map((entry) => entry.role), [
    "needs-triage",
    "needs-info",
    "ready-for-agent",
    "ready-for-human",
    "wontfix"
  ])
  assert.deepEqual(policy.wayfinding.ticketLabels, [
    "wayfinder:research",
    "wayfinder:prototype",
    "wayfinder:grilling",
    "wayfinder:task"
  ])
})

test("the issue policy validator rejects workflow drift", () => {
  const policy = loadIssuePolicy()
  for (const mutate of [
    (draft) => { draft.repository.fork = "scpwiki/wikijump" },
    (draft) => { draft.pullRequests.externalTriage = true },
    (draft) => { draft.shellPolicy.maximumUnbatchedViews = 2 },
    (draft) => { draft.triageRoles[2].label = "afk-ready" },
    (draft) => { draft.wayfinding.dependency = "task-list-only" }
  ]) {
    const draft = structuredClone(policy)
    mutate(draft)
    assert.notDeepEqual(validateIssuePolicy(draft), [])
  }
})

test("the shell policy requires explicit fork targeting for issue and PR commands", () => {
  for (const command of [
    "gh issue view 42",
    "gh pr view 42 --comments",
    "gh issue list --state open",
    "gh pr create --title x --body y"
  ]) {
    const verdict = evaluateShellCommand(command)
    assert.equal(verdict.allowed, false, command)
    assert.match(verdict.findings.join(" "), /does not explicitly target/u)
  }

  for (const command of [
    "gh issue view 42 --repo Rokurolize/wikijump",
    "gh pr view 42 --repo=Rokurolize/wikijump",
    "gh issue list --state open --repo Rokurolize/wikijump --json number,title",
    "gh -R Rokurolize/wikijump issue view 42",
    "gh issue view 42 --repo scpwiki/wikijump",
    "gh pr create --repo Rokurolize/ftml --title x --body y",
    "gh pr create --repo=Rokurolize/ftml --title x --body y",
    "gh -R Rokurolize/ftml pr edit 42 --title x",
    "gh pr merge 42 --repo Rokurolize/ftml --squash",
    "gh pr comment 42 --repo Rokurolize/ftml --body ok",
    "gh pr close 42 --repo Rokurolize/ftml",
    "gh pr view 42 --repo Rokurolize/ftml"
  ]) assert.equal(evaluateShellCommand(command).allowed, true, command)

  for (const command of [
    "gh issue edit 42 --add-label needs-triage --repo scpwiki/wikijump",
    "gh pr create --repo scpwiki/wikijump --title x --body y",
    "gh pr merge 42 --repo scpwiki/wikijump",
    "gh pr create --repo scpwiki/ftml --title x --body y",
    "gh pr merge 42 --repo scpwiki/ftml",
    "gh pr create --repo other/ftml --title x --body y",
    "gh pr create --repo Rokurolize/other --title x --body y",
    "gh issue create --repo Rokurolize/ftml --title x --body y",
    "gh issue edit 42 --repo Rokurolize/ftml --add-label x"
  ]) {
    const verdict = evaluateShellCommand(command)
    assert.equal(verdict.allowed, false, command)
    assert.match(verdict.findings.join(" "), /targets a repository other than/u)
  }
})

test("the shell policy blocks looped or repeated issue and PR views", () => {
  for (const command of [
    "for n in 1 2; do gh issue view $n --repo Rokurolize/wikijump; done",
    "while read n; do gh pr view $n --repo Rokurolize/wikijump; done < ids",
    "gh issue view 1 --repo Rokurolize/wikijump; gh issue view 2 --repo Rokurolize/wikijump",
    "gh pr view 1 --repo Rokurolize/ftml; gh pr view 2 --repo Rokurolize/ftml"
  ]) {
    const verdict = evaluateShellCommand(command)
    assert.equal(verdict.allowed, false, command)
    assert.match(verdict.findings.join(" "), /bypasses batched issue reads/u)
  }

  assert.equal(evaluateShellCommand("gh issue list --state open --json number,title,body,labels,comments --repo Rokurolize/wikijump").allowed, true)
})

test("targeted CI runs the issue policy tests", () => {
  const workflow = readFileSync(path.join(root, ".github/workflows/pr-checks.yml"), "utf8")
  assert.match(workflow, /\.github\/tests\/issue-policy\.test\.mjs/u)
})
