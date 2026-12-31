import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import test from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const globalWithServerInfo = globalThis as typeof globalThis & {
  serverInfo?: Record<string, string | null>
}
const previousServerInfo = globalWithServerInfo.serverInfo
globalWithServerInfo.serverInfo = {
  pnpmVersion: "12.28.0",
  frontendGitCommit: "0000000000000000000000000000000000000000",
  frontendName: "framerail",
  frontendVersion: "0.0.0",
  frontendDescription: "test",
  frontendRepository: "https://example.test/wikijump",
  frontendLicense: "AGPL-3.0-or-later"
}

const viteEnvHook = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "$lib/vite-env.d.ts") {
      return { url: "data:text/javascript,export {}", shortCircuit: true }
    }
    return nextResolve(specifier, context)
  }
})
const moduleHooks = registerNodeTestModuleHooks()
const { client } = await import("../src/lib/server/deepwell/index.ts")
const aboutRoute = await import("../src/routes/(native)/[x+2d]/about/+page.server.ts")
moduleHooks.deregister()
viteEnvHook.deregister()

const rawInfo = {
  package: {
    name: "deepwell-test",
    description: "Deepwell test",
    license: "AGPL-3.0-or-later",
    repository: "https://example.test/deepwell",
    version: "0.0.0"
  },
  compile_info: {
    built_at: "2026-12-31T00:00:00Z",
    rustc_version: "rustc test",
    cargo_version: "cargo test",
    git_commit: "1111111111111111111111111111111111111111",
    ftml_commit: "2222222222222222222222222222222222222222"
  }
}

test.after(() => {
  if (previousServerInfo === undefined) delete globalWithServerInfo.serverInfo
  else globalWithServerInfo.serverInfo = previousServerInfo
})

test("GET /-/about caches info per locale within TTL, resets on transport change, and bounds entries", async () => {
  const originalRequest = client.request.bind(client)
  const originalNow = Date.now
  let infoCalls = 0
  let translateCalls = 0
  let fakeNow = 1_000_000
  Date.now = () => fakeNow
  client.request = (async (method: string) => {
    if (method === "info") {
      infoCalls += 1
      return rawInfo
    }
    if (method === "translate") {
      translateCalls += 1
      return {}
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }) as typeof client.request

  try {
    const parent = async () => ({ locales: ["en-US", "en"] })
    const first = await aboutRoute.load({
      parent: parent as Parameters<typeof aboutRoute.load>[0]["parent"]
    })
    const second = await aboutRoute.load({
      parent: parent as Parameters<typeof aboutRoute.load>[0]["parent"]
    })
    assert.deepEqual(second, first)
    assert.equal(infoCalls, 1)
    assert.equal(translateCalls, 1)

    fakeNow += 60_001
    await aboutRoute.load({
      parent: parent as Parameters<typeof aboutRoute.load>[0]["parent"]
    })
    assert.equal(infoCalls, 2)

    for (let index = 0; index < 32; index += 1) {
      await aboutRoute.load({
        parent: (async () => ({ locales: [`x-loc-${index}`] })) as Parameters<
          typeof aboutRoute.load
        >[0]["parent"]
      })
    }
    const callsAfterFill = infoCalls
    await aboutRoute.load({
      parent: parent as Parameters<typeof aboutRoute.load>[0]["parent"]
    })
    assert.equal(infoCalls, callsAfterFill + 1)

    client.request = (async (method: string) => {
      if (method === "info") {
        infoCalls += 1
        return rawInfo
      }
      if (method === "translate") return {}
      throw new Error(`Unexpected Deepwell method ${method}`)
    }) as typeof client.request
    await aboutRoute.load({
      parent: parent as Parameters<typeof aboutRoute.load>[0]["parent"]
    })
    assert.equal(infoCalls, callsAfterFill + 2)
  } finally {
    Date.now = originalNow
    client.request = originalRequest
  }
})
