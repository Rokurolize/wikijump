import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { describe, it } from "node:test"

import {
  buildWikidotHovertipContainersHtml,
  wikidotHovertipTexts,
  type WikidotHovertipTexts
} from "../src/lib/wikidot/wikidot-hovertip-html.ts"

const PAGE_TIP = ["\n        ", "    "] as const
const PARENT_TIP = ["  \n        ", "    "] as const
const FOOTER_TIP = ["\n            ", "        "] as const
const LAST_FOOTER_TIP = ["\n            ", "          \n        "] as const

const ENGLISH_TIPS: WikidotHovertipTexts = [
  ["edit-button", "Click here to edit contents of this page.", PAGE_TIP]
]
const ENGLISH_SECOND_TIPS: WikidotHovertipTexts = [
  [
    "edit-sections-button",
    "Click here to toggle editing of individual sections of the page (if possible).         Watch headings for an &quot;edit&quot; link when available.",
    PAGE_TIP
  ],
  [
    "edit-append-button",
    "Append content without editing the whole page source.",
    PAGE_TIP
  ],
  ["history-button", "Check out how this page has evolved in the past.", PAGE_TIP],
  [
    "discuss-button",
    "If you want to discuss contents of this page - this is the easiest way to do it.",
    PAGE_TIP
  ],
  ["files-button", "View and manage file attachments for this page.", PAGE_TIP],
  ["site-tools-button", "A few useful tools to manage this Site.", PAGE_TIP],
  ["backlinks-button", "See pages that link to and include this page.", PAGE_TIP],
  [
    "rename-move-button",
    "Change the name (also URL address, possibly the category) of the page.",
    PAGE_TIP
  ],
  ["view-source-button", "View wiki source for this page without editing.", PAGE_TIP],
  [
    "parent-page-button",
    "View/set parent page (used for creating breadcrumbs and structured layout).",
    PARENT_TIP
  ],
  [
    "abuse-report-button",
    "Notify administrators if there is objectionable content in this page.",
    FOOTER_TIP
  ],
  [
    "bug-report-button",
    "Something does not work as expected? Find out what you can do.",
    FOOTER_TIP
  ],
  [
    "wikidot-help-button",
    "General Wikidot.com documentation and help section.",
    FOOTER_TIP
  ],
  [
    "wikidot-tos-button",
    "Wikidot.com Terms of Service - what you can, what you should not etc.",
    FOOTER_TIP
  ],
  ["wikidot-privacy-button", "Wikidot.com Privacy Policy.", LAST_FOOTER_TIP]
]

const JAPANESE_TIPS: WikidotHovertipTexts = [
  ["edit-button", "ページを編集するにはこのボタンをクリックしてください。", PAGE_TIP]
]
const JAPANESE_SECOND_TIPS: WikidotHovertipTexts = [
  [
    "edit-sections-button",
    "セクションごとの編集を切り替えるにはこのボタンをクリックしてください(ページにセクションが設定されている必要があります）。有効になった場合はセクションに&quot;編集&quot;ボタンが設置されます。",
    PAGE_TIP
  ],
  [
    "edit-append-button",
    "ページのソース全体を編集せずに、コンテンツを追加します。",
    PAGE_TIP
  ],
  [
    "history-button",
    "このページが過去にどのように変化したかを調べることができます。",
    PAGE_TIP
  ],
  [
    "discuss-button",
    "このページについて話をしたいときは、これを使うのが一番簡単な方法です。",
    PAGE_TIP
  ],
  [
    "files-button",
    "このページに添付されたファイルの閲覧や管理を行うことができます。",
    PAGE_TIP
  ],
  ["site-tools-button", "サイトの管理についての便利なツール。", PAGE_TIP],
  [
    "backlinks-button",
    "このページへリンクしている、またはこのページをincludeしているページを表示します。",
    PAGE_TIP
  ],
  [
    "rename-move-button",
    "このページの名前(それに伴いURLやページのカテゴリも)を変更します。",
    PAGE_TIP
  ],
  ["view-source-button", "編集せずにこのページのソースコードを閲覧します。", PAGE_TIP],
  [
    "parent-page-button",
    "親ページを設定/閲覧できます(パンくずリストの作成やサイトの構造化に用いられます)",
    PARENT_TIP
  ],
  ["abuse-report-button", "管理者にページの違反を通知する。", FOOTER_TIP],
  [
    "bug-report-button",
    "何か思い通りにいかないことがありますか? 何ができるか調べましょう。",
    FOOTER_TIP
  ],
  [
    "wikidot-help-button",
    "Wikidot.comのシステム概要とヘルプセクションです。",
    FOOTER_TIP
  ],
  [
    "wikidot-tos-button",
    "Wikidot 利用規約 ― 何ができるか、何をすべきでないか etc.",
    FOOTER_TIP
  ],
  ["wikidot-privacy-button", "Wikidot.com プライバシーポリシー", LAST_FOOTER_TIP]
]

const renderTips = (tips: WikidotHovertipTexts) =>
  tips
    .map(
      ([control, text, [before, after]]) =>
        `<div id="${control}-hovertip">${before}${text}${after}</div>`
    )
    .join("")

describe("Wikidot hovertip HTML", () => {
  it("selects Japanese tips only for Japanese Wikidot locales", () => {
    for (const locale of ["ja", "JA", "ja-JP", "ja_JP", "ja-corrections", "jp", "JP"]) {
      assert.deepEqual(wikidotHovertipTexts(locale), {
        first: JAPANESE_TIPS,
        second: JAPANESE_SECOND_TIPS
      })
    }
    for (const locale of [
      "en",
      "en-US",
      "en_GB",
      "fr",
      "ko-KR",
      "zh-TW",
      "jap",
      "japanese",
      "",
      null,
      undefined
    ]) {
      assert.deepEqual(wikidotHovertipTexts(locale), {
        first: ENGLISH_TIPS,
        second: ENGLISH_SECOND_TIPS
      })
    }
  })

  it("returns frozen English tip tables with exact texts and whitespace", () => {
    const tips = wikidotHovertipTexts("en")
    assert.deepEqual(tips.first, ENGLISH_TIPS)
    assert.deepEqual(tips.second, ENGLISH_SECOND_TIPS)
    assert.equal(tips.second.length, 15)
    assert.ok(Object.isFrozen(tips))
    assert.ok(Object.isFrozen(tips.first))
    assert.ok(Object.isFrozen(tips.second))
  })

  it("returns frozen Japanese tip tables with exact texts and whitespace", () => {
    const tips = wikidotHovertipTexts("ja")
    assert.deepEqual(tips.first, JAPANESE_TIPS)
    assert.deepEqual(tips.second, JAPANESE_SECOND_TIPS)
    assert.equal(tips.second.length, 15)
    assert.ok(Object.isFrozen(tips))
    assert.ok(Object.isFrozen(tips.first))
    assert.ok(Object.isFrozen(tips.second))
  })

  it("keeps stable table identities for repeated locale lookups", () => {
    assert.equal(wikidotHovertipTexts("en"), wikidotHovertipTexts(null))
    assert.equal(wikidotHovertipTexts("ja"), wikidotHovertipTexts("jp"))
    assert.equal(wikidotHovertipTexts("en").first, wikidotHovertipTexts("fr").first)
    assert.equal(wikidotHovertipTexts("ja-JP").second, wikidotHovertipTexts("ja").second)
  })

  it("preserves each tip control, text, and line wrapping without decoding entities", () => {
    const english = wikidotHovertipTexts("en")
    const japanese = wikidotHovertipTexts("ja")
    const allEnglish = [...english.first, ...english.second]
    const allJapanese = [...japanese.first, ...japanese.second]
    for (const [index, [control, text]] of allEnglish.entries()) {
      assert.equal(control, allJapanese[index][0])
      assert.doesNotMatch(text, /\n|<[^>]+>/u)
    }
    assert.equal(
      english.second[0][1],
      "Click here to toggle editing of individual sections of the page (if possible).         Watch headings for an &quot;edit&quot; link when available."
    )
    assert.equal(
      japanese.second[0][1],
      "セクションごとの編集を切り替えるにはこのボタンをクリックしてください(ページにセクションが設定されている必要があります）。有効になった場合はセクションに&quot;編集&quot;ボタンが設置されます。"
    )
    assert.deepEqual(english.second[0][2], ["\n        ", "    "])
    assert.deepEqual(english.second[9][2], ["  \n        ", "    "])
    assert.deepEqual(english.second[10][2], ["\n            ", "        "])
    assert.deepEqual(english.second[14][2], ["\n            ", "          \n        "])
  })

  it("emits the two hidden tip containers with the exact English HTML", () => {
    const html = buildWikidotHovertipContainersHtml("en")
    const expected =
      `<div id="page-options-bottom-tips" style="display: none;">${renderTips(ENGLISH_TIPS)}</div>` +
      `<div id="page-options-bottom-2-tips" style="display: none;">${renderTips(ENGLISH_SECOND_TIPS)}</div>`
    assert.equal(html, expected)
    assert.ok(
      html.startsWith('<div id="page-options-bottom-tips" style="display: none;">')
    )
    assert.ok(html.includes('</div><div id="page-options-bottom-2-tips"'))
    assert.ok(html.endsWith("</div>"))
    assert.equal(html.match(/page-options-bottom(?:-2)?-tips/gu)?.length, 2)
    assert.equal(html.match(/style="display: none;"/gu)?.length, 2)
    const controlIds = [...html.matchAll(/<div id="([a-z-]+)-hovertip">/gu)].map(
      (match) => match[1]
    )
    assert.deepEqual(controlIds, [
      "edit-button",
      "edit-sections-button",
      "edit-append-button",
      "history-button",
      "discuss-button",
      "files-button",
      "site-tools-button",
      "backlinks-button",
      "rename-move-button",
      "view-source-button",
      "parent-page-button",
      "abuse-report-button",
      "bug-report-button",
      "wikidot-help-button",
      "wikidot-tos-button",
      "wikidot-privacy-button"
    ])
    assert.equal(controlIds.length, 16)
    assert.ok(html.includes("&quot;edit&quot;"))
    assert.ok(!html.includes('"edit" link'))
  })

  it("places the edit tip and all secondary tips in their respective containers", () => {
    const html = buildWikidotHovertipContainersHtml("en")
    const firstContainer = html.slice(
      html.indexOf("page-options-bottom-tips"),
      html.indexOf('<div id="page-options-bottom-2-tips"')
    )
    const secondContainer = html.slice(
      html.indexOf('<div id="page-options-bottom-2-tips"')
    )
    assert.equal(firstContainer.match(/-hovertip"/gu)?.length, 1)
    assert.ok(firstContainer.includes('<div id="edit-button-hovertip">'))
    assert.equal(secondContainer.match(/-hovertip"/gu)?.length, 15)
    assert.ok(!secondContainer.includes('id="edit-button-hovertip"'))
    assert.ok(secondContainer.includes('<div id="wikidot-privacy-button-hovertip">'))
  })

  it("emits the exact Japanese HTML and differs from the English catalog", () => {
    const japaneseHtml = buildWikidotHovertipContainersHtml("ja")
    const expected =
      `<div id="page-options-bottom-tips" style="display: none;">${renderTips(JAPANESE_TIPS)}</div>` +
      `<div id="page-options-bottom-2-tips" style="display: none;">${renderTips(JAPANESE_SECOND_TIPS)}</div>`
    assert.equal(japaneseHtml, expected)
    assert.equal(japaneseHtml, buildWikidotHovertipContainersHtml("JA-JP"))
    assert.notEqual(japaneseHtml, buildWikidotHovertipContainersHtml("en"))
    assert.ok(
      japaneseHtml.includes("ページを編集するにはこのボタンをクリックしてください。")
    )
    assert.ok(!japaneseHtml.includes("Click here to edit contents of this page."))
  })

  it("falls back to English HTML for every non-Japanese locale", () => {
    const englishHtml = buildWikidotHovertipContainersHtml("en")
    for (const locale of [null, undefined, "", "fr", "ko-KR", "zh-TW", "japanese"]) {
      assert.equal(buildWikidotHovertipContainersHtml(locale), englishHtml)
    }
  })

  it("preserves every retained server-observed tip in both locales", async () => {
    const fixture = JSON.parse(
      await readFile(
        new URL("./fixtures/wikidot-standard-page-chrome.json", import.meta.url),
        "utf8"
      )
    )
    for (const observation of fixture.cases) {
      const html = buildWikidotHovertipContainersHtml(observation.locale)
      assert.equal(Object.keys(observation.tips).length, 16)
      for (const [id, content] of Object.entries(observation.tips)) {
        assert.ok(
          html
            .replaceAll("&quot;", '"')
            .includes(`<div id="${id}-hovertip">${content}</div>`),
          `${observation.locale}: ${id}`
        )
      }
      const orderedIds = [...html.matchAll(/<div id="([a-z-]+)-hovertip">/gu)].map(
        (match) => match[1]
      )
      assert.deepEqual(orderedIds, Object.keys(observation.tips))
    }
  })
})
