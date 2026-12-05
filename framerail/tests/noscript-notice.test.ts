import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import test from "node:test"

import { createTestViteServer } from "./vite-test-server.ts"

import defaults from "../src/lib/defaults.ts"

const baseLocales = ["en", "ja", "ko", "pl", "vi", "zh_Hans"]
const fluentRoot = new URL("../../locales/fluent/base/", import.meta.url)

const readBaseMessage = (locale: string, key: string) => {
  const source = readFileSync(new URL(`${locale}.ftl`, fluentRoot), "utf8")
  const match = new RegExp(`^${key} = (.+)$`, "mu").exec(source)
  return match?.[1].trim()
}

test("every base locale translates the noscript notice", () => {
  for (const locale of baseLocales) {
    const message = readBaseMessage(locale, "noscript-notice")
    assert.ok(message, `${locale} is missing noscript-notice`)
    assert.notEqual(message, "noscript-notice", `${locale} leaks the message key`)
  }
})

test("page loads request the noscript notice translation", () => {
  assert.deepEqual(defaults.translateKeys["noscript-notice"], {})
})

test("the app layout server-renders the localized noscript notice", async () => {
  const notice = readBaseMessage("en", "noscript-notice")
  assert.ok(notice)

  const vite = await createTestViteServer()
  try {
    const { render } = await vite.ssrLoadModule("svelte/server")
    const { default: harness } = await vite.ssrLoadModule(
      "/tests/layout-ssr-harness.svelte"
    )

    const { body } = render(harness, {
      props: {
        pageData: {
          site: { name: "Test Wiki", locale: "en", layout: "wikijump" },
          internationalization: { "noscript-notice": notice }
        }
      }
    })

    assert.match(
      body,
      new RegExp(
        `<noscript class="wj-noscript-notice[^"]*">${notice.replaceAll(".", "\\.")}</noscript>`,
        "u"
      )
    )
  } finally {
    await vite.close()
  }
})
