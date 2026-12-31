import assert from "node:assert/strict"
import { after, before, describe, mock, test } from "node:test"

import { extractSvelteComponentDocs } from "../src/lib/component/showcase/extract-docs.ts"
import { isPageErrorData } from "../src/lib/page-error-data.ts"
import {
  Timeout,
  TIMED_OUT_SYMBOL,
  clearTimeout as clearTimeoutClass,
  tick,
  timeout,
  timedout
} from "../src/lib/util/timeout.ts"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

let hooks: ReturnType<typeof registerNodeTestModuleHooks>
let createID: typeof import("../src/lib/util/index.ts").createID
let escapeRegExp: typeof import("../src/lib/util/index.ts").escapeRegExp
let hash: typeof import("../src/lib/util/index.ts").hash
let mod: typeof import("../src/lib/util/index.ts").mod
let sleep: typeof import("../src/lib/util/index.ts").sleep

describe("util, error data, and showcase docs coverage", () => {
  before(async () => {
    hooks = registerNodeTestModuleHooks()
    ;({ createID, escapeRegExp, hash, mod, sleep } =
      await import("../src/lib/util/index.ts"))
  })

  after(() => {
    hooks.deregister()
  })

  describe("timeout utilities", () => {
    test("handles default delays, missing callbacks, timing guards, and then callbacks", async () => {
      mock.timers.enable({ apis: ["setTimeout", "Date"] })
      try {
        const defaultTimer = new Timeout<string>()
        assert.equal(defaultTimer.running, true)
        assert.equal(defaultTimer.delay, undefined)
        assert.equal(defaultTimer.remaining() > 0, false)
        defaultTimer.clear()
        defaultTimer.clear()
        assert.equal(defaultTimer.expired(), true)

        const zeroDelay = new Timeout(null)
        assert.equal(zeroDelay.delay, 0)
        zeroDelay.clear()

        const noCallback = timeout(10)
        assert.equal(noCallback.running, true)
        mock.timers.tick(10)
        assert.equal(noCallback.running, false)
        assert.equal(noCallback.expired(), true)

        const probe = new Timeout(5)
        probe.clear()
        probe.ends = undefined as unknown as Date
        assert.equal(probe.remaining(), 0)
        probe.ends = new Date(Date.now() + 1000)
        probe.started = undefined as unknown as Date
        assert.equal(probe.remaining(), 0)
        probe.started = new Date()
        probe.ends = new Date(Date.now() - 5)
        assert.equal(probe.remaining(), 0)

        const values: string[] = []
        const thenTimer = new Timeout(5, () => "value")
        const thenResult = thenTimer.then((value) => {
          values.push(value)
          return `${value}!`
        })
        mock.timers.tick(5)
        assert.equal(await thenResult, "value!")
        assert.deepEqual(values, ["value"])
        const plainResult = new Timeout(5, () => "plain").then()
        mock.timers.tick(5)
        assert.equal(await plainResult, "plain")

        const delayed = new Timeout(20, () => "later", false)
        assert.equal(delayed.running, false)
        assert.equal(delayed.expired(), true)
        delayed.reset(5, () => "now")
        mock.timers.tick(5)
        assert.equal(await delayed, "now")
      } finally {
        mock.timers.reset()
      }
    })

    test("resets callbacks and promises across running and expired states", async () => {
      mock.timers.enable({ apis: ["setTimeout", "Date"] })
      try {
        const logged: unknown[][] = []
        const originalError = console.error
        console.error = (...args: unknown[]) => {
          logged.push(args)
        }
        try {
          const timer = new Timeout<number>(10, () => 1)
          assert.throws(
            () => timer.reset(1, "invalid" as unknown as () => number),
            /Timeout callback must be a function/u
          )
          assert.deepEqual(logged, [["Rejected non-function timeout callback"]])
          timer.clear()
        } finally {
          console.error = originalError
        }

        const timer = new Timeout(10, () => "first")
        const initialPromise = timer.promise
        mock.timers.tick(4)
        timer.extend(6)
        assert.equal(timer.delay, 12)
        assert.equal(timer.remaining(), 8)
        timer.reset(10)
        assert.equal(timer.promise, initialPromise)
        mock.timers.tick(10)
        assert.equal(await timer, "first")
        timer.extend(5)
        assert.equal(timer.expired(), true)

        const expiredPromise = timer.promise
        timer.reset(5, () => "second")
        assert.notEqual(timer.promise, expiredPromise)
        mock.timers.tick(5)
        assert.equal(await timer, "second")

        const broken = new Timeout(10, () => "restored")
        ;(broken as unknown as { promise?: Promise<string> }).promise = undefined
        broken.reset(5)
        mock.timers.tick(5)
        assert.equal(await broken, "restored")

        const cleared = new Timeout(5, () => "ignored")
        cleared.reset(5, null)
        mock.timers.tick(5)
        assert.equal(cleared.expired(), true)
        assert.equal(cleared.value, undefined)

        const nullCb = new Timeout(5, null)
        assert.equal(nullCb.expired(), false)
        nullCb.clear()
        const undefinedCb = new Timeout(5, undefined)
        undefinedCb.clear()
        const nullReset = new Timeout(5, () => "x")
        nullReset.reset(null, null)
        assert.equal(nullReset.delay, 0)
        nullReset.clear()
      } finally {
        mock.timers.reset()
      }
    })

    test("provides helpers for timeout, tick, clearTimeout, and timedout races", async () => {
      mock.timers.enable({ apis: ["setTimeout", "Date"] })
      try {
        const ticked = tick(() => "tick")
        mock.timers.tick(0)
        assert.equal(await ticked, "tick")

        const cleared = timeout(50, () => "late")
        clearTimeoutClass(cleared as unknown as Parameters<typeof clearTimeoutClass>[0])
        clearTimeoutClass(undefined)
        clearTimeoutClass(null)
        assert.equal(cleared.running, false)

        const completed = timedout(Promise.resolve("done"), 100)
        assert.equal(await completed, "done")

        const pending = timedout(new Promise<string>(() => {}), 5)
        mock.timers.tick(5)
        assert.equal(await pending, TIMED_OUT_SYMBOL)
      } finally {
        mock.timers.reset()
      }
    })
  })

  describe("general utility helpers", () => {
    test("hashes strings and creates deterministic IDs with and without prefixes", () => {
      assert.equal(hash(""), 0)
      assert.equal(hash("a"), 97)
      assert.equal(hash("ab"), (Math.imul(31, 97) + 98) | 0)

      const originalRandom = Math.random
      Math.random = () => 0.25
      try {
        assert.equal(createID(), `-${hash(String(0.25 * 100))}`)
        assert.equal(createID("page"), `page-${hash(`${0.25 * 100}page`)}`)
      } finally {
        Math.random = originalRandom
      }
    })

    test("escapes regular expression metacharacters", () => {
      assert.equal(
        escapeRegExp(".*+?^${}()|[]\\"),
        "\\.\\*\\+\\?\\^\\$\\{\\}\\(\\)\\|\\[\\]\\\\"
      )
      assert.equal(escapeRegExp("plain-text_123"), "plain-text_123")
    })

    test("sleeps until the scheduled delay elapses", async () => {
      mock.timers.enable({ apis: ["setTimeout"] })
      try {
        let settled = false
        const pending = sleep(25).then(() => {
          settled = true
        })
        await Promise.resolve()
        assert.equal(settled, false)
        mock.timers.tick(25)
        await pending
        assert.equal(settled, true)
      } finally {
        mock.timers.reset()
      }
    })

    test("computes modulo with positive results for negative inputs", () => {
      assert.equal(mod(5, 3), 2)
      assert.equal(mod(-1, 3), 2)
      assert.equal(mod(-3, 3), 0)
      assert.equal(mod(0, 7), 0)
    })
  })

  describe("page error data validation", () => {
    const baseForm = () => ({
      data: {},
      errors: {},
      constraints: {},
      valid: true,
      posted: false
    })

    const basePageError = () => ({
      view: "missing",
      forms: {
        pageEditForm: baseForm(),
        pageRestoreForm: baseForm()
      },
      site: { site_id: 7, default_page: "main" },
      options: {
        edit: false,
        no_redirect: false,
        no_render: false,
        debug: false,
        rerender: false,
        comments: false,
        history: false,
        data: ""
      },
      compiled_body_html: "<p>missing</p>"
    })

    test("rejects non-record values, invalid views, and malformed forms", () => {
      for (const value of [null, undefined, [], "text", 1, true]) {
        assert.equal(isPageErrorData(value), false)
      }

      const base = basePageError()
      assert.equal(isPageErrorData(base), true)
      assert.equal(isPageErrorData({ ...base, view: "permissions" }), true)
      assert.equal(isPageErrorData({ ...base, view: "other" }), false)
      assert.equal(isPageErrorData({ ...base, view: 3 }), false)
      assert.equal(isPageErrorData({ ...base, forms: null }), false)
      assert.equal(isPageErrorData({ ...base, forms: [] }), false)

      const invalidForms: Record<string, unknown>[] = [
        {},
        { valid: "yes", posted: false, data: {}, errors: {}, constraints: {} },
        { valid: true, posted: 0, data: {}, errors: {}, constraints: {} },
        { valid: true, posted: false, data: [], errors: {}, constraints: {} },
        { valid: true, posted: false, data: {}, errors: null, constraints: {} },
        { valid: true, posted: false, data: {}, errors: {}, constraints: [] },
        null as unknown as Record<string, unknown>
      ]

      for (const form of invalidForms) {
        assert.equal(
          isPageErrorData({ ...base, forms: { ...base.forms, pageEditForm: form } }),
          false
        )
        assert.equal(
          isPageErrorData({ ...base, forms: { ...base.forms, pageRestoreForm: form } }),
          false
        )
      }

      assert.equal(
        isPageErrorData({
          ...base,
          forms: {
            pageEditForm: { ...baseForm(), valid: false, posted: true },
            pageRestoreForm: baseForm()
          }
        }),
        true
      )
    })

    test("validates site fields, options fields, and compiled body html", () => {
      const base = basePageError()
      for (const site of [
        null,
        [],
        "site",
        { site_id: 1.5, default_page: "main" },
        { site_id: "7", default_page: "main" },
        { site_id: 7, default_page: 1 }
      ]) {
        assert.equal(isPageErrorData({ ...base, site }), false)
      }
      assert.equal(
        isPageErrorData({ ...base, site: { site_id: 0, default_page: "" } }),
        true
      )

      for (const options of [null, [], "options"]) {
        assert.equal(isPageErrorData({ ...base, options }), false)
      }

      const badOptions: [string, unknown][] = [
        ["edit", "false"],
        ["no_redirect", 0],
        ["no_render", null],
        ["debug", 1],
        ["rerender", "no"],
        ["comments", []],
        ["history", {}],
        ["data", 42]
      ]
      for (const [key, value] of badOptions) {
        assert.equal(
          isPageErrorData({ ...base, options: { ...base.options, [key]: value } }),
          false
        )
      }

      assert.equal(isPageErrorData({ ...base, compiled_body_html: null }), false)
      assert.equal(isPageErrorData({ ...base, compiled_body_html: 5 }), false)
    })

    test("validates optional flags, templates, and internationalization payloads", () => {
      const base = basePageError()
      assert.equal(isPageErrorData({ ...base, missing_template: true }), true)
      assert.equal(isPageErrorData({ ...base, missing_template: false }), true)
      assert.equal(isPageErrorData({ ...base, missing_template: "yes" }), false)
      assert.equal(isPageErrorData({ ...base, missing_template: 1 }), false)

      assert.equal(isPageErrorData({ ...base, restore_available: true }), true)
      assert.equal(isPageErrorData({ ...base, restore_available: false }), true)
      assert.equal(isPageErrorData({ ...base, restore_available: "yes" }), false)
      assert.equal(isPageErrorData({ ...base, restore_available: null }), false)

      assert.equal(isPageErrorData({ ...base, internationalization: {} }), true)
      assert.equal(
        isPageErrorData({ ...base, internationalization: { title: "Missing" } }),
        true
      )
      for (const internationalization of [null, [], "text", 1]) {
        assert.equal(isPageErrorData({ ...base, internationalization }), false)
      }

      const template = {
        page_id: 11,
        slug: "template",
        title: "Template",
        wikitext: "body"
      }
      assert.equal(isPageErrorData({ ...base, page_templates: [template] }), true)
      assert.equal(
        isPageErrorData({
          ...base,
          page_templates: [template, { ...template, page_id: 12 }]
        }),
        true
      )
      assert.equal(isPageErrorData({ ...base, page_templates: {} }), false)
      assert.equal(isPageErrorData({ ...base, page_templates: "templates" }), false)

      const badTemplates: unknown[] = [
        null,
        [],
        { ...template, page_id: 1.5 },
        { ...template, page_id: "11" },
        { ...template, slug: 1 },
        { ...template, title: null },
        { ...template, wikitext: [] }
      ]
      for (const bad of badTemplates) {
        assert.equal(isPageErrorData({ ...base, page_templates: [bad] }), false)
      }

      assert.equal(
        isPageErrorData({
          ...base,
          page_templates: [template],
          selected_template_page_id: 11,
          data_form: null,
          can_create: true
        }),
        true
      )
    })
  })

  describe("showcase documentation extraction", () => {
    test("parses rune props including defaults, aliases, spreads, duplicates, and comments", () => {
      const source = `
<script lang="ts">
  let {
    label,
    label,
    ...rest,
    disabled = false,
    emptyDefault =,
    class: className,
    : orphan,
    on,
    onclick,
  }: {
    // comment line
    label: string
    disabled?: boolean,
    not a prop line
    onclick?: () => void;
    on?: string
  } = $props()
</script>
`
      const docs = extractSvelteComponentDocs(source, "DemoRune")
      assert.equal(docs.name, "DemoRune")
      assert.deepEqual(docs.props, [
        { name: "label", type: "string", required: true },
        { name: "disabled", type: "boolean", defaultValue: "false", required: false },
        { name: "emptyDefault", type: "unknown", required: true },
        { name: "class", type: "unknown", required: true },
        { name: "on", type: "string", required: false },
        { name: "onclick", type: "() => void", required: false }
      ])
      assert.deepEqual(docs.events, [{ name: "click", detail: "() => void" }])
      assert.deepEqual(docs.slots, [])

      const noTypes = extractSvelteComponentDocs(
        "<script>let { value = 1, thing } = $props()</script>",
        "NoTypes"
      )
      assert.deepEqual(noTypes.props, [
        { name: "value", type: "unknown", defaultValue: "1", required: false },
        { name: "thing", type: "unknown", required: true }
      ])
    })

    test("parses export let props with types, defaults, and duplicate names", () => {
      const source = `
<script>
  export let first: string
  export let second: number = 2
  export let third = "three"
  export let first: boolean
  export let spaced:   string   =   "x"
  export let noType
  export let emptyDefault: boolean =;
</script>
`
      const docs = extractSvelteComponentDocs(source, "ExportLets")
      assert.deepEqual(docs.props, [
        { name: "first", type: "string", required: true },
        { name: "second", type: "number", defaultValue: "2", required: false },
        { name: "third", type: "unknown", defaultValue: '"three"', required: false },
        { name: "spaced", type: "string", defaultValue: '"x"', required: false },
        { name: "noType", type: "unknown", required: true },
        { name: "emptyDefault", type: "boolean", required: true }
      ])
    })

    test("deduplicates dispatched and handler-derived events", () => {
      const source = `
<script>
  dispatch("open")
  dispatch('open')
  dispatch("click")
  dispatch('close')
  export let onClick: () => void
  export let onHover: string
  export let label: string
  export let on: string
  export let onX: number
</script>
`
      const docs = extractSvelteComponentDocs(source, "Events")
      assert.deepEqual(docs.events, [
        { name: "open" },
        { name: "click" },
        { name: "close" },
        { name: "hover", detail: "string" },
        { name: "x", detail: "number" }
      ])
    })

    test("deduplicates render snippets and legacy named/default slots", () => {
      const source = `
<script>
  let { label } = $props()
</script>
{@render header()}
{@render header()}
{@render children?.()}
<slot />
<slot name="footer" />
<slot name='footer' />
<slot name="header" />
<slot name=other />
`
      const docs = extractSvelteComponentDocs(source, "Slots")
      assert.deepEqual(docs.slots, [
        { name: "header" },
        { name: "children" },
        { name: "default" },
        { name: "footer" }
      ])
    })
  })
})
