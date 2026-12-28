import assert from "node:assert/strict"
import { after, before, test } from "node:test"
import { setImmediate } from "node:timers/promises"

import { createTestViteServer } from "./vite-test-server.ts"
import {
  resolveForumPermalinkUrl as staticResolveForumPermalinkUrl,
  wikidotForumThread as staticWikidotForumThread
} from "../src/lib/wikidot/wikidot-forum-thread.ts"

let vite: Awaited<ReturnType<typeof createTestViteServer>>
let mount: typeof import("../src/lib/wikidot/wikidot-forum-thread.ts").wikidotForumThread
let resolveForumPermalinkUrl: typeof import("../src/lib/wikidot/wikidot-forum-thread.ts").resolveForumPermalinkUrl

before(async () => {
  vite = await createTestViteServer()
  mount = (await vite.ssrLoadModule("/src/lib/wikidot/wikidot-forum-thread.ts"))
    .wikidotForumThread
  resolveForumPermalinkUrl = (
    await vite.ssrLoadModule("/src/lib/wikidot/wikidot-forum-thread.ts")
  ).resolveForumPermalinkUrl
})

after(() => vite.close())

test("malformed forum permalink attributes are ignored without throwing", () => {
  assert.equal(
    staticResolveForumPermalinkUrl("http://[", "https://scp-wiki.example.test"),
    null
  )
  assert.equal(
    resolveForumPermalinkUrl("http://[", "https://scp-wiki.example.test"),
    null
  )
  assert.equal(
    resolveForumPermalinkUrl(
      "/forum/t-12/thread#post-7",
      "https://scp-wiki.example.test"
    ),
    "https://scp-wiki.example.test/forum/t-12/thread#post-7"
  )

  const previousElement = globalThis.Element
  const previousHTMLElement = globalThis.HTMLElement
  class FakeElement {
    readonly ownerDocument: {
      defaultView: EventTarget & { location: { origin: string } }
    }
    private readonly attributes: Record<string, string>

    constructor(
      ownerDocument: {
        defaultView: EventTarget & { location: { origin: string } }
      },
      attributes: Record<string, string> = {}
    ) {
      this.ownerDocument = ownerDocument
      this.attributes = attributes
    }

    getAttribute(name: string) {
      return this.attributes[name] ?? null
    }

    closest(selector: string) {
      return selector === "a[onclick]" ? this : null
    }
  }

  try {
    globalThis.Element = FakeElement as unknown as typeof Element
    globalThis.HTMLElement = FakeElement as unknown as typeof HTMLElement
    const view = Object.assign(new EventTarget(), {
      location: { origin: "https://scp-wiki.example.test" }
    })
    const document = { defaultView: view }
    const options = new FakeElement(document)
    const link = new FakeElement(document, {
      href: "http://[",
      onclick: "showPermalink(event,'12')"
    })
    let click: ((event: Event) => void) | undefined
    const root = {
      ownerDocument: document,
      querySelector(selector: string) {
        return selector === "#post-options-12" ? options : null
      },
      contains(value: unknown) {
        return value === link
      },
      addEventListener(_type: string, listener: EventListener) {
        click = listener
      },
      removeEventListener() {}
    }
    const action = staticWikidotForumThread(root as unknown as HTMLElement, {
      threadId: null
    })
    click?.({
      target: link,
      preventDefault() {},
      stopPropagation() {},
      stopImmediatePropagation() {}
    } as unknown as Event)
    action.destroy()
  } finally {
    globalThis.Element = previousElement
    globalThis.HTMLElement = previousHTMLElement
  }
})

const thread = (hash: string, delay?: Promise<void>) => {
  const requests: number[] = []
  const scrolled: string[] = []
  const location = { hash }
  const view = Object.assign(new EventTarget(), {
    location,
    async fetch(_url: string, init: RequestInit) {
      const page = Number(new URLSearchParams(String(init.body)).get("pageNo"))
      requests.push(page)
      if (requests.length === 1) await delay
      return Response.json({ status: "ok", body: String(page) })
    }
  })
  const contents = (page: number) => ({
    page,
    querySelector(selector: string) {
      if (selector.endsWith(".pager-no")) return { textContent: `page ${page} of 4` }
      if (selector === `#post-${page}` || selector === `#post-${page}0`) {
        return { scrollIntoView: () => scrolled.push(selector) }
      }
      return null
    }
  })
  let visible = contents(1)
  class Posts {
    style = {}
    querySelector(selector: string) {
      return visible.querySelector(selector)
    }
    replaceChildren(next: typeof visible) {
      visible = next
    }
  }
  const posts = new Posts()
  const root = Object.assign(new EventTarget(), {
    ownerDocument: {
      defaultView: view,
      createElement: () => ({
        innerHTML: "",
        get content() {
          return contents(Number(this.innerHTML))
        }
      })
    },
    querySelector: () => posts
  })
  const action = mount(root as unknown as HTMLElement, { threadId: 12 })
  return {
    requests,
    scrolled,
    destroy: () => action.destroy(),
    change(next: string) {
      location.hash = next
      view.dispatchEvent(new Event("hashchange"))
    }
  }
}

test("empty, unrelated and malformed fragments leave the thread alone", async () => {
  const client = thread("")
  for (const hash of ["#other", "#post-0", "#post-2x", "#post-2,.post", ""]) {
    client.change(hash)
  }
  await setImmediate()
  assert.deepEqual(client.requests, [])
  assert.deepEqual(client.scrolled, [])
})

test("initial and same-page posts scroll without a request", () => {
  const client = thread("#post-1")
  client.change("#post-10")
  assert.deepEqual(client.requests, [])
  assert.deepEqual(client.scrolled, ["#post-1", "#post-10"])
})

test("search stops on a match and skips the current page on a miss", async () => {
  const client = thread("#post-30")
  await setImmediate()
  assert.deepEqual(client.requests, [2, 3])
  client.change("#post-999")
  await setImmediate()
  assert.deepEqual(client.requests, [2, 3, 1, 2, 4])
  client.change("#post-3")
  assert.deepEqual(client.scrolled, ["#post-30", "#post-3"])
  client.change("#post-4")
  await setImmediate()
  assert.deepEqual(client.scrolled, ["#post-30", "#post-3", "#post-4"])
})

test("late replies cannot override a newer hash or outlive the action", async () => {
  for (const next of ["#post-1", "#post-4", "#other", null]) {
    const gate = Promise.withResolvers<void>()
    const client = thread("#post-2", gate.promise)
    if (next) client.change(next)
    else client.destroy()
    await setImmediate()
    gate.resolve()
    await setImmediate()
    assert.deepEqual(client.scrolled, next?.startsWith("#post-") ? [next] : [])
    client.destroy()
    client.change("#post-1")
    assert.equal(client.scrolled.length, next?.startsWith("#post-") ? 1 : 0)
  }
})
