import { strict as assert } from "node:assert"
import test from "node:test"

import { createArticleResponseCacheStores } from "../../src/lib/server/cache/article-response/stores.ts"
import type { ArticleResponseBackingStore } from "../../src/lib/server/cache/article-response/backing-store.ts"

const createSharedBackingFactory = (sharedValues: Map<string, string>) => {
  const instances: ArticleResponseBackingStore[] = []
  const createStore = () => {
    const store: ArticleResponseBackingStore = {
      async get(key) {
        return sharedValues.get(key) ?? null
      },
      async set(key, value) {
        sharedValues.set(key, value)
        return true
      },
      async pttl() {
        return 30_000
      }
    }
    instances.push(store)
    return store
  }
  return { createStore, instances }
}

test("default cache stores recover compressed responses across process-local memory lifetimes", async () => {
  const sharedValues = new Map<string, string>()
  const backing = createSharedBackingFactory(sharedValues)
  const options = {
    createRedisStore: backing.createStore,
    readDeploymentCommit: () => "0123456789abcdef"
  }
  const first = createArticleResponseCacheStores(options)

  assert.equal(await first.responseStore?.set("logical-key", "cached response", 60), true)
  assert.ok(
    [...sharedValues.keys()].some(
      (key) => key.startsWith("framerail-build=") && key.endsWith(":logical-key")
    )
  )

  const restarted = createArticleResponseCacheStores(options)
  assert.equal(await restarted.responseStore?.get("logical-key"), "cached response")
  assert.notEqual(backing.instances.length, 0)
  assert.equal(backing.instances.length % 2, 0)
})

test("default cache stores warm their independent Redis connections without blocking startup", async () => {
  const connections: string[] = []
  let created = 0
  const createRedisStore = () => {
    const name = created === 0 ? "backing" : "token"
    created += 1
    return {
      async get() {
        return null
      },
      async set() {
        return true
      },
      async connect() {
        connections.push(name)
        throw new Error("Redis unavailable")
      }
    }
  }

  createArticleResponseCacheStores({
    createRedisStore,
    readDeploymentCommit: () => "0123456789abcdef"
  })
  await new Promise((resolve) => setImmediate(resolve))

  assert.deepEqual(connections.sort(), ["backing", "token"])
})

test("default cache stores do not reuse backing responses without a deployment identity", async () => {
  const sharedValues = new Map<string, string>()
  const backing = createSharedBackingFactory(sharedValues)
  const options = {
    createRedisStore: backing.createStore,
    readDeploymentCommit: () => null
  }
  const first = createArticleResponseCacheStores(options)

  assert.equal(await first.responseStore?.set("logical-key", "cached response", 60), true)
  assert.equal(sharedValues.size, 0)

  const restarted = createArticleResponseCacheStores(options)
  assert.equal(await restarted.responseStore?.get("logical-key"), null)
})

test("explicit cache stores keep their exact ownership", () => {
  const responseStore = {
    async get() {
      return null
    },
    async set() {
      return true
    }
  }
  const tokenStore = {
    async get() {
      return null
    },
    async set() {
      return true
    }
  }

  assert.deepEqual(
    createArticleResponseCacheStores({
      responseStore,
      tokenStore,
      createRedisStore: () => {
        throw new Error("must not create default Redis stores")
      }
    }),
    { responseStore, tokenStore }
  )
})
