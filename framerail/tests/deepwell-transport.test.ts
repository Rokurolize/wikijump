import assert from "node:assert/strict"
import { after, before, test } from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

let vite: Awaited<ReturnType<typeof createTestViteServer>>
let sendJsonRpcRequest: typeof import("../src/lib/server/deepwell/index.ts").sendJsonRpcRequest
const previousRpcToken = process.env.DEEPWELL_RPC_TOKEN

before(async () => {
  process.env.DEEPWELL_RPC_TOKEN = "0".repeat(64)
  vite = await createTestViteServer()
  ;({ sendJsonRpcRequest } = await vite.ssrLoadModule(
    "/src/lib/server/deepwell/index.ts"
  ))
})

after(async () => {
  if (vite) await vite.close()
  if (previousRpcToken === undefined) delete process.env.DEEPWELL_RPC_TOKEN
  else process.env.DEEPWELL_RPC_TOKEN = previousRpcToken
})

test("Deepwell RPC transport forwards a signal and clears its timeout", async (t) => {
  const originalFetch = globalThis.fetch
  t.after(() => {
    globalThis.fetch = originalFetch
  })

  let receivedSignal: AbortSignal | undefined
  globalThis.fetch = async (_url, init) => {
    receivedSignal = init?.signal ?? undefined
    return new Response(JSON.stringify({ jsonrpc: "2.0", id: 1, result: {} }), {
      headers: { "content-type": "application/json" }
    })
  }

  await sendJsonRpcRequest({ jsonrpc: "2.0", id: 1, method: "ping", params: {} }, {}, 20)
  assert.ok(receivedSignal instanceof AbortSignal)
  assert.equal(receivedSignal!.aborted, false)
})

test("Deepwell RPC transport converts an abort into a stable timeout error", async (t) => {
  const originalFetch = globalThis.fetch
  t.after(() => {
    globalThis.fetch = originalFetch
  })

  globalThis.fetch = async (_url, init) =>
    await new Promise<Response>((_resolve, reject) => {
      init?.signal?.addEventListener("abort", () => {
        const error = new Error("aborted")
        error.name = "AbortError"
        reject(error)
      })
    })

  await assert.rejects(
    sendJsonRpcRequest({ jsonrpc: "2.0", id: 2, method: "ping", params: {} }, {}, 1),
    /DEEPWELL RPC transport timed out/u
  )
})

test("Deepwell RPC transport preserves HTTP errors", async (t) => {
  const originalFetch = globalThis.fetch
  t.after(() => {
    globalThis.fetch = originalFetch
  })

  globalThis.fetch = async () => new Response(null, { status: 503 })

  await assert.rejects(
    sendJsonRpcRequest({ jsonrpc: "2.0", id: 3, method: "ping", params: {} }, {}, 20),
    /DEEPWELL RPC transport returned HTTP 503/u
  )
})
