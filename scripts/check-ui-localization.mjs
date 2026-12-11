#!/usr/bin/env node
import { readdirSync, readFileSync, statSync } from "node:fs"
import { extname, join, resolve } from "node:path"
import { fileURLToPath } from "node:url"

const ROOT = resolve(fileURLToPath(import.meta.url), "..", "..")
const UI_EXTS = new Set([".svelte", ".ts", ".js", ".ftl"])
const UNTRANSLATED_RE = /\b(?:UT|UNTRANSLATED):/

function walk(dir, out = []) {
  for (const entry of readdirSync(dir)) {
    if (entry === "node_modules" || entry === ".svelte-kit" || entry === "target") continue
    const full = join(dir, entry)
    const st = statSync(full)
    if (st.isDirectory()) {
      walk(full, out)
    } else if (UI_EXTS.has(extname(entry))) {
      out.push(full)
    }
  }
  return out
}

export function auditUiLocalization(rootDir = ROOT) {
  const violations = []
  const scanRoots = [join(rootDir, "framerail", "src"), join(rootDir, "locales", "fluent")]

  for (const scanRoot of scanRoots) {
    for (const file of walk(scanRoot)) {
      if (file.endsWith("unified-l10n.ts")) continue
      const lines = readFileSync(file, "utf8").split("\n")
      lines.forEach((line, idx) => {
        if (UNTRANSLATED_RE.test(line)) {
          violations.push({
            file: file.slice(rootDir.length + 1),
            line: idx + 1,
            reason: "Found UT:/UNTRANSLATED: marker in UI/localization source"
          })
        }
      })
    }
  }

  const fluentDir = join(rootDir, "locales", "fluent")
  for (const domain of readdirSync(fluentDir)) {
    const domainPath = join(fluentDir, domain)
    if (!statSync(domainPath).isDirectory()) continue
    const files = readdirSync(domainPath)
    if (!files.includes("en.ftl")) {
      violations.push({
        file: `locales/fluent/${domain}`,
        line: 1,
        reason: "Missing baseline en.ftl catalog for domain"
      })
    }
  }

  return violations
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const violations = auditUiLocalization()
  if (violations.length > 0) {
    for (const v of violations) {
      console.error(`${v.file}:${v.line}: ${v.reason}`)
    }
    process.exit(1)
  }
  console.log("UI localization check passed: 0 UT:/UNTRANSLATED: markers, all Fluent domains have en.ftl.")
}
