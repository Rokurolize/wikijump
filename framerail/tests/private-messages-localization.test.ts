import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import path from "node:path"
import { test } from "node:test"
import { fileURLToPath } from "node:url"

const root = fileURLToPath(new URL("..", import.meta.url))
const localeDirectory = path.join(root, "..", "locales", "fluent", "base")
const locales = ["en", "ja", "ko", "pl", "vi", "zh_Hans"]

const expectedAttributes = [
  "compose",
  "drafts",
  "edit-draft",
  "reply",
  "recipients",
  "recipients-help",
  "subject",
  "body",
  "from",
  "to",
  "date",
  "open",
  "back",
  "unread",
  "read",
  "mark-unread",
  "mark-read",
  "page-size",
  "apply",
  "previous",
  "next",
  "inbox-empty",
  "sent-empty",
  "drafts-empty",
  "missing",
  "error-recipients",
  "error-recipient-missing",
  "error-recipient-blocked",
  "error-subject",
  "error-body",
  "error-send",
  "error-send-rate-limited",
  "desktop-notification-title"
]

function privateMessageAttributes(locale: string) {
  const lines = readFileSync(path.join(localeDirectory, `${locale}.ftl`), "utf8").split(
    "\n"
  )
  const attributes: string[] = []
  let inBlock = false

  for (const line of lines) {
    if (line.startsWith("private-messages =")) {
      inBlock = true
      continue
    }
    if (!inBlock) continue
    if (/^[^\s#]/.test(line)) break

    const attribute = /^\s+\.([A-Za-z0-9-]+)\s*=/.exec(line)
    if (attribute) attributes.push(attribute[1])
  }

  return attributes
}

test("private message copy is present exactly once in every base locale", () => {
  for (const locale of locales) {
    const attributes = privateMessageAttributes(locale)
    assert.deepEqual([...attributes].sort(), [...expectedAttributes].sort(), locale)
    assert.equal(new Set(attributes).size, attributes.length, locale)

    const source = readFileSync(path.join(localeDirectory, `${locale}.ftl`), "utf8")
    for (const key of ["delete", "inbox", "messages", "save", "send", "sent"]) {
      assert.match(source, new RegExp(`^${key} = .+`, "m"), `${locale}:${key}`)
    }
  }
})

const expectedSiteBlockAttributes = [
  "heading",
  "description",
  "site-label",
  "site-help",
  "block",
  "unblock",
  "empty",
  "blocked",
  "unblocked",
  "error",
  "error-site",
  "error-member"
]

function siteBlockAttributes(locale: string) {
  const lines = readFileSync(path.join(localeDirectory, `${locale}.ftl`), "utf8").split(
    "\n"
  )
  const attributes: string[] = []
  let inBlock = false

  for (const line of lines) {
    if (line.startsWith("site-blocks =")) {
      inBlock = true
      continue
    }
    if (!inBlock) continue
    if (/^[^\s#]/.test(line)) break

    const attribute = /^\s+\.([A-Za-z0-9-]+)\s*=/.exec(line)
    if (attribute) attributes.push(attribute[1])
  }

  return attributes
}

test("site block copy is present exactly once in every base locale", () => {
  for (const locale of locales) {
    const attributes = siteBlockAttributes(locale)
    assert.deepEqual(
      [...attributes].sort(),
      [...expectedSiteBlockAttributes].sort(),
      locale
    )
    assert.equal(new Set(attributes).size, attributes.length, locale)
  }
})
