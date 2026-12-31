import assert from "node:assert/strict"
import { existsSync, readFileSync, statSync } from "node:fs"
import path from "node:path"
import test from "node:test"
import ts from "typescript"
import zlib from "node:zlib"

const framerailRoot = path.resolve(import.meta.dirname, "..")
const sourceRoot = path.join(framerailRoot, "src")
const outputRoot = path.join(framerailRoot, ".svelte-kit/output")

const scriptSource = (file: string) => {
  const source = readFileSync(file, "utf8")
  if (!file.endsWith(".svelte")) return source
  return [...source.matchAll(/<script\b[^>]*>([\s\S]*?)<\/script>/giu)]
    .map((match) => match[1])
    .join("\n")
}

const staticImportSpecifiers = (file: string): string[] => {
  const sourceFile = ts.createSourceFile(
    file,
    scriptSource(file),
    ts.ScriptTarget.Latest,
    true,
    ts.ScriptKind.TS
  )
  const specifiers: string[] = []
  const visit = (node: ts.Node) => {
    if (
      ts.isImportDeclaration(node) &&
      !node.importClause?.isTypeOnly &&
      ts.isStringLiteral(node.moduleSpecifier)
    ) {
      specifiers.push(node.moduleSpecifier.text)
    }
    if (
      ts.isExportDeclaration(node) &&
      !node.isTypeOnly &&
      node.moduleSpecifier &&
      ts.isStringLiteral(node.moduleSpecifier)
    ) {
      specifiers.push(node.moduleSpecifier.text)
    }
    ts.forEachChild(node, visit)
  }
  visit(sourceFile)
  return specifiers
}

const existingFile = (candidate: string): string | null => {
  if (!candidate.startsWith(sourceRoot)) return null
  const variants = [candidate]
  if (candidate.endsWith(".js")) variants.push(`${candidate.slice(0, -3)}.ts`)
  if (!/\.(?:ts|js|svelte)$/u.test(candidate)) {
    variants.push(
      `${candidate}.ts`,
      `${candidate}.svelte`,
      `${candidate}.js`,
      path.join(candidate, "index.ts"),
      path.join(candidate, "index.svelte")
    )
  }
  for (const variant of variants) {
    if (existsSync(variant) && statSync(variant).isFile()) return variant
  }
  return null
}

const resolveSourceImport = (specifier: string, importer: string): string | null => {
  if (
    specifier.startsWith("$app/") ||
    specifier.startsWith("$assets/") ||
    specifier.endsWith(".css") ||
    specifier.includes("?")
  ) {
    return null
  }
  if (specifier.startsWith("$lib/")) {
    return existingFile(path.join(sourceRoot, "lib", specifier.slice("$lib/".length)))
  }
  if (specifier.startsWith(".")) {
    return existingFile(path.resolve(path.dirname(importer), specifier))
  }
  return null
}

const eagerSourceClosure = (entries: string[]): Set<string> => {
  const seen = new Set<string>()
  const queue = entries.map((entry) => path.join(sourceRoot, entry))
  for (let index = 0; index < queue.length; index += 1) {
    const file = queue[index]
    if (seen.has(file)) continue
    seen.add(file)
    for (const specifier of staticImportSpecifiers(file)) {
      const resolved = resolveSourceImport(specifier, file)
      if (resolved && !seen.has(resolved)) queue.push(resolved)
    }
  }
  return seen
}

test("article chrome does not eagerly reach deferred interaction implementations", () => {
  const closure = eagerSourceClosure([
    "routes/(app)/+layout.svelte",
    "routes/(app)/[slug]/[...extra]/PageView.svelte"
  ])
  for (const reachable of [
    "lib/wikidot/wikidot-rate-action-html.ts",
    "lib/wikidot/localized-editor-label.ts",
    "lib/wikidot/page-lock-status-labels.ts",
    "lib/site-settings.ts"
  ]) {
    assert.ok(
      closure.has(path.join(sourceRoot, reachable)),
      `${reachable} remains reachable in the eager source closure`
    )
  }
  const forbidden = [
    "lib/wikidot/page-content-behaviors-runtime.ts",
    "lib/wikidot/document-behaviors-runtime.ts",
    "lib/wikidot/wikidot-legacy-actions.ts",
    "lib/wikidot/wikidot-membership-actions.ts",
    "lib/wikidot/wikidot-gallery-lightbox.ts",
    "lib/wikidot/wikidot-site-changes.ts",
    "lib/wikidot/wikidot-tabviews.ts",
    "lib/wikidot/wikidot-toc.ts",
    "lib/wikidot/wikidot-footnotes.ts",
    "lib/wikidot/wikidot-edit-sections.ts",
    "lib/wikidot/offline-page-offsets.ts",
    "lib/wikidot/wikidot-categories.ts",
    "lib/wikidot/wikidot-new-page-helper.ts",
    "lib/wikidot/wikidot-hovertips.ts",
    "lib/wikidot/wikidot-odates.ts",
    "lib/wikidot/wikidot-timers.ts",
    "lib/wikidot/wikidot-math-copy.ts",
    "lib/wikidot/wikidot-equation-references.ts",
    "lib/wikidot/wikidot-reference-previews.ts",
    "lib/wikidot/editor-labels.ts",
    "lib/wikidot/editor-labels-client.ts",
    "routes/(app)/[slug]/[...extra]/PagePaneContent.svelte"
  ]
  assert.deepEqual(
    forbidden.filter((file) => closure.has(path.join(sourceRoot, file))),
    []
  )
})

const clientFileSize = (file: string) => {
  const contents = readFileSync(path.join(outputRoot, "client", file))
  return { raw: contents.length, gzip: zlib.gzipSync(contents).length }
}

const manifestImports = (text: string) => {
  const match =
    /client: \{start:"[^"]+",app:"[^"]+",imports:\[(.*?)\],stylesheets/su.exec(text)
  assert.ok(match, "client import list exists in the built manifest")
  return [...match[1].matchAll(/"([^"]+)"/gu)].map((match) => match[1])
}

const nodeImports = (node: number) => {
  const text = readFileSync(
    path.join(outputRoot, "server", "nodes", `${node}.js`),
    "utf8"
  )
  const match = /export const imports = \[(.*?)\];/su.exec(text)
  assert.ok(match, `client import list exists for node ${node}`)
  return [...match[1].matchAll(/"([^"]+)"/gu)].map((match) => match[1])
}

const routeNodes = (manifest: string, routeId: string): number[] => {
  const escaped = routeId.replace(/[.*+?^${}()|[\]\\]/gu, "\\$&")
  const match = new RegExp(
    `id: "${escaped}"[\\s\\S]*?page: \\{ layouts: \\[([^\\]]*)\\][^}]*leaf: ([0-9]+)`,
    "u"
  ).exec(manifest)
  assert.ok(match, `route ${routeId} exists in the built manifest`)
  return [
    ...new Set([
      ...match[1]
        .split(",")
        .map((part) => Number(part.trim()))
        .filter(Number.isFinite),
      Number(match[2])
    ])
  ]
}

const routeClientBytes = (manifest: string, routeId: string) => {
  const files = new Set(manifestImports(manifest))
  for (const node of routeNodes(manifest, routeId)) {
    for (const file of nodeImports(node)) files.add(file)
  }
  let raw = 0
  let gzip = 0
  for (const file of files) {
    const size = clientFileSize(file)
    raw += size.raw
    gzip += size.gzip
  }
  return { raw, gzip }
}

test("production article route stays within the initial client bundle budget", (t) => {
  const manifestPath = path.join(outputRoot, "server", "manifest.js")
  if (!existsSync(manifestPath)) {
    t.skip("run `pnpm build` first")
    return
  }
  const manifest = readFileSync(manifestPath, "utf8")
  const article = routeClientBytes(manifest, "/(app)/[slug]/[...extra]")
  assert.ok(
    article.raw <= 305_000,
    `article raw initial JS ${article.raw} exceeds 305000 bytes`
  )
  assert.ok(
    article.gzip <= 108_000,
    `article gzip initial JS ${article.gzip} exceeds 108000 bytes`
  )
})
