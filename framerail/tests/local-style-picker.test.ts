import { strict as assert } from "node:assert"
import test from "node:test"

import {
  LOCAL_STYLE_PRESETS,
  LOCAL_STYLE_STORAGE_KEY,
  loadLocalStyleState,
  normalizeLocalStyleState,
  resetLocalStyleState,
  resolveEffectiveLocalStyle,
  sanitizeLocalCss,
  saveLocalStyleState
} from "../src/lib/local-style-picker.ts"

function createMemoryStorage() {
  const data = new Map<string, string>()
  return {
    getItem: (key: string) => data.get(key) ?? null,
    setItem: (key: string, value: string) => {
      data.set(key, value)
    },
    removeItem: (key: string) => {
      data.delete(key)
    }
  }
}

test("local style picker persists presets, dark mode, and custom CSS in storage", () => {
  const storage = createMemoryStorage()
  saveLocalStyleState(
    {
      preset: "dark-mode",
      customCss: "#page-title { letter-spacing: 0.02em; }",
      siteOverrides: {
        "scp-wiki": { preset: "high-contrast" }
      }
    },
    storage
  )

  assert.ok(storage.getItem(LOCAL_STYLE_STORAGE_KEY))
  const loaded = loadLocalStyleState(storage)
  assert.equal(loaded.preset, "dark-mode")

  const defaultSite = resolveEffectiveLocalStyle(loaded, "wanderers-library")
  assert.equal(defaultSite.preset, "dark-mode")
  assert.ok(defaultSite.css.includes("color-scheme: dark"))
  assert.ok(defaultSite.css.includes("#page-title"))

  const overriddenSite = resolveEffectiveLocalStyle(loaded, "scp-wiki")
  assert.equal(overriddenSite.preset, "high-contrast")
  assert.ok(overriddenSite.css.includes("#ffff00"))

  const reset = resetLocalStyleState(storage)
  assert.equal(reset.preset, "default")
  assert.equal(storage.getItem(LOCAL_STYLE_STORAGE_KEY), null)
})

test("local style picker strips closing style tags and rejects unknown presets", () => {
  assert.equal(
    sanitizeLocalCss("body {}</STYLE><script>alert(1)</script>"),
    "body {}><script>alert(1)</script>"
  )
  const normalized = normalizeLocalStyleState({
    preset: "nonexistent",
    customCss: "a{color:red}</style>"
  })
  assert.equal(normalized.preset, "default")
  assert.equal(normalized.customCss, "a{color:red}>")
  assert.ok(LOCAL_STYLE_PRESETS.some((preset) => preset.id === "dark-mode"))
})

test("local style picker ignores prototype-pollution override keys", () => {
  const normalized = normalizeLocalStyleState(
    JSON.parse(
      '{"siteOverrides":{"__proto__":{"preset":"dark-mode"},"constructor":{"preset":"high-contrast"},"scp-wiki":{"preset":"compact"}}}'
    )
  )

  assert.equal(Object.getPrototypeOf(normalized.siteOverrides), Object.prototype)
  assert.deepEqual(Object.keys(normalized.siteOverrides), ["scp-wiki"])
  assert.equal(resolveEffectiveLocalStyle(normalized, "scp-wiki").preset, "compact")
})
