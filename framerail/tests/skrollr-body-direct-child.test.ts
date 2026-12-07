import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import test from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

const appTemplateUrl = new URL("../src/app.html", import.meta.url)

const wikidotPageData = {
  site: {
    name: "Test Wiki",
    locale: "en",
    layout: "wikidot",
    from_wikidot: true
  },
  page: { from_wikidot: true },
  user_session: null,
  compiled_top_bar_html: "",
  compiled_side_bar_html: "",
  compiled_body_html: "<p>Article body</p>"
}

function divBalance(markup: string): number {
  let depth = 0
  let index = 0

  while (index < markup.length) {
    const open = markup.indexOf("<div", index)
    const close = markup.indexOf("</div>", index)
    if (open === -1 && close === -1) break

    if (open !== -1 && (close === -1 || open < close)) {
      depth += 1
      index = open + 4
    } else {
      depth -= 1
      index = close + 6
    }
  }

  return depth
}

test("the document body carries the sveltekit code preload attribute", async () => {
  const template = await readFile(appTemplateUrl, "utf8")
  assert.ok(
    template.includes('<body id="html-body" data-sveltekit-preload-code="hover">'),
    "app.html must keep hover code preloading on the body element"
  )
})

test("the Wikidot shell renders #skrollr-body as a direct child of body", async () => {
  const vite = await createTestViteServer()
  try {
    const { render } = await vite.ssrLoadModule("svelte/server")
    const { default: harness } = await vite.ssrLoadModule(
      "/tests/layout-ssr-harness.svelte"
    )

    const { body } = render(harness, { props: { pageData: wikidotPageData } })

    assert.ok(
      body.includes('<div id="skrollr-body"'),
      "the Wikidot shell must render #skrollr-body"
    )
    assert.ok(
      !body.includes("data-sveltekit-preload-code"),
      "no shell wrapper may carry the preload attribute; it belongs on body"
    )

    const skrollrIndex = body.indexOf('<div id="skrollr-body"')
    assert.equal(
      divBalance(body.slice(0, skrollrIndex)),
      0,
      "#skrollr-body must not be nested inside another element"
    )
  } finally {
    await vite.close()
  }
})
