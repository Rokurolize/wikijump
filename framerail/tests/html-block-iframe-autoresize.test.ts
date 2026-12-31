import { strict as assert } from "node:assert"
import { readFileSync } from "node:fs"
import test from "node:test"
import vm from "node:vm"

import {
  applyIframeResizeMessage,
  wikidotIframeAutoresize
} from "../src/lib/wikidot/wikidot-iframe-autoresize.ts"

const WWS_MISC = new URL("../../wws/src/handler/misc.rs", import.meta.url)

function wwsHtmlBlockIframeScript() {
  const source = readFileSync(WWS_MISC, "utf8")
  const script = /const HTML_BLOCK_IFRAME_JS: &str = r##"([\s\S]*?)"##;/u.exec(
    source
  )?.[1]
  assert.ok(script, "HTML_BLOCK_IFRAME_JS must stay extractable from wws")
  return script
}

type Listener = (event: { source: unknown; data: unknown }) => void

function runHtmlBlockIframeScript({
  framed = true,
  contentHeight = 0,
  viewportHeight = 0
} = {}) {
  const posted: unknown[] = []
  const listeners: Listener[] = []
  const timers: (() => void)[] = []
  const parent = {
    postMessage(message: unknown, targetOrigin: string) {
      posted.push([message, targetOrigin])
    }
  }
  const frame = {
    innerHeight: viewportHeight,
    onload: null as unknown,
    parent: null as unknown,
    addEventListener(type: string, listener: Listener) {
      assert.equal(type, "message")
      listeners.push(listener)
    }
  }
  frame.parent = framed ? parent : frame
  const body = { scrollHeight: contentHeight, offsetHeight: 0 }
  const document: { body: typeof body; height?: number } = { body }
  let authorOnloadCalls = 0
  frame.onload = () => {
    authorOnloadCalls += 1
  }

  vm.runInNewContext(
    wwsHtmlBlockIframeScript(),
    {
      window: frame,
      document,
      setTimeout: (callback: () => void, delay: number) => {
        assert.equal(delay, 250)
        timers.push(callback)
      }
    },
    { filename: "html-block-iframe.js" }
  )

  const tick = () => {
    const next = timers.shift()
    assert.ok(next, "the script must keep polling")
    next()
  }
  const deliver = (source: unknown, data: unknown) => {
    for (const listener of listeners) listener({ source, data })
  }
  const heights = () =>
    posted.map((entry) => {
      const [message, targetOrigin] = entry as [{ type: string; height: number }, string]
      assert.equal(message.type, "wj-iframe-resize")
      assert.equal(targetOrigin, "*")
      return message.height
    })

  return {
    body,
    document,
    frame,
    parent,
    deliver,
    heights,
    tick,
    load: () => (frame.onload as () => void)(),
    authorOnloadCalls: () => authorOnloadCalls
  }
}

test("wws html-block-iframe.js reports its height to the parent after load", () => {
  const frame = runHtmlBlockIframeScript({ contentHeight: 312 })
  assert.deepEqual(frame.heights(), [])

  frame.load()
  assert.equal(frame.authorOnloadCalls(), 1)
  assert.deepEqual(frame.heights(), [312])

  frame.tick()
  assert.deepEqual(frame.heights(), [312])

  frame.body.scrollHeight = 480
  frame.tick()
  frame.body.scrollHeight = 120
  frame.tick()
  assert.deepEqual(frame.heights(), [312, 480, 120])
})

test("wws html-block-iframe.js reports an empty block once", () => {
  const frame = runHtmlBlockIframeScript({ contentHeight: 0 })
  frame.load()
  frame.tick()
  assert.deepEqual(frame.heights(), [0])
})

test("wws html-block-iframe.js falls back to document height and offset height", () => {
  const frame = runHtmlBlockIframeScript({ contentHeight: 0 })
  frame.document.height = 64
  frame.load()
  assert.deepEqual(frame.heights(), [64])

  delete frame.document.height
  frame.body.offsetHeight = 32
  frame.tick()
  assert.deepEqual(frame.heights(), [64, 32])
})

test("wws html-block-iframe.js ignores growth that only follows its own viewport", () => {
  const frame = runHtmlBlockIframeScript({ contentHeight: 20, viewportHeight: 0 })
  frame.load()
  assert.deepEqual(frame.heights(), [20])

  frame.frame.innerHeight = 20
  frame.body.scrollHeight = 40
  frame.tick()
  frame.tick()
  assert.deepEqual(frame.heights(), [20])

  frame.body.scrollHeight = 90
  frame.tick()
  assert.deepEqual(frame.heights(), [20, 90])

  frame.frame.innerHeight = 90
  frame.body.scrollHeight = 95
  frame.tick()
  assert.deepEqual(frame.heights(), [20, 90, 95])
})

test("wws html-block-iframe.js answers only the parent's report requests", () => {
  const frame = runHtmlBlockIframeScript({ contentHeight: 150 })
  const request = { type: "wj-iframe-resize-request" }

  frame.deliver(frame.parent, request)
  assert.deepEqual(frame.heights(), [])

  frame.load()
  frame.deliver(frame.parent, request)
  assert.deepEqual(frame.heights(), [150, 150])

  frame.deliver({}, request)
  frame.deliver(frame.parent, { type: "wj-iframe-resize" })
  frame.deliver(frame.parent, null)
  assert.deepEqual(frame.heights(), [150, 150])
})

test("wws html-block-iframe.js posts nothing when it is not framed", () => {
  const frame = runHtmlBlockIframeScript({ framed: false, contentHeight: 150 })
  frame.load()
  frame.tick()
  assert.deepEqual(frame.heights(), [])
})

function htmlBlockRoot(frames: { contentWindow: unknown; style: { height: string } }[]) {
  const selectors: string[] = []
  const root = {
    querySelectorAll(selector: string) {
      selectors.push(selector)
      return selector === "iframe.html-block-iframe" ? frames : []
    }
  } as unknown as ParentNode
  return { root, selectors }
}

test("applyIframeResizeMessage resizes only the files-origin frame that sent the report", () => {
  const sender = {} as MessageEventSource
  const reporting = { contentWindow: sender, style: { height: "0px" } }
  const sibling = { contentWindow: {}, style: { height: "0px" } }
  const { root, selectors } = htmlBlockRoot([sibling, reporting])

  assert.equal(
    applyIframeResizeMessage(root, { type: "wj-iframe-resize", height: 312.2 }, sender),
    true
  )
  assert.equal(reporting.style.height, "313px")
  assert.equal(sibling.style.height, "0px")
  assert.deepEqual(selectors, ["iframe.html-block-iframe"])

  assert.equal(
    applyIframeResizeMessage(root, { type: "wj-iframe-resize", height: 99_999 }, sender),
    true
  )
  assert.equal(reporting.style.height, "20000px")
})

test("applyIframeResizeMessage rejects files-origin reports it cannot tie to a frame", () => {
  const reporting = { contentWindow: {}, style: { height: "0px" } }
  const { root } = htmlBlockRoot([reporting])

  for (const [data, source] of [
    [{ type: "wj-iframe-resize", height: 300 }, null],
    [{ type: "wj-iframe-resize", height: 300 }, {}],
    [{ type: "wj-iframe-resize", height: -1 }, reporting.contentWindow],
    [{ type: "wj-iframe-resize", height: Number.NaN }, reporting.contentWindow],
    [{ type: "wj-iframe-resize", height: "300" }, reporting.contentWindow],
    [{ type: "wj-iframe-resize", id: "", height: 300 }, reporting.contentWindow],
    [{ type: "wj-iframe-resize", id: 7, height: 300 }, reporting.contentWindow]
  ] as const) {
    assert.equal(
      applyIframeResizeMessage(root, data, source as MessageEventSource | null),
      false
    )
  }
  assert.equal(reporting.style.height, "0px")
})

test("applyIframeResizeMessage keeps srcdoc reports away from files-origin frames", () => {
  const sender = {}
  const filesOrigin = { contentWindow: sender, style: { height: "0px" } }
  const selectors: string[] = []
  const root = {
    querySelectorAll(selector: string) {
      selectors.push(selector)
      return selector === "iframe.html-block-iframe" ? [filesOrigin] : []
    }
  } as unknown as ParentNode

  assert.equal(
    applyIframeResizeMessage(
      root,
      { type: "wj-iframe-resize", id: "wj-html-iframe-1-deadbeef", height: 300 },
      sender as MessageEventSource
    ),
    false
  )
  assert.equal(filesOrigin.style.height, "0px")
  assert.deepEqual(selectors, ["iframe.w-iframe-autoresize[id]"])
})

test("wikidotIframeAutoresize asks srcdoc and files-origin frames to report", () => {
  const requests: unknown[] = []
  const contentWindow = {
    postMessage: (message: unknown, targetOrigin: string) =>
      requests.push([message, targetOrigin])
  }
  const frame = { contentWindow, style: { height: "0px" } }
  const selectors: string[] = []
  const node = {
    querySelectorAll(selector: string) {
      selectors.push(selector)
      return [frame]
    }
  } as unknown as HTMLElement
  const fakeWindow = new EventTarget()

  const previous = Object.getOwnPropertyDescriptor(globalThis, "window")
  Object.defineProperty(globalThis, "window", { value: fakeWindow, configurable: true })
  try {
    const action = wikidotIframeAutoresize(node)
    assert.deepEqual(selectors, [
      "iframe.w-iframe-autoresize[id], iframe.html-block-iframe"
    ])
    assert.deepEqual(requests, [[{ type: "wj-iframe-resize-request" }, "*"]])

    fakeWindow.dispatchEvent(
      Object.assign(new Event("message"), {
        data: { type: "wj-iframe-resize", height: 88 },
        source: contentWindow
      })
    )
    assert.equal(frame.style.height, "88px")
    action.destroy()
  } finally {
    if (previous) Object.defineProperty(globalThis, "window", previous)
    else Reflect.deleteProperty(globalThis, "window")
  }
})

test("the Wikidot shell root attaches the iframe autoresize listener", () => {
  const shell = readFileSync(
    new URL("../src/lib/sigma-esque/wikidot.svelte", import.meta.url),
    "utf8"
  )
  const root = /<div\s+id="skrollr-body"(?:=>|[^>])*>/u.exec(shell)?.[0] ?? ""
  assert.match(root, /\{@attach fromAction\(wikidotIframeAutoresize\)\}/u)
})
