import assert from "node:assert/strict"
import { readdirSync, readFileSync } from "node:fs"
import path from "node:path"
import test from "node:test"
import { fileURLToPath } from "node:url"

import ts from "typescript"

const TESTS_ROOT = fileURLToPath(new URL(".", import.meta.url))
const SOURCE_EXTENSIONS = new Set([".ts", ".mjs", ".js"])
const LEGACY_JITI_ALLOWLIST = ["xmlrpc-parser-dispatch-equivalence.test.ts"]

function isJitiSpecifier(node: ts.Expression | undefined): boolean {
  if (!node) return false
  if (!ts.isStringLiteral(node) && !ts.isNoSubstitutionTemplateLiteral(node)) {
    return false
  }
  return node.text === "jiti" || node.text.startsWith("jiti/")
}

function collectJitiUsages(source: string, fileName: string): string[] {
  const scriptKind = fileName.endsWith(".ts") ? ts.ScriptKind.TS : ts.ScriptKind.JS
  const sourceFile = ts.createSourceFile(
    fileName,
    source,
    ts.ScriptTarget.Latest,
    true,
    scriptKind
  )
  const hits: string[] = []
  const record = (node: ts.Node, label: string) => {
    const { line } = sourceFile.getLineAndCharacterOfPosition(node.getStart(sourceFile))
    hits.push(`${fileName}:${line + 1} (${label})`)
  }

  const visit = (node: ts.Node) => {
    if (ts.isImportDeclaration(node) && isJitiSpecifier(node.moduleSpecifier)) {
      record(node, `import from "${(node.moduleSpecifier as ts.StringLiteral).text}"`)
    } else if (ts.isExportDeclaration(node) && isJitiSpecifier(node.moduleSpecifier)) {
      record(node, `export from "${(node.moduleSpecifier as ts.StringLiteral).text}"`)
    } else if (ts.isCallExpression(node)) {
      if (
        node.expression.kind === ts.SyntaxKind.ImportKeyword &&
        isJitiSpecifier(node.arguments[0])
      ) {
        record(node, `dynamic import("${(node.arguments[0] as ts.StringLiteral).text}")`)
      } else if (
        ts.isIdentifier(node.expression) &&
        node.expression.text === "require" &&
        isJitiSpecifier(node.arguments[0])
      ) {
        record(node, `require("${(node.arguments[0] as ts.StringLiteral).text}")`)
      }
    } else if (ts.isIdentifier(node) && node.text === "createJiti") {
      record(node, "createJiti identifier")
    }
    ts.forEachChild(node, visit)
  }

  visit(sourceFile)
  return hits
}

function listTestSourceFiles(directory: string): string[] {
  const files: string[] = []
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const fullPath = path.join(directory, entry.name)
    if (entry.isDirectory()) {
      files.push(...listTestSourceFiles(fullPath))
    } else if (entry.isFile() && SOURCE_EXTENSIONS.has(path.extname(entry.name))) {
      files.push(fullPath)
    }
  }
  return files
}

test("jiti AST guard catches executable usage and ignores comments and strings", () => {
  assert.deepEqual(
    collectJitiUsages(
      [
        '// Do not use createJiti or from "jiti" or import("jiti")',
        '/* jiti import("jiti") createJiti */',
        'export const note = "avoid createJiti and from \\"jiti\\""'
      ].join("\n"),
      "clean.ts"
    ),
    []
  )
  assert.equal(collectJitiUsages('import { createJiti } from "jiti"', "a.ts").length, 2)
  assert.equal(collectJitiUsages('import loader from "jiti"', "b.ts").length, 1)
  assert.equal(collectJitiUsages('await import("jiti")', "c.mjs").length, 1)
  assert.equal(collectJitiUsages('export { x } from "jiti/lib"', "d.ts").length, 1)
  assert.equal(collectJitiUsages('const j = require("jiti")', "e.js").length, 1)
  assert.equal(collectJitiUsages("const x = createJiti(url)", "f.ts").length, 1)
})

test("framerail/tests does not introduce jiti or createJiti usage", () => {
  const matchingFiles: string[] = []
  const details: string[] = []

  for (const file of listTestSourceFiles(TESTS_ROOT)) {
    const relative = path.relative(TESTS_ROOT, file).split(path.sep).join("/")
    const hits = collectJitiUsages(readFileSync(file, "utf8"), relative)
    if (hits.length > 0) {
      matchingFiles.push(relative)
      details.push(...hits)
    }
  }

  matchingFiles.sort()
  assert.deepEqual(
    matchingFiles,
    [...LEGACY_JITI_ALLOWLIST].sort(),
    `Unexpected jiti/createJiti usage under framerail/tests (jiti breaks V8 LCOV line mappings):\n${details.join("\n")}`
  )
})
