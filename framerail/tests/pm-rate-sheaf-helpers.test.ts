import assert from "node:assert/strict"
import { after, before, describe, it } from "node:test"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"
import type {
  ContinuationEdit,
  FtmlDiagnostic,
  FtmlHoverInfo,
  FtmlOutlineItem,
  FtmlStreamState,
  SpellDictionary,
  SpellToken
} from "../src/lib/editor/sheaf/index.ts"
import * as privateMessageViewData from "../src/lib/private-message-view-data.ts"
import type {
  PrivateMessageComposeForm,
  PrivateMessageCopy,
  PrivateMessageErrorKey,
  PrivateMessageViewData
} from "../src/lib/private-message-view-data.ts"
import type { RateBrowserAction } from "../src/lib/wikidot/wikidot-rate-action-shared.ts"
import {
  rateActionOnclick,
  validRateAction,
  validRegistryAction
} from "../src/lib/wikidot/wikidot-rate-action-shared.ts"
import {
  starAsset,
  STAR_TITLES,
  updateWikidotRateWidget
} from "../src/lib/wikidot/wikidot-rate-widget.ts"

const STAR_PREFIX = "/common--images/jquery-raty/"
const VALID_FINGERPRINT = "0123456789abcdef0123456789abcdef"

const privateMessageErrorKeys: PrivateMessageErrorKey[] = [
  "private-messages.error-body",
  "private-messages.error-recipient-blocked",
  "private-messages.error-recipient-missing",
  "private-messages.error-recipients",
  "private-messages.error-send",
  "private-messages.error-send-rate-limited",
  "private-messages.error-subject",
  "private-messages.missing"
]

const fullPrivateMessageCopy: PrivateMessageCopy = {
  cancel: "Cancel",
  save: "Save",
  send: "Send",
  "private-messages.apply": "Apply",
  "private-messages.body": "Body",
  "private-messages.date": "Date",
  "private-messages.from": "From",
  "private-messages.mark-read": "Mark read",
  "private-messages.mark-unread": "Mark unread",
  "private-messages.next": "Next",
  "private-messages.page-size": "Page size",
  "private-messages.previous": "Previous",
  "private-messages.read": "Read",
  "private-messages.recipients": "Recipients",
  "private-messages.recipients-help": "Recipients help",
  "private-messages.subject": "Subject",
  "private-messages.to": "To",
  "private-messages.unread": "Unread",
  "private-messages.error-body": "Body is required",
  "private-messages.error-recipient-blocked": "Recipient is blocked",
  "private-messages.error-recipient-missing": "Recipient is missing",
  "private-messages.error-recipients": "Recipients are required",
  "private-messages.error-send": "Send failed",
  "private-messages.error-send-rate-limited": "Send rate limited",
  "private-messages.error-subject": "Subject is required",
  "private-messages.missing": "Message is missing"
}

const fullComposeForm: PrivateMessageComposeForm = {
  composeKey: "compose-key",
  draftId: "draft-id",
  errorKey: "private-messages.error-send",
  message: "Message text",
  recipients: "recipient",
  subject: "Subject",
  wikitext: "== Body =="
}

describe("private message view data types", () => {
  it("exposes no runtime values and models copy, view data and compose forms", () => {
    assert.deepEqual(Object.keys(privateMessageViewData), [])
    assert.equal(new Set(privateMessageErrorKeys).size, 8)

    const view: PrivateMessageViewData = {
      internationalization: fullPrivateMessageCopy,
      locales: ["en", "ja"]
    }
    assert.equal(Object.keys(fullPrivateMessageCopy).length, 26)
    for (const key of privateMessageErrorKeys) {
      assert.equal(typeof fullPrivateMessageCopy[key], "string")
    }
    assert.equal(view.internationalization?.send, "Send")
    assert.deepEqual(view.locales, ["en", "ja"])

    const emptyView: PrivateMessageViewData = {}
    assert.equal(emptyView.internationalization, undefined)
    assert.equal(emptyView.locales, undefined)

    assert.equal(fullComposeForm.composeKey, "compose-key")
    assert.equal(fullComposeForm.errorKey, "private-messages.error-send")
    assert.equal(fullComposeForm.recipients, "recipient")
    assert.equal(fullComposeForm.wikitext, "== Body ==")

    const emptyForm: PrivateMessageComposeForm = {}
    assert.deepEqual(emptyForm, {})
  })
})

describe("Wikidot rate widget helpers", () => {
  it("exports the star titles and resolves on, half and off assets", () => {
    assert.deepEqual(STAR_TITLES, ["Poor", "Fair", "Good", "Very Good", "Excellent"])

    assert.equal(starAsset(0, 0), `${STAR_PREFIX}star-off.png`)
    assert.equal(starAsset(0.49, 0), `${STAR_PREFIX}star-off.png`)
    assert.equal(starAsset(0.5, 0), `${STAR_PREFIX}star-half.png`)
    assert.equal(starAsset(0.99, 0), `${STAR_PREFIX}star-half.png`)
    assert.equal(starAsset(1, 0), `${STAR_PREFIX}star-on.png`)

    assert.equal(starAsset(1.49, 1), `${STAR_PREFIX}star-off.png`)
    assert.equal(starAsset(1.5, 1), `${STAR_PREFIX}star-half.png`)
    assert.equal(starAsset(2, 1), `${STAR_PREFIX}star-on.png`)

    assert.equal(starAsset(4.49, 4), `${STAR_PREFIX}star-off.png`)
    assert.equal(starAsset(4.5, 4), `${STAR_PREFIX}star-half.png`)
    assert.equal(starAsset(5, 4), `${STAR_PREFIX}star-on.png`)
  })

  it("updates points, nice score, rating dataset, hidden input and stars", () => {
    let niceAttr: string | null = "1"
    const points = { textContent: "" }
    const hiddenScore = { value: "0" }
    const images = [{ src: "" }, { src: "" }, { src: "" }, { src: "" }, { src: "" }]
    const stars = {
      dataset: {} as Record<string, string>,
      querySelector: (selector: string) =>
        selector === 'input[name="score"]' ? hiddenScore : null,
      querySelectorAll: (selector: string) => (selector === "img" ? images : [])
    }
    const ratePoints = {
      getAttribute: (name: string) => (name === "data-nice-easter-egg" ? niceAttr : null)
    }
    const widget = {
      querySelector: (selector: string) => {
        if (selector === ".rate-points .number") return points
        if (selector === ".rate-points") return ratePoints
        if (selector === ".page-rate-widget-start") return stars
        return null
      }
    }
    const element = {
      closest: (selector: string) => {
        assert.equal(selector, ".page-rate-widget-box, .page-rate-widget")
        return widget
      }
    }

    updateWikidotRateWidget(element as unknown as HTMLElement, 69)
    assert.equal(points.textContent, "+69 (nice)")
    assert.equal(stars.dataset.rating, "69")
    assert.equal(hiddenScore.value, "69")
    assert.deepEqual(
      images.map((image) => image.src),
      Array.from({ length: 5 }, () => `${STAR_PREFIX}star-on.png`)
    )

    updateWikidotRateWidget(element as unknown as HTMLElement, 70)
    assert.equal(points.textContent, "+70")
    assert.equal(stars.dataset.rating, "70")
    assert.equal(hiddenScore.value, "70")

    niceAttr = "0"
    updateWikidotRateWidget(element as unknown as HTMLElement, 69)
    assert.equal(points.textContent, "+69")

    niceAttr = null
    updateWikidotRateWidget(element as unknown as HTMLElement, 69)
    assert.equal(points.textContent, "+69")

    niceAttr = "1"
    updateWikidotRateWidget(element as unknown as HTMLElement, 1.5)
    assert.equal(points.textContent, "+1.5")
    assert.equal(stars.dataset.rating, "1.5")
    assert.equal(hiddenScore.value, "1.5")
    assert.deepEqual(
      images.map((image) => image.src),
      [
        `${STAR_PREFIX}star-on.png`,
        `${STAR_PREFIX}star-half.png`,
        `${STAR_PREFIX}star-off.png`,
        `${STAR_PREFIX}star-off.png`,
        `${STAR_PREFIX}star-off.png`
      ]
    )
  })

  it("handles zero, negative, string and non-finite scores", () => {
    const points = { textContent: "" }
    const hiddenScore = { value: "" }
    const stars = {
      dataset: {} as Record<string, string>,
      querySelector: () => hiddenScore,
      querySelectorAll: () => []
    }
    const widget = {
      querySelector: (selector: string) => {
        if (selector === ".rate-points .number") return points
        if (selector === ".page-rate-widget-start") return stars
        return null
      }
    }
    const element = { closest: () => widget }

    updateWikidotRateWidget(element as unknown as HTMLElement, 0)
    assert.equal(points.textContent, "0")
    assert.equal(stars.dataset.rating, "0")
    assert.equal(hiddenScore.value, "0")

    updateWikidotRateWidget(element as unknown as HTMLElement, -2)
    assert.equal(points.textContent, "-2")
    assert.equal(stars.dataset.rating, "-2")
    assert.equal(hiddenScore.value, "-2")

    updateWikidotRateWidget(element as unknown as HTMLElement, "3")
    assert.equal(points.textContent, "+3")
    assert.equal(stars.dataset.rating, "3")
    assert.equal(hiddenScore.value, "3")

    updateWikidotRateWidget(element as unknown as HTMLElement, Number.NaN)
    assert.equal(points.textContent, "+3")
    assert.equal(hiddenScore.value, "3")

    updateWikidotRateWidget(element as unknown as HTMLElement, Number.POSITIVE_INFINITY)
    assert.equal(points.textContent, "+3")

    updateWikidotRateWidget(element as unknown as HTMLElement, "not-a-number")
    assert.equal(points.textContent, "+3")
  })

  it("skips absent elements without throwing", () => {
    updateWikidotRateWidget({ closest: () => null } as unknown as HTMLElement, 4)
    updateWikidotRateWidget(
      { closest: () => ({ querySelector: () => null }) } as unknown as HTMLElement,
      Number.NaN
    )

    const stars = {
      dataset: {} as Record<string, string>,
      querySelector: () => null,
      querySelectorAll: () => []
    }
    updateWikidotRateWidget(
      {
        closest: () => ({
          querySelector: (selector: string) =>
            selector === ".page-rate-widget-start" ? stars : null
        })
      } as unknown as HTMLElement,
      4
    )
    assert.equal(stars.dataset.rating, "4")

    const points = { textContent: "" }
    updateWikidotRateWidget(
      {
        closest: () => ({
          querySelector: (selector: string) =>
            selector === ".rate-points .number" ? points : null
        })
      } as unknown as HTMLElement,
      2
    )
    assert.equal(points.textContent, "+2")
  })
})

describe("Wikidot rate action validation", () => {
  it("validates registry action index and fingerprint", () => {
    assert.equal(validRegistryAction({ index: 0, fingerprint: VALID_FINGERPRINT }), true)
    assert.equal(validRegistryAction({ index: 42, fingerprint: VALID_FINGERPRINT }), true)
    assert.equal(
      validRegistryAction({ index: -1, fingerprint: VALID_FINGERPRINT }),
      false
    )
    assert.equal(
      validRegistryAction({ index: 1.5, fingerprint: VALID_FINGERPRINT }),
      false
    )
    assert.equal(
      validRegistryAction({ index: Number.NaN, fingerprint: VALID_FINGERPRINT }),
      false
    )
    assert.equal(
      validRegistryAction({
        index: Number.MAX_SAFE_INTEGER + 1,
        fingerprint: VALID_FINGERPRINT
      }),
      false
    )
    assert.equal(
      validRegistryAction({ index: "0", fingerprint: VALID_FINGERPRINT }),
      false
    )
    assert.equal(
      validRegistryAction({ index: undefined, fingerprint: VALID_FINGERPRINT }),
      false
    )
    assert.equal(validRegistryAction({ fingerprint: VALID_FINGERPRINT }), false)
    assert.equal(validRegistryAction({ index: 0 }), false)
    assert.equal(validRegistryAction({ index: 0, fingerprint: 123 }), false)
    assert.equal(validRegistryAction({ index: 0, fingerprint: "" }), false)
    assert.equal(validRegistryAction({ index: 0, fingerprint: "0".repeat(31) }), false)
    assert.equal(validRegistryAction({ index: 0, fingerprint: "0".repeat(33) }), false)
    assert.equal(
      validRegistryAction({ index: 0, fingerprint: VALID_FINGERPRINT.toUpperCase() }),
      false
    )
    assert.equal(
      validRegistryAction({ index: 0, fingerprint: `${"g".repeat(32)}` }),
      false
    )
    assert.equal(validRegistryAction({ index: 0, fingerprint: VALID_FINGERPRINT }), true)
  })

  it("validates rate and rate-cancel actions with allowed values only", () => {
    assert.equal(validRateAction(null), false)
    assert.equal(validRateAction(undefined), false)
    assert.equal(validRateAction(""), false)
    assert.equal(validRateAction(0), false)
    assert.equal(validRateAction("rate"), false)
    assert.equal(validRateAction(5), false)
    assert.equal(validRateAction([]), false)

    assert.equal(
      validRateAction({
        type: "rate",
        index: 0,
        fingerprint: VALID_FINGERPRINT,
        value: 1
      }),
      true
    )
    for (const value of [-1, 1, 2, 3, 4, 5]) {
      assert.equal(
        validRateAction({
          type: "rate",
          index: 0,
          fingerprint: VALID_FINGERPRINT,
          value
        }),
        true
      )
    }
    for (const value of [0, 6, -2, "1", null, undefined]) {
      assert.equal(
        validRateAction({
          type: "rate",
          index: 0,
          fingerprint: VALID_FINGERPRINT,
          value
        }),
        false
      )
    }

    assert.equal(
      validRateAction({ type: "rate-cancel", index: 0, fingerprint: VALID_FINGERPRINT }),
      true
    )
    assert.equal(
      validRateAction({
        type: "rate-cancel",
        index: 3,
        fingerprint: VALID_FINGERPRINT,
        value: 99
      }),
      true
    )
    assert.equal(
      validRateAction({
        type: "rate",
        index: -1,
        fingerprint: VALID_FINGERPRINT,
        value: 1
      }),
      false
    )
    assert.equal(
      validRateAction({ type: "other", index: 0, fingerprint: VALID_FINGERPRINT }),
      false
    )
    assert.equal(validRateAction({ index: 0, fingerprint: VALID_FINGERPRINT }), false)
  })

  it("builds onclick handlers for rate and rate-cancel actions", () => {
    for (const value of [-1, 1, 2, 3, 4, 5] as const) {
      const action: RateBrowserAction = {
        type: "rate",
        index: 2,
        fingerprint: VALID_FINGERPRINT,
        value
      }
      assert.equal(
        rateActionOnclick(action),
        `WIKIDOT.modules.PageRateWidgetModule.listeners.rate(event, ${value})`
      )
    }

    const cancel: RateBrowserAction = {
      type: "rate-cancel",
      index: 2,
      fingerprint: VALID_FINGERPRINT
    }
    assert.equal(
      rateActionOnclick(cancel),
      "WIKIDOT.modules.PageRateWidgetModule.listeners.cancelVote(event)"
    )
  })
})

describe("Sheaf editor public exports", () => {
  let hooks: ReturnType<typeof registerNodeTestModuleHooks>
  let sheaf: typeof import("../src/lib/editor/sheaf/index.ts")

  before(async () => {
    hooks = registerNodeTestModuleHooks()
    sheaf = await import("../src/lib/editor/sheaf/index.ts")
  })

  after(() => {
    hooks.deregister()
  })

  it("re-exports formatting assistance functions and keymap", () => {
    assert.equal(typeof sheaf.computeBlockIndent, "function")
    assert.equal(typeof sheaf.computeEnterContinuation, "function")
    assert.equal(sheaf.sheafFormattingKeymap.length, 3)
    assert.deepEqual(
      sheaf.sheafFormattingKeymap.map((binding) => binding.key),
      ["Enter", "Tab", "Shift-Tab"]
    )

    const continuation: ContinuationEdit | null = sheaf.computeEnterContinuation("* item")
    assert.deepEqual(continuation, { clearCurrentLine: false, insertPrefix: "* " })
    assert.equal(sheaf.computeBlockIndent("item", "indent"), "  item")
  })

  it("re-exports the FTML stream language and language service", () => {
    assert.ok(sheaf.ftmlLanguage)
    const state: FtmlStreamState = { inComment: false, inCodeBlock: false }
    assert.deepEqual(state, { inComment: false, inCodeBlock: false })

    const completion = sheaf.completeFtml("[[div", 5)
    assert.equal(completion?.from, 0)
    assert.ok(completion?.options.some((option) => option.label === "[[div]]"))

    const completionContext = {
      state: { doc: { toString: () => "[[di" } },
      pos: 4
    } as unknown as Parameters<typeof sheaf.ftmlCompletionSource>[0]
    assert.ok(sheaf.ftmlCompletionSource(completionContext))
    const emptyContext = {
      state: { doc: { toString: () => "plain" } },
      pos: 5
    } as unknown as Parameters<typeof sheaf.ftmlCompletionSource>[0]
    assert.equal(sheaf.ftmlCompletionSource(emptyContext), null)

    const diagnostics: FtmlDiagnostic[] = sheaf.diagnoseFtml("[[div]]")
    assert.equal(diagnostics.length, 1)
    assert.equal(diagnostics[0].code, "ftml-unclosed-block")

    const hover: FtmlHoverInfo | null = sheaf.hoverFtml("[[div]]", 2)
    assert.equal(hover?.symbol, "div")

    const outline: FtmlOutlineItem[] = sheaf.extractFtmlOutline("+ Heading\n++ Sub")
    assert.deepEqual(
      outline.map(({ level, title }) => [level, title]),
      [
        [1, "Heading"],
        [2, "Sub"]
      ]
    )

    const lint = sheaf.ftmlLinterSource
    assert.equal(typeof lint, "function")
    const view = {
      state: { doc: { toString: () => "[[div]]" } }
    } as unknown as Parameters<typeof lint>[0]
    assert.ok(Array.isArray(lint(view)))
  })

  it("re-exports spellcheck helpers and the personal dictionary", () => {
    assert.equal(sheaf.PERSONAL_DICTIONARY_STORAGE_KEY, "wikijump:sheaf-personal-dict:v1")
    assert.equal(typeof sheaf.shouldIgnoreSpellToken, "function")
    assert.equal(sheaf.shouldIgnoreSpellToken("HTTP"), true)
    assert.equal(sheaf.shouldIgnoreSpellToken("hello"), false)

    const dictionary: SpellDictionary = {
      locale: "en",
      hasWord: (word) => word === "Known"
    }
    const tokens: SpellToken[] = sheaf.extractSpellcheckTokens("Known typo")
    assert.deepEqual(
      tokens.map(({ word, from, to }) => [word, from, to]),
      [
        ["Known", 0, 5],
        ["typo", 6, 10]
      ]
    )
    assert.deepEqual(
      sheaf.checkFtmlSpelling("Known typo", dictionary).map(({ message }) => message),
      ['Unknown word "typo" (en).']
    )

    const linter = sheaf.createFtmlSpellcheckLinter(dictionary)
    const lintView = {
      state: { doc: { toString: () => "typo" } }
    } as unknown as Parameters<typeof linter>[0]
    assert.equal(linter(lintView).length, 1)

    const personal = new sheaf.PersonalDictionary([" Sheaf "])
    assert.equal(personal.has("sheaf"), true)
    assert.deepEqual(personal.list(), ["sheaf"])
  })
})
