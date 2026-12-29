import assert from "node:assert/strict"
import test from "node:test"

import {
  agoText,
  dateAgoDuration,
  formatOdateTimestamp,
  installWikidotOdates,
  parseOdateSpan,
  rewriteOdateSpan
} from "../src/lib/wikidot/wikidot-odates.ts"

const TIMESTAMP = 1455223901
const FORMAT = "%e %b %Y, %H:%M"
const ENCODED_CLASS = `odate time_${TIMESTAMP} format_%25e%20%25b%20%25Y%2C%20%25H%3A%25M%7Cagohover`

test("odate span parsing extracts timestamp, format and hover flag", () => {
  assert.deepEqual(parseOdateSpan({ className: ENCODED_CLASS }), {
    timestamp: TIMESTAMP,
    format: FORMAT,
    agoHover: true
  })
  assert.deepEqual(parseOdateSpan({ className: "odate time_42 format_%25Y" }), {
    timestamp: 42,
    format: "%Y",
    agoHover: false
  })
  assert.equal(parseOdateSpan({ className: "odate time_42" }), null)
  assert.equal(parseOdateSpan({ className: "odate format_%25Y" }), null)
  assert.equal(parseOdateSpan({ className: "odate time_nan format_%25Y" }), null)
  assert.equal(parseOdateSpan({ className: "odate time_42 format_%E0%A4%A" }), null)
  assert.equal(parseOdateSpan({} as { className: string }), null)
})

test("odate span parsing splits the format at the first pipe as live does", () => {
  // Live discards everything from the first "|" on; the tail only decides
  // the hover tip, which is on when the tail mentions "agohover" anywhere.
  assert.deepEqual(parseOdateSpan({ className: "odate time_42 format_%25c%7C%25Z" }), {
    timestamp: 42,
    format: "%c",
    agoHover: false
  })
  assert.deepEqual(
    parseOdateSpan({ className: "odate time_42 format_%25H%3A%25M%7Cfoo" }),
    { timestamp: 42, format: "%H:%M", agoHover: false }
  )
  assert.deepEqual(
    parseOdateSpan({ className: "odate time_42 format_%25H%3A%25M%7Cfoo%7Cagohover" }),
    { timestamp: 42, format: "%H:%M", agoHover: true }
  )
  assert.deepEqual(
    parseOdateSpan({ className: "odate time_42 format_%25H%3A%25M%7Cagohoverextra" }),
    { timestamp: 42, format: "%H:%M", agoHover: true }
  )
  // The tail match is case-sensitive, like live's /agohover/ test.
  assert.deepEqual(
    parseOdateSpan({ className: "odate time_42 format_%25H%3A%25M%7CAGOHOVER" }),
    { timestamp: 42, format: "%H:%M", agoHover: false }
  )
  // Leading whitespace on the format head is stripped, as live's split
  // regex consumes it.
  assert.deepEqual(parseOdateSpan({ className: "odate time_42 format_%20%25Y" }), {
    timestamp: 42,
    format: "%Y",
    agoHover: false
  })
})

test("UTC viewer sees the live server wall clock", () => {
  assert.equal(
    formatOdateTimestamp(TIMESTAMP, FORMAT, TIMESTAMP, 0),
    "11 Feb 2016, 20:51"
  )
  assert.equal(
    formatOdateTimestamp(TIMESTAMP, "%d %b %Y %H:%M", TIMESTAMP, 0),
    "11 Feb 2016 20:51"
  )
})

test("ListPages created_at probe renders the live JST text", () => {
  // LISTPAGES-DEEP D6: the sandbox span for epoch 1794843531 read
  // "17 Nov 2026, 00:38" for a +09:00 viewer.
  assert.equal(
    formatOdateTimestamp(1794843531, FORMAT, 1794843531, 540),
    "17 Nov 2026, 00:38"
  )
})

test("JST viewer sees the next-day wall clock with the comma format", () => {
  assert.equal(
    formatOdateTimestamp(TIMESTAMP, FORMAT, TIMESTAMP, 540),
    "12 Feb 2016, 05:51"
  )
})

test("other viewer timezones shift the wall clock", () => {
  assert.equal(
    formatOdateTimestamp(TIMESTAMP, FORMAT, TIMESTAMP, -300),
    "11 Feb 2016, 15:51"
  )
  assert.equal(
    formatOdateTimestamp(TIMESTAMP, FORMAT, TIMESTAMP, 330),
    "12 Feb 2016, 02:21"
  )
})

test("format grammar covers names, padding, escapes and relative time", () => {
  assert.equal(
    formatOdateTimestamp(TIMESTAMP, "%A, %B %e, %Y", TIMESTAMP, 0),
    "Thursday, February 11, 2016"
  )
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%a %b", TIMESTAMP, 0), "Thu Feb")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%R", TIMESTAMP, 0), "20:51")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "100%%", TIMESTAMP, 0), "100%")
  assert.equal(formatOdateTimestamp(1454705501, "%d", 1454705501, 0), "05")
  assert.equal(formatOdateTimestamp(1454705501, "%e", 1454705501, 0), "5")
  assert.equal(formatOdateTimestamp(1454705501, "%_d", 1454705501, 0), " 5")
  assert.equal(formatOdateTimestamp(1454705501, "%-m", 1454705501, 0), "2")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%O", TIMESTAMP + 90, 0), "1 minute")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%u", TIMESTAMP, 0), String(TIMESTAMP))
  assert.equal(
    formatOdateTimestamp(TIMESTAMP, "ts=%u", TIMESTAMP, 540),
    `ts=${TIMESTAMP}`
  )
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%Z", TIMESTAMP, 540), "GMT+09")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%z", TIMESTAMP, 330), "GMT+0530")
})

test("unsupported formats keep the server text", () => {
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%Q", TIMESTAMP, 0), null)
  assert.equal(formatOdateTimestamp(TIMESTAMP, "ends with percent%", TIMESTAMP, 0), null)
})

test("F2 date codes follow the live OZONE formatOdate conversion", () => {
  // Evidence: sandbox captures wpr-bh-f2date-01 (page 1470420912) and
  // wpr-bh-f2date-02 (page 1470420913), saved 2026-12-29, pin the server
  // span for every format below; the conversion semantics are
  // OZONE.utils.formatOdate from the live bundle v--1e049c54eb7c
  // (common--javascript/init.combined.js), executed verbatim in Node.
  // %T is %H:%M:%S in the viewer's zone.
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%T", TIMESTAMP, 0), "20:51:41")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%T", TIMESTAMP, 540), "05:51:41")
  // %y is the last two characters of getYear().
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%y", TIMESTAMP, 0), "16")
  assert.equal(formatOdateTimestamp(1104537600, "%y", 1104537600, 0), "05")
  assert.equal(formatOdateTimestamp(1709164800, "%y", 1709164800, 0), "24")
  assert.equal(formatOdateTimestamp(-2051222400, "%y", -2051222400, 0), "05")
  // %I and %p follow the viewer-zone hour; live renders midnight as "00".
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%I %p", TIMESTAMP, 0), "08 PM")
  assert.equal(formatOdateTimestamp(1672574400, "%I %p", 1672574400, 0), "12 PM")
  assert.equal(formatOdateTimestamp(1704067199, "%I %p", 1704067199, 0), "11 PM")
  assert.equal(formatOdateTimestamp(1672531200, "%I:%M %p", 1672531200, 0), "00:00 AM")
  assert.equal(formatOdateTimestamp(1672531200, "%I %p", 1672531200, 540), "09 AM")
  // Live never replaces %j, so the source text survives conversion.
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%j", TIMESTAMP, 0), "%j")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%Y %j", TIMESTAMP, 0), "2016 %j")
  // %z and %Z share one value. The Node runtime's en-US locale string has
  // no zone name to extract, so these pin live's GMT-offset fallback.
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%z", TIMESTAMP, 540), "GMT+09")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%Z", TIMESTAMP, 540), "GMT+09")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%z", TIMESTAMP, 330), "GMT+0530")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%z", TIMESTAMP, -210), "GMT-0330")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%z", TIMESTAMP, -300), "GMT-05")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%z", TIMESTAMP, 600), "GMT+10")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%z", TIMESTAMP, 0), "GMT")
  // %c is the timestamp's own Date.toLocaleString().
  assert.equal(
    formatOdateTimestamp(TIMESTAMP, "%c", TIMESTAMP, 540),
    new Date(TIMESTAMP * 1000).toLocaleString()
  )
  assert.equal(
    formatOdateTimestamp(TIMESTAMP, "%c in %z", TIMESTAMP, 0),
    `${new Date(TIMESTAMP * 1000).toLocaleString()} in GMT`
  )
  // The documented %Z example shape converts end to end.
  assert.equal(
    formatOdateTimestamp(TIMESTAMP, "%e %b %Y, %H:%M %Z", TIMESTAMP, 540),
    "12 Feb 2016, 05:51 GMT+09"
  )
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%z %Z", TIMESTAMP, 540), "GMT+09 GMT+09")
})

test("F2 follow-ups: %D and %r follow the live pre-expansions", () => {
  // Live rewrites %D to "%m/%d/%y" and %r to "%I:%M:%S %p" before the
  // single-code passes (same live bundle evidence as the F2 test above).
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%D", TIMESTAMP, 0), "02/11/16")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%D", TIMESTAMP, 540), "02/12/16")
  assert.equal(formatOdateTimestamp(-2051222400, "%D", -2051222400, 0), "01/01/05")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%r", TIMESTAMP, 0), "08:51:41 PM")
  assert.equal(formatOdateTimestamp(TIMESTAMP, "%r", TIMESTAMP, 540), "05:51:41 AM")
  // The midnight %I quirk carries into %r: hour 0 renders "00".
  assert.equal(formatOdateTimestamp(1672531200, "%r", 1672531200, 0), "00:00:00 AM")
  assert.equal(
    formatOdateTimestamp(TIMESTAMP, "%D %r", TIMESTAMP, 0),
    "02/11/16 08:51:41 PM"
  )
})

test("odate zone text extracts a zone name from the locale string when it has one", () => {
  // Older browsers include the zone in Date.toLocaleString(); live takes
  // the first run of three or more capitals (plus an optional +offset).
  const descriptor = Object.getOwnPropertyDescriptor(Date.prototype, "toLocaleString")
  assert.ok(descriptor)
  try {
    Date.prototype.toLocaleString = () =>
      "Wed Nov 15 2023 07:13:20 GMT+0900 (Japan Standard Time)"
    assert.equal(formatOdateTimestamp(TIMESTAMP, "%Z", TIMESTAMP, 540), "GMT+0900")
    Date.prototype.toLocaleString = () => "2023/11/15 07:13:20 JST"
    assert.equal(formatOdateTimestamp(TIMESTAMP, "%z", TIMESTAMP, 540), "JST")
  } finally {
    Object.defineProperty(Date.prototype, "toLocaleString", descriptor)
  }
})

test("timestamps beyond the JavaScript date range keep the server text", () => {
  for (const timestamp of [99999999999999, -99999999999999]) {
    for (const format of ["%b", "%B", "%a", "%A", "%Y"]) {
      assert.equal(formatOdateTimestamp(timestamp, format, TIMESTAMP, 0), null)
      const element = {
        className: `odate time_${timestamp} format_${encodeURIComponent(format)}`,
        textContent: "server",
        title: ""
      }
      assert.equal(rewriteOdateSpan(element as unknown as HTMLElement, TIMESTAMP), false)
      assert.equal(element.textContent, "server")
    }
  }
  assert.equal(formatOdateTimestamp(8640000000000, "%Y", TIMESTAMP, 0), "275760")
  assert.equal(formatOdateTimestamp(8640000000000, "%Y", TIMESTAMP, 540), null)
})

test("hover text follows the seconds/minutes/hours/days ladder", () => {
  assert.equal(agoText(0), "0 seconds ago")
  assert.equal(agoText(1), "1 second ago")
  assert.equal(agoText(59), "59 seconds ago")
  assert.equal(agoText(60), "1 minute ago")
  assert.equal(agoText(3599), "59 minutes ago")
  assert.equal(agoText(3600), "1 hour ago")
  assert.equal(agoText(86399), "23 hours ago")
  assert.equal(agoText(86400), "1 day ago")
  assert.equal(agoText(3 * 86400 + 5), "3 days ago")
  assert.equal(agoText(-5), "0 seconds ago")
})

test("span rewrite wires parsed values into text and hover title", () => {
  const element = { className: ENCODED_CLASS, textContent: "server", title: "" }
  const now = TIMESTAMP + 3725
  assert.equal(rewriteOdateSpan(element as unknown as HTMLElement, now), true)
  const offset = -new Date(TIMESTAMP * 1000).getTimezoneOffset()
  assert.equal(element.textContent, formatOdateTimestamp(TIMESTAMP, FORMAT, now, offset))
  assert.equal(element.title, "1 hour ago")
})

test("span rewrite drops the format tail after the first pipe", () => {
  const element = {
    className: `odate time_${TIMESTAMP} format_%25c%7C%25Z`,
    textContent: "server",
    title: ""
  }
  assert.equal(rewriteOdateSpan(element as unknown as HTMLElement, TIMESTAMP), true)
  assert.equal(element.textContent, new Date(TIMESTAMP * 1000).toLocaleString())
  assert.equal(element.title, "")
})

test("span rewrite leaves unsupported spans untouched", () => {
  const unsupported = {
    className: "odate time_42 format_%25Q",
    textContent: "server",
    title: ""
  }
  assert.equal(rewriteOdateSpan(unsupported as unknown as HTMLElement, 42), false)
  assert.equal(unsupported.textContent, "server")
  assert.equal(unsupported.title, "")
  const classless = { className: "odate time_42", textContent: "server", title: "" }
  assert.equal(rewriteOdateSpan(classless as unknown as HTMLElement, 42), false)
  assert.equal(classless.textContent, "server")
})

test("relative duration follows the OZONE calculateDateAgo ladder", () => {
  assert.equal(dateAgoDuration(0), "1 second")
  assert.equal(dateAgoDuration(1), "1 second")
  assert.equal(dateAgoDuration(59), "59 seconds")
  assert.equal(dateAgoDuration(60), "1 minute")
  assert.equal(dateAgoDuration(3599), "59 minutes")
  assert.equal(dateAgoDuration(3600), "1 hour")
  assert.equal(dateAgoDuration(86399), "23 hours")
  assert.equal(dateAgoDuration(86400), "1 day")
  assert.equal(dateAgoDuration(593 * 86400), "593 days")
  assert.equal(dateAgoDuration(-90), "1 minute")
})

test("page-info date format renders the live odate text end to end", () => {
  const timestamp = 1743596247
  assert.equal(
    formatOdateTimestamp(
      timestamp,
      "%e %b %Y, %H:%M (%O ago)",
      timestamp + 593 * 86400,
      540
    ),
    "2 Apr 2025, 21:17 (593 days ago)"
  )
})

test("hover refresh ignores non-element targets and refreshes odate titles", () => {
  const listeners = new Map<string, EventListener>()
  const root = {
    querySelectorAll: () => [],
    addEventListener: (type: string, listener: EventListener) => {
      listeners.set(type, listener)
    },
    removeEventListener: (type: string) => {
      listeners.delete(type)
    }
  }
  const globals = globalThis as unknown as Record<string, unknown>
  const originalDocument = globals.document
  const originalMutationObserver = globals.MutationObserver
  const originalNode = globals.Node
  globals.document = { documentElement: {} }
  globals.MutationObserver = class {
    observe() {
      return undefined
    }

    disconnect() {
      return undefined
    }
  }
  globals.Node = { ELEMENT_NODE: 1 }
  try {
    const uninstall = installWikidotOdates(root as unknown as HTMLElement)
    const refreshHover = listeners.get("mouseenter")
    assert.ok(refreshHover)
    const dispatch = (target: unknown) => refreshHover({ target } as unknown as Event)
    assert.doesNotThrow(() => dispatch(globals.document))
    assert.doesNotThrow(() => dispatch(null))
    assert.doesNotThrow(() => dispatch({ closest: () => null }))
    const span = { className: ENCODED_CLASS, title: "" }
    dispatch({
      closest: (selector: string) => (selector.includes("odate") ? span : null)
    })
    assert.notEqual(span.title, "")
    uninstall()
    assert.equal(listeners.size, 0)
  } finally {
    globals.document = originalDocument
    globals.MutationObserver = originalMutationObserver
    globals.Node = originalNode
  }
})

test("an out-of-range date does not stop later dates from converting", () => {
  const span = (timestamp: number) => ({
    nodeType: 1,
    className: `odate time_${timestamp} format_%25b`,
    textContent: "server",
    title: "",
    matches: () => true,
    querySelectorAll: () => []
  })
  const initial = [span(99999999999999), span(TIMESTAMP)]
  const inserted = [span(-99999999999999), span(TIMESTAMP)]
  const root = {
    querySelectorAll: () => initial,
    addEventListener: () => undefined,
    removeEventListener: () => undefined
  }
  const globals = globalThis as unknown as Record<string, unknown>
  const { document, MutationObserver, Node } = globals
  let notify: ((changes: unknown[]) => void) | undefined
  globals.document = { documentElement: {} }
  globals.MutationObserver = class {
    constructor(callback: (changes: unknown[]) => void) {
      notify = callback
    }

    observe() {
      return undefined
    }

    disconnect() {
      return undefined
    }
  }
  globals.Node = { ELEMENT_NODE: 1 }
  try {
    const uninstall = installWikidotOdates(root as unknown as HTMLElement)
    assert.deepEqual(
      initial.map(({ textContent }) => textContent),
      ["server", "Feb"]
    )
    assert.ok(notify)
    notify([{ addedNodes: inserted }])
    assert.deepEqual(
      inserted.map(({ textContent }) => textContent),
      ["server", "Feb"]
    )
    uninstall()
  } finally {
    Object.assign(globals, { document, MutationObserver, Node })
  }
})
