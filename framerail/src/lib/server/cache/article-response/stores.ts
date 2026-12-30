import {
  createCompressedArticleResponseBackingStore,
  createLayeredArticleResponseCacheStore
} from "./backing-store.ts"
import type { ArticleResponseBackingStore } from "./backing-store.ts"
import { createMemoryArticleResponseCacheStore } from "./index.ts"
import { createRedisCacheStore } from "../redis-store.ts"
import { readDeploymentGitCommitSync } from "../../deployment-commit.ts"
import { sha256Hex } from "./shared.ts"
import type { ArticleResponseCacheStore } from "./storage.ts"

export interface ArticleResponseTokenStore {
  get: (key: string) => Promise<unknown>
  connect?: () => Promise<unknown>
  mget?: (keys: string[]) => Promise<unknown[]>
  set: (key: string, value: string, ttlSeconds?: number) => Promise<unknown>
  subscribe?: (callbacks: {
    channel: string
    onSubscribed: () => void
    onMessage: (payload: string) => void
    onDisconnect: () => void
    onMalformed: () => void
  }) => { close?: () => void } | null | undefined
  reset?: () => void
}

export interface ArticleResponseCacheStores {
  responseStore: ArticleResponseCacheStore | null
  tokenStore: ArticleResponseTokenStore | null
}

const warmRedisConnection = (
  store: ArticleResponseTokenStore | ArticleResponseBackingStore | null
) => {
  try {
    void store?.connect?.().catch(() => {})
  } catch {}
}

export const createArticleResponseCacheStores = ({
  responseStore,
  tokenStore,
  createRedisStore = createRedisCacheStore,
  readDeploymentCommit = readDeploymentGitCommitSync
}: {
  responseStore?: ArticleResponseCacheStore
  tokenStore?: ArticleResponseTokenStore | null
  createRedisStore?: () =>
    (ArticleResponseTokenStore & ArticleResponseBackingStore) | null
  readDeploymentCommit?: () => string | null
} = {}): ArticleResponseCacheStores => {
  const useDefaultStores = tokenStore === undefined
  const backingRedisStore = useDefaultStores ? createRedisStore() : null
  const tokenRedisStore = useDefaultStores ? createRedisStore() : null
  const deploymentCommit = useDefaultStores ? readDeploymentCommit() : null
  const backingStore =
    backingRedisStore && deploymentCommit
      ? createCompressedArticleResponseBackingStore(backingRedisStore, {
          keyPrefix: `framerail-build=${sha256Hex(deploymentCommit)}:`
        })
      : null
  if (useDefaultStores) {
    warmRedisConnection(tokenRedisStore)
    if (backingStore) warmRedisConnection(backingRedisStore)
  }

  return {
    responseStore:
      responseStore ??
      createLayeredArticleResponseCacheStore({
        memoryStore: createMemoryArticleResponseCacheStore(),
        backingStore
      }),
    tokenStore: useDefaultStores
      ? (tokenRedisStore as ArticleResponseTokenStore | null)
      : tokenStore
  }
}
