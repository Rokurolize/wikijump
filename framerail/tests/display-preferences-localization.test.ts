import assert from "node:assert/strict"
import { existsSync, readFileSync, readdirSync } from "node:fs"
import test from "node:test"

import {
  buildDisplayPreferenceLabels,
  displayPreferenceEnglishLabels,
  displayPreferenceLabelKeys,
  interpolateDisplayPreferenceLabel,
  type DisplayPreferenceCatalogue
} from "../src/lib/display-preference-labels.ts"

const locales = ["en", "ja", "ko", "pl", "vi", "zh_Hans"]
const catalogueRoot = new URL("../../locales/fluent/", import.meta.url)
type DisplayPreferenceLabelId = keyof typeof displayPreferenceEnglishLabels

const parseCatalogue = (locale: string): DisplayPreferenceCatalogue => {
  const catalogue: DisplayPreferenceCatalogue = {}
  const fragmentsRoot = new URL("base/.fragments/", catalogueRoot)
  const sources = [readFileSync(new URL(`base/${locale}.ftl`, catalogueRoot), "utf8")]
  if (existsSync(fragmentsRoot)) {
    for (const name of readdirSync(fragmentsRoot).sort()) {
      if (name.endsWith(`.${locale}.ftl`)) {
        sources.push(readFileSync(new URL(name, fragmentsRoot), "utf8"))
      }
    }
  }
  for (const source of sources) {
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

test("locale order templates interpolate runtime values in every locale", () => {
  const english = buildDisplayPreferenceLabels(parseCatalogue("en"))
  assert.equal(
    interpolateDisplayPreferenceLabel(english.localeOrderFallback, { index: 2 }),
    "Fallback 2"
  )
  assert.equal(
    interpolateDisplayPreferenceLabel(english.localeOrderMoveUp, { locale: "日本語" }),
    "Move 日本語 up"
  )

  for (const locale of locales) {
    const labels = buildDisplayPreferenceLabels(parseCatalogue(locale))
    const replacements: [string, Record<string, string | number>][] = [
      [labels.localeOrderFallback, { index: 3 }],
      [labels.localeOrderMoveUp, { locale: "日本語" }],
      [labels.localeOrderMoveDown, { locale: "日本語" }],
      [labels.localeOrderRemove, { locale: "日本語" }]
    ]
    for (const [template, variables] of replacements) {
      const value = interpolateDisplayPreferenceLabel(template, variables)
      assert.ok(value.length > 0, `${locale} produced an empty parameterized label`)
      assert.ok(!/\{\s*\$/u.test(value), `${locale} left a placeholder in ${value}`)
    }
    assert.equal(
      interpolateDisplayPreferenceLabel(labels.localeOrderFallback, {
        index: 3
      }).includes("3"),
      true,
      `${locale} dropped the fallback index`
    )
  }
})
