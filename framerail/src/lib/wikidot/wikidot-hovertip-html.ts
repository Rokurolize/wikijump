import { isJapaneseWikidotLocale } from "./wikidot-locale.ts"

export type WikidotHovertipTexts = readonly (readonly [
  string,
  string,
  readonly string[]
])[]

const PAGE_TIP = Object.freeze(["\n        ", "    "])
const PARENT_TIP = Object.freeze(["  \n        ", "    "])
const FOOTER_TIP = Object.freeze(["\n            ", "        "])
const LAST_FOOTER_TIP = Object.freeze(["\n            ", "          \n        "])

const ENGLISH_TIPS = Object.freeze({
  first: Object.freeze([
    ["edit-button", "Click here to edit contents of this page.", PAGE_TIP]
  ] as const),
  second: Object.freeze([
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
  ] as const)
})

const JAPANESE_TIPS = Object.freeze({
  first: Object.freeze([
    ["edit-button", "ページを編集するにはこのボタンをクリックしてください。", PAGE_TIP]
  ] as const),
  second: Object.freeze([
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
  ] as const)
})

export const wikidotHovertipTexts = (locale: string | null | undefined) =>
  isJapaneseWikidotLocale(locale) ? JAPANESE_TIPS : ENGLISH_TIPS

const tipsHtml = (tips: WikidotHovertipTexts) =>
  tips
    .map(
      ([control, text, [before, after]]) =>
        `<div id="${control}-hovertip">${before}${text}${after}</div>`
    )
    .join("")

export const buildWikidotHovertipContainersHtml = (locale: string | null | undefined) => {
  const { first, second } = wikidotHovertipTexts(locale)
  return (
    `<div id="page-options-bottom-tips" style="display: none;">${tipsHtml(first)}</div>` +
    `<div id="page-options-bottom-2-tips" style="display: none;">${tipsHtml(second)}</div>`
  )
}
