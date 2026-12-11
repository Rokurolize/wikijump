import { readFile } from "node:fs/promises"
import { basename } from "node:path"

import type { Plugin } from "vite"

import { extractSvelteComponentDocs } from "./extract-docs.ts"

const DOCS_QUERY = "?docs"

export function svelteDocsPlugin(): Plugin {
  return {
    name: "wikijump-svelte-docs",
    enforce: "pre",
    async load(id) {
      if (!id.endsWith(DOCS_QUERY)) return null
      const filePath = id.slice(0, -DOCS_QUERY.length)
      if (!filePath.endsWith(".svelte")) return null

      const source = await readFile(filePath, "utf8")
      const componentName = basename(filePath, ".svelte")
      const docs = extractSvelteComponentDocs(source, componentName)

      return [
        `import component from ${JSON.stringify(filePath)};`,
        `export const docs = ${JSON.stringify(docs)};`,
        "export { component };",
        "export default { component, docs };"
      ].join("\n")
    }
  }
}
