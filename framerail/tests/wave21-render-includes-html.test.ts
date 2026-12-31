/* eslint-disable no-script-url -- javascript: URLs are rejected-link fixtures */
import { strict as assert } from "node:assert"
import { createHash } from "node:crypto"
import { readFileSync } from "node:fs"
import test from "node:test"

import { buildGeneratedStylesheetLinksHead } from "../src/lib/generated-page-styles.ts"
import {
  EMBEDDED_HTML_AUTORESIZE_SCRIPT_HASH,
  applyIframeResizeMessage,
  wikidotIframeAutoresize
} from "../src/lib/wikidot/wikidot-iframe-autoresize.ts"

test("buildGeneratedStylesheetLinksHead renders safe stylesheet links and drops unsafe URLs", () => {
  const html = buildGeneratedStylesheetLinksHead([
    {
      href: "https://cdn.example.com/theme.css",
      media: "screen",
      integrity: "sha256-abc123==",
      crossorigin: "anonymous"
    },
    { href: "/local--code/theme:dark/1" },
    { href: "javascript:alert(1)" },
    { href: "//evil.example/a.css" },
    { href: "http://insecure.example/a.css" }
  ])

  assert.equal(
    html,
    '<link rel="stylesheet" href="https://cdn.example.com/theme.css" media="screen" integrity="sha256-abc123==" crossorigin="anonymous" /><link rel="stylesheet" href="/local--code/theme:dark/1" />'
  )
})

test("applyIframeResizeMessage updates only the matching autoresize iframe from its own contentWindow", () => {
  const fakeWinA = {} as MessageEventSource
  const fakeWinB = {} as MessageEventSource
  const iframeA = {
    id: "wj-html-iframe-1-deadbeef",
    contentWindow: fakeWinA,
    style: { height: "0" }
  }
  const iframeB = {
    id: "wj-html-iframe-2-cafebabe",
    contentWindow: fakeWinB,
    style: { height: "0" }
  }
  const fakeRoot = {
    querySelectorAll: () => [iframeA, iframeB]
  } as unknown as ParentNode

  assert.equal(
    applyIframeResizeMessage(
      fakeRoot,
      { type: "wj-iframe-resize", id: "wj-html-iframe-1-deadbeef", height: 420.2 },
      fakeWinA
    ),
    true
  )
  assert.equal(iframeA.style.height, "421px")
  assert.equal(iframeB.style.height, "0")

  // Spoofed source window must be rejected
  assert.equal(
    applyIframeResizeMessage(
      fakeRoot,
      { type: "wj-iframe-resize", id: "wj-html-iframe-1-deadbeef", height: 999 },
      fakeWinB
    ),
    false
  )
  assert.equal(iframeA.style.height, "421px")
})

const scriptHash = (script: string) =>
  `sha256-${createHash("sha256").update(script, "utf8").digest("base64")}`

test("the CSP hash matches the autoresize script Deepwell injects", () => {
  const source = readFileSync(
    new URL(
      "../../deepwell/src/services/render/embedded_html_iframe.rs",
      import.meta.url
    ),
    "utf8"
  )
  const pieces = /const AUTORESIZE_SCRIPT: &str = concat!\((.*?)\n\);/su.exec(source)?.[1]
  assert(pieces, "AUTORESIZE_SCRIPT is missing")
  const script = [...pieces.matchAll(/"([^"\\]*)"/gu)].map((match) => match[1]).join("")
  assert.equal(scriptHash(script), EMBEDDED_HTML_AUTORESIZE_SCRIPT_HASH)

  const manifest = readFileSync(
    new URL("./fixtures/wikidot-well-formed/manifest.json", import.meta.url),
    "utf8"
  )
  const { cases } = JSON.parse(manifest) as {
    cases: { id: string; reference_html: string }[]
  }
  const reference = cases.find(({ id }) => id === "html-srcdoc-sandbox-autoresize")
  const escaped = script.replaceAll("&", "&amp;").replaceAll(">", "&gt;")
  assert(
    reference?.reference_html.includes(`&gt;${escaped}&lt;/script&gt;`),
    "the browser fixture must carry the script Deepwell injects"
  )
})

test("wikidotIframeAutoresize asks existing frames to report and stops listening on destroy", () => {
  const requests: unknown[] = []
  const contentWindow = {
    postMessage: (message: unknown, targetOrigin: string) =>
      requests.push([message, targetOrigin])
  } as unknown as MessageEventSource
  const loaded = {
    id: "wj-html-iframe-1-deadbeef",
    contentWindow,
    style: { height: "0" }
  }
  const detached = {
    id: "wj-html-iframe-2-cafebabe",
    contentWindow: null,
    style: { height: "0" }
  }
  const node = {
    querySelectorAll: () => [loaded, detached]
  } as unknown as HTMLElement
  const fakeWindow = new EventTarget()
  const report = (height: number) =>
    fakeWindow.dispatchEvent(
      Object.assign(new Event("message"), {
        data: { type: "wj-iframe-resize", id: loaded.id, height },
        source: contentWindow
      })
    )

  const previous = Object.getOwnPropertyDescriptor(globalThis, "window")
  Object.defineProperty(globalThis, "window", { value: fakeWindow, configurable: true })
  try {
    const action = wikidotIframeAutoresize(node)
    assert.deepEqual(requests, [[{ type: "wj-iframe-resize-request" }, "*"]])

    report(120)
    assert.equal(loaded.style.height, "120px")
    action.destroy()
    report(240)
    assert.equal(loaded.style.height, "120px")
  } finally {
    if (previous) Object.defineProperty(globalThis, "window", previous)
    else Reflect.deleteProperty(globalThis, "window")
  }
})
