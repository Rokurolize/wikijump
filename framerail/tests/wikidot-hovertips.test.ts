import { strict as assert } from "node:assert"
import test from "node:test"

import {
  buildWikidotHovertipContainersHtml,
  installWikidotHovertips,
  positionWikidotHovertip,
  wikidotHovertipTexts
} from "../src/lib/wikidot/wikidot-hovertips.ts"

const WIKIDOT_CONTROL_ORDER = [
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
]

test("emits Wikidot's two hidden tip containers in source order", () => {
  for (const locale of ["en", "ja"]) {
    const html = buildWikidotHovertipContainersHtml(locale)
    assert.match(
      html,
      /^<div id="page-options-bottom-tips" style="display: none;"><div id="edit-button-hovertip">[^<]+<\/div><\/div><div id="page-options-bottom-2-tips" style="display: none;">/u
    )
    assert.deepEqual(
      [...html.matchAll(/<div id="([a-z-]+)-hovertip">/gu)].map((match) => match[1]),
      WIKIDOT_CONTROL_ORDER
    )
  }
})

test("uses the live English and Japanese tip texts", () => {
  const english = new Map([
    ...wikidotHovertipTexts("en").first,
    ...wikidotHovertipTexts("en").second
  ] as unknown as [string, string][])
  const japanese = new Map([
    ...wikidotHovertipTexts("ja").first,
    ...wikidotHovertipTexts("ja").second
  ] as unknown as [string, string][])
  assert.equal(english.get("edit-button"), "Click here to edit contents of this page.")
  assert.equal(
    english.get("edit-sections-button"),
    "Click here to toggle editing of individual sections of the page (if possible).         Watch headings for an &quot;edit&quot; link when available."
  )
  assert.equal(english.get("wikidot-privacy-button"), "Wikidot.com Privacy Policy.")
  assert.equal(
    japanese.get("edit-button"),
    "ページを編集するにはこのボタンをクリックしてください。"
  )
  assert.equal(japanese.get("wikidot-privacy-button"), "Wikidot.com プライバシーポリシー")
})

const VIEWPORT = { width: 1366, height: 900 }
const TIP = { width: 260, height: 32 }
const pointer = (clientX: number, clientY: number, scrollY = 0) => ({
  pageX: clientX,
  pageY: clientY + scrollY,
  clientX,
  clientY
})

test("positions tips with Wikidot's centered rule", () => {
  const position = (x: number, y: number, scrollY: number) =>
    positionWikidotHovertip(pointer(x, y, scrollY), TIP, VIEWPORT)
  assert.deepEqual(position(400, 300, 200), { left: 270, top: 520 })
  assert.deepEqual(position(30, 300, 200), { left: 20, top: 520 })
  assert.deepEqual(position(1360, 300, 200), { left: 1086, top: 520 })
  assert.deepEqual(position(400, 880, 1120), { left: 270, top: 2000 - (32 + 30) + 20 })
})

test("positions tips without the centered rule beside the pointer", () => {
  const position = (x: number, y: number, scrollY: number) =>
    positionWikidotHovertip(pointer(x, y, scrollY), TIP, VIEWPORT, false)
  assert.deepEqual(position(400, 300, 200), { left: 420, top: 520 })
  assert.deepEqual(position(1360, 300, 200), { left: 1360 - (260 + 30) + 20, top: 520 })
  assert.deepEqual(position(400, 880, 1120), { left: 420, top: 2000 - (32 + 30) + 20 })
})

test("default tip contents preserve the retained server HTML in both locales", async () => {
  const { readFile } = await import("node:fs/promises")
  const fixture = JSON.parse(
    await readFile(
      new URL("./fixtures/wikidot-standard-page-chrome.json", import.meta.url),
      "utf8"
    )
  )
  for (const observation of fixture.cases) {
    const html = buildWikidotHovertipContainersHtml(observation.locale)
    for (const [id, content] of Object.entries(observation.tips)) {
      assert.ok(
        html
          .replaceAll("&quot;", '"')
          .includes(`<div id="${id}-hovertip">${content}</div>`),
        `${observation.locale}: ${id}`
      )
    }
  }
})

test("page tips follow the pointer over their control until uninstalled", () => {
  type Listener = (event: ReturnType<typeof pointer>) => void
  const createElement = (tagName: string, id = "") => {
    const listeners = new Map<string, Listener>()
    return {
      tagName,
      id,
      className: "",
      innerHTML: "Tip",
      style: {} as Record<string, string>,
      offsetWidth: TIP.width,
      offsetHeight: TIP.height,
      parentElement: null,
      children: [] as unknown[],
      listeners,
      ownerDocument: undefined as unknown,
      addEventListener: (type: string, listener: Listener) =>
        listeners.set(type, listener),
      removeEventListener: (type: string) => listeners.delete(type),
      appendChild(child: unknown) {
        this.children.push(child)
      },
      getBoundingClientRect: () => ({ left: 10, top: -40 }),
      getElementsByTagName: () => [] as unknown[]
    }
  }
  const controls = [createElement("A", "edit-button")]
  const tips = ["edit-button", "late-button"].map((id) =>
    createElement("DIV", `${id}-hovertip`)
  )
  const body = createElement("BODY")
  body.getElementsByTagName = () => tips
  let mutate = () => {}
  let isObserving = true
  const document = {
    body,
    defaultView: {
      scrollX: 0,
      scrollY: 100,
      MutationObserver: class {
        constructor(callback: () => void) {
          mutate = callback
        }
        observe() {}
        disconnect() {
          isObserving = false
        }
      }
    },
    documentElement: { clientWidth: VIEWPORT.width, clientHeight: VIEWPORT.height },
    createElement,
    getElementById: (id: string) =>
      [...controls, ...(body.children as typeof controls)].find(
        (element) => element.id === id
      ) ?? null
  }
  controls[0].ownerDocument = document

  const uninstall = installWikidotHovertips(document as unknown as Document)
  const [container] = body.children as ReturnType<typeof createElement>[]
  assert.equal(container.id, "odialog-hovertips")
  assert.deepEqual(container.children, [tips[0]])
  assert.equal(tips[0].className, "hovertip ")
  assert.equal(tips[0].innerHTML, '<div class="content">Tip</div>')

  controls[0].listeners.get("mouseover")?.(pointer(400, 300, 100))
  assert.deepEqual(tips[0].style, {
    position: "absolute",
    display: "block",
    border: "1px solid black",
    left: "260px",
    top: "360px"
  })
  controls[0].listeners.get("mouseout")?.(pointer(0, 0))
  assert.equal(tips[0].style.display, "none")

  controls.push(
    Object.assign(createElement("SPAN", "late-button"), { ownerDocument: document })
  )
  mutate()
  assert.deepEqual(container.children, tips)
  assert.equal(controls[1].style.cursor, "help")

  uninstall()
  assert.equal(isObserving, false)
  assert.deepEqual(
    controls.map((control) => control.listeners.size),
    [0, 0]
  )
})
