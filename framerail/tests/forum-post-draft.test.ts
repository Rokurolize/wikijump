import assert from "node:assert/strict"
import { describe, it } from "node:test"

import {
  clearForumPostDraft,
  countForumPostWords,
  evaluateForumCollapsibleRecommendation,
  forumPostDraftKey,
  hasForumCollapsible,
  loadForumPostDraft,
  saveForumPostDraft,
  submitForumPostWithRecovery,
  type StorageLike
} from "../src/lib/forum-post-draft.ts"

function createMemoryStorage(): StorageLike {
  const map = new Map<string, string>()
  return {
    getItem(key) {
      return map.get(key) ?? null
    },
    setItem(key, value) {
      map.set(key, value)
    },
    removeItem(key) {
      map.delete(key)
    }
  }
}

describe("forum post local draft recovery (#2911)", () => {
  const scope = { siteId: 7, threadId: 42, parentPostId: null }

  it("builds distinct keys for root, reply, and edit scopes", () => {
    assert.notEqual(
      forumPostDraftKey({ siteId: 7, threadId: 42, parentPostId: null }),
      forumPostDraftKey({ siteId: 7, threadId: 42, parentPostId: 99 })
    )
    assert.notEqual(
      forumPostDraftKey({ siteId: 7, threadId: 42, parentPostId: 99 }),
      forumPostDraftKey({ siteId: 7, threadId: 42, postId: 99 })
    )
  })

  it("saves, loads, expires, and clears drafts", () => {
    const storage = createMemoryStorage()
    assert.equal(
      saveForumPostDraft(storage, scope, {
        title: "Author Note",
        source: "Thanks for reading!",
        updatedAt: 1_000,
        failedSubmission: false
      }),
      true
    )

    const loaded = loadForumPostDraft(storage, scope, 2_000, 60_000)
    assert.deepEqual(loaded, {
      title: "Author Note",
      source: "Thanks for reading!",
      updatedAt: 1_000,
      failedSubmission: false
    })

    // Expired drafts are discarded automatically
    assert.equal(loadForumPostDraft(storage, scope, 100_000, 60_000), null)
    assert.equal(storage.getItem(forumPostDraftKey(scope)), null)

    // Empty drafts clear storage instead of storing blank noise
    saveForumPostDraft(storage, scope, {
      title: "x",
      source: "y",
      updatedAt: 1_000,
      failedSubmission: false
    })
    assert.equal(
      saveForumPostDraft(storage, scope, {
        title: "   ",
        source: "\n",
        updatedAt: 2_000,
        failedSubmission: false
      }),
      false
    )
    assert.equal(loadForumPostDraft(storage, scope, 2_000), null)
    clearForumPostDraft(storage, scope)
  })

  it("preserves draft on network failure and clears it after successful retry", async () => {
    const storage = createMemoryStorage()
    const failed = await submitForumPostWithRecovery(
      storage,
      scope,
      { title: "Long Critique", source: "Detailed feedback paragraph." },
      async () => {
        throw new Error("Failed to fetch")
      },
      () => 5_000
    )

    assert.deepEqual(failed, {
      ok: false,
      draftPreserved: true,
      error: "Failed to fetch"
    })
    const recovered = loadForumPostDraft(storage, scope, 5_500)
    assert.deepEqual(recovered, {
      title: "Long Critique",
      source: "Detailed feedback paragraph.",
      updatedAt: 5_000,
      failedSubmission: true,
      lastError: "Failed to fetch"
    })

    const succeeded = await submitForumPostWithRecovery(
      storage,
      scope,
      { title: recovered.title, source: recovered.source },
      async () => ({ forum_post_id: 1234 }),
      () => 6_000
    )
    assert.deepEqual(succeeded, { ok: true, value: { forum_post_id: 1234 } })
    assert.equal(loadForumPostDraft(storage, scope, 6_500), null)
  })

  it("handles failing storage implementations gracefully", () => {
    const brokenStorage: StorageLike = {
      getItem() {
        throw new Error("SecurityError")
      },
      setItem() {
        throw new Error("QuotaExceededError")
      },
      removeItem() {
        throw new Error("SecurityError")
      }
    }
    assert.equal(
      saveForumPostDraft(brokenStorage, scope, {
        title: "Test",
        source: "Body",
        failedSubmission: false
      }),
      false
    )
    assert.equal(loadForumPostDraft(brokenStorage, scope), null)
  })
})

describe("forum collapsible word-limit recommendation (#2920)", () => {
  it("counts words and detects existing collapsible blocks", () => {
    assert.equal(countForumPostWords("   "), 0)
    assert.equal(countForumPostWords("one two\nthree\tfour"), 4)
    assert.equal(hasForumCollapsible("plain text"), false)
    assert.equal(
      hasForumCollapsible('intro [[COLLAPSIBLE show="+ More"]] body [[/collapsible]]'),
      true
    )
  })

  it("recommends a collapsible only when above limit and none is present", () => {
    const text = "one two three four five six"
    const disabled = evaluateForumCollapsibleRecommendation(text, null)
    assert.equal(disabled.recommendCollapsible, false)
    assert.equal(disabled.message, null)

    const withinLimit = evaluateForumCollapsibleRecommendation(text, 6)
    assert.equal(withinLimit.recommendCollapsible, false)

    const aboveLimit = evaluateForumCollapsibleRecommendation(text, 5)
    assert.equal(aboveLimit.recommendCollapsible, true)
    assert.equal(aboveLimit.wordCount, 6)
    assert.equal(aboveLimit.wordLimit, 5)
    assert.match(aboveLimit.message ?? "", /\[\[collapsible\]\]/)

    const withCollapsible = evaluateForumCollapsibleRecommendation(
      "one two three [[collapsible]] four five six [[/collapsible]]",
      3
    )
    assert.equal(withCollapsible.hasCollapsible, true)
    assert.equal(withCollapsible.recommendCollapsible, false)
    assert.equal(withCollapsible.message, null)
  })
})
