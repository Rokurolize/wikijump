import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import test from "node:test"

import {
  accountSettingsEnglishLabels,
  accountSettingsLabelKeys,
  buildAccountSettingsLabels,
  type AccountSettingsCatalogue
} from "../src/lib/account-settings-labels.ts"

const locales = ["en", "ja", "ko", "pl", "vi", "zh_Hans"]
const catalogueRoot = new URL("../../locales/fluent/", import.meta.url)
type AccountSettingsLabelId = keyof typeof accountSettingsEnglishLabels

const parseCatalogue = (locale: string): AccountSettingsCatalogue => {
  const catalogue: AccountSettingsCatalogue = {}
  for (const domain of ["base", "wiki-auth"]) {
    const source = readFileSync(new URL(`${domain}/${locale}.ftl`, catalogueRoot), "utf8")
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

test("every account settings label has a catalogue entry in every UI locale", () => {
  for (const locale of locales) {
    const catalogue = parseCatalogue(locale)
    for (const [rawId, key] of Object.entries(accountSettingsLabelKeys)) {
      const id = rawId as AccountSettingsLabelId
      const value = catalogue[key]
      assert.equal(typeof value, "string", `${locale} is missing ${key}`)
      assert.ok(value!.length > 0, `${locale} has an empty value for ${key}`)
      if (locale === "en") {
        assert.equal(value, accountSettingsEnglishLabels[id], `en value for ${key}`)
      }
    }
  }
})

test("account settings labels fall back to English without leaking identifiers", () => {
  const empty = buildAccountSettingsLabels({})
  for (const [rawId, key] of Object.entries(accountSettingsLabelKeys)) {
    const id = rawId as AccountSettingsLabelId
    assert.equal(empty[id], accountSettingsEnglishLabels[id])
    assert.notEqual(empty[id], key)
  }

  const transformed = buildAccountSettingsLabels({
    "account-settings.email-verified": "Address confirmed",
    "reset-password": "reset-password"
  })
  assert.equal(transformed.emailVerified, "Address confirmed")
  assert.equal(transformed.resetPassword, accountSettingsEnglishLabels.resetPassword)
})

test("each locale resolves account settings labels without raw identifiers", () => {
  for (const locale of locales) {
    const labels = buildAccountSettingsLabels(parseCatalogue(locale))
    for (const [rawId, key] of Object.entries(accountSettingsLabelKeys)) {
      const id = rawId as AccountSettingsLabelId
      assert.notEqual(labels[id], key, `${locale} leaked ${key}`)
      assert.ok(labels[id].length > 0)
    }
  }
})
