import { statSync } from "node:fs"
import { registerHooks } from "node:module"
import { fileURLToPath, pathToFileURL } from "node:url"

const libraryRoot = fileURLToPath(new URL("../src/lib/", import.meta.url))
const sourceRoot = fileURLToPath(new URL("../src/", import.meta.url))

const candidates = (base: string) => [
  base,
  `${base}.ts`,
  `${base}/index.ts`,
  ...(base.endsWith(".js") ? [`${base.slice(0, -".js".length)}.ts`] : [])
]

const fileUrl = (base: string) => {
  for (const candidate of candidates(base)) {
    if (statSync(candidate, { throwIfNoEntry: false })?.isFile()) {
      return pathToFileURL(candidate).href
    }
  }
  return null
}

const dataModule = (source: string) =>
  `data:text/javascript,${encodeURIComponent(source)}`

export const registerNodeTestModuleHooks = () =>
  registerHooks({
    resolve(specifier, context, nextResolve) {
      if (specifier === "sveltekit-superforms") {
        return {
          url: dataModule(
            "export default class TestSvelteComponent {};" +
              "export const fail=()=>({});" +
              "export const superValidate=async()=>({});" +
              "export const withFiles=(value)=>value;"
          ),
          shortCircuit: true
        }
      }
      if (specifier === "sveltekit-superforms/adapters") {
        return {
          url: dataModule("export const valibot=(schema)=>schema;"),
          shortCircuit: true
        }
      }

      let base: string | null = null
      if (specifier.startsWith("$lib/")) {
        base = `${libraryRoot}${specifier.slice("$lib/".length)}`
      } else if (
        specifier.startsWith(".") &&
        context.parentURL?.startsWith("file:") &&
        fileURLToPath(context.parentURL).startsWith(sourceRoot)
      ) {
        base = fileURLToPath(new URL(specifier, context.parentURL))
      }
      if (base !== null) {
        const resolved = fileUrl(base)
        if (resolved) return { url: resolved, shortCircuit: true }
      }
      return nextResolve(specifier, context)
    },
    load(url, context, nextLoad) {
      if (url.endsWith(".svelte") && url.startsWith(`file://${sourceRoot}`)) {
        return {
          format: "module",
          source: "export default class TestSvelteComponent {}",
          shortCircuit: true
        }
      }
      return nextLoad(url, context)
    }
  })
