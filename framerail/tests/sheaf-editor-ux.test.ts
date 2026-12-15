import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { resolve } from "node:path"
import { describe, it } from "node:test"

import {
  isRtlLocale,
  pseudoLocalizeRtl,
  resolveTextDirection,
  RTL_TEST_LOCALE_TAG
} from "../src/lib/editor/rtl-locale.ts"
import {
  DEFAULT_SHEAF_SETTINGS,
  loadSheafSettings,
  normalizeSheafSettings,
  saveSheafSettings,
  SHEAF_SETTINGS_STORAGE_KEY
} from "../src/lib/editor/settings.ts"
import {
  buildSheafStateKey,
  clampSelectionToDoc,
  clearSheafState,
  loadSheafState,
  saveSheafState,
  SHEAF_STATE_VERSION,
  type StorageLike
} from "../src/lib/editor/state.ts"

function createMemoryStorage(): StorageLike {
  const map = new Map<string, string>()
  return {
    getItem: (key) => map.get(key) ?? null,
    setItem: (key, value) => {
      map.set(key, value)
    },
    removeItem: (key) => {
      map.delete(key)
    }
  }
}

describe("RTL test locale and Sheaf logical CSS (#3142)", () => {
  it("identifies RTL locales including the ar-x-rtl test locale", () => {
    assert.equal(RTL_TEST_LOCALE_TAG, "ar-x-rtl")
    assert.equal(isRtlLocale("ar-x-rtl"), true)
    assert.equal(isRtlLocale("he-IL"), true)
    assert.equal(isRtlLocale("fa"), true)
    assert.equal(isRtlLocale("en-US"), false)
    assert.equal(isRtlLocale("ja"), false)
    assert.equal(resolveTextDirection("ar-x-rtl"), "rtl")
    assert.equal(resolveTextDirection("en"), "ltr")
    assert.equal(pseudoLocalizeRtl("Sheaf"), "\u2067Sheaf\u2069")
  })

  it("ships ar-x-rtl Fluent locale with full sheaf key parity", () => {
    const enFtl = readFileSync(
      resolve(import.meta.dirname, "../../locales/fluent/sheaf/en.ftl"),
      "utf8"
    )
    const rtlFtl = readFileSync(
      resolve(import.meta.dirname, "../../locales/test-locales/sheaf/ar-x-rtl.ftl"),
      "utf8"
    )
    const extractKeys = (content: string) =>
      content
        .split("\n")
        .map((line) => /^\s*(\.?[a-z0-9-]+)\s*=/u.exec(line)?.[1])
        .filter((k): k is string => Boolean(k))
    assert.deepEqual(extractKeys(rtlFtl), extractKeys(enFtl))
  })

  it("avoids physical left/right margin, padding, and border in Sheaf components", () => {
    for (const rel of [
      "../src/lib/component/WikitextEditor.svelte",
      "../src/lib/component/SheafSettingsMenu.svelte"
    ]) {
      const src = readFileSync(resolve(import.meta.dirname, rel), "utf8")
      assert.equal(
        /(?:margin|padding|border)-(?:left|right)\s*:/u.test(src),
        false,
        `Expected CSS logical properties in ${rel}`
      )
    }
  })
})

describe("Sheaf state serialization and restoration (#3161)", () => {
  it("saves, restores, clamps selection, and expires stale snapshots", () => {
    const storage = createMemoryStorage()
    const key = buildSheafStateKey("SCP-Wiki", "SCP-173")
    assert.equal(key, "wikijump:sheaf-state:v1:scp-wiki:scp-173")

    const ok = saveSheafState(storage, {
      version: SHEAF_STATE_VERSION,
      key,
      savedAt: 1_000,
      doc: "Hello Wikijump",
      selectionAnchor: 4,
      selectionHead: 99,
      scrollTop: 120,
      scrollLeft: 0,
      title: "SCP-173",
      comments: "draft"
    })
    assert.equal(ok, true)

    const restored = loadSheafState(storage, key, 60_000, 10_000)
    assert.ok(restored)
    assert.equal(restored.doc, "Hello Wikijump")
    assert.equal(restored.selectionAnchor, 4)
    assert.equal(restored.selectionHead, "Hello Wikijump".length)
    assert.equal(restored.scrollTop, 120)
    assert.equal(restored.title, "SCP-173")

    const expired = loadSheafState(storage, key, 5_000, 10_000)
    assert.equal(expired, null)

    clearSheafState(storage, key)
    assert.equal(loadSheafState(storage, key), null)
    assert.deepEqual(clampSelectionToDoc(-5, 200, 10), { anchor: 0, head: 10 })
  })
})

describe("Sheaf settings menu persistence (#3162)", () => {
  it("defaults old and invalid settings to full-document spellchecking", () => {
    const storage = createMemoryStorage()
    assert.equal(DEFAULT_SHEAF_SETTINGS.spellcheckNearCursor, false)
    for (const spellcheckNearCursor of [undefined, null, "true", 1]) {
      storage.setItem(
        SHEAF_SETTINGS_STORAGE_KEY,
        JSON.stringify({ spellcheckNearCursor, darkMode: true })
      )
      const settings = loadSheafSettings(storage)
      assert.equal(settings.spellcheckNearCursor, false)
      assert.equal(settings.darkMode, true)
    }
  })

  it("persists the cursor preference independently of the spellcheck switch", () => {
    const storage = createMemoryStorage()
    const settings = { ...DEFAULT_SHEAF_SETTINGS, spellcheckNearCursor: true }
    assert.ok(saveSheafSettings(storage, settings))
    assert.deepEqual(loadSheafSettings(storage), settings)
    settings.spellcheck = false
    assert.ok(saveSheafSettings(storage, settings))
    assert.deepEqual(loadSheafSettings(storage), settings)
    assert.ok(saveSheafSettings(storage, { ...DEFAULT_SHEAF_SETTINGS }))
    assert.deepEqual(loadSheafSettings(storage), DEFAULT_SHEAF_SETTINGS)
  })

  it("normalizes untrusted input and persists toggles cleanly", () => {
    const storage = createMemoryStorage()
    assert.deepEqual(loadSheafSettings(storage), DEFAULT_SHEAF_SETTINGS)

    const updated = normalizeSheafSettings({
      gutters: false,
      spellcheck: false,
      darkMode: true,
      rtlPreview: true
    })
    assert.equal(updated.gutters, false)
    assert.equal(updated.spellcheck, false)
    assert.equal(updated.darkMode, true)
    assert.equal(updated.rtlPreview, true)
    assert.equal(updated.lineWrapping, true)

    assert.equal(saveSheafSettings(storage, updated), true)
    assert.deepEqual(loadSheafSettings(storage), updated)
  })
})
