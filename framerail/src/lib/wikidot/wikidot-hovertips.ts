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

const POINTER_GAP = 20

export const positionWikidotHovertip = (
  pointer: { pageX: number; pageY: number; clientX: number; clientY: number },
  tip: { width: number; height: number },
  viewport: { width: number; height: number },
  centered = true
): { left: number; top: number } => {
  let top = pointer.pageY
  if (
    viewport.height - pointer.clientY < tip.height + 2 * POINTER_GAP &&
    pointer.clientY > tip.height + 1.5 * POINTER_GAP
  ) {
    top -= tip.height + 1.5 * POINTER_GAP
  }
  top += POINTER_GAP
  if (!centered) {
    let left = pointer.pageX
    if (
      viewport.width - pointer.clientX < tip.width + 2 * POINTER_GAP &&
      pointer.clientX > tip.width + 1.5 * POINTER_GAP
    ) {
      left -= tip.width + 1.5 * POINTER_GAP
    }
    return { left: left + POINTER_GAP, top }
  }
  let left = pointer.clientX - tip.width * 0.5
  if (left + tip.width > viewport.width - POINTER_GAP) {
    left = viewport.width - tip.width - POINTER_GAP
  }
  if (left < POINTER_GAP) left = POINTER_GAP
  return { left, top }
}

function hovertipContainer(document: Document): HTMLElement {
  const existing = document.getElementById("odialog-hovertips")
  if (existing) return existing

  const container = document.createElement("div")
  container.id = "odialog-hovertips"
  container.style.position = "absolute"
  container.style.zIndex = "100"
  container.style.top = "0px"
  container.style.width = "100%"
  document.body.appendChild(container)
  return container
}

interface WikidotHovertipOptions {
  centered: boolean
  /** Widest the tip may be, as a share of the viewport's width. */
  widthLimit?: number
}

/** Shows `tip` while the pointer is over `control`. */
function bindWikidotHovertip(
  control: HTMLElement,
  tip: HTMLElement,
  { centered, widthLimit }: WikidotHovertipOptions
) {
  const document = control.ownerDocument
  const container = hovertipContainer(document)
  tip.style.position = "absolute"
  tip.style.display = "none"
  tip.style.border = "1px solid black"
  if (control.tagName.toLowerCase() !== "a") control.style.cursor = "help"
  container.appendChild(tip)

  const place = (left: number, top: number) => {
    const { scrollX, scrollY } = document.defaultView as Window
    const containerBox = container.getBoundingClientRect()
    tip.style.left = `${left - (containerBox.left + scrollX)}px`
    tip.style.top = `${top - (containerBox.top + scrollY)}px`
  }
  const move = (event: MouseEvent) => {
    const size = { width: tip.offsetWidth, height: tip.offsetHeight }
    const viewport = {
      width: document.documentElement.clientWidth,
      height: document.documentElement.clientHeight
    }
    // Wikidot places the tip by its size from before this limit applied.
    if (widthLimit && size.width > widthLimit * viewport.width) {
      tip.style.width = `${widthLimit * viewport.width}px`
    }
    const { left, top } = positionWikidotHovertip(event, size, viewport, centered)
    place(left, top)
  }
  const show = (event: MouseEvent) => {
    tip.style.display = "block"
    // An auto-width tip shrinks near the right edge, so measure it at the origin.
    place(0, 0)
    move(event)
  }
  const hide = () => {
    tip.style.display = "none"
  }
  control.addEventListener("mouseover", show)
  control.addEventListener("mousemove", move)
  control.addEventListener("mouseout", hide)
  return {
    show,
    release: () => {
      control.removeEventListener("mouseover", show)
      control.removeEventListener("mousemove", move)
      control.removeEventListener("mouseout", hide)
    }
  }
}

export interface WikidotHovertip {
  show: (event: MouseEvent) => void
  remove: () => void
}

/** Gives `control` its own tip, like Wikidot's `makeTip`. */
export function createWikidotHovertip(
  control: HTMLElement,
  content: readonly (Node | string)[],
  options: WikidotHovertipOptions
): WikidotHovertip {
  const tip = control.ownerDocument.createElement("div")
  tip.className = "hovertip "
  tip.style.width = "auto"
  tip.style.backgroundColor = "white"
  const body = control.ownerDocument.createElement("div")
  body.className = "content"
  body.append(...content)
  tip.append(body)
  const { show, release } = bindWikidotHovertip(control, tip, options)
  return {
    show,
    remove: () => {
      release()
      tip.remove()
    }
  }
}

export const installWikidotHovertips = (document: Document): (() => void) => {
  const window = document.defaultView
  const body = document.body
  if (!window || !body) return () => {}

  const container = hovertipContainer(document)
  const releases: (() => void)[] = []
  let pending = [...body.getElementsByTagName("div")].filter(
    (element) => element.id.endsWith("-hovertip") && element.parentElement !== container
  )

  const attach = (tip: HTMLElement) => {
    const control = document.getElementById(tip.id.replace(/-hovertip$/u, ""))
    if (!control || control === tip) return false

    if (!/hovertip/u.test(tip.className)) tip.className = `hovertip ${tip.className}`
    const hasContent = [...tip.getElementsByTagName("div")].some((element) =>
      element.classList.contains("content")
    )
    if (!hasContent) tip.innerHTML = `<div class="content">${tip.innerHTML}</div>`
    releases.push(bindWikidotHovertip(control, tip, { centered: true }).release)
    return true
  }

  const attachPending = () => {
    pending = pending.filter((tip) => !attach(tip))
  }
  attachPending()

  const observer = new window.MutationObserver(() => {
    if (pending.length) attachPending()
  })
  observer.observe(body, { childList: true, subtree: true })

  return () => {
    observer.disconnect()
    for (const release of releases) release()
  }
}
