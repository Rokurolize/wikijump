import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { describe, it } from "node:test"

import {
  normalizePageLockType,
  resolveLockPermissionDisplay
} from "../src/lib/wikidot/page-lock-permissions.ts"

const WIKI_PAGE_LOCALES = ["en", "ja", "zh_Hans", "ko", "vi", "pl"] as const

describe("page lock permission requirements", () => {
  it("normalizes permission-only, wikidot, and unknown lock types to permission-only", () => {
    assert.equal(normalizePageLockType("permission-only"), "permission-only")
    assert.equal(normalizePageLockType("wikidot"), "permission-only")
    assert.equal(normalizePageLockType(null), "permission-only")
    assert.equal(normalizePageLockType(undefined), "permission-only")
    assert.equal(normalizePageLockType("unknown"), "permission-only")
    assert.equal(
      normalizePageLockType("author-or-permission-only"),
      "author-or-permission-only"
    )
  })

  it("resolves localized label and concrete edit permission text for each lock type", () => {
    const i18n = {
      "wiki-page-lock.permission-only": "Permission Only",
      "wiki-page-lock.author-or-permission-only": "Permission/Author Only",
      "wiki-page-lock.permission-only-text":
        "Only site administrators, moderators or members with lock bypass permission, whitelisted users, or users with an active temporary release can edit.",
      "wiki-page-lock.author-or-permission-only-text":
        "Only site members who are page authors, site administrators, moderators or members with lock bypass permission, whitelisted users, or users with an active temporary release can edit."
    }

    const permDisplay = resolveLockPermissionDisplay("permission-only", i18n)
    assert.equal(permDisplay.lockType, "permission-only")
    assert.equal(permDisplay.labelKey, "wiki-page-lock.permission-only")
    assert.equal(permDisplay.descriptionKey, "wiki-page-lock.permission-only-text")
    assert.equal(permDisplay.label, i18n["wiki-page-lock.permission-only"])
    assert.equal(permDisplay.description, i18n["wiki-page-lock.permission-only-text"])

    const wikidotDisplay = resolveLockPermissionDisplay("wikidot", i18n)
    assert.deepEqual(wikidotDisplay, permDisplay)

    const authorDisplay = resolveLockPermissionDisplay("author-or-permission-only", i18n)
    assert.equal(authorDisplay.lockType, "author-or-permission-only")
    assert.equal(authorDisplay.labelKey, "wiki-page-lock.author-or-permission-only")
    assert.equal(
      authorDisplay.descriptionKey,
      "wiki-page-lock.author-or-permission-only-text"
    )
    assert.equal(authorDisplay.label, i18n["wiki-page-lock.author-or-permission-only"])
    assert.equal(
      authorDisplay.description,
      i18n["wiki-page-lock.author-or-permission-only-text"]
    )
  })

  it("falls back to concrete English permission requirements when i18n entries are missing", () => {
    const permFallback = resolveLockPermissionDisplay("permission-only")
    assert.match(permFallback.description, /site administrators/u)
    assert.match(permFallback.description, /moderators or members with lock bypass/u)
    assert.match(permFallback.description, /whitelisted users/u)
    assert.match(permFallback.description, /temporary release/u)
    assert.doesNotMatch(permFallback.description, /perhaps/u)

    const authorFallback = resolveLockPermissionDisplay("author-or-permission-only")
    assert.match(authorFallback.description, /site members who are page authors/u)
    assert.match(authorFallback.description, /site administrators/u)
    assert.match(authorFallback.description, /whitelisted users/u)
    assert.match(authorFallback.description, /temporary release/u)
    assert.doesNotMatch(authorFallback.description, /perhaps/u)
  })

  it("defines concrete lock permission requirement strings across all wiki-page locales", async () => {
    for (const locale of WIKI_PAGE_LOCALES) {
      const content = await readFile(
        new URL(`../../locales/fluent/wiki-page/${locale}.ftl`, import.meta.url),
        "utf8"
      )
      const permMatch = /^ {2}\.permission-only-text = (.+)$/mu.exec(content)
      const authorMatch = /^ {2}\.author-or-permission-only-text = (.+)$/mu.exec(content)
      assert.ok(permMatch, `${locale}: missing .permission-only-text`)
      assert.ok(authorMatch, `${locale}: missing .author-or-permission-only-text`)
      assert.notEqual(
        permMatch[1],
        authorMatch[1],
        `${locale}: permission-only and author-or-permission-only descriptions must differ`
      )
    }

    const enContent = await readFile(
      new URL("../../locales/fluent/wiki-page/en.ftl", import.meta.url),
      "utf8"
    )
    assert.match(
      enContent,
      /^ {2}\.permission-only-text = Only site administrators, moderators or members with lock bypass permission, whitelisted users, or users with an active temporary release can edit\.$/mu
    )
    assert.match(
      enContent,
      /^ {2}\.author-or-permission-only-text = Only site members who are page authors, site administrators, moderators or members with lock bypass permission, whitelisted users, or users with an active temporary release can edit\.$/mu
    )
  })

  it("wires LockPane.svelte to display concrete lock permission requirements", async () => {
    const source = await readFile(
      new URL("../src/routes/(app)/[slug]/[...extra]/LockPane.svelte", import.meta.url),
      "utf8"
    )
    assert.match(source, /resolveLockPermissionDisplay/u)
    assert.match(source, /data-lock-permission-details/u)
    assert.doesNotMatch(source, /`wiki-page-lock\.\$\{lock\.lock_type\}`/u)
  })
})
