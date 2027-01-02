#!/usr/bin/env node
import { execFileSync } from "node:child_process"
import { existsSync, readFileSync, statSync } from "node:fs"
import path from "node:path"
import { pathToFileURL } from "node:url"

const defaultCodecovConfig = "codecov.yml"
const executableExtensions = new Set([
  ".c",
  ".cc",
  ".cjs",
  ".cpp",
  ".cts",
  ".go",
  ".h",
  ".hpp",
  ".java",
  ".js",
  ".jsx",
  ".mjs",
  ".mts",
  ".py",
  ".rb",
  ".rs",
  ".sh",
  ".svelte",
  ".ts",
  ".tsx",
])

const toPosix = (value) => value.split(path.sep).join("/")

function stripYamlComment(line) {
  let quote = null
  for (let index = 0; index < line.length; index += 1) {
    const ch = line[index]
    if (quote) {
      if (quote === '"' && ch === "\\") index += 1
      else if (ch === quote) quote = null
      continue
    }
    if (ch === '"' || ch === "'") {
      quote = ch
      continue
    }
    if (ch === "#" && (index === 0 || /\s/u.test(line[index - 1]))) return line.slice(0, index)
  }
  return line
}

function findMappingColon(text) {
  let quote = null
  for (let index = 0; index < text.length; index += 1) {
    const ch = text[index]
    if (quote) {
      if (quote === '"' && ch === "\\") index += 1
      else if (ch === quote) quote = null
      continue
    }
    if (ch === '"' || ch === "'") {
      quote = ch
      continue
    }
    if (ch === ":" && (index === text.length - 1 || /\s/u.test(text[index + 1]))) return index
  }
  return -1
}

function parseScalar(raw) {
  const value = raw.trim()
  if (value.length >= 2 && value.startsWith('"') && value.endsWith('"')) return value.slice(1, -1).replace(/\\"/gu, '"')
  if (value.length >= 2 && value.startsWith("'") && value.endsWith("'")) return value.slice(1, -1).replace(/''/gu, "'")
  if (value === "true") return true
  if (value === "false") return false
  if (value === "null" || value === "~") return null
  return value
}

function tokenizeYaml(text) {
  const tokens = []
  for (const rawLine of text.split(/\r?\n/u)) {
    const line = stripYamlComment(rawLine)
    const content = line.trim()
    if (content.length === 0 || content === "---" || content === "...") continue
    const indent = line.match(/^ */u)[0].length
    tokens.push({ indent, content })
  }
  return tokens
}

function parseYamlBlock(tokens, start, indent) {
  const first = tokens[start]
  if (!first) return [null, start]
  if (first.content === "-" || first.content.startsWith("- ")) {
    const sequence = []
    let index = start
    while (index < tokens.length) {
      const token = tokens[index]
      if (token.indent !== indent) break
      if (!(token.content === "-" || token.content.startsWith("- "))) break
      const rest = token.content.slice(1).trim()
      index += 1
      if (rest.length === 0) {
        if (index < tokens.length && tokens[index].indent > indent) {
          const [child, next] = parseYamlBlock(tokens, index, tokens[index].indent)
          sequence.push(child)
          index = next
        } else {
          sequence.push(null)
        }
        continue
      }
      const colon = findMappingColon(rest)
      if (colon === -1) {
        sequence.push(parseScalar(rest))
        continue
      }
      const map = {}
      const key = String(parseScalar(rest.slice(0, colon)))
      const valueText = rest.slice(colon + 1).trim()
      if (valueText.length === 0) {
        if (index < tokens.length && tokens[index].indent > indent) {
          const [child, next] = parseYamlBlock(tokens, index, tokens[index].indent)
          map[key] = child
          index = next
        } else {
          map[key] = null
        }
      } else {
        map[key] = parseScalar(valueText)
      }
      if (index < tokens.length && tokens[index].indent > indent) {
        const [extra, next] = parseYamlBlock(tokens, index, tokens[index].indent)
        if (extra && typeof extra === "object" && !Array.isArray(extra)) Object.assign(map, extra)
        index = next
      }
      sequence.push(map)
    }
    return [sequence, index]
  }
  const map = {}
  let index = start
  while (index < tokens.length) {
    const token = tokens[index]
    if (token.indent !== indent) break
    if (token.content === "-" || token.content.startsWith("- ")) break
    const colon = findMappingColon(token.content)
    index += 1
    if (colon === -1) continue
    const key = String(parseScalar(token.content.slice(0, colon)))
    const valueText = token.content.slice(colon + 1).trim()
    if (valueText.length === 0) {
      if (index < tokens.length && tokens[index].indent > indent) {
        const [child, next] = parseYamlBlock(tokens, index, tokens[index].indent)
        map[key] = child
        index = next
      } else {
        map[key] = null
      }
    } else {
      map[key] = parseScalar(valueText)
    }
  }
  return [map, index]
}

export function parseCodecovConfig(text) {
  const tokens = tokenizeYaml(text)
  if (tokens.length === 0) return { paths: [], ignore: [] }
  const [document] = parseYamlBlock(tokens, 0, tokens[0].indent)
  const patch = document?.coverage?.status?.patch
  const patchDefault = patch && typeof patch === "object" ? (patch.default ?? patch) : null
  const rawPaths = patchDefault?.paths
  const rawIgnore = document?.ignore
  const normalizeList = (value) => {
    const list = Array.isArray(value) ? value : typeof value === "string" ? [value] : []
    return list.filter((entry) => typeof entry === "string" && entry.length > 0)
  }
  return { paths: normalizeList(rawPaths), ignore: normalizeList(rawIgnore) }
}

export function globToRegExp(pattern) {
  let value = String(pattern).replace(/\\/gu, "/").replace(/^\.\//u, "")
  if (value.endsWith("/")) value += "**"
  let source = "^"
  for (let index = 0; index < value.length; index += 1) {
    const ch = value[index]
    if (ch === "*") {
      if (value[index + 1] === "*") {
        index += 1
        if (value[index + 1] === "/") {
          index += 1
          source += "(?:.*/)?"
        } else {
          source += ".*"
        }
      } else {
        source += "[^/]*"
      }
      continue
    }
    if (ch === "?") {
      source += "[^/]"
      continue
    }
    if (".+^${}()|[]\\".includes(ch)) {
      source += `\\${ch}`
      continue
    }
    source += ch
  }
  source += "$"
  return new RegExp(source, "u")
}

function isInside(root, candidate) {
  const relativePath = path.relative(root, candidate)
  return relativePath.length > 0 && relativePath !== ".." && !relativePath.startsWith(`..${path.sep}`) && !path.isAbsolute(relativePath)
}

function normalizeReportPath(rawPath, { repoRoot, reportPath = null, baseDirs = [] }) {
  let value = String(rawPath).trim()
  if (value.startsWith("file://")) value = value.slice("file://".length)
  const queryIndex = value.indexOf("?")
  if (queryIndex !== -1) value = value.slice(0, queryIndex)
  if (value.length === 0) return ""
  const candidates = []
  if (path.isAbsolute(value)) {
    candidates.push(path.resolve(value))
  } else {
    const bases = [repoRoot, ...baseDirs]
    if (reportPath) {
      const reportDirectory = path.dirname(path.resolve(reportPath))
      bases.push(reportDirectory, path.dirname(reportDirectory))
    }
    for (const base of bases) candidates.push(path.resolve(base, value))
  }
  const relativeCandidates = []
  for (const candidate of candidates) {
    if (!isInside(repoRoot, candidate)) continue
    relativeCandidates.push(toPosix(path.relative(repoRoot, candidate)))
  }
  for (const relativePath of relativeCandidates) {
    if (existsSync(path.join(repoRoot, relativePath))) return relativePath
  }
  if (relativeCandidates.length > 0) return relativeCandidates[0]
  return toPosix(path.normalize(value)).replace(/^(?:\.\/)+/u, "")
}

export function parseLcov(text, { repoRoot, reportPath = null }) {
  const entries = []
  let currentFile = null
  for (const rawLine of text.split(/\r?\n/u)) {
    const line = rawLine.trimEnd()
    if (line.startsWith("SF:")) {
      currentFile = normalizeReportPath(line.slice(3), { repoRoot, reportPath })
      continue
    }
    if (line === "end_of_record") {
      currentFile = null
      continue
    }
    if (!currentFile || !line.startsWith("DA:")) continue
    const fields = line.slice(3).split(",")
    const number = Number.parseInt(fields[0], 10)
    const hits = Number.parseInt(fields[1], 10)
    if (Number.isFinite(number) && Number.isFinite(hits)) entries.push({ file: currentFile, line: number, hits })
  }
  return entries
}

function decodeXml(text) {
  const cdata = text.match(/^\s*<!\[CDATA\[([\s\S]*?)\]\]>\s*$/u)
  if (cdata) return cdata[1]
  return text.replace(/&(?:#(\d+)|#x([0-9a-fA-F]+)|(amp|lt|gt|quot|apos));/gu, (match, decimal, hex, named) => {
    if (decimal) return String.fromCodePoint(Number.parseInt(decimal, 10))
    if (hex) return String.fromCodePoint(Number.parseInt(hex, 16))
    if (named === "amp") return "&"
    if (named === "lt") return "<"
    if (named === "gt") return ">"
    if (named === "quot") return '"'
    return "'"
  })
}

function xmlAttribute(attributes, name) {
  const match = attributes.match(new RegExp(`\\b${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`, "u"))
  if (!match) return null
  return decodeXml(match[1] ?? match[2] ?? "")
}

export function parseCobertura(text, { repoRoot, reportPath = null }) {
  const content = text.replace(/<!--[\s\S]*?-->/gu, "")
  const sourceDirs = []
  const sourcesBlock = content.match(/<sources\b[^>]*>([\s\S]*?)<\/sources>/u)
  if (sourcesBlock) {
    for (const match of sourcesBlock[1].matchAll(/<source\b[^>]*>([\s\S]*?)<\/source>/gu)) {
      const source = decodeXml(match[1].trim())
      if (!source) continue
      if (path.isAbsolute(source)) {
        sourceDirs.push(source)
      } else {
        sourceDirs.push(path.resolve(repoRoot, source))
        if (reportPath) sourceDirs.push(path.resolve(path.dirname(path.resolve(reportPath)), source))
      }
    }
  }
  const entries = []
  for (const opening of content.matchAll(/<class\b([^>]*)>/gu)) {
    const attributes = opening[1]
    if (attributes.trimEnd().endsWith("/")) continue
    const filename = xmlAttribute(attributes, "filename")
    if (!filename) continue
    const bodyStart = opening.index + opening[0].length
    const bodyEnd = content.indexOf("</class>", bodyStart)
    if (bodyEnd === -1) continue
    const body = content.slice(bodyStart, bodyEnd)
    const file = normalizeReportPath(filename, { repoRoot, reportPath, baseDirs: sourceDirs })
    if (!file) continue
    for (const lineMatch of body.matchAll(/<line\b([^>]*?)\/?>/gu)) {
      const number = Number.parseInt(xmlAttribute(lineMatch[1], "number") ?? "", 10)
      const hits = Number.parseInt(xmlAttribute(lineMatch[1], "hits") ?? "", 10)
      if (Number.isFinite(number) && Number.isFinite(hits)) entries.push({ file, line: number, hits })
    }
  }
  return entries
}

function decodeGitQuotedPath(value) {
  if (!(value.startsWith('"') && value.endsWith('"'))) return value
  const inner = value.slice(1, -1)
  const chars = [...inner]
  const bytes = []
  for (let index = 0; index < chars.length; index += 1) {
    const ch = chars[index]
    if (ch !== "\\") {
      bytes.push(...Buffer.from(ch, "utf8"))
      continue
    }
    index += 1
    if (index >= chars.length) {
      bytes.push(0x5c)
      break
    }
    const escape = chars[index]
    if (escape === "a") bytes.push(7)
    else if (escape === "b") bytes.push(8)
    else if (escape === "t") bytes.push(9)
    else if (escape === "n") bytes.push(10)
    else if (escape === "v") bytes.push(11)
    else if (escape === "f") bytes.push(12)
    else if (escape === "r") bytes.push(13)
    else if (escape === '"') bytes.push(34)
    else if (escape === "\\") bytes.push(92)
    else if (/[0-7]/u.test(escape)) {
      let octal = escape
      for (let count = 0; count < 2 && index + 1 < chars.length && /[0-7]/u.test(chars[index + 1]); count += 1) {
        index += 1
        octal += chars[index]
      }
      bytes.push(Number.parseInt(octal, 8) & 0xff)
    } else {
      bytes.push(...Buffer.from(escape, "utf8"))
    }
  }
  return Buffer.from(bytes).toString("utf8")
}

export function parseDiffLines(diff) {
  const files = new Map()
  let currentFile = null
  let newLine = 0
  let remainingOld = 0
  let remainingNew = 0
  for (const rawLine of diff.split("\n")) {
    if (rawLine.startsWith("\\")) continue
    const hunk = rawLine.match(/^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/u)
    if (hunk) {
      newLine = Number(hunk[3])
      remainingOld = hunk[2] === undefined ? 1 : Number(hunk[2])
      remainingNew = hunk[4] === undefined ? 1 : Number(hunk[4])
      continue
    }
    if (remainingOld > 0 || remainingNew > 0) {
      if (rawLine.startsWith("+")) {
        if (currentFile) files.get(currentFile).set(newLine, rawLine.slice(1))
        newLine += 1
        remainingNew -= 1
        continue
      }
      if (rawLine.startsWith("-")) {
        remainingOld -= 1
        continue
      }
      if (rawLine.startsWith(" ")) {
        newLine += 1
        remainingOld -= 1
        remainingNew -= 1
        continue
      }
    }
    if (rawLine.startsWith("diff --git ")) {
      currentFile = null
      continue
    }
    if (rawLine.startsWith("+++ ")) {
      const target = rawLine.slice(4).replace(/\r$/u, "")
      if (target === "/dev/null") {
        currentFile = null
        continue
      }
      const unquoted = decodeGitQuotedPath(target)
      currentFile = unquoted.startsWith("b/") ? unquoted.slice(2) : unquoted
      if (!files.has(currentFile)) files.set(currentFile, new Map())
      continue
    }
  }
  return files
}

function git(args, cwd) {
  return execFileSync("git", ["-c", "core.quotePath=false", ...args], { cwd, encoding: "utf8", maxBuffer: 64 * 1024 * 1024 })
}

function addUntrackedLines(repoRoot, changed) {
  const output = git(["ls-files", "--others", "--exclude-standard", "-z"], repoRoot)
  for (const relativePath of output.split("\0").filter(Boolean)) {
    const fullPath = path.join(repoRoot, relativePath)
    let stats
    try {
      stats = statSync(fullPath)
    } catch {
      continue
    }
    if (!stats.isFile() || stats.size > 2 * 1024 * 1024) continue
    const buffer = readFileSync(fullPath)
    if (buffer.includes(0)) continue
    const lines = buffer.toString("utf8").split("\n")
    if (lines.at(-1) === "") lines.pop()
    const lineMap = new Map()
    lines.forEach((line, index) => lineMap.set(index + 1, line.replace(/\r$/u, "")))
    changed.set(toPosix(relativePath), lineMap)
  }
}

function collectChangedLines({ repoRoot, base, worktree }) {
  const mergeBase = git(["merge-base", base, "HEAD"], repoRoot).trim()
  if (!mergeBase) throw new Error(`no merge base between ${base} and HEAD`)
  const args = ["diff", "--no-renames", "--no-ext-diff", "--unified=0", "--src-prefix=a/", "--dst-prefix=b/", mergeBase]
  if (!worktree) args.push("HEAD")
  const changed = parseDiffLines(git(args, repoRoot))
  if (worktree) addUntrackedLines(repoRoot, changed)
  return changed
}

function looksExecutableLine(file, text) {
  const trimmed = text.trim()
  if (trimmed.length === 0) return false
  const extension = path.posix.extname(file).toLowerCase()
  if ([".py", ".rb", ".sh"].includes(extension)) return !trimmed.startsWith("#")
  if ([".rs", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".cts", ".go", ".java", ".c", ".cc", ".cpp", ".h", ".hpp"].includes(extension)) {
    return !(trimmed.startsWith("//") || trimmed.startsWith("/*") || trimmed.startsWith("*") || trimmed.startsWith("*/"))
  }
  return true
}

function hasExecutableChangedLines(file, lines) {
  if (!executableExtensions.has(path.posix.extname(file).toLowerCase())) return false
  for (const text of lines.values()) {
    if (looksExecutableLine(file, text)) return true
  }
  return false
}

function readReport(reportPath) {
  if (!existsSync(reportPath)) throw new Error(`coverage report not found: ${reportPath}`)
  return readFileSync(reportPath, "utf8")
}

function loadCoverage({ lcovReports, coberturaReports, repoRoot }) {
  const coverage = new Map()
  const add = (file, line, hits) => {
    if (!file || !Number.isFinite(line) || line <= 0 || !Number.isFinite(hits)) return
    let lines = coverage.get(file)
    if (!lines) {
      lines = new Map()
      coverage.set(file, lines)
    }
    lines.set(line, (lines.get(line) ?? 0) + hits)
  }
  for (const reportPath of lcovReports) {
    for (const entry of parseLcov(readReport(reportPath), { repoRoot, reportPath })) add(entry.file, entry.line, entry.hits)
  }
  for (const reportPath of coberturaReports) {
    for (const entry of parseCobertura(readReport(reportPath), { repoRoot, reportPath })) add(entry.file, entry.line, entry.hits)
  }
  return coverage
}

function requiredValue(argv, index, flag) {
  if (index >= argv.length) throw new Error(`${flag} requires a value`)
  return argv[index]
}

function parseArguments(argv) {
  const options = {
    base: "origin/develop",
    worktree: false,
    lcov: [],
    cobertura: [],
    codecovConfig: defaultCodecovConfig,
    codecovConfigExplicit: false,
    repoRoot: null,
  }
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index]
    if (arg === "--base") options.base = requiredValue(argv, ++index, arg)
    else if (arg === "--worktree") options.worktree = true
    else if (arg === "--lcov") options.lcov.push(requiredValue(argv, ++index, arg))
    else if (arg === "--cobertura") options.cobertura.push(requiredValue(argv, ++index, arg))
    else if (arg === "--codecov-config") {
      options.codecovConfig = requiredValue(argv, ++index, arg)
      options.codecovConfigExplicit = true
    } else if (arg === "--repo-root") {
      options.repoRoot = requiredValue(argv, ++index, arg)
    } else {
      throw new Error(`unknown argument: ${arg}`)
    }
  }
  return options
}

export function run(argv, cwd = process.cwd()) {
  const options = parseArguments(argv)
  const repoRoot = path.resolve(cwd, options.repoRoot ?? ".")
  const configPath = path.resolve(repoRoot, options.codecovConfig)
  let config = { paths: [], ignore: [] }
  if (existsSync(configPath)) {
    config = parseCodecovConfig(readFileSync(configPath, "utf8"))
  } else if (options.codecovConfigExplicit) {
    throw new Error(`codecov config not found: ${configPath}`)
  }
  const patchPatterns = config.paths.map(globToRegExp)
  const ignorePatterns = config.ignore.map(globToRegExp)
  const inScope = (file) => {
    if (ignorePatterns.some((pattern) => pattern.test(file))) return false
    if (patchPatterns.length === 0) return true
    return patchPatterns.some((pattern) => pattern.test(file))
  }
  const changed = collectChangedLines({ repoRoot, base: options.base, worktree: options.worktree })
  const scoped = new Map()
  for (const [file, lines] of changed) {
    if (lines.size === 0 || !inScope(file)) continue
    scoped.set(file, lines)
  }
  const coverage = loadCoverage({
    lcovReports: options.lcov.map((report) => path.resolve(repoRoot, report)),
    coberturaReports: options.cobertura.map((report) => path.resolve(repoRoot, report)),
    repoRoot,
  })
  let total = 0
  let hit = 0
  const missed = []
  const missingCoverage = []
  for (const [file, lines] of [...scoped.entries()].sort(([left], [right]) => left.localeCompare(right))) {
    const fileCoverage = coverage.get(file)
    if (!fileCoverage) {
      if (hasExecutableChangedLines(file, lines)) missingCoverage.push(file)
      continue
    }
    for (const [line, text] of [...lines.entries()].sort(([left], [right]) => left - right)) {
      const hits = fileCoverage.get(line)
      if (hits === undefined) continue
      total += 1
      if (hits > 0) hit += 1
      else missed.push({ file, line, text })
    }
  }
  if (missed.length === 0 && missingCoverage.length === 0) {
    console.log(`patch coverage: ok (${scoped.size} file(s) checked, ${hit}/${total} changed executable lines hit)`)
    return 0
  }
  for (const file of missingCoverage) console.error(`missing coverage: ${file}: changed executable lines are missing from all supplied coverage reports`)
  for (const item of missed) console.error(`${item.file}:${item.line}: ${item.text.trim()}`)
  const missingNote = missingCoverage.length > 0 ? `, ${missingCoverage.length} file(s) missing coverage` : ""
  console.error(`patch coverage: FAILED (${scoped.size} file(s) checked, ${hit}/${total} changed executable lines hit${missingNote})`)
  return 1
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    process.exitCode = run(process.argv.slice(2))
  } catch (error) {
    console.error(`patch coverage: ${error.message}`)
    process.exitCode = 2
  }
}
