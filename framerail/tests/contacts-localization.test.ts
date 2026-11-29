import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import test from "node:test"

const locales = ["en", "ja", "ko", "pl", "vi", "zh_Hans"]
const contactKeys = [
  "contacts",
  "contacts.list",
  "contacts.list-empty",
  "contacts.incoming",
  "contacts.incoming-empty",
  "contacts.outgoing",
  "contacts.outgoing-empty",
  "contacts.accept",
  "contacts.decline",
  "contacts.cancel",
  "contacts.remove",
  "contacts.add",
  "contacts.request-sent",
  "contacts.request-received",
  "contacts.existing",
  "contacts.imported-unavailable",
  "contacts.error",
  "account-settings.contacts-note"
]

const parseCatalogue = (locale: string): Record<string, string> => {
  const catalogue: Record<string, string> = {}
  const source = readFileSync(
    new URL(`../../locales/fluent/base/${locale}.ftl`, import.meta.url),
    "utf8"
  )
  let messageId: string | undefined
  for (const line of source.split("\n")) {
    const message = /^([a-zA-Z][a-zA-Z0-9-.]*)\s*=\s*(.*)$/u.exec(line)
    if (message) {
      messageId = message[1]
      catalogue[message[1]] = message[2].trim()
      continue
    }
    const attribute = /^\s+\.([a-zA-Z][a-zA-Z0-9-]*)\s*=\s*(.+)$/u.exec(line)
    if (attribute && messageId) {
      catalogue[`${messageId}.${attribute[1]}`] = attribute[2].trim()
    }
  }
  return catalogue
}

test("every contacts label has a catalogue entry in every UI locale", () => {
  for (const locale of locales) {
    const catalogue = parseCatalogue(locale)
    for (const key of contactKeys) {
      assert.equal(typeof catalogue[key], "string", `${locale} is missing ${key}`)
      assert.ok(catalogue[key].length > 0, `${locale} has an empty value for ${key}`)
    }
  }
})
