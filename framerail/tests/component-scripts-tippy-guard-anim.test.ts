import assert from "node:assert/strict"
import { registerHooks } from "node:module"
import { after, afterEach, before, beforeEach, describe, test } from "node:test"

import * as easings from "svelte/easing"
import type { Props } from "tippy.js"

type TippyRecord =
  { type: "disable" | "enable" | "destroy" } | { type: "setProps"; opts: Partial<Props> }

interface TippyCall {
  elem: Element
  opts: Partial<Props>
  records: TippyRecord[]
}

interface SharedState {
  reducedMotion: boolean
  tippyCalls: TippyCall[]
}

const testGlobal = globalThis as typeof globalThis & {
  __componentScriptsTest?: SharedState
}

const state = () => {
  const current = testGlobal.__componentScriptsTest
  assert.ok(current)
  return current
}

const tippyStubSource = [
  'export const followCursor = { name: "followCursor" }',
  'export const inlinePositioning = { name: "inlinePositioning" }',
  'export const roundArrow = "<svg data-round-arrow></svg>"',
  "export default function createTippy(elem, opts) {",
  "  const records = []",
  "  const tp = {",
  '    disable() { records.push({ type: "disable" }) },',
  '    enable() { records.push({ type: "enable" }) },',
  '    setProps(next) { records.push({ type: "setProps", opts: next }) },',
  '    destroy() { records.push({ type: "destroy" }) }',
  "  }",
  "  globalThis.__componentScriptsTest.tippyCalls.push({ elem, opts, records })",
  "  return tp",
  "}"
].join("\n")

const mediaStubSource =
  "export const Media = { get reducedMotion() { return globalThis.__componentScriptsTest.reducedMotion } }"

const dataUrl = (source: string) => `data:text/javascript,${encodeURIComponent(source)}`

class FakeElement {
  label: string | null
  dialog: Element | null

  constructor(label: string | null = null, dialog: Element | null = null) {
    this.label = label
    this.dialog = dialog
  }

  getAttribute(name: string) {
    return name === "aria-label" ? this.label : null
  }

  closest(selector: string) {
    return selector === "dialog" ? this.dialog : null
  }
}

const fakeElement = (label: string | null = null, dialog: Element | null = null) =>
  new FakeElement(label, dialog) as unknown as Element

describe("component scripts: tippy, guard, animation", () => {
  let hooks: ReturnType<typeof registerHooks> | null = null
  let Tippy: typeof import("../src/lib/component/scripts/tippy.ts")
  let Guard: typeof import("../src/lib/component/scripts/use-guard.ts")
  let Animation: typeof import("../src/lib/component/scripts/animation.ts")
  let tippyStub: typeof import("tippy.js")

  before(async () => {
    testGlobal.__componentScriptsTest = { reducedMotion: false, tippyCalls: [] }
    hooks = registerHooks({
      resolve(specifier, context, nextResolve) {
        if (specifier === "tippy.js") {
          return { url: dataUrl(tippyStubSource), shortCircuit: true }
        }
        if (
          specifier === "./media.svelte" &&
          context.parentURL?.endsWith("/component/scripts/animation.ts")
        ) {
          return { url: dataUrl(mediaStubSource), shortCircuit: true }
        }
        return nextResolve(specifier, context)
      }
    })
    try {
      ;[Tippy, Guard, Animation, tippyStub] = await Promise.all([
        import("../src/lib/component/scripts/tippy.ts"),
        import("../src/lib/component/scripts/use-guard.ts"),
        import("../src/lib/component/scripts/animation.ts"),
        import("tippy.js")
      ])
    } finally {
      hooks.deregister()
      hooks = null
    }
  })

  beforeEach(() => {
    testGlobal.__componentScriptsTest = { reducedMotion: false, tippyCalls: [] }
  })

  afterEach(() => {
    delete testGlobal.__componentScriptsTest
  })

  after(() => {
    hooks?.deregister()
    delete testGlobal.__componentScriptsTest
  })

  describe("tippy options", () => {
    test("exports the shared default options and plugin list", () => {
      const defaults = Tippy.DEFAULT_TIPPY_OPTS
      assert.equal(defaults.ignoreAttributes, true)
      assert.equal(defaults.theme, "wikijump")
      assert.equal(defaults.arrow, tippyStub.roundArrow)
      assert.equal(defaults.animation, "scale")
      assert.deepEqual(defaults.touch, ["hold", 600])
      assert.deepEqual(defaults.duration, [50, 100])
      assert.deepEqual(defaults.delay, [400, 50])
      assert.equal(defaults.inlinePositioning, true)
      assert.equal(defaults.plugins?.length, 2)
      assert.equal(defaults.plugins?.[0], tippyStub.followCursor)
      assert.equal(defaults.plugins?.[1], tippyStub.inlinePositioning)
    })

    test("parseTipOpts keeps explicit content and applies defaults", () => {
      const parsed = Tippy.parseTipOpts(fakeElement("aria label"), {
        content: "explicit"
      })
      assert.equal(parsed.content, "explicit")
      assert.equal(parsed.theme, "wikijump")
      assert.equal(parsed.appendTo, undefined)
      assert.equal(parsed.popperOptions, undefined)
    })

    test("parseTipOpts falls back to aria-label and then to an empty string for object options", () => {
      const labeled = Tippy.parseTipOpts(fakeElement("from aria"), {})
      assert.equal(labeled.content, "from aria")
      const unlabeled = Tippy.parseTipOpts(fakeElement(null), {})
      assert.equal(unlabeled.content, "")
    })

    test("parseTipOpts turns string options into content", () => {
      const parsed = Tippy.parseTipOpts(fakeElement("ignored aria"), "string content")
      assert.equal(parsed.content, "string content")
      assert.equal(parsed.theme, "wikijump")
    })

    test("parseTipOpts handles falsy options with and without aria-label", () => {
      const labeled = Tippy.parseTipOpts(fakeElement("fallback aria"), "")
      assert.equal(labeled.content, "fallback aria")
      const unlabeled = Tippy.parseTipOpts(fakeElement(null), "")
      assert.equal(unlabeled.content, "")
    })

    test("parseTipOpts handles undefined options through the falsy branch", () => {
      const parsed = Tippy.parseTipOpts(
        fakeElement("undefined aria"),
        undefined as unknown as Partial<Props>
      )
      assert.equal(parsed.content, "undefined aria")
    })

    test("parseTipOpts scopes a dialog as appendTo with fixed popper positioning", () => {
      const dialog = fakeElement()
      const parsed = Tippy.parseTipOpts(fakeElement("inside dialog", dialog), {})
      assert.equal(parsed.appendTo, dialog)
      assert.deepEqual(parsed.popperOptions, { strategy: "fixed" })
    })

    test("parseTipOpts preserves existing popperOptions when targeting a dialog", () => {
      const dialog = fakeElement()
      const parsed = Tippy.parseTipOpts(fakeElement("inside dialog", dialog), {
        popperOptions: { placement: "top" } as NonNullable<
          Partial<Props>["popperOptions"]
        >
      })
      assert.equal(parsed.appendTo, dialog)
      assert.deepEqual(parsed.popperOptions, { placement: "top", strategy: "fixed" })
    })

    test("parseTipOpts leaves appendTo and popperOptions untouched outside dialogs", () => {
      const parsed = Tippy.parseTipOpts(fakeElement("outside"), {
        popperOptions: { strategy: "absolute" } as NonNullable<
          Partial<Props>["popperOptions"]
        >
      })
      assert.equal(parsed.appendTo, undefined)
      assert.deepEqual(parsed.popperOptions, { strategy: "absolute" })
    })

    test("parseTipOpts does not override an explicit appendTo", () => {
      const explicitTarget = fakeElement()
      const dialog = fakeElement()
      const parsed = Tippy.parseTipOpts(fakeElement("explicit target", dialog), {
        appendTo: explicitTarget
      })
      assert.equal(parsed.appendTo, explicitTarget)
      assert.equal(parsed.popperOptions, undefined)
    })
  })

  describe("tip lifecycle", () => {
    test("tip creates a tippy instance with default options and disables empty content", () => {
      const elem = fakeElement(null)
      const handle = Tippy.tip(elem)
      assert.equal(state().tippyCalls.length, 1)
      const call = state().tippyCalls[0]
      assert.equal(call.elem, elem)
      assert.equal(call.opts.content, "")
      assert.equal(call.opts.theme, "wikijump")
      assert.deepEqual(call.records, [{ type: "disable" }])
      handle.destroy()
      assert.deepEqual(call.records, [{ type: "disable" }, { type: "destroy" }])
    })

    test("tip enables non-empty content and update re-parses options", () => {
      const elem = fakeElement("aria initial")
      const handle = Tippy.tip(elem, { content: "visible" })
      const call = state().tippyCalls[0]
      assert.equal(call.opts.content, "visible")
      assert.deepEqual(call.records, [{ type: "enable" }])

      handle.update("updated")
      assert.equal(call.records.length, 3)
      const setPropsCall = call.records[1]
      assert.equal(setPropsCall.type, "setProps")
      if (setPropsCall.type === "setProps") {
        assert.equal(setPropsCall.opts.content, "updated")
        assert.equal(setPropsCall.opts.theme, "wikijump")
      }
      assert.deepEqual(call.records[2], { type: "enable" })
    })

    test("update without arguments falls back to aria-label and can disable content", () => {
      const labeled = fakeElement("aria update")
      const labeledHandle = Tippy.tip(labeled, "initial")
      const labeledCall = state().tippyCalls[0]
      labeledHandle.update()
      assert.equal(labeledCall.records.length, 3)
      const labeledUpdate = labeledCall.records[1]
      assert.equal(labeledUpdate.type, "setProps")
      if (labeledUpdate.type === "setProps") {
        assert.equal(labeledUpdate.opts.content, "aria update")
      }
      assert.deepEqual(labeledCall.records[2], { type: "enable" })

      const unlabeled = fakeElement(null)
      const unlabeledHandle = Tippy.tip(unlabeled, "initial")
      const unlabeledCall = state().tippyCalls[1]
      unlabeledHandle.update()
      assert.equal(unlabeledCall.records.length, 3)
      const unlabeledUpdate = unlabeledCall.records[1]
      assert.equal(unlabeledUpdate.type, "setProps")
      if (unlabeledUpdate.type === "setProps") {
        assert.equal(unlabeledUpdate.opts.content, "")
      }
      assert.deepEqual(unlabeledCall.records[2], { type: "disable" })
    })

    test("tip on a dialog forwards the dialog append target", () => {
      const dialog = fakeElement()
      const elem = fakeElement("dialog tip", dialog)
      const handle = Tippy.tip(elem, "dialog content")
      const call = state().tippyCalls[0]
      assert.equal(call.opts.appendTo, dialog)
      assert.deepEqual(call.opts.popperOptions, { strategy: "fixed" })
      handle.destroy()
      assert.deepEqual(call.records, [{ type: "enable" }, { type: "destroy" }])
    })
  })

  describe("guard lifecycle", () => {
    test("activates on mount and forwards updates while active", () => {
      const log: string[] = []
      const node = { id: "guard-node" } as unknown as HTMLElement
      const factory = (target: HTMLElement, value: number) => {
        assert.equal(target, node)
        log.push(`create:${value}`)
        return {
          update(next: number) {
            log.push(`update:${next}`)
          },
          destroy() {
            log.push("destroy")
          }
        }
      }

      const handle = Guard.guard<number>(node, { when: true, use: [factory, 1] })
      assert.deepEqual(log, ["create:1"])

      handle.update({ when: true, use: [factory, 2] })
      assert.deepEqual(log, ["create:1", "update:2"])

      handle.update({ when: false, use: [factory, 3] })
      assert.deepEqual(log, ["create:1", "update:2", "destroy"])

      handle.update({ when: false, use: [factory, 4] })
      assert.deepEqual(log, ["create:1", "update:2", "destroy"])

      handle.destroy()
      assert.deepEqual(log, ["create:1", "update:2", "destroy"])
    })

    test("stays inactive when disabled and recreates after being destroyed", () => {
      const log: string[] = []
      const node = { id: "guard-node-2" } as unknown as HTMLElement
      const factory = (_target: HTMLElement, value: number) => {
        log.push(`create:${value}`)
        return {
          update(next: number) {
            log.push(`update:${next}`)
          },
          destroy() {
            log.push("destroy")
          }
        }
      }

      const handle = Guard.guard<number>(node, { when: false, use: [factory, 1] })
      assert.deepEqual(log, [])

      handle.update({ when: false, use: [factory, 2] })
      assert.deepEqual(log, [])

      handle.update({ when: true, use: [factory, 3] })
      assert.deepEqual(log, ["create:3"])

      handle.update({ when: true, use: [factory, 4] })
      assert.deepEqual(log, ["create:3", "update:4"])

      handle.destroy()
      assert.deepEqual(log, ["create:3", "update:4", "destroy"])

      handle.destroy()
      assert.deepEqual(log, ["create:3", "update:4", "destroy"])

      handle.update({ when: true, use: [factory, 5] })
      assert.deepEqual(log, ["create:3", "update:4", "destroy", "create:5"])
    })
  })

  describe("animation", () => {
    const node = { id: "animated-node" } as unknown as Element

    test("anim applies default timing, easing, and string css callbacks", () => {
      const result = Animation.anim(node, {
        css: (t, u) => `opacity: ${t}; margin: ${u}`
      })
      assert.equal(result.delay, 0)
      assert.equal(result.duration, 500)
      assert.equal(result.easing, easings.quintInOut)
      assert.equal(result.css?.(0.25, 0.75), "opacity: 0.25; margin: 0.75")
    })

    test("anim honors explicit timing, easing, and array css callbacks", () => {
      const result = Animation.anim(node, {
        delay: 25,
        duration: 200,
        easing: "quadOut",
        css: () => ["opacity: 0.5", "transform: none"]
      })
      assert.equal(result.delay, 25)
      assert.equal(result.duration, 200)
      assert.equal(result.easing, easings.quadOut)
      assert.equal(result.css?.(0, 0), "opacity: 0.5;transform: none")
    })

    test("anim skips animation when reduced motion is requested", () => {
      state().reducedMotion = true
      let cssCalls = 0
      const result = Animation.anim(node, {
        css: () => {
          cssCalls += 1
          return "opacity: 1"
        }
      })
      assert.deepEqual(result, {})
      assert.equal(cssCalls, 0)
    })

    test("anim runs when reduced motion is off or forceReduced is set", () => {
      state().reducedMotion = false
      const normal = Animation.anim(node, { css: () => "opacity: 1" })
      assert.equal(normal.duration, 500)

      state().reducedMotion = true
      const forced = Animation.anim(node, {
        forceReduced: true,
        css: () => "opacity: 1"
      })
      assert.equal(forced.duration, 500)
      assert.equal(forced.css?.(0.5, 0.5), "opacity: 1")
    })

    test("unfold measures node height and builds a max-height animation", () => {
      const measured = {
        getBoundingClientRect: () => ({ height: 120 })
      } as unknown as Element
      const result = Animation.unfold(measured, {
        delay: 10,
        duration: 300,
        easing: "cubicOut"
      })
      assert.equal(result.delay, 10)
      assert.equal(result.duration, 300)
      assert.equal(result.easing, easings.cubicOut)
      assert.equal(result.css?.(0.5, 0.5), "max-height: 60px")
      assert.equal(result.css?.(1, 0), "max-height: 120px")
    })

    test("unfold respects reduced motion unless forced", () => {
      state().reducedMotion = true
      const measured = {
        getBoundingClientRect: () => ({ height: 80 })
      } as unknown as Element
      assert.deepEqual(Animation.unfold(measured, {}), {})
      const forced = Animation.unfold(measured, { forceReduced: true })
      assert.equal(forced.css?.(0.25, 0.75), "max-height: 20px")
    })
  })
})
