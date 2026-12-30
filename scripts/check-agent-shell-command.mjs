import os from "node:os"

import {loadIssuePolicy} from "./check-issue-policy.mjs"

export function shellTokens(command) {
  const tokens = []
  const pattern = /"([^"]*)"|'([^']*)'|([^\s;|&]+)|([;|&]+)/gu
  for (const match of command.matchAll(pattern)) tokens.push(match[1] ?? match[2] ?? match[3] ?? match[4])
  return tokens
}

function homeForms(home) {
  return new Set(["~", "~/", "$HOME", "${HOME}", home, home.endsWith("/") ? home : `${home}/`])
}

function commandSegments(tokens) {
  const segments = [[]]
  for (const token of tokens) {
    if (/^[;|&]+$/u.test(token)) segments.push([])
    else segments[segments.length - 1].push(token)
  }
  return segments.filter((segment) => segment.length > 0)
}

function executableName(token) {
  return token?.split("/").pop()?.toLowerCase() ?? ""
}

function skipEnvArguments(segment, index) {
  while (index < segment.length) {
    const token = segment[index]
    if (/^[A-Za-z_][A-Za-z0-9_]*=/u.test(token)) {
      index += 1
      continue
    }
    if (["-i", "--ignore-environment", "-0", "--null"].includes(token)) {
      index += 1
      continue
    }
    if (["-u", "--unset", "-C", "--chdir", "-S", "--split-string"].includes(token)) {
      index += 2
      continue
    }
    if (/^(?:--unset|--chdir|--split-string)=/u.test(token)) {
      index += 1
      continue
    }
    break
  }
  return index
}

function skipTimeoutArguments(segment, index) {
  while (index < segment.length && segment[index].startsWith("-")) {
    if (["-k", "--kill-after", "-s", "--signal"].includes(segment[index])) index += 2
    else index += 1
  }
  return index < segment.length ? index + 1 : index
}

function firstCommandIndex(segment) {
  let index = 0
  while (index < segment.length) {
    if (/^[A-Za-z_][A-Za-z0-9_]*=/u.test(segment[index])) {
      index += 1
      continue
    }
    const executable = executableName(segment[index])
    if (executable === "command") {
      index += 1
      continue
    }
    if (executable === "env") {
      index = skipEnvArguments(segment, index + 1)
      continue
    }
    if (executable === "timeout") {
      index = skipTimeoutArguments(segment, index + 1)
      continue
    }
    break
  }
  return index
}

function exactHomeSearch(command, home) {
  const homes = homeForms(home)
  for (const segment of commandSegments(shellTokens(command))) {
    const commandIndex = firstCommandIndex(segment)
    const executable = executableName(segment[commandIndex])
    const args = segment.slice(commandIndex + 1)
    if (executable === "find") {
      if (args.some((arg) => homes.has(arg))) return "find rooted at the home directory"
    }
    if (executable === "rg" || executable === "ripgrep") {
      if (args.some((arg) => homes.has(arg))) return "ripgrep rooted at the home directory"
    }
    if (executable === "grep" || executable === "ggrep") {
      const recursive = args.some((arg) => /^-[^-]*[rR]/u.test(arg) || arg === "--recursive")
      if (recursive && args.some((arg) => homes.has(arg))) return "recursive grep rooted at the home directory"
    }
  }
  return null
}

function windowsGit(command) {
  for (const segment of commandSegments(shellTokens(command))) {
    const index = firstCommandIndex(segment)
    const executable = executableName(segment[index])
    const raw = segment[index] ?? ""
    if (executable === "git.exe" || /^\/mnt\/[a-z]\/.*\/git(?:\.exe)?$/iu.test(raw) || (/^\/mnt\/[a-z]\//iu.test(raw) && segment.some((token) => executableName(token) === "git.exe"))) return "Windows Git invoked from WSL"
  }
  return null
}

function isIndirectValue(value) {
  return !value || value.startsWith("$") || value.startsWith("`") || value === "-"
}

function secretCommandLine(command) {
  const tokens = shellTokens(command)
  for (const [index, token] of tokens.entries()) {
    const assignment = token.match(/^([A-Za-z_][A-Za-z0-9_]*)=(.*)$/u)
    if (assignment && /(?:^|_)(?:TOKEN|PASSWORD|SECRET|API_KEY|COOKIE|SESSION)(?:_|$)/u.test(assignment[1]) && !isIndirectValue(assignment[2])) return `${assignment[1]} carries a literal secret in the shell command`
    if (/^[a-z][a-z0-9+.-]*:\/\/[^\s/@:]+:[^\s/@]+@/iu.test(token) && !token.includes("$")) return "a URL carries a password in the shell command"
    const option = token.match(/^(--(?:password|token|secret|api-key|session-cookie|cookie))(?:=(.*))?$/iu)
    if (option) {
      const value = option[2] ?? tokens[index + 1]
      if (!isIndirectValue(value) && !value?.startsWith("-")) return `${option[1]} carries a literal secret in the shell command`
    }
  }
  return null
}

function githubRepositoryOption(segment) {
  for (const [index, token] of segment.entries()) {
    if (token === "--repo" || token === "-R") return segment[index + 1] ?? null
    if (token.startsWith("--repo=")) return token.slice("--repo=".length)
  }
  return null
}

const ALLOWED_CROSS_REPO_PR_FORKS = new Set(["Rokurolize/ftml"])

function githubIssueWorkflow(command) {
  let unscoped = false
  let wrongRepository = false
  let viewCount = 0
  let policy = null
  for (const segment of commandSegments(shellTokens(command))) {
    const commandIndex = firstCommandIndex(segment)
    if (executableName(segment[commandIndex]) !== "gh") continue
    const args = segment.slice(commandIndex + 1)
    const nounIndex = args.findIndex((token) => token === "issue" || token === "pr")
    if (nounIndex < 0) continue
    const noun = args[nounIndex]
    const verb = args[nounIndex + 1]
    policy ??= loadIssuePolicy()
    const repository = githubRepositoryOption(args)
    const allowedWriteRepository =
      repository === policy.repository.fork ||
      (noun === "pr" && ALLOWED_CROSS_REPO_PR_FORKS.has(repository))
    if (repository === null) unscoped = true
    else if (!allowedWriteRepository && !["checks", "diff", "list", "status", "view"].includes(verb)) wrongRepository = true
    if (verb === "view") viewCount += 1
  }
  const looped = /\b(?:for|while)\b[\s\S]*\bgh\s+(?:issue|pr)\s+view\b/u.test(command)
  if (!policy && !looped) return null
  policy ??= loadIssuePolicy()
  const findings = []
  if (unscoped) findings.push(`gh issue/pr command does not explicitly target ${policy.repository.fork}`)
  if (wrongRepository) findings.push(`gh issue/pr command targets a repository other than ${policy.repository.fork}`)
  if (looped || viewCount > policy.shellPolicy.maximumUnbatchedViews) findings.push("looped or repeated gh issue/pr view bypasses batched issue reads")
  return findings
}

function cargoTarget(command, repoRoot) {
  const tokens = shellTokens(command)
  for (const token of tokens) {
    const assignment = token.match(/^CARGO_TARGET_DIR=(.*)$/u)
    if (!assignment) continue
    const value = assignment[1]
    const allowed = value === "target" || value.startsWith("target/") || value === "./target" || value.startsWith("./target/") || value === "${PWD}/target" || value.startsWith("${PWD}/target/") || value === "$PWD/target" || value.startsWith("$PWD/target/") || value === "${REPO_ROOT}/target" || value.startsWith("${REPO_ROOT}/target/") || value === "$REPO_ROOT/target" || value.startsWith("$REPO_ROOT/target/") || value === `${repoRoot}/target` || value.startsWith(`${repoRoot}/target/`)
    if (!allowed) return "CARGO_TARGET_DIR points outside the checkout"
  }
  for (const segment of commandSegments(tokens)) {
    const commandIndex = firstCommandIndex(segment)
    if (executableName(segment[commandIndex]) !== "rm") continue
    const args = segment.slice(commandIndex + 1)
    const recursive = args.some((arg) => /^-[^-]*[rR]/u.test(arg) || arg === "--recursive")
    const target = args.some((arg) => arg === "target" || arg === "./target" || arg.startsWith("target/") || arg.startsWith("./target/") || arg === `${repoRoot}/target` || arg.startsWith(`${repoRoot}/target/`))
    if (recursive && target) return "broad Cargo target deletion bypasses lease-aware cleanup"
  }
  return null
}

export function evaluateShellCommand(command, {home = os.homedir(), repoRoot = process.cwd()} = {}) {
  const findings = [
    exactHomeSearch(command, home),
    windowsGit(command),
    secretCommandLine(command),
    githubIssueWorkflow(command),
    cargoTarget(command, repoRoot)
  ].flat().filter(Boolean)
  return {allowed: findings.length === 0, findings}
}

if (process.argv[1] === new URL(import.meta.url).pathname) {
  let input = ""
  process.stdin.setEncoding("utf8")
  for await (const chunk of process.stdin) input += chunk
  const payload = input.trim() ? JSON.parse(input) : {}
  const command = payload.tool_input?.command
  if (typeof command === "string") {
    const verdict = evaluateShellCommand(command)
    if (!verdict.allowed) {
      console.error(`agent shell policy: ${verdict.findings.join("; ")}`)
      process.exit(2)
    }
  }
}
