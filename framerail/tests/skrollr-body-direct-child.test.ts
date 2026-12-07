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

test("the served document body stays clean of sveltekit preload attributes", async () => {
  const template = await readFile(appTemplateUrl, "utf8")
  assert.ok(
    template.includes('<body id="html-body">'),
    "app.html must keep the served <body> tag unchanged; preload lives on the shell root"
  )
  assert.ok(
    !template.includes('<body id="html-body" data-sveltekit-preload-code'),
    "the hover code preload attribute belongs on the Wikidot shell root, not on <body>"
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
      /<div id="skrollr-body"[^>]*data-sveltekit-preload-code="hover"/u.test(body),
      "the Wikidot shell root must carry the hover code preload attribute"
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
