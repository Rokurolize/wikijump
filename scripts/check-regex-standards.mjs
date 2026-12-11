#!/usr/bin/env node
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import { fileURLToPath } from "node:url"

const FORBIDDEN_PATTERNS = [
  { name: "pcre-atomic-group", re: /\(\?>/ },
  { name: "pcre-possessive-quantifier", re: /(?:\+\+|\*\+)/ },
  { name: "pcre-backreference", re: /\\[1-9]/ }
]

export function auditRegexSource(source) {
  const findings = []
  const regexLiteralRe = /Regex::new\(r#*"([^"]+)"#*\)/g
  for (const match of source.matchAll(regexLiteralRe)) {
    const pattern = match[1]
    for (const rule of FORBIDDEN_PATTERNS) {
      if (rule.re.test(pattern)) {
        findings.push({ rule: rule.name, pattern })
      }
    }
  }
  return findings
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const files = process.argv.slice(2)
  let count = 0
  for (const file of files) {
    const findings = auditRegexSource(readFileSync(file, "utf8"))
    for (const f of findings) {
      console.error(`${file}: ${f.rule} in ${f.pattern}`)
      count += 1
    }
  }
  process.exit(count > 0 ? 1 : 0)
}
