import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import test from "node:test"

import {
  buildDisplayPreferenceLabels,
  displayPreferenceEnglishLabels,
  displayPreferenceLabelKeys,
  type DisplayPreferenceCatalogue
} from "../src/lib/display-preference-labels.ts"

const locales = ["en", "ja", "ko", "pl", "vi", "zh_Hans"]
const catalogueRoot = new URL("../../locales/fluent/", import.meta.url)
type DisplayPreferenceLabelId = keyof typeof displayPreferenceEnglishLabels

const parseCatalogue = (locale: string): DisplayPreferenceCatalogue => {
  const catalogue: DisplayPreferenceCatalogue = {}
  const source = readFileSync(new URL(`base/${locale}.ftl`, catalogueRoot), "utf8")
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

test("every display preference label has a catalogue entry in every UI locale", () => {
  for (const locale of locales) {
    const catalogue = parseCatalogue(locale)
    for (const [rawId, key] of Object.entries(displayPreferenceLabelKeys)) {
      const id = rawId as DisplayPreferenceLabelId
      const value = catalogue[key]
      assert.equal(typeof value, "string", `${locale} is missing ${key}`)
      assert.ok(value!.length > 0, `${locale} has an empty value for ${key}`)
      if (locale === "en") {
        assert.equal(value, displayPreferenceEnglishLabels[id], `en value for ${key}`)
      }
    }
  }
})

test("display preference labels fall back to English without leaking identifiers", () => {
  const empty = buildDisplayPreferenceLabels({})
  for (const [rawId, key] of Object.entries(displayPreferenceLabelKeys)) {
    const id = rawId as DisplayPreferenceLabelId
    assert.equal(empty[id], displayPreferenceEnglishLabels[id])
    assert.notEqual(empty[id], key)
  }
})

test("each locale resolves display preference labels without raw identifiers", () => {
  for (const locale of locales) {
    const labels = buildDisplayPreferenceLabels(parseCatalogue(locale))
    for (const [rawId, key] of Object.entries(displayPreferenceLabelKeys)) {
      const id = rawId as DisplayPreferenceLabelId
      assert.notEqual(labels[id], key, `${locale} leaked ${key}`)
      assert.ok(labels[id].length > 0)
    }
  }
})
