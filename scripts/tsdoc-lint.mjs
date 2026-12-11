#!/usr/bin/env node
/**
 * TSDoc conformance validator and ESLint plugin for Framerail TypeScript
 * sources.
 */

import { readdirSync, readFileSync, statSync } from "node:fs"
import { extname, join, resolve } from "node:path"
import { fileURLToPath } from "node:url"

export const ALLOWED_TSDOC_TAGS = new Set([
  "@alpha",
  "@beta",
  "@decorator",
  "@defaultValue",
  "@deprecated",
  "@eventProperty",
  "@example",
  "@experimental",
  "@inheritDoc",
  "@internal",
  "@label",
  "@link",
  "@override",
  "@packageDocumentation",
  "@param",
  "@privateRemarks",
  "@public",
  "@readonly",
  "@remarks",
  "@returns",
  "@sealed",
  "@see",
  "@svelte",
  "@throws",
  "@typeParam",
  "@virtual",
  "@wikidot"
])

/**
 * Validates a single TSDoc block comment body (without outer slash-star
 * delimiters).
 *
 * @param commentValue - Raw text inside `/** ... *\/`
 * @returns List of TSDoc conformance violation messages
 */
export function validateTsdocComment(commentValue) {
  const violations = []
  const lines = commentValue.split(/\r?\n/u).map((line) => line.replace(/^\s*\* ?/u, ""))
  let inFence = false

  for (const line of lines) {
    const trimmed = line.trim()
    if (trimmed.startsWith("```")) {
      inFence = !inFence
      continue
    }
    if (inFence) continue

    if (/^@return\b(?!s\b)/u.test(trimmed)) {
      violations.push("Use TSDoc '@returns' instead of JSDoc '@return'.")
    }

    if (/^@(?:param|returns|throws|typeParam)\s+\{[^}]+\}/u.test(trimmed)) {
      violations.push(
        "Omit JSDoc '{Type}' annotations in TSDoc tags; rely on TypeScript types instead."
      )
    }

    const paramMatch = trimmed.match(/^@param\s+([A-Za-z_$][\w$]*)(.*)$/u)
    if (paramMatch) {
      const rest = paramMatch[2].trim()
      if (rest.length > 0 && !rest.startsWith("-")) {
        violations.push(
          `TSDoc '@param ${paramMatch[1]}' must separate the description with a hyphen ('-').`
        )
      }
    }

    const tagMatch = trimmed.match(/^(@[A-Za-z][A-Za-z0-9]*)\b/u)
    if (tagMatch && !ALLOWED_TSDOC_TAGS.has(tagMatch[1])) {
      violations.push(`Unsupported TSDoc tag '${tagMatch[1]}'.`)
    }

    const inlineLinks = trimmed.match(/\{@link\b[^}]*$/u)
    if (inlineLinks) {
      violations.push("Unclosed inline '{@link ...}' TSDoc tag.")
    }
  }

  return violations
}

/**
 * Extracts and validates all TSDoc comments from TypeScript source text.
 *
 * @param source - TypeScript file content
 * @returns Array of `{ line, message }` diagnostics
 */
export function lintTsdocSource(source) {
  const diagnostics = []
  const docCommentPattern = /\/\*\*([\s\S]*?)\*\//gu
  let match
  while ((match = docCommentPattern.exec(source)) !== null) {
    const line = source.slice(0, match.index).split("\n").length
    for (const message of validateTsdocComment(match[1])) {
      diagnostics.push({ line, message })
    }
  }
  return diagnostics
}

export const tsdocPlugin = {
  rules: {
    syntax: {
      meta: {
        type: "suggestion",
        docs: {
          description: "Enforce TSDoc comment syntax on TypeScript doc comments"
        },
        schema: []
      },
      create(context) {
        return {
          Program() {
            const sourceCode = context.sourceCode
            for (const comment of sourceCode.getAllComments()) {
              if (comment.type !== "Block" || !comment.value.startsWith("*")) continue
              const body = comment.value.slice(1)
              for (const message of validateTsdocComment(body)) {
                context.report({
                  loc: comment.loc,
                  message
                })
              }
            }
          }
        }
      }
    }
  }
}

function collectTsFiles(dir, results = []) {
  for (const entry of readdirSync(dir)) {
    if (entry === "node_modules" || entry === ".svelte-kit" || entry === "build") continue
    const full = join(dir, entry)
    const stat = statSync(full)
    if (stat.isDirectory()) {
      collectTsFiles(full, results)
    } else if (extname(full) === ".ts" && !full.endsWith(".d.ts")) {
      results.push(full)
    }
  }
  return results
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const roots = process.argv.slice(2)
  const targets = roots.length > 0 ? roots.map((r) => resolve(r)) : [resolve("src")]
  let totalErrors = 0
  for (const target of targets) {
    const files = statSync(target).isDirectory() ? collectTsFiles(target) : [target]
    for (const file of files) {
      const diags = lintTsdocSource(readFileSync(file, "utf8"))
      for (const diag of diags) {
        console.error(`${file}:${diag.line}: ${diag.message}`)
        totalErrors += 1
      }
    }
  }
  if (totalErrors > 0) {
    process.exitCode = 1
  }
}
