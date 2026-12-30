import assert from "node:assert/strict"
import { after, test } from "node:test"

import {
  installWikidotCategories,
  type WikidotCategoriesRoot
} from "../src/lib/wikidot/wikidot-categories.ts"
import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

const hooks = registerNodeTestModuleHooks()
after(() => hooks.deregister())

type FakeCategoryElement = {
  style?: { display: string }
  innerHTML?: string
  textContent?: string
}

type FakeCategoryEvent = {
  target?: unknown
  preventDefault(): void
  stopPropagation(): void
}

type RecordedRequest = { url: string; init: RequestInit }

type RecordedListener = {
  type: string
  listener: (event: FakeCategoryEvent) => void
  capture: boolean | undefined
}

test("Wikidot Categories loads once then toggles the retained page list locally", async () => {
  const elements = new Map<string, FakeCategoryElement>([
    [
      "category-pages-17",
      {
        style: { display: "none" },
        innerHTML: ""
      }
    ],
    [
      "category-pages-toggler-17",
      {
        textContent: "+ list pages"
      }
    ]
  ])
  const requests: RecordedRequest[] = []
  const root = {
    document: {
      getElementById(id: string) {
        return elements.get(id) ?? null
      }
    },
    async fetch(url: string, init: RequestInit) {
      requests.push({ url, init })
      return {
        async json() {
          return {
            status: "ok",
            categoryId: 17,
            body: '<ul><li><a href="/alpha">Alpha</a></li></ul>'
          }
        }
      }
    }
  }
  let prevented = 0
  let stopped = 0
  const event: FakeCategoryEvent = {
    preventDefault() {
      prevented += 1
    },
    stopPropagation() {
      stopped += 1
    }
  }

  const module = installWikidotCategories(root as unknown as WikidotCategoriesRoot)
  assert.equal(module.listeners.toggleListPages!(event as unknown as Event, 17), false)
  assert.equal(elements.get("category-pages-17")!.style!.display, "block")
  assert.equal(
    elements.get("category-pages-17")!.innerHTML,
    '<div class="wait-block">loading page list...</div>'
  )
  assert.equal(elements.get("category-pages-toggler-17")!.textContent, "- hide pages")
  assert.equal(requests.length, 1)
  assert.equal(requests[0].url, "/ajax-module-connector.php")
  assert.equal(requests[0].init.method, "POST")
  assert.equal(
    requests[0].init.body!.toString(),
    "moduleName=list%2FWikiCategoriesPageListModule&category_id=17"
  )

  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(
    elements.get("category-pages-17")!.innerHTML,
    '<ul><li><a href="/alpha">Alpha</a></li></ul>'
  )

  assert.equal(module.listeners.toggleListPages!(event as unknown as Event, 17), false)
  assert.equal(elements.get("category-pages-17")!.style!.display, "none")
  assert.equal(elements.get("category-pages-toggler-17")!.textContent, "+ list pages")
  assert.equal(requests.length, 1)

  assert.equal(module.listeners.toggleListPages!(event as unknown as Event, 17), false)
  assert.equal(elements.get("category-pages-17")!.style!.display, "block")
  assert.equal(elements.get("category-pages-toggler-17")!.textContent, "- hide pages")
  assert.equal(requests.length, 1)
  assert.equal(prevented, 3)
  assert.equal(stopped, 3)
})

test("Wikidot Categories ignores malformed or detached controls without a request", () => {
  let requests = 0
  const root = {
    document: { getElementById: () => null },
    async fetch() {
      requests += 1
    }
  }
  const module = installWikidotCategories(root as unknown as WikidotCategoriesRoot)

  assert.equal(module.listeners.toggleListPages!(undefined, 0), false)
  assert.equal(module.listeners.toggleListPages!(undefined, Number.NaN), false)
  assert.equal(module.listeners.toggleListPages!(undefined, 17), false)
  const cleanup = installWikidotCategories(root as unknown as WikidotCategoriesRoot)
  cleanup()
  cleanup()
  assert.equal(requests, 0)
})

test("Wikidot Categories delegates retained inline controls under strict CSP", async () => {
  const listeners: RecordedListener[] = []
  const list = { style: { display: "none" }, innerHTML: "" }
  const toggler = {
    id: "category-pages-toggler-17",
    textContent: "+ list pages",
    closest(selector: string) {
      return selector === 'a[id^="category-pages-toggler-"]' ? this : null
    },
    getAttribute(name: string) {
      return name === "onclick"
        ? "WIKIDOT.modules.WikiCategoriesModule.listeners.toggleListPages(event, 17)"
        : null
    }
  }
  const elements = new Map<string, FakeCategoryElement | typeof toggler>([
    ["category-pages-17", list],
    ["category-pages-toggler-17", toggler]
  ])
  const requests: RecordedRequest[] = []
  const root = {
    document: {
      addEventListener(
        type: string,
        listener: (event: FakeCategoryEvent) => void,
        capture?: boolean
      ) {
        listeners.push({ type, listener, capture })
      },
      getElementById(id: string) {
        return elements.get(id) ?? null
      }
    },
    async fetch(url: string, init: RequestInit) {
      requests.push({ url, init })
      return {
        async json() {
          return { status: "ok", categoryId: 17, body: "<ul><li>Alpha</li></ul>" }
        }
      }
    }
  }
  let prevented = 0
  let stopped = 0
  const event: FakeCategoryEvent = {
    target: toggler,
    preventDefault() {
      prevented += 1
    },
    stopPropagation() {
      stopped += 1
    }
  }

  installWikidotCategories(root as unknown as WikidotCategoriesRoot)
  installWikidotCategories(root as unknown as WikidotCategoriesRoot)
  assert.equal(listeners.length, 1)
  assert.deepEqual(
    { type: listeners[0].type, capture: listeners[0].capture },
    { type: "click", capture: true }
  )

  listeners[0].listener(event)
  assert.equal(prevented, 1)
  assert.equal(stopped, 1)
  assert.equal(list.style.display, "block")
  assert.equal(toggler.textContent, "- hide pages")
  assert.equal(requests.length, 1)

  await new Promise((resolve) => setImmediate(resolve))
  assert.equal(list.innerHTML, "<ul><li>Alpha</li></ul>")
})

test("Wikidot Categories removes its capture listener and remounts once", () => {
  const listeners: ((event: FakeCategoryEvent) => void)[] = []
  const active = new Set<(event: FakeCategoryEvent) => void>()
  const list = { style: { display: "none" }, innerHTML: "" }
  const toggler = {
    id: "category-pages-toggler-17",
    textContent: "+ list pages",
    closest: () => toggler,
    getAttribute: () =>
      "WIKIDOT.modules.WikiCategoriesModule.listeners.toggleListPages(event, 17)"
  }
  const root = {
    document: {
      addEventListener(_type: string, listener: (event: FakeCategoryEvent) => void) {
        listeners.push(listener)
        active.add(listener)
      },
      removeEventListener(_type: string, listener: (event: FakeCategoryEvent) => void) {
        active.delete(listener)
      },
      getElementById: (id: string) =>
        id === "category-pages-17"
          ? list
          : id === "category-pages-toggler-17"
            ? toggler
            : null
    },
    fetch: async () => ({ json: async () => ({}) })
  }
  let callbacks = 0
  const event = {
    target: toggler,
    preventDefault() {
      callbacks += 1
    },
    stopPropagation() {}
  }
  const dispatch = () => active.forEach((listener) => listener(event))

  const first = installWikidotCategories(root as unknown as WikidotCategoriesRoot)
  assert.equal(installWikidotCategories(root as unknown as WikidotCategoriesRoot), first)
  dispatch()
  assert.equal(callbacks, 1)
  first()
  first()
  dispatch()
  assert.equal(callbacks, 1)
  const second = installWikidotCategories(root as unknown as WikidotCategoriesRoot)
  assert.equal(listeners.length, 2)
  dispatch()
  assert.equal(callbacks, 2)
  second()
})

test("Wikidot Categories ignores delegated clicks that fail the retained-control guards", () => {
  const listeners: RecordedListener[] = []
  let requests = 0
  const root = {
    document: {
      addEventListener(
        type: string,
        listener: (event: FakeCategoryEvent) => void,
        capture?: boolean
      ) {
        listeners.push({ type, listener, capture })
      },
      getElementById: () => null
    },
    async fetch() {
      requests += 1
    }
  }
  installWikidotCategories(root as unknown as WikidotCategoriesRoot)
  assert.equal(listeners.length, 1)
  const dispatch = (target: unknown) =>
    listeners[0].listener({
      target,
      preventDefault() {},
      stopPropagation() {}
    })

  dispatch(null)
  dispatch({ closest: () => null })
  dispatch({ closest: () => ({}) })
  dispatch({
    closest: () => ({
      id: "category-pages-toggler-0",
      getAttribute: () =>
        "WIKIDOT.modules.WikiCategoriesModule.listeners.toggleListPages(event, 0)"
    })
  })
  dispatch({
    closest: () => ({
      id: "category-pages-toggler-17",
      getAttribute: () => "WIKIDOT.modules.OtherModule.listeners.toggle(event)"
    })
  })
  assert.equal(requests, 0)
})

test("Wikidot Categories list callback tolerates a detached list and an empty body", () => {
  const list = { style: { display: "none" }, innerHTML: "placeholder" }
  const elements = new Map<string, FakeCategoryElement>([["category-pages-17", list]])
  const root = {
    document: {
      getElementById: (id: string) => elements.get(id) ?? null
    },
    fetch: async () => {
      throw new Error("callbacks are invoked directly in this test")
    }
  }
  const module = installWikidotCategories(root as unknown as WikidotCategoriesRoot)

  module.callbacks.listPages?.({ status: "ok", categoryId: 23, body: "<ul></ul>" })
  assert.equal(list.innerHTML, "placeholder")

  module.callbacks.listPages?.({ status: "ok", categoryId: 17 })
  assert.equal(list.innerHTML, "")
})
