/* eslint-disable no-script-url -- javascript: URLs are rejected-link fixtures */
import { strict as assert } from "node:assert"
import test from "node:test"

import { buildGeneratedStylesheetLinksHead } from "../src/lib/generated-page-styles.ts"
import { applyIframeResizeMessage } from "../src/lib/wikidot/wikidot-iframe-autoresize.ts"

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
