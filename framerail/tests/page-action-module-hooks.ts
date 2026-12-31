import { readFileSync } from "node:fs"
import { registerHooks } from "node:module"
import { fileURLToPath } from "node:url"

import ts from "typescript"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const sourceRoot = fileURLToPath(new URL("../src/", import.meta.url))

export const registerPageActionModuleHooks = (superformsStubUrl?: string) => {
  const baseHooks = registerNodeTestModuleHooks()
  const stubHooks = registerHooks({
    resolve(specifier, context, nextResolve) {
      if (
        superformsStubUrl !== undefined &&
        (specifier === "sveltekit-superforms" ||
          specifier === "sveltekit-superforms/adapters")
      ) {
        return { url: superformsStubUrl, shortCircuit: true }
      }
      return nextResolve(specifier, context)
    },
    load(url, context, nextLoad) {
      if (url.startsWith("file:") && url.endsWith(".ts")) {
        const path = fileURLToPath(url)
        if (path.startsWith(sourceRoot)) {
          const source = readFileSync(path, "utf8")
          if (/^\s*export\s+enum\s+[A-Z]/m.test(source)) {
            const output = ts.transpileModule(source, {
              compilerOptions: {
                module: ts.ModuleKind.ESNext,
                target: ts.ScriptTarget.ES2022,
                inlineSourceMap: true,
                inlineSources: true
              },
              fileName: path
            })
            return { format: "module", source: output.outputText, shortCircuit: true }
          }
        }
      }
      return nextLoad(url, context)
    }
  })
  return {
    deregister() {
      stubHooks.deregister()
      baseHooks.deregister()
    }
  }
}
