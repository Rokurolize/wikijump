import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { after, afterEach, describe, test } from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

type RequestFn = (method: string, params: unknown, context: unknown) => Promise<unknown>

interface RecordedCall {
  method: string
  params: unknown
  context: unknown
}

const hooks = registerNodeTestModuleHooks()
const deepwellStubUrl = `data:text/javascript,${encodeURIComponent(
  "export const client = { request: async () => { throw new Error('unconfigured test RPC') } }"
)}`
const deepwellHooks = registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier === "$lib/server/deepwell") {
      return { url: deepwellStubUrl, shortCircuit: true }
    }
    return nextResolve(specifier, context)
  }
})
const { client } = (await import(deepwellStubUrl)) as unknown as {
  client: { request: RequestFn }
}
const pageTranslation = await import("../src/lib/server/deepwell/page-translation.ts")
const userBlock = await import("../src/lib/server/deepwell/user-block.ts")

const originalClientRequest = client.request
const requestContext = {
  sessionToken: "test-session-token",
  siteId: 17,
  page: "example"
}

const recordCalls = (calls: RecordedCall[], response: unknown): RequestFn => {
  return async (method, params, context) => {
    calls.push({ method, params, context })
    return response
  }
}

describe("Deepwell page translation and user block adapters", () => {
  afterEach(() => {
    client.request = originalClientRequest
  })

  after(() => {
    deepwellHooks.deregister()
    hooks.deregister()
  })

  test("pageTranslationGet resolves numeric page ids before slugs and forwards context", async () => {
    const calls: RecordedCall[] = []
    const response = {
      queried_page_id: 23,
      original: {
        page_id: 23,
        site_id: 17,
        site_slug: "scp-wiki",
        site_name: "SCP Wiki",
        site_locale: "en",
        language: "en",
        page_slug: "scp-173",
        page_title: "SCP-173",
        url: "/scp-173",
        is_original: true
      },
      translations: []
    }
    client.request = recordCalls(calls, response)

    assert.strictEqual(
      await pageTranslation.pageTranslationGet(
        { siteId: 17, pageSlug: "scp-173", pageId: 23 },
        requestContext
      ),
      response
    )
    assert.strictEqual(
      await pageTranslation.pageTranslationGet(
        { siteId: 17, pageSlug: "ignored", pageId: 0 },
        requestContext
      ),
      response
    )
    assert.strictEqual(
      await pageTranslation.pageTranslationGet(
        { siteId: 17, pageSlug: "scp-173" },
        requestContext
      ),
      response
    )
    assert.strictEqual(
      await pageTranslation.pageTranslationGet(
        { siteId: 17, pageId: 24 },
        requestContext
      ),
      response
    )

    assert.deepEqual(calls, [
      {
        method: "page_translation_get",
        params: { site_id: 17, page: 23 },
        context: requestContext
      },
      {
        method: "page_translation_get",
        params: { site_id: 17, page: 0 },
        context: requestContext
      },
      {
        method: "page_translation_get",
        params: { site_id: 17, page: "scp-173" },
        context: requestContext
      },
      {
        method: "page_translation_get",
        params: { site_id: 17, page: 24 },
        context: requestContext
      }
    ])
  })

  test("pageTranslationSet forwards identifiers, actor, metadata, and empty metadata fallback", async () => {
    const calls: RecordedCall[] = []
    const response = { queried_page_id: 23, original: null, translations: [] }
    client.request = recordCalls(calls, response)
    const metadata = {
      kind: "translation" as const,
      language: "ja",
      source_revision_number: 4,
      note: "Translated from English"
    }

    assert.strictEqual(
      await pageTranslation.pageTranslationSet(
        {
          siteId: 17,
          page: "scp-173",
          originalSiteId: 18,
          originalPage: 23,
          updatedBy: 41,
          metadata
        },
        requestContext
      ),
      response
    )
    assert.strictEqual(
      await pageTranslation.pageTranslationSet(
        {
          siteId: 17,
          page: 24,
          originalSiteId: 18,
          originalPage: "scp-173",
          updatedBy: 42
        },
        requestContext
      ),
      response
    )

    assert.deepEqual(calls, [
      {
        method: "page_translation_set",
        params: {
          site_id: 17,
          page: "scp-173",
          original_site_id: 18,
          original_page: 23,
          updated_by: 41,
          metadata
        },
        context: requestContext
      },
      {
        method: "page_translation_set",
        params: {
          site_id: 17,
          page: 24,
          original_site_id: 18,
          original_page: "scp-173",
          updated_by: 42,
          metadata: {}
        },
        context: requestContext
      }
    ])
    const secondParams = calls[1]!.params as { metadata: unknown }
    assert.notStrictEqual(secondParams.metadata, metadata)
    assert.strictEqual((calls[0]!.params as { metadata: unknown }).metadata, metadata)
  })

  test("pageTranslationRemove forwards page identifiers and returns boolean results", async () => {
    const calls: RecordedCall[] = []
    let response = true
    client.request = async (method, params, context) => {
      calls.push({ method, params, context })
      return response
    }

    assert.strictEqual(
      await pageTranslation.pageTranslationRemove(
        { siteId: 17, page: 23, removedBy: 41 },
        requestContext
      ),
      true
    )
    response = false
    assert.strictEqual(
      await pageTranslation.pageTranslationRemove(
        { siteId: 17, page: "scp-173", removedBy: 42 },
        requestContext
      ),
      false
    )

    assert.deepEqual(calls, [
      {
        method: "page_translation_remove",
        params: { site_id: 17, page: 23, removed_by: 41 },
        context: requestContext
      },
      {
        method: "page_translation_remove",
        params: { site_id: 17, page: "scp-173", removed_by: 42 },
        context: requestContext
      }
    ])
  })

  test("userBlockSet applies each default independently and ignores the RPC result", async () => {
    const calls: RecordedCall[] = []
    client.request = recordCalls(calls, { accepted: true })

    assert.strictEqual(await userBlock.userBlockSet(41), undefined)
    assert.strictEqual(await userBlock.userBlockSet(42, "spam"), undefined)
    assert.strictEqual(
      await userBlock.userBlockSet(43, "harassment", "192.0.2.5"),
      undefined
    )
    assert.strictEqual(
      await userBlock.userBlockSet(44, "impersonation", "2001:db8::1", requestContext),
      undefined
    )

    assert.deepEqual(calls, [
      {
        method: "user_block_set",
        params: { target_user_id: 41, reason: "", ip_address: "127.0.0.1" },
        context: {}
      },
      {
        method: "user_block_set",
        params: { target_user_id: 42, reason: "spam", ip_address: "127.0.0.1" },
        context: {}
      },
      {
        method: "user_block_set",
        params: {
          target_user_id: 43,
          reason: "harassment",
          ip_address: "192.0.2.5"
        },
        context: {}
      },
      {
        method: "user_block_set",
        params: {
          target_user_id: 44,
          reason: "impersonation",
          ip_address: "2001:db8::1"
        },
        context: requestContext
      }
    ])
  })

  test("userBlockRemove applies defaults and returns the RPC boolean", async () => {
    const calls: RecordedCall[] = []
    let response = true
    client.request = async (method, params, context) => {
      calls.push({ method, params, context })
      return response
    }

    assert.strictEqual(await userBlock.userBlockRemove(41), true)
    response = false
    assert.strictEqual(await userBlock.userBlockRemove(42, "192.0.2.5"), false)
    response = true
    assert.strictEqual(
      await userBlock.userBlockRemove(43, "2001:db8::1", requestContext),
      true
    )

    assert.deepEqual(calls, [
      {
        method: "user_block_remove",
        params: { target_user_id: 41, ip_address: "127.0.0.1" },
        context: {}
      },
      {
        method: "user_block_remove",
        params: { target_user_id: 42, ip_address: "192.0.2.5" },
        context: {}
      },
      {
        method: "user_block_remove",
        params: { target_user_id: 43, ip_address: "2001:db8::1" },
        context: requestContext
      }
    ])
  })

  test("userBlockStatus applies the default context and returns the status object", async () => {
    const calls: RecordedCall[] = []
    const response = { blocked_by_me: true, blocked_by_them: false }
    client.request = recordCalls(calls, response)

    assert.strictEqual(await userBlock.userBlockStatus(41), response)
    assert.strictEqual(await userBlock.userBlockStatus(42, requestContext), response)

    assert.deepEqual(calls, [
      {
        method: "user_block_status",
        params: { target_user_id: 41 },
        context: {}
      },
      {
        method: "user_block_status",
        params: { target_user_id: 42 },
        context: requestContext
      }
    ])
  })

  test("userBlockList applies the default context and returns the id array", async () => {
    const calls: RecordedCall[] = []
    const response = [7, 9]
    client.request = recordCalls(calls, response)

    assert.strictEqual(await userBlock.userBlockList(), response)
    assert.strictEqual(await userBlock.userBlockList(requestContext), response)

    assert.deepEqual(calls, [
      { method: "user_block_list", params: {}, context: {} },
      { method: "user_block_list", params: {}, context: requestContext }
    ])
  })

  test("page translation and user block adapters propagate RPC errors", async () => {
    const error = new Error("Deepwell unavailable")
    client.request = async () => {
      throw error
    }
    const rejectsWithError = (received: unknown) => received === error

    await assert.rejects(
      pageTranslation.pageTranslationGet({ siteId: 17, pageSlug: "x" }, requestContext),
      rejectsWithError
    )
    await assert.rejects(
      pageTranslation.pageTranslationSet(
        {
          siteId: 17,
          page: 23,
          originalSiteId: 18,
          originalPage: 24,
          updatedBy: 41
        },
        requestContext
      ),
      rejectsWithError
    )
    await assert.rejects(
      pageTranslation.pageTranslationRemove(
        { siteId: 17, page: 23, removedBy: 41 },
        requestContext
      ),
      rejectsWithError
    )
    await assert.rejects(userBlock.userBlockSet(41), rejectsWithError)
    await assert.rejects(userBlock.userBlockRemove(41), rejectsWithError)
    await assert.rejects(userBlock.userBlockStatus(41), rejectsWithError)
    await assert.rejects(userBlock.userBlockList(), rejectsWithError)
  })
})
