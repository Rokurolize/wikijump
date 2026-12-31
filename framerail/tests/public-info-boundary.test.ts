import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { fileURLToPath } from "node:url"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

const rawInfo = {
  package: {
    name: "PUBLIC_PACKAGE_NAME_SENTINEL",
    description: "PUBLIC_PACKAGE_DESCRIPTION_SENTINEL",
    license: "PUBLIC_PACKAGE_LICENSE_SENTINEL",
    repository: "https://PUBLIC_REPOSITORY_SENTINEL.example/",
    version: "PUBLIC_PACKAGE_VERSION_SENTINEL"
  },
  compile_info: {
    built_at: "PUBLIC_BUILT_AT_SENTINEL",
    rustc_version: "PUBLIC_RUSTC_VERSION_SENTINEL",
    cargo_version: "PUBLIC_CARGO_VERSION_SENTINEL",
    endian: "PRIVATE_ENDIAN_SENTINEL",
    target: "PRIVATE_TARGET_SENTINEL",
    threads: 987654321,
    git_commit: "PUBLIC_GIT_COMMIT_SENTINEL",
    ftml_commit: "PUBLIC_FTML_COMMIT_SENTINEL"
  },
  current_time: "PRIVATE_CURRENT_TIME_SENTINEL",
  hostname: "PRIVATE_HOSTNAME_SENTINEL",
  config_path: "PRIVATE_CONFIG_PATH_SENTINEL",
  future_private_field: "PRIVATE_FUTURE_FIELD_SENTINEL"
}

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let render: typeof import("svelte/server").render
let client: typeof import("../src/lib/server/deepwell/index.ts").client
let originalClientRequest: typeof client.request
let aboutPage: SsrModuleExport
let aboutRoute: SsrModuleExport

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()

  ;({ render } = await vite.ssrLoadModule("svelte/server"))
  ;({ client } = await vite.ssrLoadModule("/src/lib/server/deepwell/index.ts"))
  originalClientRequest = client.request.bind(client)
  ;({ default: aboutPage } = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/about/+page.svelte"
  ))
  aboutRoute = await vite.ssrLoadModule(
    "/src/routes/(native)/[x+2d]/about/+page.server.ts"
  )
})

after(async () => {
  if (client && originalClientRequest) client.request = originalClientRequest
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

test("GET /-/about projects Deepwell info to its public fields", async () => {
  client.request = async (method) => {
    if (method === "info") return rawInfo
    if (method === "translate") return {}
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const data = await aboutRoute.load({
    parent: async () => ({ locales: ["en-US", "en"] })
  })

  assert.deepEqual(data.backend, {
    package: {
      name: "PUBLIC_PACKAGE_NAME_SENTINEL",
      description: "PUBLIC_PACKAGE_DESCRIPTION_SENTINEL",
      license: "PUBLIC_PACKAGE_LICENSE_SENTINEL",
      repository: "https://PUBLIC_REPOSITORY_SENTINEL.example/",
      version: "PUBLIC_PACKAGE_VERSION_SENTINEL"
    },
    compile_info: {
      rustc_version: "PUBLIC_RUSTC_VERSION_SENTINEL",
      cargo_version: "PUBLIC_CARGO_VERSION_SENTINEL",
      built_at: "PUBLIC_BUILT_AT_SENTINEL",
      git_commit: "PUBLIC_GIT_COMMIT_SENTINEL",
      ftml_commit: "PUBLIC_FTML_COMMIT_SENTINEL"
    }
  })

  const body = render(aboutPage, { props: { data } }).body
  assert.match(body, /PUBLIC_PACKAGE_NAME_SENTINEL/u)
  assert.match(body, /PUBLIC_RUSTC_VERSION_SENTINEL/u)
  assert.match(body, /PUBLIC_CARGO_VERSION_SENTINEL/u)
  assert.match(body, /PUBLIC_BUILT_AT_SENTINEL/u)
  assert.ok(
    body.includes(
      'href="https://github.com/Rokurolize/wikijump/commit/PUBLIC_GIT_COMMIT_SENTINEL"'
    )
  )
  assert.ok(
    body.includes(
      'href="https://github.com/Rokurolize/ftml/commit/PUBLIC_FTML_COMMIT_SENTINEL"'
    )
  )
  assert.doesNotMatch(body, /PRIVATE_[A-Z_]+_SENTINEL/u)
  assert.doesNotMatch(body, /<textarea\b/u)
})

test("GET /-/about caches info per locale within TTL, resets on transport change, and bounds entries", async () => {
  let infoCalls = 0
  let translateCalls = 0
  client.request = async (method) => {
    if (method === "info") {
      infoCalls += 1
      return rawInfo
    }
    if (method === "translate") {
      translateCalls += 1
      return {}
    }
    throw new Error(`Unexpected Deepwell method ${method}`)
  }

  const originalNow = Date.now
  let fakeNow = 1_000_000
  Date.now = () => fakeNow
  try {
    const first = await aboutRoute.load({
      parent: async () => ({ locales: ["en-US", "en"] })
    })
    const second = await aboutRoute.load({
      parent: async () => ({ locales: ["en-US", "en"] })
    })
    assert.deepEqual(second, first)
    assert.equal(infoCalls, 1)
    assert.equal(translateCalls, 1)

    fakeNow += 60_001
    await aboutRoute.load({
      parent: async () => ({ locales: ["en-US", "en"] })
    })
    assert.equal(infoCalls, 2)

    for (let index = 0; index < 32; index += 1) {
      await aboutRoute.load({
        parent: async () => ({ locales: [`x-loc-${index}`] })
      })
    }
    const callsAfterFill = infoCalls
    await aboutRoute.load({
      parent: async () => ({ locales: ["en-US", "en"] })
    })
    assert.equal(infoCalls, callsAfterFill + 1)

    client.request = async (method) => {
      if (method === "info") {
        infoCalls += 1
        return rawInfo
      }
      if (method === "translate") return {}
      throw new Error(`Unexpected Deepwell method ${method}`)
    }
    await aboutRoute.load({
      parent: async () => ({ locales: ["en-US", "en"] })
    })
    assert.equal(infoCalls, callsAfterFill + 2)
  } finally {
    Date.now = originalNow
  }
})
