import {readFileSync} from "node:fs"

const expectedRoles = [
  ["needs-triage", "needs-triage", "Maintainer needs to evaluate this issue"],
  ["needs-info", "needs-info", "Waiting on reporter for more information"],
  ["ready-for-agent", "ready-for-agent", "Fully specified, ready for an AFK agent"],
  ["ready-for-human", "ready-for-human", "Requires human implementation"],
  ["wontfix", "wontfix", "Will not be actioned"]
]
const expectedTicketLabels = ["wayfinder:research", "wayfinder:prototype", "wayfinder:grilling", "wayfinder:task"]
const policyUrl = new URL("../.github/issue-policy.json", import.meta.url)

export function loadIssuePolicy() {
  return JSON.parse(readFileSync(policyUrl, "utf8"))
}

function isPlainObject(value) {
  return value !== null && typeof value === "object" && !Array.isArray(value)
}

export function validateIssuePolicy(policy) {
  const errors = []
  if (!isPlainObject(policy)) return ["policy must be an object"]
  if (policy.version !== 1) errors.push("version must be 1")
  if (policy.repository?.fork !== "Rokurolize/wikijump") errors.push("repository.fork must be Rokurolize/wikijump")
  if (policy.repository?.upstreamReference !== "scpwiki/wikijump") errors.push("repository.upstreamReference must be scpwiki/wikijump")
  if (policy.pullRequests?.externalTriage !== false) errors.push("pullRequests.externalTriage must be false")
  if (policy.shellPolicy?.requireExplicitRepository !== true) errors.push("shellPolicy.requireExplicitRepository must be true")
  if (policy.shellPolicy?.forbidViewLoops !== true) errors.push("shellPolicy.forbidViewLoops must be true")
  if (policy.shellPolicy?.maximumUnbatchedViews !== 1) errors.push("shellPolicy.maximumUnbatchedViews must be 1")
  if (!Array.isArray(policy.triageRoles)) {
    errors.push("triageRoles must be an array")
  } else {
    if (policy.triageRoles.length !== expectedRoles.length) errors.push("triageRoles must contain the five canonical roles")
    for (const [index, [role, label, meaning]] of expectedRoles.entries()) {
      const actual = policy.triageRoles[index]
      if (actual?.role !== role) errors.push(`triageRoles[${index}].role must be ${role}`)
      if (actual?.label !== label) errors.push(`triageRoles[${index}].label must be ${label}`)
      if (actual?.meaning !== meaning) errors.push(`triageRoles[${index}].meaning does not match the canonical meaning`)
    }
    const labels = policy.triageRoles.map((entry) => entry?.label)
    if (new Set(labels).size !== labels.length) errors.push("triage role labels must be unique")
  }
  if (policy.wayfinding?.mapLabel !== "wayfinder:map") errors.push("wayfinding.mapLabel must be wayfinder:map")
  if (JSON.stringify(policy.wayfinding?.ticketLabels) !== JSON.stringify(expectedTicketLabels)) errors.push("wayfinding.ticketLabels must be the four canonical ticket labels in order")
  if (policy.wayfinding?.dependency !== "github-blocked-by") errors.push("wayfinding.dependency must be github-blocked-by")
  if (policy.wayfinding?.claim !== "assign:@me") errors.push("wayfinding.claim must be assign:@me")
  const issueCommands = policy.operations?.issueCommands
  for (const key of ["create", "read", "listBatched", "comment", "addLabel", "removeLabel", "close"]) {
    if (typeof issueCommands?.[key] !== "string" || !issueCommands[key].includes("{fork}")) errors.push(`operations.issueCommands.${key} must be a fork-qualified command template`)
  }
  const pullRequestCommands = policy.operations?.pullRequestCommands
  for (const key of ["read", "diff", "listExternal", "comment", "addLabel", "removeLabel", "close"]) {
    if (typeof pullRequestCommands?.[key] !== "string" || !pullRequestCommands[key].includes("{fork}")) errors.push(`operations.pullRequestCommands.${key} must be a fork-qualified command template`)
  }
  if (policy.operations?.batchedReads?.preferred !== "one gh issue list --json request or one GraphQL request with aliases") errors.push("operations.batchedReads.preferred does not match the batched-read rule")
  if (policy.operations?.batchedReads?.freezeAcceptanceInputs !== true) errors.push("operations.batchedReads.freezeAcceptanceInputs must be true")
  if (JSON.stringify(policy.wayfinding?.mapBodySections) !== JSON.stringify(["Notes", "Decisions-so-far", "Fog"])) errors.push("wayfinding.mapBodySections must be Notes, Decisions-so-far, and Fog")
  if (policy.wayfinding?.dependencyAdd !== "gh api --method POST repos/{fork}/issues/{childNumber}/dependencies/blocked_by -F issue_id={blockerDatabaseId}") errors.push("wayfinding.dependencyAdd does not match the native blocked-by command template")
  if (policy.wayfinding?.blockerDatabaseId !== "gh api repos/{fork}/issues/{number} --jq .id") errors.push("wayfinding.blockerDatabaseId does not match the database-id command template")
  if (policy.wayfinding?.frontier !== "open children without open blockers or assignees; first in map order wins") errors.push("wayfinding.frontier does not match the frontier rule")
  if (JSON.stringify(policy.wayfinding?.resolve) !== JSON.stringify(["comment the answer", "close the ticket", "append a context pointer to the map Decisions-so-far"])) errors.push("wayfinding.resolve must be the three-step resolution sequence")
  return errors
}

if (process.argv[1] === new URL(import.meta.url).pathname) {
  const errors = validateIssuePolicy(loadIssuePolicy())
  if (errors.length > 0) {
    for (const error of errors) console.error(`issue policy: ${error}`)
    process.exit(1)
  }
  console.log("issue policy: ok")
}
