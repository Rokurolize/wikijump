import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import test from "node:test"

const locales = ["en", "ja", "ko", "pl", "vi", "zh_Hans"]
const key = "forum-post-permalink-copied"
const fluentRoot = new URL("../../locales/fluent/base/", import.meta.url)

const readMessage = (locale: string, messageKey: string) => {
  const source = readFileSync(new URL(`${locale}.ftl`, fluentRoot), "utf8")
  const match = new RegExp(`^${messageKey} = (.+)$`, "mu").exec(source)
  return match?.[1].trim()
}

test("every base locale translates the forum permalink copy confirmation", () => {
  for (const locale of locales) {
    const message = readMessage(locale, key)
    assert.ok(message, `${locale} is missing ${key}`)
    assert.notEqual(message, key, `${locale} leaks the message key`)
  }
  assert.equal(readMessage("en", key), "Copied post link to clipboard.")
})

test("the forum thread route requests and types the permalink confirmation", async () => {
  const route = readFileSync(
    new URL(
      "../src/routes/(app)/forum/t-[thread=id]/[...name]/+page.server.ts",
      import.meta.url
    ),
    "utf8"
  )
  const types = readFileSync(new URL("../src/types/index.ts", import.meta.url), "utf8")

  assert.ok(route.includes(`"${key}": {}`), `thread route requests ${key}`)
  assert.ok(types.includes(`"${key}": string`), `types/index.ts types ${key}`)
})
