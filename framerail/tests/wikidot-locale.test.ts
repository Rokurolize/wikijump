import assert from "node:assert/strict"
import { describe, it } from "node:test"

import {
  editDeniedPopup,
  editLockDeniedDialog,
  editPermissionDeniedDialog,
  editPermissionDeniedMessage,
  isEnglishWikidotLocale,
  isJapaneseWikidotLocale,
  toIntlLocales
} from "../src/lib/wikidot/wikidot-locale.ts"

describe("Wikidot locale compatibility", () => {
  it("recognizes Wikidot Japanese locale identifiers", () => {
    assert.equal(isJapaneseWikidotLocale("ja-corrections"), true)
    assert.equal(isJapaneseWikidotLocale("ja_JP"), true)
    assert.equal(isJapaneseWikidotLocale("en"), false)
  })

  it("maps ja-corrections only at the Intl boundary", () => {
    const wikidotLocales = ["en-US", "ja-corrections", "en"]

    assert.deepEqual(toIntlLocales(wikidotLocales), ["en-US", "ja", "en"])
    assert.deepEqual(wikidotLocales, ["en-US", "ja-corrections", "en"])
    assert.doesNotThrow(() =>
      new Date("2026-07-22T00:00:00Z").toLocaleString(toIntlLocales(wikidotLocales))
    )
  })

  it("recognizes Wikidot English locale identifiers", () => {
    assert.equal(isEnglishWikidotLocale("en"), true)
    assert.equal(isEnglishWikidotLocale("en_US"), true)
    assert.equal(isEnglishWikidotLocale("ja"), false)
    assert.equal(isEnglishWikidotLocale("ko-KR"), false)
    assert.equal(isEnglishWikidotLocale(null), false)
  })

  it("returns the retained Wikidot denial dialog only for English locales", () => {
    assert.deepEqual(editPermissionDeniedDialog("en"), {
      title: "Permission error",
      message: "Please note:",
      extraMessage:
        "Sorry, you can not edit this page. Only members of this site, owner (creator) of this page, site administrators and perhaps selected moderators are allowed to do it.",
      actionLink: { href: "#action:login", label: "Sign in as Wikidot user" },
      inlineActionLink: true,
      closeLabel: "close message"
    })
    assert.deepEqual(
      editPermissionDeniedDialog("en-US"),
      editPermissionDeniedDialog("en")
    )
    assert.equal(editPermissionDeniedDialog("ja"), null)
    assert.equal(editPermissionDeniedDialog("ko-KR"), null)
    assert.equal(editPermissionDeniedDialog("zh-TW"), null)
    assert.equal(editPermissionDeniedDialog(null), null)
  })

  it("presents a lock denial with its reason, distinct from a permission denial", () => {
    const internationalization = {
      "editor-lock-denied-title": "Page locked",
      "editor-lock-denied-lead-in": "Please note:",
      "editor-lock-denied-message": "Locked: { $reason }",
      "editor-lock-reason-none": "no reason given",
      close: "close"
    }
    const lockResult = {
      can_edit: false,
      lock_status: {
        lock_present: true,
        can_edit: false,
        lock_type: "permission-only",
        reason: "Moderation hold",
        expires_at: null
      }
    }

    assert.deepEqual(editLockDeniedDialog(internationalization, lockResult), {
      state: true,
      title: "Page locked",
      message: "Please note:",
      extraMessage: "Locked: Moderation hold",
      closeLabel: "close",
      data: null
    })

    const permissionPopup = editDeniedPopup(
      { can_edit: false },
      internationalization,
      "en"
    )
    assert.equal(permissionPopup.title, "Permission error")
    assert.equal(
      permissionPopup.extraMessage,
      "Sorry, you can not edit this page. Only members of this site, owner (creator) of this page, site administrators and perhaps selected moderators are allowed to do it."
    )
    assert.deepEqual(permissionPopup.actionLink, {
      href: "#action:login",
      label: "Sign in as Wikidot user"
    })

    const lockPopup = editDeniedPopup(lockResult, internationalization, "en")
    assert.equal(lockPopup.title, "Page locked")
    assert.equal(lockPopup.extraMessage, "Locked: Moderation hold")
    assert.equal(lockPopup.actionLink, undefined)

    assert.equal(
      editLockDeniedDialog(internationalization, {
        can_edit: true,
        lock_status: { ...lockResult.lock_status, can_edit: true }
      }),
      null
    )

    assert.deepEqual(
      editLockDeniedDialog(undefined, {
        can_edit: false,
        lock_status: { ...lockResult.lock_status, reason: "  " }
      }),
      {
        state: true,
        title: "Page locked",
        message: "Please note:",
        extraMessage:
          "This page is locked, so you cannot edit it. Reason: no reason given",
        closeLabel: null,
        data: null
      }
    )
  })

  it("localizes the page edit permission error for the EN/CN/KO/JP theme branches", () => {
    assert.equal(
      editPermissionDeniedMessage("ja-corrections"),
      "このページを編集する権限がありません。"
    )
    assert.equal(
      editPermissionDeniedMessage("ko-KR"),
      "이 페이지를 편집할 권한이 없습니다."
    )
    assert.equal(editPermissionDeniedMessage("zh-CN"), "您没有权限编辑此页面。")
    assert.equal(editPermissionDeniedMessage("zh-TW"), "您沒有權限編輯此頁面。")
    assert.equal(
      editPermissionDeniedMessage("en"),
      "You don't have permission to edit this page."
    )
  })
})
