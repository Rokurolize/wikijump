/* eslint-disable no-script-url -- Wikidot footnote and legacy fixtures use javascript: handlers that compatibility requires */
import assert from "node:assert/strict"
import { afterEach, beforeEach, describe, test } from "node:test"

import {
  isFootnoteDefinitionId,
  legacyReferenceTargetId,
  PersistentFootnoteState,
  wikidotFootnotes
} from "../src/lib/wikidot/wikidot-footnotes.ts"
import {
  performWikidotLegacyAction,
  planWikidotRateActionBindings,
  planWikidotStandaloneActionBindings,
  wikidotLegacyActions
} from "../src/lib/wikidot/wikidot-legacy-actions.ts"
import type { RateBrowserAction } from "../src/lib/wikidot/wikidot-legacy-actions.ts"
import { installWikidotNewPageHelper } from "../src/lib/wikidot/wikidot-new-page-helper.ts"
import type {
  NewPageHelperResponse,
  WikidotNewPageRoot
} from "../src/lib/wikidot/wikidot-new-page-helper.ts"

type GlobalSnapshot = {
  name: string
  descriptor: PropertyDescriptor | undefined
}

const snapshotGlobals = (...names: string[]): GlobalSnapshot[] =>
  names.map((name) => ({
    name,
    descriptor: Object.getOwnPropertyDescriptor(globalThis, name)
  }))

const restoreGlobals = (snapshots: GlobalSnapshot[]): void => {
  for (const { name, descriptor } of snapshots) {
    if (descriptor) Object.defineProperty(globalThis, name, descriptor)
    else Reflect.deleteProperty(globalThis, name)
  }
}

const setGlobal = (name: string, value: unknown): void => {
  Object.defineProperty(globalThis, name, {
    value,
    writable: true,
    configurable: true,
    enumerable: true
  })
}

type FakeFootnoteEvent = {
  target?: unknown
  key?: string
  shiftKey?: boolean
  preventDefault: () => void
  stopPropagation: () => void
}

const makeEvent = (fields: Partial<FakeFootnoteEvent> = {}) => {
  const calls = { prevented: 0, stopped: 0 }
  const event: FakeFootnoteEvent = {
    preventDefault: () => {
      calls.prevented += 1
    },
    stopPropagation: () => {
      calls.stopped += 1
    },
    ...fields
  }
  return { event, calls }
}

class FakeFootnoteElement {
  tagName = "div"
  id = ""
  innerHTML = ""
  className = ""
  textContent = ""
  title = ""
  type = ""
  style: Record<string, string> = {}
  attributes = new Map<string, string>()
  children: FakeFootnoteElement[] = []
  parentElement: FakeFootnoteElement | null = null
  ownerDocument: unknown = undefined
  dataset: Record<string, string> = {}
  visible = false
  removed = false
  clicked = 0
  scrollCalls: unknown[] = []
  animateCalls: { frames: unknown; options: unknown }[] = []
  animate: ((frames: unknown, options: unknown) => unknown) | undefined = undefined
  insertedAfter: FakeFootnoteElement[] = []
  classes = new Set<string>()
  listeners = new Map<string, ((event: FakeFootnoteEvent) => void)[]>()
  querySelectorImpl: ((selector: string) => FakeFootnoteElement | null) | null = null
  querySelectorAllImpl: ((selector: string) => FakeFootnoteElement[]) | null = null
  closestImpl: ((selector: string) => FakeFootnoteElement | null) | null = null
  cloneImpl: ((deep: boolean) => FakeFootnoteElement) | null = null
  clickEffect: (() => void) | null = null

  classList = {
    contains: (name: string) => this.classes.has(name)
  }

  addClass(name: string): void {
    this.classes.add(name)
  }

  append(...elements: FakeFootnoteElement[]): void {
    for (const element of elements) {
      this.children.push(element)
      element.parentElement = this
    }
  }

  getAttribute(name: string): string | null {
    return this.attributes.get(name) ?? null
  }

  setAttribute(name: string, value: string): void {
    this.attributes.set(name, value)
  }

  removeAttribute(name: string): void {
    this.attributes.delete(name)
  }

  addEventListener(type: string, listener: (event: FakeFootnoteEvent) => void): void {
    const entries = this.listeners.get(type) ?? []
    entries.push(listener)
    this.listeners.set(type, entries)
  }

  emit(type: string, event: FakeFootnoteEvent): void {
    for (const listener of this.listeners.get(type) ?? []) listener(event)
  }

  contains(candidate: FakeFootnoteElement): boolean {
    return candidate === this || this.children.some((child) => child.contains(candidate))
  }

  descendants(): FakeFootnoteElement[] {
    const found: FakeFootnoteElement[] = []
    for (const child of this.children) {
      found.push(child, ...child.descendants())
    }
    return found
  }

  querySelector(selector: string): FakeFootnoteElement | null {
    if (this.querySelectorImpl) return this.querySelectorImpl(selector)
    if (selector === "a") {
      return this.descendants().find((child) => child.tagName === "a") ?? null
    }
    if (selector === "a.collapsible-block-link") {
      return (
        this.descendants().find(
          (child) => child.tagName === "a" && child.classes.has("collapsible-block-link")
        ) ?? null
      )
    }
    return null
  }

  querySelectorAll(selector: string): FakeFootnoteElement[] {
    if (this.querySelectorAllImpl) return this.querySelectorAllImpl(selector)
    if (selector === "a[onclick]") {
      return this.descendants().filter(
        (child) => child.tagName === "a" && child.attributes.has("onclick")
      )
    }
    if (selector === "[id]") {
      return this.descendants().filter((child) => child.id !== "")
    }
    return []
  }

  closest(selector: string): FakeFootnoteElement | null {
    if (this.closestImpl) return this.closestImpl(selector)
    if (selector === "a" && this.tagName === "a") return this
    return null
  }

  cloneNode(deep: boolean): FakeFootnoteElement {
    if (this.cloneImpl) return this.cloneImpl(deep)
    const clone = new FakeFootnoteElement()
    clone.innerHTML = this.innerHTML
    return clone
  }

  insertAdjacentElement(_position: string, element: FakeFootnoteElement): void {
    this.insertedAfter.push(element)
  }

  getClientRects(): unknown[] {
    return this.visible ? [{}] : []
  }

  scrollIntoView(options: unknown): void {
    this.scrollCalls.push(options)
  }

  click(event?: FakeFootnoteEvent): void {
    this.clicked += 1
    this.clickEffect?.()
    const clickEvent = event ?? makeEvent().event
    for (const listener of this.listeners.get("click") ?? []) listener(clickEvent)
  }

  remove(): void {
    this.removed = true
  }
}

class FakeMutationObserver {
  static instances: FakeMutationObserver[] = []
  readonly callback: () => void
  observed: { node: unknown; options: unknown }[] = []
  disconnected = false

  constructor(callback: () => void) {
    this.callback = callback
    FakeMutationObserver.instances.push(this)
  }

  observe(node: unknown, options: unknown): void {
    this.observed.push({ node, options })
  }

  disconnect(): void {
    this.disconnected = true
  }
}

const makeFootnoteDocument = (created: FakeFootnoteElement[]) => ({
  createElement: (tagName: string) => {
    const element = new FakeFootnoteElement()
    element.tagName = tagName
    created.push(element)
    return element
  }
})

const makeOwnerDocument = (
  lookup: (id: string) => FakeFootnoteElement | null = () => null
) => {
  const listeners = new Map<string, ((event: FakeFootnoteEvent) => void)[]>()
  return {
    listeners,
    getElementById: lookup,
    addEventListener(type: string, listener: (event: FakeFootnoteEvent) => void) {
      const entries = listeners.get(type) ?? []
      entries.push(listener)
      listeners.set(type, entries)
    }
  }
}

const makeFootnoteLink = (targetId: string): FakeFootnoteElement => {
  const link = new FakeFootnoteElement()
  link.tagName = "a"
  link.setAttribute("onclick", `WIKIDOT.page.utils.scrollToReference('${targetId}')`)
  return link
}

const makeFootnoteTarget = (id: string): FakeFootnoteElement => {
  const target = new FakeFootnoteElement()
  target.id = id
  return target
}

describe("wikidot footnotes coverage", () => {
  let snapshots: GlobalSnapshot[]
  let created: FakeFootnoteElement[]
  let reducedMotion: boolean

  beforeEach(() => {
    snapshots = snapshotGlobals("document", "window", "Element", "MutationObserver")
    created = []
    reducedMotion = false
    FakeMutationObserver.instances = []
    setGlobal("document", makeFootnoteDocument(created))
    setGlobal("window", {
      matchMedia: (query: string) => ({ matches: reducedMotion, query })
    })
    setGlobal("Element", FakeFootnoteElement)
    setGlobal("MutationObserver", FakeMutationObserver)
  })

  afterEach(() => {
    restoreGlobals(snapshots)
  })

  test("footnote state and target id helpers handle boundary values", () => {
    const state = new PersistentFootnoteState()
    assert.equal(isFootnoteDefinitionId("footnote-a_b-1"), true)
    assert.equal(isFootnoteDefinitionId("footnoteref-1"), false)
    assert.equal(isFootnoteDefinitionId("footnote-"), false)
    assert.equal(state.close("missing"), false)
    assert.equal(state.toggle("footnote-1"), true)
    assert.equal(state.toggle("footnote-1"), false)
  })

  test("popover clone strips javascript anchors and jump reveals an animated footnote", () => {
    const root = new FakeFootnoteElement()
    const link = makeFootnoteLink("footnote-1")
    const sup = new FakeFootnoteElement()
    sup.tagName = "sup"
    link.closestImpl = (selector) =>
      selector === "sup" ? sup : selector === "a" ? link : null
    link.parentElement = sup
    const target = makeFootnoteTarget("footnote-1")
    target.visible = true
    const clone = new FakeFootnoteElement()
    clone.innerHTML = "  . Footnote body"
    const cloneAnchor = new FakeFootnoteElement()
    cloneAnchor.tagName = "a"
    cloneAnchor.setAttribute("href", "javascript:void(0)")
    clone.querySelectorImpl = (selector) => (selector === "a" ? cloneAnchor : null)
    target.cloneImpl = () => clone
    target.animate = (frames, options) => {
      target.animateCalls.push({ frames, options })
      return undefined
    }
    root.append(link, target)
    const ownerDocument = makeOwnerDocument((id) => (id === target.id ? target : null))
    root.ownerDocument = ownerDocument

    const behavior = wikidotFootnotes(root as unknown as HTMLElement)
    const open = makeEvent({ target: link, shiftKey: true })
    root.emit("click", open.event)

    assert.equal(link.getAttribute("onclick"), null)
    assert.equal(link.getAttribute("aria-expanded"), "true")
    assert.equal(open.calls.prevented, 1)
    assert.equal(cloneAnchor.removed, true)
    assert.equal(sup.insertedAfter.length, 1)
    const popover = created.find((element) => element.className === "wj-footnote-popover")
    const content = created.find(
      (element) => element.className === "wj-footnote-popover-content"
    )
    const actions = created.find(
      (element) => element.className === "wj-footnote-popover-actions"
    )
    const jump = created.find(
      (element) => element.className === "wj-footnote-popover-jump"
    )
    const close = created.find(
      (element) => element.className === "wj-footnote-popover-close"
    )
    assert.ok(popover)
    assert.ok(content)
    assert.ok(actions)
    assert.ok(jump)
    assert.ok(close)
    assert.equal(popover.getAttribute("role"), "dialog")
    assert.equal(popover.getAttribute("data-footnote-id"), "footnote-1")
    assert.match(popover.style.cssText ?? "", /position:relative/u)
    assert.equal(content.innerHTML, "Footnote body")
    assert.deepEqual(actions.children, [jump, close])
    assert.equal(jump.textContent, "↓")
    assert.equal(jump.title, "Jump to footnote")
    assert.equal(close.textContent, "×")
    assert.equal(close.getAttribute("aria-label"), "Close footnote")

    const jumpEvent = makeEvent()
    jump.click(jumpEvent.event)
    assert.equal(jumpEvent.calls.prevented, 1)
    assert.equal(jumpEvent.calls.stopped, 1)
    assert.deepEqual(target.scrollCalls, [{ behavior: "smooth", block: "center" }])
    assert.equal(target.animateCalls.length, 1)
    assert.deepEqual(target.animateCalls[0].options, {
      duration: 1600,
      easing: "ease-out"
    })

    const closeEvent = makeEvent()
    close.click(closeEvent.event)
    assert.equal(popover.removed, true)
    assert.equal(link.getAttribute("aria-expanded"), "false")
    assert.equal(closeEvent.calls.prevented, 1)
    assert.equal(closeEvent.calls.stopped, 1)
    behavior.destroy()
  })

  test("popover cloning accepts absent, empty, and relative anchors and toggles closed", () => {
    const variants = [
      (clone: FakeFootnoteElement) => {
        clone.querySelectorImpl = () => null
      },
      (clone: FakeFootnoteElement) => {
        const anchor = new FakeFootnoteElement()
        anchor.tagName = "a"
        clone.querySelectorImpl = (selector) => (selector === "a" ? anchor : null)
      },
      (clone: FakeFootnoteElement) => {
        const anchor = new FakeFootnoteElement()
        anchor.tagName = "a"
        anchor.setAttribute("href", "/relative")
        clone.querySelectorImpl = (selector) => (selector === "a" ? anchor : null)
      }
    ]

    for (const [index, configure] of variants.entries()) {
      const root = new FakeFootnoteElement()
      const link = makeFootnoteLink(`footnote-${index + 1}`)
      const target = makeFootnoteTarget(`footnote-${index + 1}`)
      target.visible = true
      target.cloneImpl = () => {
        const clone = new FakeFootnoteElement()
        clone.innerHTML = `. Body ${index + 1}`
        configure(clone)
        return clone
      }
      root.append(link, target)
      root.ownerDocument = makeOwnerDocument((id) => (id === target.id ? target : null))

      const behavior = wikidotFootnotes(root as unknown as HTMLElement, {
        persistentPopover: true
      })
      const open = makeEvent({ target: link })
      root.emit("click", open.event)
      assert.equal(link.getAttribute("aria-expanded"), "true")
      const popover = created.at(-1)
      assert.ok(popover)
      const closed = makeEvent({ target: link })
      root.emit("click", closed.event)
      assert.equal(link.getAttribute("aria-expanded"), "false")
      behavior.destroy()
    }
  })

  test("reveals footnotes inside collapsible blocks and yui tab panels", () => {
    reducedMotion = false
    const runCollapsible = () => {
      const root = new FakeFootnoteElement()
      const link = makeFootnoteLink("footnote-1")
      const target = makeFootnoteTarget("footnote-1")
      target.animate = (frames, options) => {
        target.animateCalls.push({ frames, options })
        return undefined
      }
      const unfolded = new FakeFootnoteElement()
      unfolded.addClass("collapsible-block-unfolded")
      const folded = new FakeFootnoteElement()
      folded.addClass("collapsible-block-folded")
      const foldLink = new FakeFootnoteElement()
      foldLink.tagName = "a"
      foldLink.addClass("collapsible-block-link")
      foldLink.clickEffect = () => {
        target.visible = true
      }
      folded.querySelectorImpl = (selector) =>
        selector === "a.collapsible-block-link" ? foldLink : null
      const block = new FakeFootnoteElement()
      block.addClass("collapsible-block")
      block.append(folded, unfolded)
      unfolded.append(target)
      root.append(link, block)
      root.ownerDocument = makeOwnerDocument(() => target)
      return { root, link, target, foldLink }
    }

    const collapsible = runCollapsible()
    const collapsibleBehavior = wikidotFootnotes(
      collapsible.root as unknown as HTMLElement
    )
    const collapsibleClick = makeEvent({ target: collapsible.link })
    collapsible.root.emit("click", collapsibleClick.event)
    assert.equal(collapsible.foldLink.clicked, 1)
    assert.equal(collapsible.target.visible, true)
    assert.equal(collapsibleClick.calls.prevented, 1)
    assert.deepEqual(collapsible.target.scrollCalls, [
      { behavior: "smooth", block: "center" }
    ])
    assert.equal(collapsible.target.animateCalls.length, 1)
    collapsibleBehavior.destroy()

    const root = new FakeFootnoteElement()
    const link = makeFootnoteLink("footnote-2")
    const target = makeFootnoteTarget("footnote-2")
    target.animate = (frames, options) => {
      target.animateCalls.push({ frames, options })
      return undefined
    }
    const panel0 = new FakeFootnoteElement()
    const panel1 = new FakeFootnoteElement()
    const yuiContent = new FakeFootnoteElement()
    yuiContent.addClass("yui-content")
    const tabView = new FakeFootnoteElement()
    const tab0 = new FakeFootnoteElement()
    const tab1 = new FakeFootnoteElement()
    tab1.clickEffect = () => {
      target.visible = true
    }
    tabView.querySelectorAllImpl = (selector) =>
      selector === ":scope > .yui-nav > li > a" ? [tab0, tab1] : []
    yuiContent.closestImpl = (selector) => (selector === ".yui-navset" ? tabView : null)
    yuiContent.append(panel0, panel1)
    panel1.append(target)
    root.append(link, yuiContent)
    root.ownerDocument = makeOwnerDocument(() => target)
    const behavior = wikidotFootnotes(root as unknown as HTMLElement)
    root.emit("click", makeEvent({ target: link }).event)
    assert.equal(tab0.clicked, 0)
    assert.equal(tab1.clicked, 1)
    assert.equal(target.visible, true)
    assert.equal(target.scrollCalls.length, 1)
    behavior.destroy()
  })

  test("hidden footnote targets stay hidden when reveal controls are absent", () => {
    const cases: {
      build: (root: FakeFootnoteElement, target: FakeFootnoteElement) => void
      expectedScrolls?: number
    }[] = [
      {
        build: (root, target) => {
          const unfolded = new FakeFootnoteElement()
          unfolded.addClass("collapsible-block-unfolded")
          const folded = new FakeFootnoteElement()
          folded.addClass("collapsible-block-folded")
          folded.querySelectorImpl = () => null
          const block = new FakeFootnoteElement()
          block.addClass("collapsible-block")
          block.append(folded, unfolded)
          unfolded.append(target)
          root.append(block)
        }
      },
      {
        build: (root, target) => {
          const block = new FakeFootnoteElement()
          block.addClass("collapsible-block")
          block.append(target)
          root.append(block)
        }
      },
      {
        build: (root, target) => {
          const other = new FakeFootnoteElement()
          const unfolded = new FakeFootnoteElement()
          unfolded.addClass("collapsible-block-unfolded")
          const block = new FakeFootnoteElement()
          block.addClass("collapsible-block")
          block.append(other, unfolded, target)
          root.append(block)
        }
      },
      {
        build: (root, target) => {
          const panel = new FakeFootnoteElement()
          const yuiContent = new FakeFootnoteElement()
          yuiContent.addClass("yui-content")
          yuiContent.closestImpl = () => null
          yuiContent.append(panel)
          panel.append(target)
          root.append(yuiContent)
        }
      },
      {
        build: (root, target) => {
          const panel = new FakeFootnoteElement()
          const yuiContent = new FakeFootnoteElement()
          yuiContent.addClass("yui-content")
          const tabView = new FakeFootnoteElement()
          tabView.querySelectorAllImpl = () => []
          yuiContent.closestImpl = (selector) =>
            selector === ".yui-navset" ? tabView : null
          yuiContent.append(panel)
          panel.append(target)
          root.append(yuiContent)
        }
      },
      {
        build: (root, target) => {
          const hiddenPanel = new FakeFootnoteElement()
          hiddenPanel.append(target)
          const yuiContent = new FakeFootnoteElement()
          yuiContent.addClass("yui-content")
          target.parentElement = hiddenPanel
          hiddenPanel.parentElement = yuiContent
          root.append(yuiContent)
        }
      },
      {
        build: (root, target) => {
          const unfolded = new FakeFootnoteElement()
          unfolded.addClass("collapsible-block-unfolded")
          const block = new FakeFootnoteElement()
          block.addClass("collapsible-block")
          block.append(unfolded)
          unfolded.append(target)
          target.visible = true
          root.append(block)
        },
        expectedScrolls: 1
      }
    ]

    for (const [index, entry] of cases.entries()) {
      const root = new FakeFootnoteElement()
      const link = makeFootnoteLink(`footnote-${index + 1}`)
      const target = makeFootnoteTarget(`footnote-${index + 1}`)
      entry.build(root, target)
      root.append(link)
      root.ownerDocument = makeOwnerDocument(() => target)
      const behavior = wikidotFootnotes(root as unknown as HTMLElement)
      root.emit("click", makeEvent({ target: link }).event)
      assert.equal(target.scrollCalls.length, entry.expectedScrolls ?? 0)
      behavior.destroy()
    }
  })

  test("scroll behavior honors reduced motion and absent animate methods", () => {
    reducedMotion = true
    const root = new FakeFootnoteElement()
    const link = makeFootnoteLink("footnote-1")
    const target = makeFootnoteTarget("footnote-1")
    target.visible = true
    target.animate = (frames, options) => {
      target.animateCalls.push({ frames, options })
      return undefined
    }
    root.append(link, target)
    root.ownerDocument = makeOwnerDocument(() => target)
    const first = wikidotFootnotes(root as unknown as HTMLElement)
    root.emit("click", makeEvent({ target: link }).event)
    assert.deepEqual(target.scrollCalls, [{ behavior: "auto", block: "center" }])
    assert.equal(target.animateCalls.length, 0)
    first.destroy()

    reducedMotion = false
    const root2 = new FakeFootnoteElement()
    const link2 = makeFootnoteLink("footnote-2")
    const target2 = makeFootnoteTarget("footnote-2")
    target2.visible = true
    root2.append(link2, target2)
    root2.ownerDocument = makeOwnerDocument(() => target2)
    const second = wikidotFootnotes(root2 as unknown as HTMLElement)
    root2.emit("click", makeEvent({ target: link2 }).event)
    assert.deepEqual(target2.scrollCalls, [{ behavior: "smooth", block: "center" }])
    assert.equal(target2.animateCalls.length, 0)
    second.destroy()
  })

  test("ignores unrelated clicks, handles keyboard escapes, and disconnects observers", () => {
    const root = new FakeFootnoteElement()
    const invalidLink = new FakeFootnoteElement()
    invalidLink.tagName = "a"
    invalidLink.setAttribute("onclick", "alert('not-a-footnote')")
    const validLink = makeFootnoteLink("footnote-1")
    const unboundAnchor = new FakeFootnoteElement()
    unboundAnchor.tagName = "a"
    const child = new FakeFootnoteElement()
    const target = makeFootnoteTarget("footnote-1")
    target.visible = true
    root.append(invalidLink, validLink, unboundAnchor, child, target)
    const ownerDocument = makeOwnerDocument((id) => (id === target.id ? target : null))
    root.ownerDocument = ownerDocument

    const behavior = wikidotFootnotes(root as unknown as HTMLElement)
    assert.equal(invalidLink.getAttribute("onclick"), "alert('not-a-footnote')")
    assert.equal(validLink.getAttribute("onclick"), null)

    const nonElement = makeEvent({ target: {} })
    root.emit("click", nonElement.event)
    assert.equal(nonElement.calls.prevented, 0)
    const nonAnchor = makeEvent({ target: child })
    root.emit("click", nonAnchor.event)
    assert.equal(nonAnchor.calls.prevented, 0)
    const unbound = makeEvent({ target: unboundAnchor })
    root.emit("click", unbound.event)
    assert.equal(unbound.calls.prevented, 0)
    const outsideLink = new FakeFootnoteElement()
    outsideLink.tagName = "a"
    const outside = makeEvent({ target: outsideLink })
    root.emit("click", outside.event)
    assert.equal(outside.calls.prevented, 0)

    const keydown = ownerDocument.listeners.get("keydown") ?? []
    assert.equal(keydown.length, 1)
    const enter = makeEvent({ key: "Enter" })
    keydown[0](enter.event)
    const emptyEscape = makeEvent({ key: "Escape" })
    keydown[0](emptyEscape.event)
    assert.equal(validLink.getAttribute("aria-expanded"), null)

    root.emit("click", makeEvent({ target: validLink, shiftKey: true }).event)
    assert.equal(validLink.getAttribute("aria-expanded"), "true")
    keydown[0](makeEvent({ key: "Escape" }).event)
    assert.equal(validLink.getAttribute("aria-expanded"), "false")

    const lateLink = makeFootnoteLink("footnote-2")
    root.append(lateLink)
    const observer = FakeMutationObserver.instances[0]
    assert.ok(observer)
    assert.equal(observer.observed.length, 1)
    observer.callback()
    assert.equal(lateLink.getAttribute("onclick"), null)
    behavior.destroy()
    assert.equal(observer.disconnected, true)
  })

  test("works without ownerDocument and resolves duplicate ids within the node", () => {
    const root = new FakeFootnoteElement()
    const link = makeFootnoteLink("footnote-1")
    const target = makeFootnoteTarget("footnote-1")
    target.visible = true
    root.append(link, target)
    const behavior = wikidotFootnotes(root as unknown as HTMLElement)
    root.emit("click", makeEvent({ target: link }).event)
    assert.equal(target.scrollCalls.length, 1)
    behavior.destroy()
  })

  test("popover jump does nothing when the target cannot be revealed", () => {
    const root = new FakeFootnoteElement()
    const link = makeFootnoteLink("footnote-1")
    const target = makeFootnoteTarget("footnote-1")
    target.visible = false
    root.append(link, target)
    root.ownerDocument = makeOwnerDocument(() => target)
    const behavior = wikidotFootnotes(root as unknown as HTMLElement, {
      persistentPopover: true
    })
    root.emit("click", makeEvent({ target: link }).event)
    const jump = created.find(
      (element) => element.className === "wj-footnote-popover-jump"
    )
    assert.ok(jump)
    jump.click()
    assert.equal(target.scrollCalls.length, 0)
    behavior.destroy()
  })

  test("legacy reference target helper trims and rejects malformed handlers", () => {
    assert.equal(
      legacyReferenceTargetId("  WIKIDOT.page.utils.scrollToReference('bibitem-4'); "),
      "bibitem-4"
    )
    assert.equal(
      legacyReferenceTargetId("WIKIDOT.page.utils.scrollToReference('x y')"),
      null
    )
  })
})

class FakePageElement {
  parentElement: FakePageElement | null = null
}

class FakePageForm extends FakePageElement {
  elements: FakePageElement[] = []
  templateSelect: FakePageSelect | null = null
  onsubmitAttr: string | null = null
  box: FakePageElement | null = null

  getAttribute(name: string): string | null {
    return name === "onsubmit" ? this.onsubmitAttr : null
  }

  closest(selector: string): FakePageElement | null {
    return selector === ".new-page-box" ? this.box : null
  }

  querySelector(selector: string): FakePageSelect | null {
    return selector === "select[name='template']" ? this.templateSelect : null
  }
}

class FakePageSelect extends FakePageElement {
  name = ""
  value = ""
  disabled = false
}

class FakePageInput extends FakePageElement {
  name = ""
  type = "text"
  value = ""
  disabled = false
  checked = false
}

class FakePageTextArea extends FakePageElement {
  name = ""
  value = ""
  disabled = false
}

const flushAsync = async (): Promise<void> => {
  await new Promise<void>((resolve) => setImmediate(resolve))
  await new Promise<void>((resolve) => setImmediate(resolve))
}

describe("wikidot new page helper coverage", () => {
  let snapshots: GlobalSnapshot[]

  beforeEach(() => {
    snapshots = snapshotGlobals(
      "Element",
      "HTMLFormElement",
      "HTMLInputElement",
      "HTMLSelectElement",
      "HTMLTextAreaElement",
      "fetch"
    )
    setGlobal("Element", FakePageElement)
    setGlobal("HTMLFormElement", FakePageForm)
    setGlobal("HTMLInputElement", FakePageInput)
    setGlobal("HTMLSelectElement", FakePageSelect)
    setGlobal("HTMLTextAreaElement", FakePageTextArea)
    setGlobal("fetch", async () => {
      throw new Error("unexpected fetch")
    })
  })

  afterEach(() => {
    restoreGlobals(snapshots)
  })

  const makeRoot = (
    cookie = "",
    overrides: Partial<{
      document: unknown
      href: string
      origin: string
    }> = {}
  ) => {
    let reloads = 0
    const location = {
      href: overrides.href ?? "https://wiki.example.test/source-page",
      origin: overrides.origin ?? "https://wiki.example.test",
      reload: () => {
        reloads += 1
      }
    }
    const root = {
      location,
      document:
        "document" in overrides
          ? overrides.document
          : {
              cookie,
              addEventListener() {
                return undefined
              },
              removeEventListener() {
                return undefined
              }
            }
    } as unknown as WikidotNewPageRoot
    return { root, location, reloads: () => reloads }
  }

  const pageEvent = (target: unknown) => {
    const calls = { prevented: 0, stopped: 0 }
    const event = {
      target,
      preventDefault: () => {
        calls.prevented += 1
      },
      stopPropagation: () => {
        calls.stopped += 1
      }
    } as unknown as Event
    return { event, calls }
  }

  test("listener.create handles missing events, forms, and template selection", () => {
    const { root } = makeRoot()
    const notifications: string[] = []
    const helper = installWikidotNewPageHelper(root, (message) =>
      notifications.push(message)
    )
    assert.equal(helper.listeners.create(undefined as unknown as Event), false)

    const noTarget = pageEvent(undefined)
    assert.equal(helper.listeners.create(noTarget.event), false)
    assert.equal(noTarget.calls.prevented, 1)
    assert.equal(noTarget.calls.stopped, 1)

    const nonElement = pageEvent({})
    assert.equal(helper.listeners.create(nonElement.event), false)

    const outsideTarget = new FakePageElement()
    assert.equal(helper.listeners.create(pageEvent(outsideTarget).event), false)

    const form = new FakePageForm()
    const select = new FakePageSelect()
    select.name = "template"
    select.value = ""
    form.templateSelect = select
    const child = new FakePageElement()
    child.parentElement = form
    const emptyTemplate = pageEvent(child)
    assert.equal(helper.listeners.create(emptyTemplate.event), false)
    assert.deepEqual(notifications, ["Please select a template."])
    assert.equal(emptyTemplate.calls.prevented, 1)
    assert.equal(emptyTemplate.calls.stopped, 1)
  })

  test("submit listener classifies forms and ensures the Wikidot module shape", () => {
    const submitListeners: ((event: Event) => void)[] = []
    const documentObject = {
      cookie: "",
      addEventListener(type: string, listener: (event: Event) => void) {
        if (type === "submit") submitListeners.push(listener)
      },
      removeEventListener(type: string, listener: (event: Event) => void) {
        if (type !== "submit") return
        const index = submitListeners.indexOf(listener)
        if (index >= 0) submitListeners.splice(index, 1)
      }
    }
    const { root } = makeRoot("", { document: documentObject })
    const notifications: string[] = []
    const helper = installWikidotNewPageHelper(root, (message) =>
      notifications.push(message)
    )
    assert.equal(
      installWikidotNewPageHelper(root, () => notifications.push("duplicate")),
      helper
    )
    assert.equal(submitListeners.length, 1)

    const dispatch = (target: unknown) => {
      for (const listener of [...submitListeners]) {
        listener(pageEvent(target).event)
      }
    }
    dispatch(new FakePageElement())
    const otherForm = new FakePageForm()
    otherForm.onsubmitAttr = "other()"
    dispatch(otherForm)
    assert.deepEqual(notifications, [])

    const boxForm = new FakePageForm()
    boxForm.box = new FakePageElement()
    const emptySelect = new FakePageSelect()
    emptySelect.value = ""
    boxForm.templateSelect = emptySelect
    dispatch(boxForm)
    assert.deepEqual(notifications, ["Please select a template."])

    const onsubmitForm = new FakePageForm()
    onsubmitForm.onsubmitAttr =
      "WIKIDOT.modules.NewPageHelperModule.listeners.create(event)"
    onsubmitForm.templateSelect = emptySelect
    dispatch(onsubmitForm)
    assert.deepEqual(notifications, [
      "Please select a template.",
      "Please select a template."
    ])

    helper()
    helper()
    assert.equal(submitListeners.length, 0)

    const rootWithoutNamespace = {
      location: {
        href: "https://wiki.example.test/",
        origin: "https://wiki.example.test"
      }
    } as unknown as WikidotNewPageRoot
    const first = installWikidotNewPageHelper(rootWithoutNamespace, () => {})
    const wikidotRoot = rootWithoutNamespace as unknown as {
      WIKIDOT?: { modules?: Record<string, unknown> }
    }
    assert.ok(wikidotRoot.WIKIDOT?.modules?.NewPageHelperModule)
    first()

    const existingNamespace = {
      location: {
        href: "https://wiki.example.test/",
        origin: "https://wiki.example.test"
      },
      WIKIDOT: { modules: {} }
    } as unknown as WikidotNewPageRoot
    installWikidotNewPageHelper(existingNamespace, () => {})()
    const existingModules = existingNamespace as unknown as {
      WIKIDOT?: { modules?: Record<string, unknown> }
    }
    assert.ok(existingModules.WIKIDOT?.modules?.NewPageHelperModule)

    const partialModule = {
      location: {
        href: "https://wiki.example.test/",
        origin: "https://wiki.example.test"
      },
      WIKIDOT: { modules: { NewPageHelperModule: {} } }
    } as unknown as WikidotNewPageRoot
    const partial = installWikidotNewPageHelper(partialModule, () => {})
    assert.equal(typeof partial.listeners.create, "function")
    assert.equal(typeof partial.callbacks.create, "function")
    partial()
  })

  test("submission serializes form controls and token cookies then reloads", async () => {
    const { root, location, reloads } = makeRoot(
      "other=1; wikidot_token7=abc=def; trailing=2"
    )
    const calls: { url: string; init: RequestInit }[] = []
    setGlobal("fetch", async (url: string, init: RequestInit) => {
      calls.push({ url, init })
      return {
        json: async () => ({ status: "ok", goToUrl: "." })
      }
    })
    const notifications: string[] = []
    const helper = installWikidotNewPageHelper(root, (message) =>
      notifications.push(message)
    )

    const form = new FakePageForm()
    const template = new FakePageSelect()
    template.name = "template"
    template.value = "default"
    form.templateSelect = template

    const title = new FakePageInput()
    title.name = "title"
    title.value = "My Title"
    const checked = new FakePageInput()
    checked.name = "checkbox-checked"
    checked.type = "checkbox"
    checked.value = "yes"
    checked.checked = true
    const unchecked = new FakePageInput()
    unchecked.name = "checkbox-unchecked"
    unchecked.type = "checkbox"
    unchecked.value = "no"
    const radio = new FakePageInput()
    radio.name = "radio-unchecked"
    radio.type = "radio"
    radio.value = "r"
    const disabled = new FakePageInput()
    disabled.name = "disabled"
    disabled.value = "ignored"
    disabled.disabled = true
    const unnamed = new FakePageInput()
    unnamed.value = "ignored"
    const select = new FakePageSelect()
    select.name = "color"
    select.value = "red"
    const textArea = new FakePageTextArea()
    textArea.name = "comments"
    textArea.value = "hello"
    form.elements = [
      template,
      title,
      checked,
      unchecked,
      radio,
      disabled,
      unnamed,
      select,
      textArea,
      new FakePageElement()
    ]

    const submit = pageEvent(form)
    assert.equal(helper.listeners.create(submit.event), false)
    assert.equal(submit.calls.prevented, 1)
    assert.equal(submit.calls.stopped, 1)
    await flushAsync()

    assert.deepEqual(notifications, [])
    assert.equal(calls.length, 1)
    assert.equal(calls[0].url, "/ajax-module-connector.php")
    assert.equal(calls[0].init.method, "POST")
    assert.deepEqual(calls[0].init.headers, {
      "content-type": "application/x-www-form-urlencoded"
    })
    assert.equal(calls[0].init.credentials, "same-origin")
    const body = calls[0].init.body as URLSearchParams
    assert.equal(body.get("template"), "default")
    assert.equal(body.get("title"), "My Title")
    assert.equal(body.get("checkbox-checked"), "yes")
    assert.equal(body.has("checkbox-unchecked"), false)
    assert.equal(body.has("radio-unchecked"), false)
    assert.equal(body.has("disabled"), false)
    assert.equal(body.has(""), false)
    assert.equal(body.get("color"), "red")
    assert.equal(body.get("comments"), "hello")
    assert.equal(body.get("action"), "misc/NewPageHelperAction")
    assert.equal(body.get("event"), "createNewPage")
    assert.equal(body.get("moduleName"), "Empty")
    assert.equal(body.get("wikidot_token7"), "abc=def")
    assert.equal(location.href, "https://wiki.example.test/source-page")
    assert.equal(reloads(), 1)
  })

  test("successful fetch routes without cookies or template select and reports JSON errors", async () => {
    const { root, location } = makeRoot("", { document: undefined })
    const requests: string[] = []
    let responseData: NewPageHelperResponse = {
      status: "ok",
      unixName: "run-owned:new-page"
    }
    setGlobal("fetch", async (_url: string, init: RequestInit) => {
      requests.push((init.body as URLSearchParams).toString())
      return {
        json: async () => responseData
      }
    })
    const notifications: string[] = []
    const helper = installWikidotNewPageHelper(root, (message) =>
      notifications.push(message)
    )
    const form = new FakePageForm()
    const input = new FakePageInput()
    input.name = "field"
    input.value = "value"
    form.elements = [input]
    const event = pageEvent(form)
    assert.equal(helper.listeners.create(event.event), false)
    await flushAsync()
    assert.equal(requests.length, 1)
    assert.ok(!requests[0].includes("wikidot_token7"))
    assert.equal(location.href, "/run-owned:new-page/edit/true")

    const rootWithoutToken = makeRoot("foo=bar")
    const helperWithoutToken = installWikidotNewPageHelper(
      rootWithoutToken.root,
      () => {}
    )
    const tokenBody: string[] = []
    setGlobal("fetch", async (_url: string, init: RequestInit) => {
      tokenBody.push((init.body as URLSearchParams).toString())
      return {
        json: async () => responseData
      }
    })
    helperWithoutToken.listeners.create(pageEvent(new FakePageForm()).event)
    await flushAsync()
    assert.equal(tokenBody.length, 1)
    assert.ok(!tokenBody[0].includes("wikidot_token7"))

    const rootWithCookieMismatch = makeRoot("other=1")
    const mismatchHelper = installWikidotNewPageHelper(
      rootWithCookieMismatch.root,
      () => {}
    )
    const mismatchBodies: string[] = []
    setGlobal("fetch", async (_url: string, init: RequestInit) => {
      mismatchBodies.push((init.body as URLSearchParams).toString())
      return { json: async () => ({ status: "ok", unixName: "next" }) }
    })
    mismatchHelper.listeners.create(pageEvent(new FakePageForm()).event)
    await flushAsync()
    assert.equal(mismatchBodies.length, 1)
    assert.ok(!mismatchBodies[0].includes("wikidot_token7"))

    responseData = { status: "ok", unixName: "after-error" }
    setGlobal("fetch", async () => ({
      json: async () => {
        throw new Error("bad json")
      }
    }))
    const failingHelper = installWikidotNewPageHelper(makeRoot().root, (message) =>
      notifications.push(`json:${message}`)
    )
    failingHelper.listeners.create(pageEvent(new FakePageForm()).event)
    await flushAsync()
    assert.deepEqual(notifications, ["json:NewPage request failed"])
  })

  test("redirect routing covers reload, missing unixName, invalid bases, and errors", () => {
    const rootHarness = makeRoot()
    const notifications: string[] = []
    const helper = installWikidotNewPageHelper(rootHarness.root, (message) =>
      notifications.push(message)
    )
    helper.callbacks.create(null as unknown as NewPageHelperResponse)
    assert.deepEqual(notifications, ["NewPage request failed"])
    helper.callbacks.create({ status: "error", message: "exists" })
    assert.deepEqual(notifications, ["NewPage request failed", "exists"])

    helper.callbacks.create({ status: "ok", goToUrl: "." })
    assert.equal(rootHarness.reloads(), 1)

    const missingUnix = makeRoot()
    installWikidotNewPageHelper(missingUnix.root, () => {}).callbacks.create({
      status: "ok"
    })
    assert.equal(missingUnix.location.href, "https://wiki.example.test/source-page")

    const invalidBase = makeRoot("", { href: "not a valid url" })
    installWikidotNewPageHelper(invalidBase.root, () => {}).callbacks.create({
      status: "ok",
      goToUrl: "safe"
    })
    assert.equal(invalidBase.location.href, "not a valid url")

    const offOrigin = makeRoot()
    installWikidotNewPageHelper(offOrigin.root, () => {}).callbacks.create({
      status: "ok",
      goToUrl: "//attacker.example/path"
    })
    assert.equal(offOrigin.location.href, "https://wiki.example.test/source-page")

    const valid = makeRoot()
    installWikidotNewPageHelper(valid.root, () => {}).callbacks.create({
      status: "ok",
      unixName: "page",
      templateId: "1",
      pageTitle: "Title",
      tags: "a b",
      parentPage: "parent"
    })
    assert.equal(
      valid.location.href,
      "/page/edit/true/t/1/title/Title/tags/a%20b/parentPage/parent"
    )
  })
})

type MockActionElement = {
  parentElement?: unknown
  onclick?: ((event: unknown) => unknown) | null
  append?: () => void
  name?: string
  type?: string
  value?: string
  alt?: string
  title?: string
  src?: string
  getAttribute(name: string): string | null
  removeAttribute(name: string): void
  setAttribute(name: string, value: string): void
}

const makeActionElement = (): MockActionElement => {
  const attributes = new Map<string, string>()
  return {
    parentElement: undefined,
    getAttribute(name: string) {
      return attributes.get(name) ?? null
    },
    removeAttribute(name: string) {
      attributes.delete(name)
    },
    setAttribute(name: string, value: string) {
      attributes.set(name, value)
    }
  }
}

const WIKIDOT_PRINTUSER_LINKS = [
  '.printuser > a[href^="https://www.wikidot.com/user:info/"][onclick]',
  '.printuser > a[href^="http://www.wikidot.com/user:info/"][onclick]'
].join(", ")

type MockLegacyElement = {
  attributes: Map<string, string>
  onclick?: ((event: unknown) => unknown) | null
  getAttribute(name: string): string | null
}

const makePrintuserElement = (
  onclick: string | null,
  href: string | null
): MockLegacyElement => {
  const attributes = new Map<string, string>()
  if (onclick !== null) attributes.set("onclick", onclick)
  if (href !== null) attributes.set("href", href)
  return {
    attributes,
    getAttribute(name: string) {
      return attributes.get(name) ?? null
    }
  }
}

const makeLegacyRoot = (query: (selector: string) => unknown[] = () => []) => {
  const listeners = new Map<string, ((...args: unknown[]) => unknown)[]>()
  const removed: { type: string; listener: unknown }[] = []
  const root = {
    addEventListener(type: string, listener: (...args: unknown[]) => unknown) {
      const entries = listeners.get(type) ?? []
      entries.push(listener)
      listeners.set(type, entries)
    },
    removeEventListener(type: string, listener: (...args: unknown[]) => unknown) {
      removed.push({ type, listener })
      const entries = listeners.get(type) ?? []
      const index = entries.indexOf(listener)
      if (index >= 0) entries.splice(index, 1)
    },
    querySelectorAll(selector: string) {
      return query(selector)
    }
  }
  return { root, listeners, removed }
}

describe("wikidot legacy actions coverage", () => {
  let snapshots: GlobalSnapshot[]

  beforeEach(() => {
    snapshots = snapshotGlobals("WIKIDOT", "document", "location")
  })

  afterEach(() => {
    restoreGlobals(snapshots)
  })

  test("default userInfo listener validates ids, document availability, and anchors", () => {
    const { root } = makeLegacyRoot()
    wikidotLegacyActions(root as unknown as HTMLElement, {
      actions: [],
      runtime: {}
    })
    const globalRef = globalThis as unknown as {
      WIKIDOT?: {
        page?: { listeners?: { userInfo?: (userId: number) => unknown } }
      }
    }
    const listener = globalRef.WIKIDOT?.page?.listeners?.userInfo
    assert.equal(typeof listener, "function")
    assert.equal(listener!(1.5), false)
    assert.equal(listener!(Number.MAX_SAFE_INTEGER + 1), false)
    assert.equal(listener!(42), false)

    setGlobal("document", {})
    assert.equal(listener!(42), false)

    const expected = "WIKIDOT.page.listeners.userInfo(20000007); return false;"
    const anchors = [
      makePrintuserElement("other()", "https://www.wikidot.com/user:info/a"),
      makePrintuserElement(expected, "https://www.wikidot.com/user:info/alice")
    ]
    const assigned: string[] = []
    let seenSelector = ""
    setGlobal("document", {
      querySelectorAll(selector: string) {
        seenSelector = selector
        return anchors
      }
    })
    setGlobal("location", {
      assign: (url: string) => {
        assigned.push(url)
      }
    })
    assert.equal(listener!(20000007), false)
    assert.equal(seenSelector, WIKIDOT_PRINTUSER_LINKS)
    assert.deepEqual(assigned, ["/user:info/alice"])

    setGlobal("document", {
      querySelectorAll: () => [
        makePrintuserElement(expected, "https://example.test/not-user")
      ]
    })
    assert.equal(listener!(20000007), false)
    assert.deepEqual(assigned, ["/user:info/alice"])

    setGlobal("document", {
      querySelectorAll: () => [anchors[1]]
    })
    setGlobal("location", undefined)
    assert.equal(listener!(20000007), false)

    setGlobal("location", {})
    assert.equal(listener!(20000007), false)
    assert.deepEqual(assigned, ["/user:info/alice"])

    setGlobal("document", { querySelectorAll: () => [] })
    assert.equal(listener!(20000007), false)
    setGlobal("document", {
      querySelectorAll: () => [makePrintuserElement(expected, null)]
    })
    assert.equal(listener!(20000007), false)
    assert.deepEqual(assigned, ["/user:info/alice"])
  })

  test("existing userInfo listeners are preserved", () => {
    const existing = () => "kept"
    const globalRef = globalThis as unknown as {
      WIKIDOT?: {
        page?: { listeners?: { userInfo?: (userId: number) => unknown } }
      }
    }
    setGlobal("WIKIDOT", {
      page: { listeners: { userInfo: existing } }
    })
    const { root } = makeLegacyRoot()
    wikidotLegacyActions(root as unknown as HTMLElement, {
      actions: [],
      runtime: {}
    })
    assert.equal(globalRef.WIKIDOT?.page?.listeners?.userInfo, existing)
  })

  test("printuser binding skips malformed handlers and binds valid numeric ids", () => {
    const calls: number[] = []
    setGlobal("WIKIDOT", {
      page: {
        listeners: {
          userInfo: (userId: number) => {
            calls.push(userId)
            return false
          }
        }
      }
    })
    const missingOnclick = makePrintuserElement(
      null,
      "https://www.wikidot.com/user:info/a"
    )
    const malformed = makePrintuserElement(
      "WIKIDOT.page.listeners.userInfo(bad); return false;",
      "https://www.wikidot.com/user:info/b"
    )
    const huge = makePrintuserElement(
      "WIKIDOT.page.listeners.userInfo(999999999999999999999999); return false;",
      "https://www.wikidot.com/user:info/c"
    )
    const validOnclick = "WIKIDOT.page.listeners.userInfo(20000017); return false;"
    const valid = makePrintuserElement(
      validOnclick,
      "https://www.wikidot.com/user:info/d"
    )
    const { root } = makeLegacyRoot((selector) =>
      selector === WIKIDOT_PRINTUSER_LINKS ? [missingOnclick, malformed, huge, valid] : []
    )
    const behavior = wikidotLegacyActions(root as unknown as HTMLElement, {
      actions: [],
      runtime: {}
    })
    assert.equal(missingOnclick.onclick, undefined)
    assert.equal(malformed.onclick, undefined)
    assert.equal(huge.onclick, undefined)
    assert.equal(typeof valid.onclick, "function")
    assert.equal(valid.onclick!({}), false)
    assert.deepEqual(calls, [20000017])
    behavior.destroy()
  })

  test("performWikidotLegacyAction catches failures and rejects invalid descriptors", async () => {
    const errors: unknown[] = []
    const thrown = new Error("boom")
    assert.equal(
      await performWikidotLegacyAction(
        makeActionElement() as unknown as Parameters<
          typeof performWikidotLegacyAction
        >[0],
        { type: "edit" },
        {
          edit: () => {
            throw thrown
          },
          error: (error: unknown) => {
            errors.push(error)
          }
        }
      ),
      false
    )
    assert.deepEqual(errors, [thrown])
    const failingNotification = new Error("notification failed")
    const rejectedElement = makeActionElement()
    await assert.rejects(
      performWikidotLegacyAction(
        rejectedElement as unknown as Parameters<typeof performWikidotLegacyAction>[0],
        { type: "edit" },
        {
          edit: () => {
            throw thrown
          },
          error: () => {
            throw failingNotification
          }
        }
      ),
      (error: unknown) => error === failingNotification
    )
    assert.equal(rejectedElement.getAttribute("aria-busy"), null)
    assert.equal(
      await performWikidotLegacyAction(
        makeActionElement() as unknown as Parameters<
          typeof performWikidotLegacyAction
        >[0],
        { type: "source" },
        {
          source: () => {
            throw new Error("quiet")
          }
        }
      ),
      false
    )

    const fingerprint = "0123456789abcdef0123456789abcdef"
    const invalidActions = [
      { type: "set-tags", index: -1, fingerprint },
      { type: "set-tags", index: 0, fingerprint: "bad" },
      { type: "set-tags", index: 1.5, fingerprint },
      { type: "rate", index: 0, fingerprint: "bad", value: 1 },
      { type: "rate-cancel", index: -1, fingerprint }
    ]
    let calls = 0
    for (const action of invalidActions) {
      assert.equal(
        await performWikidotLegacyAction(
          makeActionElement() as unknown as Parameters<
            typeof performWikidotLegacyAction
          >[0],
          action as unknown as Parameters<typeof performWikidotLegacyAction>[1],
          {
            setTags: () => {
              calls += 1
            },
            rate: () => {
              calls += 1
            },
            cancelRate: () => {
              calls += 1
            }
          }
        ),
        false
      )
    }
    assert.equal(calls, 0)

    assert.equal(
      await performWikidotLegacyAction(
        makeActionElement() as unknown as Parameters<
          typeof performWikidotLegacyAction
        >[0],
        {
          type: "set-tags",
          index: 0,
          fingerprint
        },
        {}
      ),
      false
    )
    assert.equal(
      await performWikidotLegacyAction(
        makeActionElement() as unknown as Parameters<
          typeof performWikidotLegacyAction
        >[0],
        { type: "rate", index: 0, fingerprint, value: 1 },
        {}
      ),
      false
    )
    assert.equal(
      await performWikidotLegacyAction(
        makeActionElement() as unknown as Parameters<
          typeof performWikidotLegacyAction
        >[0],
        { type: "rate-cancel", index: 0, fingerprint },
        {}
      ),
      false
    )
  })

  test("rate planning validates star groups and rejects mixed control sources", () => {
    const fingerprint = "0123456789abcdef0123456789abcdef"
    const control = () =>
      makeActionElement() as unknown as Parameters<
        typeof planWikidotRateActionBindings
      >[0][number]
    const stars = Array.from({ length: 5 }, control)
    const point = control()
    const actions: RateBrowserAction[] = Array.from({ length: 5 }, (_, index) => ({
      type: "rate",
      index,
      fingerprint,
      value: (index + 1) as 1 | 2 | 3 | 4 | 5
    }))

    assert.deepEqual(planWikidotRateActionBindings([point], [stars], actions), [])
    assert.deepEqual(
      planWikidotRateActionBindings(
        [],
        [[control(), control(), control(), control()], [control()]],
        actions
      ),
      []
    )
    const cancelFirst = [
      { type: "rate-cancel", index: 0, fingerprint },
      ...actions.slice(1)
    ] as RateBrowserAction[]
    assert.deepEqual(planWikidotRateActionBindings([], [stars], cancelFirst), [])
    const wrongValue = actions.map((action, index) =>
      index === 0 && action.type === "rate" ? { ...action, value: 2 } : action
    ) as RateBrowserAction[]
    assert.deepEqual(planWikidotRateActionBindings([], [stars], wrongValue), [])
  })

  test("widget initialization preserves existing images and parses missing ratings", () => {
    const existingImages = [
      makeActionElement() as unknown as Parameters<
        typeof planWikidotRateActionBindings
      >[0][number],
      makeActionElement() as unknown as Parameters<
        typeof planWikidotRateActionBindings
      >[0][number]
    ]
    const existingWidget = {
      querySelector: (selector: string) =>
        selector === "img" ? existingImages[0] : null,
      querySelectorAll: (selector: string) => (selector === "img" ? existingImages : [])
    }
    const createdElements: MockActionElement[] = []
    const widgetFor = (dataset: Record<string, string>) => ({
      dataset,
      style: {} as Record<string, string>,
      ownerDocument: {
        createElement: () => {
          const element = makeActionElement()
          element.append = () => {}
          createdElements.push(element)
          return element
        }
      },
      querySelector: () => null,
      querySelectorAll: () => [],
      append: () => undefined
    })
    const widgets = [
      existingWidget,
      widgetFor({}),
      widgetFor({ rating: "bad" }),
      widgetFor({ rating: "2.5" })
    ]
    const { root } = makeLegacyRoot((selector) =>
      selector === ".page-rate-widget-start" ? widgets : []
    )
    wikidotLegacyActions(root as unknown as HTMLElement, {
      actions: [],
      rateActions: [],
      runtime: {}
    })
    assert.ok(createdElements.length > 0)
    const images = createdElements.filter((element) => element.alt !== undefined)
    assert.equal(images.length, 5 * 3)
    const scores = createdElements.filter((element) => element.name === "score")
    assert.deepEqual(
      scores.map((score) => score.value),
      ["0", "0", "2.5"]
    )
  })

  test("keydown ignores non-actions and activates rate-cancel with Space from child targets", async () => {
    const { root, listeners } = makeLegacyRoot((selector) =>
      selector.includes(".cancel") ? [cancelControl] : []
    )
    const cancelControl = makeActionElement()
    cancelControl.setAttribute("href", "javascript:;")
    cancelControl.setAttribute(
      "onclick",
      "WIKIDOT.modules.PageRateWidgetModule.listeners.cancelVote(event)"
    )
    Object.defineProperty(cancelControl, "parentElement", {
      value: root,
      writable: true,
      configurable: true
    })
    const fingerprint = "0123456789abcdef0123456789abcdef"
    let cancelled = 0
    const behavior = wikidotLegacyActions(root as unknown as HTMLElement, {
      actions: [],
      rateActions: [{ type: "rate-cancel", index: 0, fingerprint }],
      runtime: {
        cancelRate: () => {
          cancelled += 1
        }
      }
    })
    const keydown = listeners.get("keydown")?.[0] as (
      event: unknown
    ) => Promise<boolean> | undefined
    assert.equal(
      keydown({
        target: root,
        key: "Enter",
        preventDefault: () => {},
        stopPropagation: () => {}
      }),
      undefined
    )
    const child = {
      parentElement: cancelControl
    }
    let prevented = 0
    let stopped = 0
    const result = keydown({
      target: child,
      key: "Space",
      preventDefault: () => {
        prevented += 1
      },
      stopPropagation: () => {
        stopped += 1
      }
    })
    assert.equal(await result, true)
    assert.equal(cancelled, 1)
    assert.equal(prevented, 1)
    assert.equal(stopped, 1)
    behavior.destroy()

    const unbound = makeActionElement()
    unbound.setAttribute("href", "javascript:;")
    const unboundRoot = makeLegacyRoot((selector) =>
      selector.includes(".rateup") ? [unbound] : []
    )
    const unboundBehavior = wikidotLegacyActions(
      unboundRoot.root as unknown as HTMLElement,
      {
        actions: [],
        rateActions: [],
        runtime: { rate: () => {} }
      }
    )
    const unboundKeydown = unboundRoot.listeners.get("keydown")?.[0] as (
      event: unknown
    ) => Promise<boolean> | undefined
    assert.equal(
      unboundKeydown({
        target: unbound,
        key: " ",
        preventDefault: () => {},
        stopPropagation: () => {}
      }),
      undefined
    )
    assert.equal(
      unboundRoot.listeners.get("click")?.[0]({
        target: unbound,
        preventDefault: () => {},
        stopPropagation: () => {}
      }),
      undefined
    )
    unboundBehavior.destroy()
  })

  test("binding skips empty candidates and destroy releases bound elements", async () => {
    const { root, removed } = makeLegacyRoot((selector) =>
      selector === 'a[href="javascript:;"]' ? [undefined] : []
    )
    const emptyBehavior = wikidotLegacyActions(root as unknown as HTMLElement, {
      actions: [{ type: "edit" }],
      runtime: { edit: () => {} }
    })
    assert.deepEqual(
      planWikidotStandaloneActionBindings(
        [
          makeActionElement() as unknown as Parameters<
            typeof planWikidotStandaloneActionBindings
          >[0][number]
        ],
        [{ type: "history" }]
      ).length,
      1
    )
    emptyBehavior.destroy()
    assert.equal(removed.length, 2)

    const action = makeActionElement()
    Object.defineProperty(action, "parentElement", {
      value: root,
      writable: true,
      configurable: true
    })
    const { root: boundRoot, listeners } = makeLegacyRoot((selector) =>
      selector === 'a[href="javascript:;"]' ? [action] : []
    )
    Object.defineProperty(action, "parentElement", {
      value: boundRoot,
      writable: true,
      configurable: true
    })
    let edits = 0
    const behavior = wikidotLegacyActions(boundRoot as unknown as HTMLElement, {
      actions: [{ type: "edit" }],
      runtime: {
        edit: () => {
          edits += 1
        }
      }
    })
    const click = listeners.get("click")?.[0] as (
      event: unknown
    ) => Promise<boolean> | undefined
    assert.equal(
      await click({
        target: action,
        preventDefault: () => {},
        stopPropagation: () => {}
      }),
      true
    )
    assert.equal(edits, 1)
    behavior.destroy()
  })
})
