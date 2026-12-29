import { strict as assert } from "node:assert"
import test from "node:test"

import {
  createCompressedArticleResponseBackingStore,
  createLayeredArticleResponseCacheStore
} from "../../src/lib/server/cache/article-response/backing-store.ts"
import type { ArticleResponseBackingStore } from "../../src/lib/server/cache/article-response/backing-store.ts"
import type { ArticleResponseCacheStore } from "../../src/lib/server/cache/article-response/storage.ts"

const createBackingStore = (
  initial: Record<string, string> = {},
  { pttl }: { pttl?: number } = {}
) => {
  const values = new Map(Object.entries(initial))
  const calls = { get: 0, set: 0, pttl: 0 }
  const store: ArticleResponseBackingStore = {
    async get(key) {
      calls.get += 1
      return values.get(key) ?? null
    },
    async set(key, value) {
      calls.set += 1
      values.set(key, value)
      return true
    },
    async pttl() {
      calls.pttl += 1
      return pttl ?? -1
    }
  }
  return { store, values, calls }
}

test("compressed backing store round-trips large Unicode values in compressed form", async () => {
  const backing = createBackingStore()
  const store = createCompressedArticleResponseBackingStore(backing.store)
  const value = `汉字🏴‍☠️ ${"compressable article html".repeat(200)}`

  assert.equal(await store.set("article", value, 60), true)
  const stored = backing.values.get("article")!
  assert.match(stored, /^wj-br1:/u)
  assert.ok(stored.length < value.length)
  assert.equal(await store.get("article"), value)
  assert.equal(await store.pttl?.("article"), -1)
  assert.equal(backing.calls.pttl, 1)
})

test("compressed backing store applies its deployment key prefix to reads writes and PTTL", async () => {
  const backing = createBackingStore()
  const keys: string[] = []
  backing.store.pttl = async (key) => {
    keys.push(key)
    return 500
  }
  const store = createCompressedArticleResponseBackingStore(backing.store, {
    keyPrefix: "deployment:"
  })

  assert.equal(await store.set("article", "value", 60), true)
  assert.equal(backing.values.has("deployment:article"), true)
  assert.equal(backing.values.has("article"), false)
  assert.equal(await store.get("article"), "value")
  await store.pttl?.("article")
  assert.deepEqual(keys, ["deployment:article"])
})

test("compressed backing store uses one capped Redis write when commands are available", async () => {
  const commands: (string | number)[][] = []
  let directWrites = 0
  const backingStore: ArticleResponseBackingStore = {
    async get() {
      return null
    },
    async set() {
      directWrites += 1
      return true
    },
    async command(parts) {
      commands.push(parts)
      return 1
    }
  }
  const store = createCompressedArticleResponseBackingStore(backingStore, {
    keyPrefix: "deployment:",
    indexKey: "test:index",
    maxEntries: 3,
    now: () => 12345
  })

  assert.equal(await store.set("article", "value", 60), true)
  assert.equal(directWrites, 0)
  assert.equal(commands.length, 1)
  assert.equal(commands[0][0], "EVAL")
  assert.match(String(commands[0][1]), /SETEX/u)
  assert.deepEqual(commands[0].slice(2, 6), [2, "deployment:article", "test:index", 60])
  assert.equal(commands[0][7], 12345)
  assert.equal(commands[0][8], 3)
})

test("compressed backing store writes nonpositive or fractional lifetimes without expiry", async () => {
  for (const ttlSeconds of [undefined, 0, -1, 0.5]) {
    const commands: (string | number)[][] = []
    const store = createCompressedArticleResponseBackingStore(
      {
        async get() {
          return null
        },
        async set() {
          return true
        },
        async command(parts) {
          commands.push(parts)
          return 1
        }
      },
      { maxEntries: 3 }
    )

    assert.equal(await store.set("article", "value", ttlSeconds), true)
    assert.equal(commands[0][5], 0)
  }
})

test("compressed backing store falls back to a direct write when the cap is disabled", async () => {
  const backing = createBackingStore()
  const store = createCompressedArticleResponseBackingStore(backing.store, {
    maxEntries: 0
  })

  assert.equal(await store.set("article", "value", 60), true)
  assert.equal(typeof backing.values.get("article"), "string")
})

test("compressed backing store keeps oversized compressed entries out of the backing tier", async () => {
  const backing = createBackingStore()
  const store = createCompressedArticleResponseBackingStore(backing.store, {
    maxEntryBytes: 32
  })

  assert.equal(await store.set("article", "value".repeat(100), 60), false)
  assert.equal(backing.values.has("article"), false)
})

test("compressed backing store passes through legacy uncompressed values", async () => {
  const backing = createBackingStore({ article: '{"status":200}' })
  const store = createCompressedArticleResponseBackingStore(backing.store)

  assert.equal(await store.get("article"), '{"status":200}')
})

test("compressed backing store treats malformed compressed values as missing", async () => {
  const backing = createBackingStore({ article: "wj-br1:not-valid compressed data" })
  const store = createCompressedArticleResponseBackingStore(backing.store)

  assert.equal(await store.get("article"), null)
})

test("compressed backing store reports compression or backing write failure", async () => {
  const store = createCompressedArticleResponseBackingStore({
    async get() {
      return null
    },
    async set() {
      throw new Error("backing unavailable")
    }
  })

  assert.equal(await store.set("article", "value"), false)
})

test("layered store prefers memory and does not consult the backing store", async () => {
  const backing = createBackingStore()
  const memory: ArticleResponseCacheStore = {
    async get() {
      return "memory value"
    },
    async set() {
      return true
    }
  }
  const store = createLayeredArticleResponseCacheStore({
    memoryStore: memory,
    backingStore: backing.store
  })

  assert.equal(await store.get("article"), "memory value")
  assert.equal(backing.calls.get, 0)
})

test("layered store returns null on a memory miss without a backing store", async () => {
  const store = createLayeredArticleResponseCacheStore({
    memoryStore: {
      async get() {
        return null
      },
      async set() {
        return true
      }
    },
    backingStore: null
  })

  assert.equal(await store.get("article"), null)
})

test("layered store promotes a backing hit using the backing entry's remaining TTL", async () => {
  const backing = createBackingStore({ article: "backing value" }, { pttl: 500 })
  const writes: { value: string; ttlSeconds: number | undefined }[] = []
  const memory: ArticleResponseCacheStore = {
    async get() {
      return null
    },
    async set(_key, value, ttlSeconds) {
      writes.push({ value, ttlSeconds })
      return true
    }
  }
  const store = createLayeredArticleResponseCacheStore({
    memoryStore: memory,
    backingStore: backing.store
  })

  assert.equal(await store.get("article"), "backing value")
  assert.deepEqual(writes, [{ value: "backing value", ttlSeconds: 0.5 }])
})

test("layered store promotes a backing hit with the default TTL when PTTL is unavailable", async () => {
  const backingStore: ArticleResponseBackingStore = {
    async get() {
      return "backing value"
    },
    async set() {
      return true
    }
  }
  const writes: (number | undefined)[] = []
  const store = createLayeredArticleResponseCacheStore({
    memoryStore: {
      async get() {
        return null
      },
      async set(_key, _value, ttlSeconds) {
        writes.push(ttlSeconds)
        return true
      }
    },
    backingStore
  })

  assert.equal(await store.get("article"), "backing value")
  assert.deepEqual(writes, [undefined])
})

test("layered store does not promote non-string backing values", async () => {
  const backingStore: ArticleResponseBackingStore = {
    async get() {
      return { unexpected: true }
    },
    async set() {
      return true
    }
  }
  let memoryWrites = 0
  const store = createLayeredArticleResponseCacheStore({
    memoryStore: {
      async get() {
        return null
      },
      async set() {
        memoryWrites += 1
        return true
      }
    },
    backingStore
  })

  assert.deepEqual(await store.get("article"), { unexpected: true })
  assert.equal(memoryWrites, 0)
})

test("layered store treats backing read failure as a cache miss", async () => {
  const store = createLayeredArticleResponseCacheStore({
    memoryStore: {
      async get() {
        return null
      },
      async set() {
        return true
      }
    },
    backingStore: {
      async get() {
        throw new Error("backing unavailable")
      },
      async set() {
        return true
      }
    }
  })

  assert.equal(await store.get("article"), null)
})

test("layered store uses the default memory TTL when PTTL fails", async () => {
  const writes: (number | undefined)[] = []
  const store = createLayeredArticleResponseCacheStore({
    memoryStore: {
      async get() {
        return null
      },
      async set(_key, _value, ttlSeconds) {
        writes.push(ttlSeconds)
        return true
      }
    },
    backingStore: {
      async get() {
        return "backing value"
      },
      async set() {
        return true
      },
      async pttl() {
        throw new Error("pttl unavailable")
      }
    }
  })

  assert.equal(await store.get("article"), "backing value")
  assert.deepEqual(writes, [undefined])
})

test("layered store returns a backing hit when memory promotion fails", async () => {
  const store = createLayeredArticleResponseCacheStore({
    memoryStore: {
      async get() {
        return null
      },
      async set() {
        throw new Error("memory full")
      }
    },
    backingStore: {
      async get() {
        return "backing value"
      },
      async set() {
        return true
      },
      async pttl() {
        return 500
      }
    }
  })

  assert.equal(await store.get("article"), "backing value")
})

test("compressed and layered stores delegate reset ownership", () => {
  const resets: string[] = []
  const backing = createCompressedArticleResponseBackingStore({
    async get() {
      return null
    },
    async set() {
      return true
    },
    reset() {
      resets.push("backing")
    }
  })
  backing.reset?.()

  const layered = createLayeredArticleResponseCacheStore({
    memoryStore: {
      async get() {
        return null
      },
      async set() {
        return true
      },
      reset() {
        resets.push("memory")
      }
    },
    backingStore: backing
  })
  layered.reset?.()

  assert.deepEqual(resets, ["backing", "memory", "backing"])
})

test("layered store write succeeds when either tier succeeds", async () => {
  const outcomes: [boolean, boolean, boolean][] = [
    [true, false, true],
    [false, true, true],
    [false, false, false]
  ]
  for (const [memoryResult, backingResult, expected] of outcomes) {
    const store = createLayeredArticleResponseCacheStore({
      memoryStore: {
        async get() {
          return null
        },
        async set() {
          return memoryResult
        }
      },
      backingStore: {
        async get() {
          return null
        },
        async set() {
          return backingResult
        }
      }
    })

    assert.equal(await store.set("article", "value"), expected)
  }
})

test("layered store write succeeds when a tier rejects", async () => {
  const store = createLayeredArticleResponseCacheStore({
    memoryStore: {
      async get() {
        return null
      },
      async set() {
        throw new Error("memory unavailable")
      }
    },
    backingStore: {
      async get() {
        return null
      },
      async set() {
        return true
      }
    }
  })

  assert.equal(await store.set("article", "value"), true)
})
