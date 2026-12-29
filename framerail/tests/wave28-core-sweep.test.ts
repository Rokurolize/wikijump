import assert from "node:assert/strict"
import { existsSync, readFileSync } from "node:fs"
import { resolve } from "node:path"
import { setImmediate } from "node:timers/promises"
import { describe, it } from "node:test"

import {
  isAllowedDynamicFontSource,
  isValidFontFamilyName,
  loadDynamicFont
} from "../src/lib/dynamic-font-loader.ts"
import {
  computeBlockIndent,
  computeEnterContinuation
} from "../src/lib/editor/sheaf/formatting-assistance.ts"
import { ftmlLanguage } from "../src/lib/editor/sheaf/ftml-language.ts"
import {
  completeFtml,
  diagnoseFtml,
  extractFtmlOutline,
  hoverFtml
} from "../src/lib/editor/sheaf/ftml-language-service.ts"
import {
  checkFtmlSpelling,
  extractSpellcheckTokens,
  PersonalDictionary
} from "../src/lib/editor/sheaf/spellcheck.ts"
import {
  EXTERNAL_LINK_CLASS,
  INTERNAL_LINK_CLASS,
  syncExternalLinkClass
} from "../src/lib/external-links.ts"
import {
  buildRichPreviewMetaTags,
  renderRichPreviewSvg
} from "../src/lib/rich-preview-image.ts"
import { buildStatusSnapshot, formatUptimePercent } from "../src/lib/status-monitor.ts"
import {
  hasUntranslatedPlaceholder,
  resolveUnifiedMessage
} from "../src/lib/unified-l10n.ts"
import {
  resolveForumPermalinkUrl,
  wikidotForumThread
} from "../src/lib/wikidot/wikidot-forum-thread.ts"

const REPO_ROOT = resolve(import.meta.dirname, "..", "..")

it("ignores malformed forum permalink attributes without throwing", async () => {
  assert.equal(
    resolveForumPermalinkUrl("http://[", "https://scp-wiki.example.test"),
    null
  )
  assert.equal(
    resolveForumPermalinkUrl(
      "/forum/t-12/thread#post-7",
      "https://scp-wiki.example.test"
    ),
    "https://scp-wiki.example.test/forum/t-12/thread#post-7"
  )

  const previousElement = globalThis.Element
  const previousHTMLElement = globalThis.HTMLElement
  class FakeElement {
    readonly ownerDocument: {
      defaultView: EventTarget & { location: { origin: string } }
    }
    private readonly attributes: Record<string, string>

    constructor(
      ownerDocument: {
        defaultView: EventTarget & { location: { origin: string } }
      },
      attributes: Record<string, string> = {}
    ) {
      this.ownerDocument = ownerDocument
      this.attributes = attributes
    }

    getAttribute(name: string) {
      return this.attributes[name] ?? null
    }

    setAttribute(name: string, value: string) {
      this.attributes[name] = value
    }

    closest(selector: string) {
      return selector === "a[onclick]" ? this : null
    }
  }

  try {
    globalThis.Element = FakeElement as unknown as typeof Element
    globalThis.HTMLElement = FakeElement as unknown as typeof HTMLElement
    const copied: string[] = []
    const view = Object.assign(new EventTarget(), {
      location: { origin: "https://scp-wiki.example.test" },
      navigator: { clipboard: { writeText: async (url: string) => copied.push(url) } }
    })
    const document = { defaultView: view }
    const options = new FakeElement(document)
    const link = new FakeElement(document, {
      href: "http://[",
      onclick: "showPermalink(event,'12')"
    })
    let click: ((event: Event) => void) | undefined
    const root = {
      ownerDocument: document,
      querySelector(selector: string) {
        return selector === "#post-options-12" ? options : null
      },
      contains(value: unknown) {
        return value === link
      },
      addEventListener(_type: string, listener: EventListener) {
        click = listener
      },
      removeEventListener() {}
    }
    const action = wikidotForumThread(root as unknown as HTMLElement, { threadId: null })
    click?.({
      target: link,
      preventDefault() {},
      stopPropagation() {},
      stopImmediatePropagation() {}
    } as unknown as Event)
    await setImmediate()
    link.setAttribute("href", "/forum/t-12/thread#post-7")
    click?.({
      target: link,
      preventDefault() {},
      stopPropagation() {},
      stopImmediatePropagation() {}
    } as unknown as Event)
    await setImmediate()
    assert.deepEqual(copied, ["https://scp-wiki.example.test/forum/t-12/thread#post-7"])
    action.destroy()
  } finally {
    globalThis.Element = previousElement
    globalThis.HTMLElement = previousHTMLElement
  }
})

describe("Wave 28 Sheaf editor & FTML language features (#3082, #3088, #3084, #3083)", () => {
  it("provides CodeMirror StreamLanguage for FTML (#3082)", () => {
    assert.equal(ftmlLanguage.name, "ftml")
    assert.equal(
      existsSync(resolve(REPO_ROOT, "framerail/src/lib/editor/sheaf/SheafEditor.svelte")),
      true
    )
  })

  it("continues blockquotes/lists on Enter and indents blocks (#3088)", () => {
    assert.deepEqual(computeEnterContinuation("> Quote line"), {
      clearCurrentLine: false,
      insertPrefix: "> "
    })
    assert.deepEqual(computeEnterContinuation("> "), {
      clearCurrentLine: true,
      insertPrefix: ""
    })
    assert.deepEqual(computeEnterContinuation("** Nested item"), {
      clearCurrentLine: false,
      insertPrefix: "** "
    })
    assert.equal(computeBlockIndent("* Item", "indent"), "** Item")
    assert.equal(computeBlockIndent("** Item", "outdent"), "* Item")
    assert.equal(computeBlockIndent("[[div]]", "indent"), "  [[div]]")
  })

  it("provides FTML completions, diagnostics, hover docs, and outline (#3084)", () => {
    const comp = completeFtml("[[mod", 5)
    assert.ok(comp)
    assert.ok(comp.options.some((opt) => opt.label === "[[module ListPages]]"))

    const diags = diagnoseFtml("[[div]]hello[[/span]]")
    assert.ok(diags.some((d) => d.code === "ftml-mismatched-close"))
    assert.ok(diags.some((d) => d.code === "ftml-unclosed-block"))

    const hover = hoverFtml("[[collapsible]]", 4)
    assert.equal(hover?.symbol, "collapsible")

    const outline = extractFtmlOutline("+ Intro\n++ Details\nBody")
    assert.equal(outline.length, 2)
    assert.equal(outline[1].level, 2)
    assert.equal(outline[1].title, "Details")
  })

  it("spellchecks prose while skipping FTML markup and honoring personal dictionary (#3083)", () => {
    const source = '[[div class="xyz"]]Hello SCP-173 wrld https://example.org[[/div]]'
    const tokens = extractSpellcheckTokens(source)
    assert.deepEqual(
      tokens.map((t) => t.word),
      ["Hello", "wrld"]
    )

    const dict = {
      locale: "en-US",
      hasWord: (w: string) => w.toLowerCase() === "hello",
      suggest: () => ["world"]
    }
    const personal = new PersonalDictionary()
    const before = checkFtmlSpelling(source, dict, personal)
    assert.equal(before.length, 1)
    assert.match(before[0].message, /wrld/)

    personal.add("wrld")
    const after = checkFtmlSpelling(source, dict, personal)
    assert.equal(after.length, 0)
  })
})

describe("Wave 28 Framerail web & localization features (#3089, #3077, #3069, #3068, #3012)", () => {
  it("renders rich SVG preview images and OG/Twitter meta tags (#3089)", () => {
    const svg = renderRichPreviewSvg({
      siteName: "SCP Wiki",
      pageTitle: "SCP-173",
      slug: "scp-173",
      author: "Moto42",
      rating: 900,
      tags: ["euclid", "scp"],
      themeOverride: { accentColor: "#2288ff", badgeLabel: "Series I" }
    })
    assert.ok(svg.startsWith("<svg "))
    assert.ok(svg.includes("#2288ff"))
    assert.ok(svg.includes("Series I"))

    const tags = buildRichPreviewMetaTags(
      "https://scp-wiki.wikijump.com",
      "scp-173",
      "SCP-173"
    )
    assert.ok(
      tags.some(
        (t) => t.name === "og:image" && t.content.endsWith("/scp-173/preview-image.svg")
      )
    )
  })

  it("adds rel=noopener noreferrer and distinguishes internal/external links (#3077)", () => {
    const attrs = new Map<string, string>([
      ["href", "https://external.example/page"],
      ["rel", "nofollow"]
    ])
    const classes = new Set<string>()
    const externalAnchor = {
      getAttribute: (name: string) => attrs.get(name) ?? null,
      setAttribute: (name: string, value: string) => {
        attrs.set(name, value)
      },
      classList: {
        contains: (token: string) => classes.has(token),
        add: (token: string) => {
          classes.add(token)
        },
        remove: (token: string) => {
          classes.delete(token)
        }
      }
    }

    assert.equal(
      syncExternalLinkClass(externalAnchor, "https://scp-wiki.wikijump.com"),
      true
    )
    assert.equal(classes.has(EXTERNAL_LINK_CLASS), true)
    assert.equal(attrs.get("rel"), "nofollow noopener noreferrer")

    attrs.set("href", "/scp-173")
    assert.equal(
      syncExternalLinkClass(externalAnchor, "https://scp-wiki.wikijump.com"),
      false
    )
    assert.equal(classes.has(INTERNAL_LINK_CLASS), true)
  })

  it("builds uptime status snapshots and formats percentages (#3069)", () => {
    const snap = buildStatusSnapshot([
      {
        component: "deepwell-rpc",
        status: "degraded",
        uptimePercent: 99.5,
        p50LatencyMs: 12,
        p95LatencyMs: 80,
        p99LatencyMs: 140,
        sampleCount: 100
      }
    ])
    assert.equal(snap.overallStatus, "degraded")
    assert.equal(formatUptimePercent(snap.overallUptimePercent), "99.50%")
  })

  it("validates and loads dynamic fonts via FontFace API (#3068)", async () => {
    assert.equal(isValidFontFamilyName("Source Han Sans TC"), true)
    assert.equal(isValidFontFamilyName("Bad</style>"), false)
    assert.equal(isAllowedDynamicFontSource("/local--files/theme/font.woff2"), true)
    assert.equal(isAllowedDynamicFontSource("https://evil.example/font.woff2"), false)

    const added: unknown[] = []
    const fakeFace = {
      load: async () => fakeFace
    } as unknown as FontFace

    await loadDynamicFont(
      {
        family: "Source Han Sans TC",
        srcUrl: "/local--files/theme/shs.woff2",
        unicodeRange: "U+4E00-9FFF"
      },
      {
        createFontFace: () => fakeFace,
        fontSet: {
          add(face) {
            added.push(face)
          }
        }
      }
    )
    assert.equal(added.length, 1)
  })

  it("resolves unified constant-key localization with fallback (#3012, #2794)", () => {
    assert.equal(
      resolveUnifiedMessage("CLOSE_WINDOW_PROMPT", ["pl-PL", "en"]),
      "Zamknij okno"
    )
    assert.equal(resolveUnifiedMessage("SAVE_PAGE_ACTION", ["de-DE"]), "Save")
    assert.equal(hasUntranslatedPlaceholder("UT: Missing"), true)
    assert.equal(hasUntranslatedPlaceholder("Save"), false)
  })
})

describe("Wave 28 CI, pre-commit hook, and coverage tooling (#3081, #3080, #2929)", () => {
  it("includes coverage runner, pre-commit Prettier hook, and Codecov workflow", () => {
    assert.equal(
      existsSync(resolve(REPO_ROOT, "scripts/run-framerail-coverage.mjs")),
      true
    )
    assert.equal(existsSync(resolve(REPO_ROOT, "scripts/hooks/pre-commit")), true)
    assert.equal(existsSync(resolve(REPO_ROOT, "codecov.yml")), true)
    const workflow = readFileSync(
      resolve(REPO_ROOT, ".github/workflows/codecov.yml"),
      "utf8"
    )
    assert.match(workflow, /codecov\/codecov-action@[0-9a-f]{40}\s+#\s*v\d+/u)
  })
})
