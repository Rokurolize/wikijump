import assert from "node:assert/strict"
import { afterEach, beforeEach, describe, it } from "node:test"

import type { StorageLike } from "../src/lib/forum-post-draft.ts"
import {
  DEFAULT_FORUM_DRAFT_MAX_AGE_MS,
  clearForumPostDraft,
  countForumPostWords,
  evaluateForumCollapsibleRecommendation,
  forumPostDraftKey,
  hasForumCollapsible,
  loadForumPostDraft,
  saveForumPostDraft,
  submitForumPostWithRecovery
} from "../src/lib/forum-post-draft.ts"
import {
  WIKIDOT_PRINT_FONT_SIZES,
  WIKIDOT_PRINTER_FRIENDLY_PREFIX,
  buildWikidotPrintOptionsHtml,
  buildWikidotPrintSourceInfoHtml,
  buildWikidotPrinterFriendlyUrl,
  wikidotPrintView
} from "../src/lib/wikidot/wikidot-print-view.ts"

class MemoryStorage implements StorageLike {
  readonly values = new Map<string, string>()
  failGet = false
  failSet = false
  failRemove = false

  getItem(key: string): string | null {
    if (this.failGet) throw new Error("get failed")
    return this.values.get(key) ?? null
  }

  setItem(key: string, value: string): void {
    if (this.failSet) throw new Error("set failed")
    this.values.set(key, value)
  }

  removeItem(key: string): void {
    if (this.failRemove) throw new Error("remove failed")
    this.values.delete(key)
  }
}

const draftScope = { siteId: 12, threadId: 34, parentPostId: 56 }
const savedDraft = {
  title: "A title",
  source: "Some source",
  updatedAt: 1_000,
  failedSubmission: false,
  lastError: ""
}

class FakeStyle {
  fontSize = ""
  private readonly values = new Map<string, string>()
  private readonly priorities = new Map<string, string>()

  getPropertyValue(name: string): string {
    return this.values.get(name) ?? ""
  }

  getPropertyPriority(name: string): string {
    return this.priorities.get(name) ?? ""
  }

  setProperty(name: string, value: string, priority = ""): void {
    this.values.set(name, value)
    this.priorities.set(name, priority)
  }

  removeProperty(name: string): void {
    this.values.delete(name)
    this.priorities.delete(name)
  }
}

class FakeElement {
  readonly style = new FakeStyle()
  hidden = false
  textContent = ""
  private readonly attributes = new Map<string, string>()
  private readonly closestResults = new Map<string, FakeElement | null>()

  constructor(attributes: Record<string, string> = {}) {
    for (const [name, value] of Object.entries(attributes)) {
      this.attributes.set(name, value)
    }
  }

  setClosest(selector: string, result: FakeElement | null): void {
    this.closestResults.set(selector, result)
  }

  closest(selector: string): FakeElement | null {
    return this.closestResults.get(selector) ?? null
  }

  getAttribute(name: string): string | null {
    return this.attributes.get(name) ?? null
  }

  setAttribute(name: string, value: string): void {
    this.attributes.set(name, value)
  }
}

class FakeRoot extends EventTarget {
  readonly content: FakeElement | null
  readonly sourceInfo: FakeElement | null
  readonly controls: FakeElement[]
  private readonly queries = new Map<string, FakeElement | null>()

  constructor({
    content = new FakeElement(),
    sourceInfo = new FakeElement(),
    controls = []
  }: {
    content?: FakeElement | null
    sourceInfo?: FakeElement | null
    controls?: FakeElement[]
  } = {}) {
    super()
    this.content = content
    this.sourceInfo = sourceInfo
    this.controls = controls
    this.queries.set("#page-content", content)
    this.queries.set("#print-head", sourceInfo)
  }

  querySelector<T extends FakeElement>(selector: string): T | null {
    return (this.queries.get(selector) ?? null) as T | null
  }

  querySelectorAll(selector: string): FakeElement[] {
    if (
      selector.startsWith('a[onclick^="WIKIDOT.printview.listeners.changeFontFamily"]')
    ) {
      return this.controls
    }
    return []
  }
}

const click = (root: FakeRoot, target: unknown) => {
  const event = new Event("click", { cancelable: true })
  Object.defineProperty(event, "target", { configurable: true, value: target })
  root.dispatchEvent(event)
  return event
}

const elementWithClosest = (selector: string, match: FakeElement | null) => {
  const target = new FakeElement()
  target.setClosest(selector, match)
  return target
}

describe("forum post drafts", () => {
  it("builds edit, reply and root draft keys", () => {
    assert.equal(
      forumPostDraftKey({ siteId: 1, threadId: 2, postId: 3 }),
      "wj:forum-post-draft:v1:site:1:thread:2:edit:3"
    )
    assert.equal(
      forumPostDraftKey({ siteId: 1, threadId: 2, parentPostId: 3, postId: null }),
      "wj:forum-post-draft:v1:site:1:thread:2:parent:3"
    )
    assert.equal(
      forumPostDraftKey({ siteId: 1, threadId: 2, parentPostId: undefined }),
      "wj:forum-post-draft:v1:site:1:thread:2:parent:root"
    )
  })

  it("saves, loads and clears a draft, including optional error data", () => {
    const storage = new MemoryStorage()
    assert.equal(saveForumPostDraft(storage, draftScope, savedDraft), true)
    assert.deepEqual(loadForumPostDraft(storage, draftScope, 1_000), {
      title: savedDraft.title,
      source: savedDraft.source,
      updatedAt: savedDraft.updatedAt,
      failedSubmission: false
    })
    assert.equal(
      saveForumPostDraft(storage, draftScope, {
        title: "default timestamp",
        source: "body",
        failedSubmission: false
      }),
      true
    )
    const timestamped = JSON.parse(
      storage.getItem(forumPostDraftKey(draftScope)) ?? "null"
    ) as {
      updatedAt: unknown
    }
    assert.equal(typeof timestamped.updatedAt, "number")

    const noError = { ...savedDraft, lastError: undefined }
    assert.equal(saveForumPostDraft(storage, draftScope, noError), true)
    assert.deepEqual(loadForumPostDraft(storage, draftScope, 1_000), {
      title: savedDraft.title,
      source: savedDraft.source,
      updatedAt: savedDraft.updatedAt,
      failedSubmission: false
    })

    clearForumPostDraft(storage, draftScope)
    assert.equal(loadForumPostDraft(storage, draftScope, 1_000), null)
  })

  it("handles unavailable storage, empty drafts and storage exceptions", () => {
    assert.equal(saveForumPostDraft(null, draftScope, savedDraft), false)
    assert.equal(loadForumPostDraft(undefined, draftScope), null)
    clearForumPostDraft(null, draftScope)

    const storage = new MemoryStorage()
    storage.setItem(forumPostDraftKey(draftScope), JSON.stringify(savedDraft))
    assert.equal(
      saveForumPostDraft(storage, draftScope, {
        title: "  ",
        source: "\n",
        failedSubmission: false
      }),
      false
    )
    assert.equal(storage.getItem(forumPostDraftKey(draftScope)), null)

    storage.failSet = true
    assert.equal(saveForumPostDraft(storage, draftScope, savedDraft), false)
    storage.failSet = false
    storage.failGet = true
    assert.equal(loadForumPostDraft(storage, draftScope), null)
    storage.failGet = false
    storage.failRemove = true
    clearForumPostDraft(storage, draftScope)
  })

  it("rejects empty, malformed and expired stored values", () => {
    const storage = new MemoryStorage()
    assert.equal(loadForumPostDraft(storage, draftScope), null)
    storage.values.set(forumPostDraftKey(draftScope), "")
    assert.equal(loadForumPostDraft(storage, draftScope), null)

    const cases = [
      "not json",
      JSON.stringify({ title: "title", source: 3, updatedAt: 1 }),
      JSON.stringify({ title: "title", source: "source", updatedAt: null })
    ]
    for (const raw of cases) {
      storage.values.set(forumPostDraftKey(draftScope), raw)
      assert.equal(loadForumPostDraft(storage, draftScope, 10, 0), null)
      assert.equal(storage.getItem(forumPostDraftKey(draftScope)), null)
    }

    storage.values.set(
      forumPostDraftKey(draftScope),
      JSON.stringify({ title: "old", source: "text", updatedAt: 1 })
    )
    assert.equal(
      loadForumPostDraft(
        storage,
        draftScope,
        DEFAULT_FORUM_DRAFT_MAX_AGE_MS + 2,
        DEFAULT_FORUM_DRAFT_MAX_AGE_MS
      ),
      null
    )
  })

  it("normalizes stored failure flags and optional error strings", () => {
    const storage = new MemoryStorage()
    storage.values.set(
      forumPostDraftKey(draftScope),
      JSON.stringify({
        title: "title",
        source: "source",
        updatedAt: 5,
        failedSubmission: 1,
        lastError: 4
      })
    )
    assert.deepEqual(loadForumPostDraft(storage, draftScope, 5), {
      title: "title",
      source: "source",
      updatedAt: 5,
      failedSubmission: true
    })
    storage.values.set(
      forumPostDraftKey(draftScope),
      JSON.stringify({
        title: "title",
        source: "source",
        updatedAt: 5,
        failedSubmission: 0,
        lastError: "retry"
      })
    )
    assert.deepEqual(loadForumPostDraft(storage, draftScope, 5), {
      title: "title",
      source: "source",
      updatedAt: 5,
      failedSubmission: false,
      lastError: "retry"
    })
  })

  it("preserves a successful submission only until it completes", async () => {
    const storage = new MemoryStorage()
    const calls: string[] = []
    const result = await submitForumPostWithRecovery(
      storage,
      draftScope,
      { title: "title", source: "source" },
      async () => {
        calls.push("submit")
        return 42
      },
      () => 20
    )
    assert.deepEqual(result, { ok: true, value: 42 })
    assert.deepEqual(calls, ["submit"])
    assert.equal(loadForumPostDraft(storage, draftScope, 20), null)
  })

  it("marks failed submissions and chooses useful fallback error messages", async () => {
    const storage = new MemoryStorage()
    const failed = await submitForumPostWithRecovery(
      storage,
      draftScope,
      { title: "title", source: "source" },
      async () => {
        throw new Error("server rejected")
      },
      () => 30
    )
    assert.deepEqual(failed, {
      ok: false,
      draftPreserved: true,
      error: "server rejected"
    })
    assert.deepEqual(loadForumPostDraft(storage, draftScope, 30), {
      title: "title",
      source: "source",
      updatedAt: 30,
      failedSubmission: true,
      lastError: "server rejected"
    })

    const fallback = await submitForumPostWithRecovery(
      storage,
      draftScope,
      { title: "title", source: "source" },
      async () => {
        throw new Error("  ")
      },
      () => 40
    )
    assert.equal(fallback.ok, false)
    if (!fallback.ok) {
      assert.equal(fallback.error, "Network error while submitting forum post.")
    }

    storage.failSet = true
    const unavailable = await submitForumPostWithRecovery(
      storage,
      draftScope,
      { title: "title", source: "source" },
      () => Promise.reject({ offline: true }),
      () => 50
    )
    assert.deepEqual(unavailable, {
      ok: false,
      draftPreserved: false,
      error: "Network error while submitting forum post."
    })
  })

  it("counts words, detects collapsibles and evaluates recommendations", () => {
    assert.equal(countForumPostWords("  \n  "), 0)
    assert.equal(countForumPostWords("one\ttwo\nthree"), 3)
    assert.equal(hasForumCollapsible("Before [[COLLAPSIBLE]] after"), true)
    assert.equal(hasForumCollapsible("plain text"), false)

    assert.deepEqual(evaluateForumCollapsibleRecommendation("one two three", 2.9), {
      wordCount: 3,
      wordLimit: 2,
      hasCollapsible: false,
      recommendCollapsible: true,
      message:
        "Your post is 3 words (above this site's 2-word guideline). Consider wrapping long sections in a [[collapsible]] block."
    })
    assert.deepEqual(evaluateForumCollapsibleRecommendation("one two", 2), {
      wordCount: 2,
      wordLimit: 2,
      hasCollapsible: false,
      recommendCollapsible: false,
      message: null
    })
    assert.deepEqual(evaluateForumCollapsibleRecommendation("one two three", 0), {
      wordCount: 3,
      wordLimit: null,
      hasCollapsible: false,
      recommendCollapsible: false,
      message: null
    })
    for (const limit of [null, undefined, Number.NaN, Number.POSITIVE_INFINITY, -1]) {
      assert.equal(
        evaluateForumCollapsibleRecommendation("one two three", limit).wordLimit,
        null
      )
    }
    assert.equal(
      evaluateForumCollapsibleRecommendation("one two three [[collapsible]]", 1)
        .recommendCollapsible,
      false
    )
  })
})

describe("Wikidot print view", () => {
  const originalPrint = Object.getOwnPropertyDescriptor(globalThis, "print")
  const originalClose = Object.getOwnPropertyDescriptor(globalThis, "close")

  beforeEach(() => {
    Object.defineProperty(globalThis, "print", {
      configurable: true,
      value: undefined,
      writable: true
    })
    Object.defineProperty(globalThis, "close", {
      configurable: true,
      value: undefined,
      writable: true
    })
  })

  afterEach(() => {
    if (originalPrint) Object.defineProperty(globalThis, "print", originalPrint)
    else Reflect.deleteProperty(globalThis, "print")
    if (originalClose) Object.defineProperty(globalThis, "close", originalClose)
    else Reflect.deleteProperty(globalThis, "close")
  })

  it("builds printer URLs, option controls and escaped source information", () => {
    assert.equal(WIKIDOT_PRINTER_FRIENDLY_PREFIX, "/printer--friendly/")
    assert.equal(
      buildWikidotPrinterFriendlyUrl("docs/start"),
      "/printer--friendly/docs/start"
    )
    assert.deepEqual(
      [...WIKIDOT_PRINT_FONT_SIZES],
      ["6pt", "8pt", "10pt", "12pt", "14pt", "16pt"]
    )
    const options = buildWikidotPrintOptionsHtml()
    assert.match(options, /id="print-options"/u)
    assert.match(options, /changeFontSize\(event, '6pt'\)/u)
    assert.match(options, /changeFontFamily\(event, 'times-new-roman'\)/u)
    assert.match(options, /toggleSourceInfo\(event\)/u)
    assert.match(options, /window\.print\(\)/u)
    assert.match(options, /Close this window/u)
    assert.equal(
      buildWikidotPrintSourceInfoHtml({
        siteName: "A & <site>",
        siteUrl: "https://example.test/?a=1&b=2",
        pageTitle: "A > page",
        pageUrl: "https://example.test/a?<b>"
      }),
      '<div id="print-head">\nSite: <b>A &amp; &lt;site&gt;</b> at https://example.test/?a=1&amp;b=2\n<br/>\nSource page: <b>A &gt; page</b> at https://example.test/a?&lt;b&gt;\n</div>'
    )
  })

  it("handles print, font size, font family, source toggle, close and destroy clicks", () => {
    let printCalls = 0
    let closeCalls = 0
    globalThis.print = () => {
      printCalls++
    }
    globalThis.close = () => {
      closeCalls++
    }

    const content = new FakeElement()
    content.style.setProperty("font-family", "Original Serif", "important")
    const sourceInfo = new FakeElement()
    const originalControl = new FakeElement({
      onclick: "WIKIDOT.printview.listeners.changeFontFamily(event, 'original')",
      "aria-pressed": "true"
    })
    const georgiaControl = new FakeElement({
      onclick: "WIKIDOT.printview.listeners.changeFontFamily(event, 'georgia')",
      "aria-pressed": "false"
    })
    const controls = [originalControl, georgiaControl, new FakeElement()]
    const root = new FakeRoot({ content, sourceInfo, controls })
    const action = wikidotPrintView(root as unknown as HTMLElement)

    const printLink = new FakeElement()
    const printTarget = elementWithClosest('a[onclick="window.print()"]', printLink)
    assert.equal(click(root, printTarget).defaultPrevented, true)
    assert.equal(printCalls, 1)

    const sizeLink = new FakeElement({
      onclick: "WIKIDOT.printview.listeners.changeFontSize(event, '14pt')"
    })
    const sizeTarget = elementWithClosest(
      'a[onclick^="WIKIDOT.printview.listeners.changeFontSize"]',
      sizeLink
    )
    assert.equal(click(root, sizeTarget).defaultPrevented, true)
    assert.equal(content.style.fontSize, "14pt")

    const malformedSize = new FakeElement({
      onclick: "WIKIDOT.printview.listeners.changeFontSize(event, 'bogus')"
    })
    const malformedSizeTarget = elementWithClosest(
      'a[onclick^="WIKIDOT.printview.listeners.changeFontSize"]',
      malformedSize
    )
    assert.equal(click(root, malformedSizeTarget).defaultPrevented, false)
    const missingSize = new FakeElement()
    const missingSizeTarget = elementWithClosest(
      'a[onclick^="WIKIDOT.printview.listeners.changeFontSize"]',
      missingSize
    )
    assert.equal(click(root, missingSizeTarget).defaultPrevented, false)

    const georgiaTarget = elementWithClosest(
      'a[onclick^="WIKIDOT.printview.listeners.changeFontFamily"]',
      georgiaControl
    )
    assert.equal(click(root, georgiaTarget).defaultPrevented, true)
    assert.equal(content.style.getPropertyValue("font-family"), "Georgia")
    assert.equal(originalControl.getAttribute("aria-pressed"), "false")
    assert.equal(georgiaControl.getAttribute("aria-pressed"), "true")

    const originalTarget = elementWithClosest(
      'a[onclick^="WIKIDOT.printview.listeners.changeFontFamily"]',
      originalControl
    )
    assert.equal(click(root, originalTarget).defaultPrevented, true)
    assert.equal(content.style.getPropertyValue("font-family"), "Original Serif")
    assert.equal(content.style.getPropertyPriority("font-family"), "important")

    const toggleLink = new FakeElement()
    const toggleTarget = elementWithClosest(
      'a[onclick="WIKIDOT.printview.listeners.toggleSourceInfo(event)"]',
      toggleLink
    )
    assert.equal(click(root, toggleTarget).defaultPrevented, true)
    assert.equal(sourceInfo.hidden, true)
    assert.equal(toggleLink.getAttribute("aria-pressed"), "true")
    click(root, toggleTarget)
    assert.equal(sourceInfo.hidden, false)
    assert.equal(toggleLink.getAttribute("aria-pressed"), "false")

    const closeLink = new FakeElement()
    const closeTarget = elementWithClosest(
      '#print-options a[href="javascript:;"]:not([onclick])',
      closeLink
    )
    assert.equal(click(root, closeTarget).defaultPrevented, true)
    assert.equal(closeCalls, 1)

    action.destroy()
    assert.equal(click(root, printTarget).defaultPrevented, false)
    assert.equal(printCalls, 1)
  })

  it("restores an empty original font, handles invalid controls and missing elements", () => {
    const content = new FakeElement()
    const root = new FakeRoot({ content, sourceInfo: null, controls: [] })
    const action = wikidotPrintView(root as unknown as HTMLElement)
    const invalidFamily = new FakeElement({
      onclick: "WIKIDOT.printview.listeners.changeFontFamily(event, 'unknown')"
    })
    const invalidTarget = elementWithClosest(
      'a[onclick^="WIKIDOT.printview.listeners.changeFontFamily"]',
      invalidFamily
    )
    assert.equal(click(root, invalidTarget).defaultPrevented, false)
    const missingFamily = new FakeElement()
    const missingFamilyTarget = elementWithClosest(
      'a[onclick^="WIKIDOT.printview.listeners.changeFontFamily"]',
      missingFamily
    )
    assert.equal(click(root, missingFamilyTarget).defaultPrevented, false)

    const original = new FakeElement({
      onclick: "WIKIDOT.printview.listeners.changeFontFamily(event, 'original')"
    })
    const originalTarget = elementWithClosest(
      'a[onclick^="WIKIDOT.printview.listeners.changeFontFamily"]',
      original
    )
    assert.equal(click(root, originalTarget).defaultPrevented, true)
    assert.equal(content.style.getPropertyValue("font-family"), "")

    const toggle = new FakeElement()
    const toggleTarget = elementWithClosest(
      'a[onclick="WIKIDOT.printview.listeners.toggleSourceInfo(event)"]',
      toggle
    )
    assert.equal(click(root, toggleTarget).defaultPrevented, true)
    assert.equal(toggle.getAttribute("aria-pressed"), null)

    const missingClosest = new Event("click", { cancelable: true })
    Object.defineProperty(missingClosest, "target", { configurable: true, value: {} })
    root.dispatchEvent(missingClosest)
    const nullTarget = new Event("click", { cancelable: true })
    Object.defineProperty(nullTarget, "target", { configurable: true, value: null })
    root.dispatchEvent(nullTarget)
    action.destroy()
  })

  it("does not fail when a valid family click has no content", () => {
    const root = new FakeRoot({ content: null })
    const action = wikidotPrintView(root as unknown as HTMLElement)
    const georgia = new FakeElement({
      onclick: "WIKIDOT.printview.listeners.changeFontFamily(event, 'georgia')"
    })
    const target = elementWithClosest(
      'a[onclick^="WIKIDOT.printview.listeners.changeFontFamily"]',
      georgia
    )
    assert.equal(click(root, target).defaultPrevented, true)
    action.destroy()
  })
})
