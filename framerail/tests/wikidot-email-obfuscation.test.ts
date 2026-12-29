import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import test from "node:test"

import {
  decodeWikidotEmailObfuscation,
  observeWikidotEmailObfuscation
} from "../src/lib/wikidot/wikidot-email-obfuscation.ts"

test("decodes a plain Wikidot email address", () => {
  assert.deepEqual(decodeWikidotEmailObfuscation("vog.isfn|ofni#vog.isfn|ofni"), {
    address: "info@nfsi.gov",
    label: "info@nfsi.gov"
  })
})

test("keeps the authored label separate from the decoded mailto target", () => {
  assert.deepEqual(decodeWikidotEmailObfuscation("moc.elpmaxe|troppus#em liame"), {
    address: "support@example.com",
    label: "email me"
  })
})

test("decodes apostrophes after browser HTML entity decoding", () => {
  assert.deepEqual(
    decodeWikidotEmailObfuscation("moc.elpmaxe|arah'o#moc.elpmaxe|arah'o"),
    { address: "o'hara@example.com", label: "o'hara@example.com" }
  )
})

test("leaves malformed or non-email encodings unrecognized", () => {
  for (const value of [
    "info@nfsi.gov",
    "vog.isfn|ofni",
    "no-domain|ofni#ofni",
    "invalid|value#label",
    "vog.isfn|ofni#"
  ]) {
    assert.equal(decodeWikidotEmailObfuscation(value), null, value)
  }
})

class FakeElement {
  href = ""
  style = { visibility: "" }
  childNodes: { nodeType: number }[]
  textContent: string
  emails: FakeElement[]

  constructor(textContent = "", emails: FakeElement[] = []) {
    this.textContent = textContent
    this.childNodes = [{ nodeType: 3 }]
    this.emails = emails
  }

  get firstChild() {
    return this.childNodes[0]
  }

  matches() {
    return false
  }

  querySelectorAll() {
    return this.emails
  }

  replaceChildren(link: FakeElement) {
    this.childNodes = [Object.assign(link, { nodeType: 1 })]
    this.textContent = link.textContent
  }
}

test("one shell observer decodes side-bar emails and a _404 body added later", () => {
  const globals = globalThis as unknown as Record<string, unknown>
  const { document, Element, MutationObserver, Node } = globals
  let notify: ((records: unknown[]) => void) | undefined
  let disconnected = false
  Object.assign(globals, {
    document: { createElement: () => new FakeElement() },
    Element: FakeElement,
    MutationObserver: class {
      constructor(callback: (records: unknown[]) => void) {
        notify = callback
      }

      observe() {
        return undefined
      }

      disconnect() {
        disconnected = true
      }
    },
    Node: { TEXT_NODE: 3 }
  })
  try {
    const encoded = "gro.elpmaxe|redaer#gro.elpmaxe|redaer"
    const sideBarEmail = new FakeElement(encoded)
    const missingPageEmail = new FakeElement(encoded)
    const shell = new FakeElement("", [sideBarEmail])

    const stop = observeWikidotEmailObfuscation(shell as unknown as Element)
    assert.ok(notify)
    notify([{ addedNodes: [new FakeElement("", [missingPageEmail])] }])

    for (const email of [sideBarEmail, missingPageEmail]) {
      assert.equal(email.textContent, "reader@example.org")
      assert.equal(email.style.visibility, "visible")
      assert.equal(
        (email.firstChild as unknown as FakeElement).href,
        "mailto:reader@example.org"
      )
    }
    stop()
    assert.equal(disconnected, true)
  } finally {
    Object.assign(globals, { document, Element, MutationObserver, Node })
  }
})

test("the Wikidot shell root and printer page attach their installers", async () => {
  const read = (path: string) => readFile(new URL(path, import.meta.url), "utf8")
  const shell = await read("../src/lib/sigma-esque/wikidot.svelte")
  assert.match(
    /<div\s+id="skrollr-body"(?:=>|[^>])*>/u.exec(shell)?.[0] ?? "",
    /\{@attach observeWikidotEmailObfuscation\}/u
  )
  const printer = await read("../src/routes/printer--friendly/[...path]/+page.svelte")
  const container = /<div\s+id="container"(?:=>|[^>])*>/u.exec(printer)?.[0] ?? ""
  assert.match(container, /\{@attach observeWikidotEmailObfuscation\}/u)
  assert.match(container, /\{@attach installWikidotOdates\}/u)
})
