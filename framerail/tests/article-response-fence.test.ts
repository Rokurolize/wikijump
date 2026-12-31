import assert from "node:assert/strict"
import { describe, test } from "node:test"

import {
  buildAnonymousArticleResponseCacheFences,
  buildAnonymousPermissionFenceKeys,
  buildPublicContentFenceKey,
  normalizeFenceVersion,
  parsePermissionFence,
  readAnonymousArticleResponseCacheFences
} from "../src/lib/server/cache/article-response/fence-values.ts"
import { applyFenceInvalidationToSites } from "../src/lib/server/cache/article-response/fence-reducer.ts"
import { parseFenceInvalidationMessage } from "../src/lib/server/cache/article-response/fence-message.ts"
import { createArticleResponseFenceState } from "../src/lib/server/cache/article-response/fence-state.ts"

describe("article response fence values", () => {
  test("normalizes versions and parses permission pairs", () => {
    assert.equal(normalizeFenceVersion(undefined), "0")
    assert.equal(normalizeFenceVersion(null), "0")
    assert.equal(normalizeFenceVersion("0"), "0")
    assert.equal(normalizeFenceVersion("0019"), "0019")
    for (const value of [1, false, "", " 1", "1 ", "-1", "1.0", "1e3"]) {
      assert.equal(normalizeFenceVersion(value), null)
    }

    assert.equal(parsePermissionFence(null), null)
    for (const value of ["", "site=1", "site=1,user=x", "user=1,site=2"]) {
      assert.equal(parsePermissionFence(value), null)
    }
    assert.deepEqual(parsePermissionFence("site=001,user=27"), {
      sitePermissionFence: "001",
      userPermissionFence: "27"
    })
  })

  test("builds the public and anonymous fence keys", () => {
    assert.equal(
      buildPublicContentFenceKey(42),
      "deepwell:public-content:site:42:version"
    )
    assert.deepEqual(buildAnonymousPermissionFenceKeys(42), {
      siteKey: "permission:site:42:version",
      userKey: "permission:site:42:user:anonymous:version"
    })
  })

  test("builds anonymous cache fences only for a complete cache identity", () => {
    const input = {
      siteId: 42,
      siteSlug: "example",
      requestHost: "example.test",
      route: { slug: "main", extra: "part" },
      requestLocales: ["en"],
      backendLocales: ["en", "ja"],
      publicContentFence: "7",
      permissionFence: "site=3,user=4"
    }
    assert.deepEqual(buildAnonymousArticleResponseCacheFences(input), input)
    assert.equal(
      buildAnonymousArticleResponseCacheFences({
        ...input,
        route: undefined
      })?.route,
      null
    )
    for (const invalid of [
      { siteId: 0 },
      { siteId: 1.5 },
      { siteSlug: "" },
      { requestHost: "" },
      { requestLocales: null },
      { backendLocales: null },
      { publicContentFence: "" },
      { permissionFence: undefined }
    ]) {
      assert.equal(
        buildAnonymousArticleResponseCacheFences({ ...input, ...invalid } as never),
        null
      )
    }
  })

  test("reads anonymous fences through mget and normalizes missing values", async () => {
    const calls: string[][] = []
    const store = {
      async mget(keys: string[]) {
        calls.push(keys)
        return ["8", undefined, null]
      },
      async get() {
        throw new Error("get should not be used when mget exists")
      }
    }
    assert.deepEqual(
      await readAnonymousArticleResponseCacheFences({ store, siteId: 42 }),
      {
        publicContentFence: "8",
        permissionFence: "site=0,user=0"
      }
    )
    assert.deepEqual(calls, [
      [
        "deepwell:public-content:site:42:version",
        "permission:site:42:version",
        "permission:site:42:user:anonymous:version"
      ]
    ])
  })

  test("reads anonymous fences with individual gets and rejects invalid stores", async () => {
    const calls: string[] = []
    const store = {
      async get(key: string) {
        calls.push(key)
        return key.includes("public-content") ? "9" : "10"
      }
    }
    assert.deepEqual(
      await readAnonymousArticleResponseCacheFences({ store, siteId: 42 }),
      {
        publicContentFence: "9",
        permissionFence: "site=10,user=10"
      }
    )
    assert.equal(calls.length, 3)

    for (const args of [
      { store: null, siteId: 42 },
      { store: undefined, siteId: 42 },
      { store, siteId: 0 },
      { store, siteId: -1 },
      { store, siteId: 1.2 },
      { store, siteId: Number.NaN }
    ]) {
      assert.equal(await readAnonymousArticleResponseCacheFences(args), null)
    }
    assert.equal(
      await readAnonymousArticleResponseCacheFences({
        store: {
          async get() {
            return "bad"
          }
        },
        siteId: 42
      }),
      null
    )
    assert.equal(
      await readAnonymousArticleResponseCacheFences({
        store: {
          async mget() {
            return ["1", "2", "not-a-version"]
          },
          async get() {
            throw new Error("get should not be used when mget exists")
          }
        },
        siteId: 42
      }),
      null
    )
    assert.equal(
      await readAnonymousArticleResponseCacheFences({
        store: {
          async get() {
            throw new Error("backend unavailable")
          }
        },
        siteId: 42
      }),
      null
    )
  })
})

describe("article response fence reducer", () => {
  const site = () => ({
    publicContentFence: "10",
    sitePermissionFence: "20",
    userPermissionFence: "30"
  })

  test("applies public content messages only when they advance a known site", () => {
    const sites = new Map([[1, site()]])
    let clears = 0
    const clearHotResponses = () => {
      clears += 1
    }

    applyFenceInvalidationToSites({
      sites,
      message: { type: "public-content", siteId: 99, version: "100" },
      clearHotResponses
    })
    assert.equal(clears, 1)
    applyFenceInvalidationToSites({
      sites,
      message: { type: "public-content", siteId: 1, version: "10" },
      clearHotResponses
    })
    assert.equal(clears, 1)
    applyFenceInvalidationToSites({
      sites,
      message: { type: "public-content", siteId: 1, version: "11" },
      clearHotResponses
    })
    assert.equal(clears, 2)
    assert.equal(sites.get(1)?.publicContentFence, "11")
  })

  test("applies anonymous permission messages when either version advances", () => {
    const sites = new Map([[1, site()]])
    let clears = 0
    const clearHotResponses = () => {
      clears += 1
    }

    applyFenceInvalidationToSites({
      sites,
      message: {
        type: "anonymous-permission",
        siteId: 1,
        siteVersion: "20",
        userVersion: "30"
      },
      clearHotResponses
    })
    assert.equal(clears, 0)
    applyFenceInvalidationToSites({
      sites,
      message: {
        type: "anonymous-permission",
        siteId: 99,
        siteVersion: "21",
        userVersion: "31"
      },
      clearHotResponses
    })
    assert.equal(clears, 1)
    applyFenceInvalidationToSites({
      sites,
      message: {
        type: "anonymous-permission",
        siteId: 1,
        siteVersion: "21",
        userVersion: "30"
      },
      clearHotResponses
    })
    assert.equal(clears, 2)
    assert.deepEqual(sites.get(1), {
      publicContentFence: "10",
      sitePermissionFence: "21",
      userPermissionFence: "30"
    })
    applyFenceInvalidationToSites({
      sites,
      message: {
        type: "anonymous-permission",
        siteId: 1,
        siteVersion: "21",
        userVersion: "31"
      },
      clearHotResponses
    })
    assert.equal(clears, 3)
    assert.equal(sites.get(1)?.userPermissionFence, "31")
    applyFenceInvalidationToSites({
      sites,
      message: { type: "user-permission" },
      clearHotResponses
    })
    assert.equal(clears, 3)
  })
})

describe("article response fence state", () => {
  const pair = (publicContentFence = "10", permissionFence = "site=20,user=30") => ({
    publicContentFence,
    permissionFence
  })

  test("seeds, trusts, reads, and validates site fences", () => {
    let clears = 0
    const state = createArticleResponseFenceState({
      clearHotResponses: () => {
        clears += 1
      }
    })
    assert.equal(state.isTrusted(), false)
    assert.equal(state.revision(), 0)
    assert.equal(state.readFences(1), null)
    assert.equal(state.seedSite({ siteId: 1, fences: null, seedRevision: 0 }), null)
    assert.equal(
      state.seedSite({ siteId: 1, fences: pair("10", "bad"), seedRevision: 0 }),
      null
    )
    assert.deepEqual(state.seedSite({ siteId: 1, fences: pair(), seedRevision: 0 }), {
      publicContentFence: "10",
      sitePermissionFence: "20",
      userPermissionFence: "30"
    })
    assert.deepEqual(state.readFences(1), pair())
    assert.equal(state.areFencesCurrent({ siteId: 1, ...pair() }), null)
    state.markTrusted()
    assert.equal(state.isTrusted(), true)
    assert.equal(state.canValidateFencesLocally(1), true)
    assert.equal(state.canValidateFencesLocally(2), false)
    assert.equal(state.areFencesCurrent({ siteId: 1, ...pair() }), true)
    assert.equal(state.areFencesCurrent({ siteId: 1, ...pair("11") }), false)
    assert.equal(state.areFencesCurrent({ siteId: 2, ...pair() }), null)
    assert.equal(clears, 0)
  })

  test("preserves existing state when a seed revision is stale and poisons on invalidation", () => {
    let clears = 0
    const state = createArticleResponseFenceState({
      clearHotResponses: () => {
        clears += 1
      }
    })
    state.seedSite({ siteId: 1, fences: pair(), seedRevision: 0 })
    state.applyMessage({ type: "public-content", siteId: 99, version: "1" })
    assert.equal(state.revision(), 1)
    assert.deepEqual(state.seedSite({ siteId: 1, fences: pair("99"), seedRevision: 0 }), {
      publicContentFence: "10",
      sitePermissionFence: "20",
      userPermissionFence: "30"
    })
    assert.equal(state.seedSite({ siteId: 2, fences: pair(), seedRevision: 0 }), null)
    state.markTrusted()
    state.applyMessage({ type: "public-content", siteId: 1, version: "11" })
    assert.equal(state.revision(), 2)
    assert.equal(state.readFences(1)?.publicContentFence, "11")
    state.applyMessage({ type: "user-permission" })
    assert.equal(state.revision(), 2)
    assert.equal(state.readFences(1)?.publicContentFence, "11")
    state.poison()
    assert.equal(state.revision(), 3)
    assert.equal(state.isTrusted(), false)
    assert.equal(state.readFences(1), null)
    assert.equal(state.canValidateFencesLocally(1), false)
    assert.equal(clears, 3)
  })
})

describe("article response fence messages", () => {
  test("parses public, anonymous, and user permission messages", () => {
    assert.deepEqual(
      parseFenceInvalidationMessage(
        JSON.stringify({ type: "public-content", site_id: 7, version: "12" })
      ),
      { type: "public-content", siteId: 7, version: "12" }
    )
    assert.deepEqual(
      parseFenceInvalidationMessage(
        JSON.stringify({
          type: "anonymous-permission",
          site_id: 7,
          site_version: "2",
          user_version: "3"
        })
      ),
      { type: "anonymous-permission", siteId: 7, siteVersion: "2", userVersion: "3" }
    )
    assert.deepEqual(
      parseFenceInvalidationMessage(
        JSON.stringify({ type: "user-permission", site_id: 7, user_id: 9, version: "4" })
      ),
      { type: "user-permission" }
    )
  })

  test("rejects malformed, unknown, and incomplete fence messages", () => {
    for (const payload of [
      undefined,
      null,
      42,
      "not json",
      "null",
      "[]",
      "{}",
      JSON.stringify({ type: "unknown", site_id: 1 }),
      JSON.stringify({ type: "public-content", site_id: 0, version: "1" }),
      JSON.stringify({ type: "public-content", site_id: 1.5, version: "1" }),
      JSON.stringify({ type: "public-content", site_id: 1, version: "bad" }),
      JSON.stringify({
        type: "anonymous-permission",
        site_id: 1,
        site_version: "bad",
        user_version: "1"
      }),
      JSON.stringify({
        type: "anonymous-permission",
        site_id: 1,
        site_version: "1",
        user_version: "bad"
      }),
      JSON.stringify({ type: "user-permission", site_id: 1, user_id: 0, version: "1" }),
      JSON.stringify({ type: "user-permission", site_id: 1, user_id: 1.5, version: "1" }),
      JSON.stringify({ type: "user-permission", site_id: 1, user_id: 1, version: "bad" }),
      JSON.stringify({ type: "user-permission", site_id: 1, user_id: "1", version: "1" })
    ]) {
      assert.equal(parseFenceInvalidationMessage(payload), null)
    }
  })
})
