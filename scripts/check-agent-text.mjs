import { execFileSync } from "node:child_process"
import { readFileSync, statSync } from "node:fs"
import { extname, join } from "node:path"
import { pathToFileURL } from "node:url"

const markdownExtensions = new Set([".md", ".markdown"])
const sourceExtensions = new Set([".rs", ".ts", ".tsx", ".js", ".mjs", ".cjs", ".py", ".sh", ".bash", ".css", ".scss", ".svelte", ".toml", ".yaml", ".yml"])
const documentationAllowlist = [
  /(?:^|\/)ATTRIBUTION\.md$/u,
  /(?:^|\/)LICENSE(?:\.md)?$/u,
  /(?:^|\/)LICENSES\/[^/]+\.md$/u,
  /^\.claude\/skills\/[^/]+\/SKILL\.md$/u,
  /^\.github\/pull_request_template\.md$/u,
]

const attributionZones = [
  { prefix: "install/local/theme-lab/ports/", attribution: "install/local/theme-lab/ATTRIBUTION.md", content: () => true },
  { prefix: "install/local/theme-lab/publication/", attribution: "install/local/theme-lab/ATTRIBUTION.md", content: () => true },
  { prefix: "install/local/theme-lab/sigma10-migration/repo-assets/", attribution: "install/local/theme-lab/ATTRIBUTION.md", content: () => true },
  { prefix: "deepwell/seeder/", attribution: "deepwell/seeder/ATTRIBUTION.md", content: (path) => /\.(?:ftml|wikidot|txt|css|html|png|jpe?g|gif|svg|ttf|otf|woff2?)$/iu.test(path) },
  { prefix: "install/local/wikidot-verification/artifacts/", attribution: "install/local/wikidot-verification/ATTRIBUTION.md", content: () => true },
  { prefix: "install/local/wikidot-verification/fixtures/", attribution: "install/local/wikidot-verification/ATTRIBUTION.md", content: () => true },
  { prefix: "framerail/static/wikidot/styles/", attribution: "framerail/static/wikidot/ATTRIBUTION.md", content: () => true },
  { prefix: "docs/wikidot-specifications/conformance/", attribution: "docs/wikidot-specifications/ATTRIBUTION.md", content: () => true },
]

export function parseNameStatus(output) {
  const fields = output.split("\0").filter(Boolean)
  const rows = []
  for (let index = 0; index < fields.length; index += 2) {
    const status = fields[index]
    if (status[0] === "R" || status[0] === "C") {
      rows.push({ status: status[0], path: fields[index + 2] })
      index += 1
    } else {
      rows.push({ status: status[0], path: fields[index + 1] })
    }
  }
  return rows
}

export function parseDiff(diff) {
  const files = []
  let file = null
  let hunk = null
  let newLine = 0
  for (const line of diff.split("\n")) {
    if (line.startsWith("diff --git ")) {
      if (file) files.push(file)
      file = { path: "", hunks: [] }
      hunk = null
      continue
    }
    if (!file) continue
    if (line.startsWith("+++ b/") || line.startsWith("+++ /dev/null")) {
      const target = line.slice(4)
      file.path = target === "/dev/null" ? "" : target.replace(/^b\//u, "")
      continue
    }
    const match = line.match(/^@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@/u)
    if (match) {
      newLine = Number(match[1])
      hunk = []
      file.hunks.push(hunk)
      continue
    }
    if (!hunk || line.length === 0) continue
    const marker = line[0]
    if (marker === "+" || marker === " ") {
      hunk.push({ kind: marker === "+" ? "added" : "context", line: line.slice(1), number: newLine })
      newLine += 1
    } else if (marker === "\\") {
      continue
    }
  }
  if (file) files.push(file)
  return files.filter((entry) => entry.path)
}

function markdownStructural(line) {
  const trimmed = line.trim()
  return trimmed.length === 0 ||
    trimmed === "---" ||
    trimmed.startsWith("#") ||
    trimmed.startsWith(">") ||
    trimmed.startsWith("|") ||
    trimmed.startsWith("```") ||
    trimmed.startsWith("~~~") ||
    /^[-*+]\s+/u.test(trimmed) ||
    /^\d+[.)]\s+/u.test(trimmed) ||
    /^<\/?[A-Za-z][^>]*>\s*$/u.test(trimmed) ||
    /^[A-Za-z][A-Za-z0-9_-]*:\s+/u.test(trimmed) ||
    line.startsWith("    ") ||
    line.startsWith("\t")
}

function markdownPlainProse(line) {
  return !markdownStructural(line)
}

export function proseWrapViolations(text, label) {
  const violations = []
  const lines = text.split("\n")
  let inFence = false
  for (let index = 0; index < lines.length - 1; index += 1) {
    const line = lines[index]
    if (/^(```|~~~)/u.test(line.trim())) inFence = !inFence
    if (inFence) continue
    const next = lines[index + 1]
    if (markdownPlainProse(line) && markdownPlainProse(next)) {
      violations.push({ label, line: index + 1, message: "adjacent prose lines hard-wrap a paragraph; write the paragraph as one line" })
    }
  }
  return violations
}

function markdownViolations(file) {
  const violations = []
  for (const hunk of file.hunks) {
    for (let index = 0; index < hunk.length - 1; index += 1) {
      const current = hunk[index]
      const next = hunk[index + 1]
      if (current.kind !== "added" || next.kind !== "added") continue
      if (markdownPlainProse(current.line) && markdownPlainProse(next.line)) {
        violations.push({ path: file.path, line: next.number, message: "added prose is hard-wrapped across adjacent Markdown lines; write the paragraph as one line" })
      }
    }
  }
  return violations
}

function fullLineComment(line, extension) {
  const trimmed = line.trim()
  if (trimmed.startsWith("#!")) return null
  if ([".rs", ".ts", ".tsx", ".js", ".mjs", ".cjs", ".css", ".scss", ".svelte"].includes(extension) && trimmed.startsWith("//")) {
    if (trimmed.startsWith("///")) return null
    return trimmed.slice(2).trim()
  }
  if ([".py", ".sh", ".bash", ".toml", ".yaml", ".yml"].includes(extension) && trimmed.startsWith("#")) return trimmed.slice(1).trim()
  if (trimmed.startsWith("/*") && trimmed.endsWith("*/") && !trimmed.startsWith("/**")) return trimmed.slice(2, -2).trim()
  return null
}

function forbiddenCommentReason(body) {
  if (!body) return null
  if (/https?:\/\//u.test(body) || /\bRFC\s*\d+\b/iu.test(body) || /\b(?:issue|issues|pull|pulls)\s+#\d+\b/iu.test(body)) return null
  if (/^(?:copyright|license|licensed|spdx-license-identifier)\b/iu.test(body)) return null
  if (/^(?:[-=*_#]{3,}\s*)+$/.test(body) || /^[-=*_#]{2,}\s+.+\s+[-=*_#]{2,}$/u.test(body)) return "section banner comments are not kept"
  if (/^(?:step|phase)\s+\d+\b/iu.test(body)) return "step or phase narration is not kept"
  if (/^(?:first|then|next|finally|now)\s+(?:we\s+)?(?:create|build|check|load|read|write|run|return|compute|resolve|render|parse|validate|insert|update|delete|fetch)\b/iu.test(body)) return "narration of the following code is not kept"
  if (/^(?:this|the)\s+(?:function|method|test|script|module|class|struct|enum|block|loop|query|check|helper)\s+(?:does|is|handles|checks|creates|returns|runs|loads|reads|writes)\b/iu.test(body)) return "comments must not restate what the code says"
  if (/^(?:let|const|var|fn|async\s+fn|function|if|for|while|match|return|import|use|pub|def|class)\b.*[;{}()]\s*$/u.test(body)) return "commented-out code is deleted rather than preserved"
  if (/^[A-Za-z_$][\w.$[\]()]*\s*=\s*[^=].*;\s*$/u.test(body)) return "commented-out code is deleted rather than preserved"
  return null
}

const coverageDodgePatterns = [
  [/\.\s*transpose\s*\(\s*\)\s*\?\s*\.\s*map\s*\(\s*\|\s*_\s*\|\s*\(\s*\)\s*\)/gu, "do not chain `.transpose()?.map(|_| ())` to hide an `if` false-branch counter; keep an idiomatic `if` and cover its false branch"],
  [/\.\s*into_iter\s*\(\s*\)\s*\.\s*for_each\s*\(/gu, "do not rewrite `if let` or loops into `.into_iter().for_each(...)` to hide branch coverage; use `for ... in` or `if let Some(...)`"],
  [/#\s*!?\s*\[\s*rustfmt\s*::\s*skip\s*\]/gu, "do not add `#[rustfmt::skip]` or `#![rustfmt::skip]`; format the code instead"],
  [/#\s*!?\s*\[\s*cfg_attr\s*\([^\]]*rustfmt\s*::\s*skip[^\]]*\)\s*\]/gu, "do not add `#[cfg_attr(..., rustfmt::skip)]`; format the code instead"],
]
const letDiscardPattern = /\blet\s+_\s*=\s*/gu
const discardCallPattern = /\.\s*(then_some|then|or_else)\s*\(/yu
const letDiscardMessage = (call) => `do not rewrite an \`if\` into \`let _ = (...).${call}(...)\` to hide its false-branch coverage; write a real test or remove the redundant branch`

function isIdentChar(ch) {
  return /[A-Za-z0-9_]/u.test(ch)
}

function rawStringHashes(line, index) {
  const ch = line[index]
  let isPrefix = false
  if (ch === "r") isPrefix = index === 0 || !isIdentChar(line[index - 1])
  if (ch === "r" && index > 0 && line[index - 1] === "b") isPrefix = index === 1 || !isIdentChar(line[index - 2])
  if (!isPrefix) return [null, index]
  let cursor = index + 1
  while (cursor < line.length && line[cursor] === "#") cursor += 1
  if (cursor < line.length && line[cursor] === "\"") return [cursor - (index + 1), cursor + 1]
  return [null, index]
}

function stripRustCommentsAndLiterals(line, state) {
  let blockCommentDepth = state.blockComment
  let rawHashes = state.rawHashes
  let inString = state.inString
  let stringEscaped = state.stringEscaped
  let out = ""
  let index = 0
  while (index < line.length) {
    const ch = line[index]
    const next = line[index + 1] ?? ""
    if (blockCommentDepth > 0) {
      if (ch === "/" && next === "*") {
        blockCommentDepth += 1
        index += 2
      } else if (ch === "*" && next === "/") {
        blockCommentDepth -= 1
        if (blockCommentDepth === 0) out += " "
        index += 2
      } else {
        index += 1
      }
      continue
    }
    if (rawHashes !== null) {
      const closer = `"${"#".repeat(rawHashes)}`
      const pos = line.indexOf(closer, index)
      if (pos === -1) break
      out += "\"\""
      index = pos + closer.length
      rawHashes = null
      continue
    }
    if (inString) {
      if (stringEscaped) stringEscaped = false
      else if (ch === "\\") stringEscaped = true
      else if (ch === "\"") {
        inString = false
        out += "\"\""
      }
      index += 1
      continue
    }
    if (ch === "/" && next === "/") break
    if (ch === "/" && next === "*") {
      blockCommentDepth = 1
      index += 2
      continue
    }
    const [hashes, afterOpener] = rawStringHashes(line, index)
    if (hashes !== null) {
      rawHashes = hashes
      index = afterOpener
      continue
    }
    if (ch === "\"") {
      inString = true
      stringEscaped = false
      index += 1
      continue
    }
    if (ch === "'") {
      if (next === "\\") {
        const end = line.indexOf("'", index + 2)
        if (end !== -1 && end <= index + 13) {
          out += "' '"
          index = end + 1
          continue
        }
      } else if (index + 2 < line.length && line[index + 2] === "'") {
        out += "' '"
        index += 3
        continue
      }
    }
    out += ch
    index += 1
  }
  state.blockComment = blockCommentDepth
  state.rawHashes = rawHashes
  state.inString = inString
  state.stringEscaped = stringEscaped && inString
  return out
}

function findLetDiscardCallEnd(stream, start) {
  const stack = []
  let prevNonWs = ""
  for (let index = start; index < stream.length; index += 1) {
    const ch = stream[index]
    if (ch === "(" || ch === "{" || ch === "[") {
      const isGrouping = ch === "(" && (prevNonWs === "" || prevNonWs === "(") && stack.every(Boolean)
      stack.push(isGrouping)
    } else if (ch === ")" || ch === "}" || ch === "]") {
      if (stack.length === 0) return null
      stack.pop()
    } else if (ch === ";" && stack.length === 0) return null
    else if (ch === "." && stack.every(Boolean)) {
      discardCallPattern.lastIndex = index
      const match = discardCallPattern.exec(stream)
      if (match) return { end: match.index + match[0].length, call: match[1] }
    }
    if (!/\s/u.test(ch)) prevNonWs = ch
  }
  return null
}

function firstAddedLine(spans, start, end) {
  for (const span of spans) {
    if (span.isAdded && span.start < end && span.end > start) return span.number
  }
  return null
}

function newLexicalState() {
  return { blockComment: 0, rawHashes: null, inString: false, stringEscaped: false }
}

function lexicalStateBefore(sourceLines, lineNumber) {
  const state = newLexicalState()
  const limit = Math.max(0, lineNumber - 1)
  for (let index = 0; index < limit && index < sourceLines.length; index += 1) {
    stripRustCommentsAndLiterals(sourceLines[index], state)
  }
  return state
}

function coverageDodgeViolations(file, root = null) {
  if (extname(file.path) !== ".rs") return []
  let sourceLines = null
  if (root) {
    try {
      const candidate = join(root, file.path)
      if (statSync(candidate, { throwIfNoEntry: false })?.isFile()) {
        sourceLines = readFileSync(candidate, "utf8").split("\n")
      }
    } catch {
      sourceLines = null
    }
  }
  const violations = []
  for (const hunk of file.hunks) {
    const parts = []
    const spans = []
    let cursor = 0
    const state = sourceLines && hunk.length > 0
      ? lexicalStateBefore(sourceLines, hunk[0].number)
      : newLexicalState()
    for (const row of hunk) {
      const cleaned = stripRustCommentsAndLiterals(row.line, state)
      if (cleaned.trim().length === 0) continue
      const chunk = `${cleaned}\n`
      parts.push(chunk)
      spans.push({ start: cursor, end: cursor + chunk.length, number: row.number, isAdded: row.kind === "added" })
      cursor += chunk.length
    }
    const stream = parts.join("")
    for (const match of stream.matchAll(letDiscardPattern)) {
      const found = findLetDiscardCallEnd(stream, match.index + match[0].length)
      if (found === null) continue
      const lineNumber = firstAddedLine(spans, match.index, found.end)
      if (lineNumber !== null) violations.push({ path: file.path, line: lineNumber, message: letDiscardMessage(found.call) })
    }
    for (const [pattern, message] of coverageDodgePatterns) {
      for (const match of stream.matchAll(pattern)) {
        const lineNumber = firstAddedLine(spans, match.index, match.index + match[0].length)
        if (lineNumber !== null) violations.push({ path: file.path, line: lineNumber, message })
      }
    }
  }
  return violations
}

function commentViolations(file) {
  const extension = extname(file.path)
  if (!sourceExtensions.has(extension)) return []
  const violations = []
  for (const hunk of file.hunks) {
    for (const row of hunk) {
      if (row.kind !== "added") continue
      const body = fullLineComment(row.line, extension)
      if (body === null) continue
      const reason = forbiddenCommentReason(body)
      if (reason) violations.push({ path: file.path, line: row.number, message: reason })
    }
  }
  return violations
}

function bulkWikiViolation(file, rows) {
  const added = file.hunks.flat().filter((row) => row.kind === "added").map((row) => row.line)
  const bytes = added.reduce((total, line) => total + line.length + 1, 0)
  const markers = added.join("\n").match(/\[\[(?:module|include|div|span|table|tabview|collapsible|html|iftags|ifcategory)\b/giu)?.length ?? 0
  if (bytes > 20_000 && markers >= 8) {
    const zone = attributionZones.find((candidate) => file.path.startsWith(candidate.prefix) && candidate.content(file.path))
    if (!zone || !rows.some((row) => row.path === zone.attribution)) {
      return [{ path: file.path, line: 1, message: "adds bulk Wikidot page-source-shaped content; use the shared corpus or cover the derived material in attribution instead" }]
    }
  }
  return []
}

function documentationViolation(row) {
  if (!["A", "C"].includes(row.status)) return []
  const lower = row.path.toLowerCase()
  const isMarkdown = markdownExtensions.has(extname(lower))
  const isAdr = /(?:^|\/)(?:adr|adrs|architecture-decisions?)(?:\/|$)/u.test(lower) || /(?:^|\/)adr-\d+/u.test(lower)
  if (!isMarkdown && !isAdr) return []
  if (documentationAllowlist.some((pattern) => pattern.test(row.path)) && !isAdr) return []
  return [{ path: row.path, line: 1, message: "new architecture decision records and documentation files are not added; encode the rule in code, types, tests, or linting" }]
}

function attributionViolations(rows) {
  const changed = new Set(rows.map((row) => row.path))
  const violations = []
  for (const row of rows) {
    if (!["A", "C"].includes(row.status)) continue
    for (const zone of attributionZones) {
      if (!row.path.startsWith(zone.prefix) || row.path === zone.attribution || !zone.content(row.path)) continue
      if (!changed.has(zone.attribution)) {
        violations.push({ path: row.path, line: 1, message: `new wiki-derived material in this area must be accompanied by an update to ${zone.attribution}` })
      }
    }
  }
  return violations
}

export function lintChangeSet(rows, files, proseInputs = [], root = null) {
  const violations = []
  violations.push(...rows.flatMap(documentationViolation))
  violations.push(...attributionViolations(rows))
  for (const file of files) {
    if (markdownExtensions.has(extname(file.path))) violations.push(...markdownViolations(file))
    violations.push(...commentViolations(file))
    violations.push(...coverageDodgeViolations(file, root))
    violations.push(...bulkWikiViolation(file, rows))
  }
  for (const input of proseInputs) violations.push(...proseWrapViolations(input.text, input.label))
  return violations
}

function git(args, cwd) {
  return execFileSync("git", args, { cwd, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 })
}

function parseArguments(argv) {
  const options = { base: "", head: "HEAD", event: "", worktree: false, proseFiles: [], localCommitMessages: true }
  for (let index = 0; index < argv.length; index += 1) {
    if (argv[index] === "--base") options.base = argv[++index]
    else if (argv[index] === "--head") options.head = argv[++index]
    else if (argv[index] === "--github-event") options.event = argv[++index]
    else if (argv[index] === "--worktree") options.worktree = true
    else if (argv[index] === "--prose-file") options.proseFiles.push(argv[++index])
    else if (argv[index] === "--no-commit-messages") options.localCommitMessages = false
    else throw new Error(`unknown argument: ${argv[index]}`)
  }
  if (!options.base) throw new Error("--base is required")
  return options
}


function untrackedInputs(cwd) {
  const output = git(["ls-files", "--others", "--exclude-standard", "-z"], cwd)
  const rows = []
  const files = []
  for (const filePath of output.split("\0").filter(Boolean)) {
    rows.push({ status: "A", path: filePath })
    try {
      const diskPath = join(cwd, filePath)
      if (statSync(diskPath, { throwIfNoEntry: false })?.size > 1024 * 1024) continue
      const buffer = readFileSync(diskPath)
      if (buffer.includes(0)) continue
      const lines = buffer.toString("utf8").split("\n")
      if (lines.at(-1) === "") lines.pop()
      files.push({ path: filePath, hunks: [lines.map((line, index) => ({ kind: "added", line, number: index + 1 }))] })
    } catch {
      continue
    }
  }
  return { rows, files }
}

function commitMessages(base, head, cwd) {
  const output = git(["log", "--format=%B%x00", `${base}..${head}`], cwd)
  return output.split("\0").map((text, index) => text.trim()).filter(Boolean).map((text, index) => ({ label: `commit message ${index + 1}`, text }))
}

const dependabotLogins = new Set(["dependabot[bot]", "app/dependabot"])
const devinSessionFooter = /(?:\n?Link to Devin session: \S+\nOpen in Devin Desktop: \S+\nRequested by: \S+|\n?<!-- devin-bot-banner-begin -->[\s\S]*?<!-- devin-bot-banner-end -->)\s*$/u

export function pullRequestBodyInputs(event) {
  const body = event?.pull_request?.body
  if (!body) return []
  const logins = [event.pull_request?.user?.login, event.pull_request?.author?.login, event.sender?.login]
  if (logins.some((login) => typeof login === "string" && dependabotLogins.has(login.toLowerCase()))) return []
  return [{ label: "pull request body", text: body.replace(/\r\n?/gu, "\n").replace(devinSessionFooter, "") }]
}

function pullRequestBody(eventPath) {
  if (!eventPath) return []
  return pullRequestBodyInputs(JSON.parse(readFileSync(eventPath, "utf8")))
}

function proseFiles(paths) {
  return paths.map((file) => ({ label: `prose input ${file}`, text: readFileSync(file, "utf8") }))
}

export function run(argv, cwd = process.cwd()) {
  const options = parseArguments(argv)
  const diffs = [
    git(["diff", "--find-renames", "--name-status", "-z", options.base, options.head], cwd),
    git(["diff", "--find-renames", "--unified=3", options.base, options.head], cwd),
  ]
  if (options.worktree) {
    diffs[0] += git(["diff", "--find-renames", "--name-status", "-z"], cwd)
    diffs[0] += git(["diff", "--find-renames", "--name-status", "-z", "--cached"], cwd)
    diffs[1] += git(["diff", "--find-renames", "--unified=3"], cwd)
    diffs[1] += git(["diff", "--find-renames", "--unified=3", "--cached"], cwd)
  }
  const rows = parseNameStatus(diffs[0])
  const files = parseDiff(diffs[1])
  if (options.worktree) {
    const untracked = untrackedInputs(cwd)
    rows.push(...untracked.rows.filter((row) => !rows.some((existing) => existing.path === row.path)))
    files.push(...untracked.files.filter((file) => !files.some((existing) => existing.path === file.path)))
  }
  const proseInputs = [...(options.localCommitMessages ? commitMessages(options.base, options.head, cwd) : []), ...pullRequestBody(options.event), ...proseFiles(options.proseFiles)]
  const violations = [...new Map(lintChangeSet(rows, files, proseInputs, cwd).map((violation) => [`${violation.path ?? violation.label}:${violation.line}:${violation.message}`, violation])).values()]
  if (violations.length === 0) {
    console.log("agent text policy: ok")
    return 0
  }
  for (const violation of violations) console.error(`${violation.path ?? violation.label}:${violation.line}: ${violation.message}`)
  console.error(`agent text policy: ${violations.length} violation(s)`)
  return 1
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    process.exitCode = run(process.argv.slice(2))
  } catch (error) {
    console.error(`agent text policy: ${error.message}`)
    process.exitCode = 2
  }
}
