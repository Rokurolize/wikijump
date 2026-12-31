import assert from "node:assert/strict"
import test from "node:test"

import { diagnoseWikitext } from "../src/lib/wikidot/wikitext-syntax-diagnostics.ts"
import { createWikitextSaveGuard } from "../src/lib/wikidot/wikitext-save-guard.ts"

const codes = (source: string) => diagnoseWikitext(source).map((issue) => issue.code)

test("empty and well formed input are clean", () => {
  assert.deepEqual(diagnoseWikitext(""), [])
  assert.deepEqual(codes("[[div]]x[[/div]][[collapsible]]x[[/collapsible]]"), [])
  assert.deepEqual(codes("[[tabview]][[tab]]x[[/tab]][[/tabview]][[span]]x[[/span]]"), [])
  assert.deepEqual(codes("[[code]] [[div]] @@ ** [[/code]]"), [])
  assert.deepEqual(codes("[[html]] [[/div]] [[/html]]"), [])
  assert.deepEqual(codes("[[module CSS]]body{}[[/module]]"), [])
  assert.deepEqual(
    codes(
      "[[module Rate]][[/module]][[module ListPages]][[/module]][[module Redirect]][[/module]][[module Comments]][[/module]]"
    ),
    []
  )
})

test("reports every supported unclosed block and stray closer", () => {
  const source = "[[div]][[collapsible]][[tabview]][[tab]][[span]][[module CSS]]"
  assert.equal(codes(source).filter((code) => code === "unclosed-block").length, 6)
  assert.equal(codes("[[code]]").filter((code) => code === "unclosed-block").length, 1)
  assert.equal(codes("[[html]]").filter((code) => code === "unclosed-block").length, 1)
  assert.deepEqual(
    codes(
      "[[/div]][[/collapsible]][[/tabview]][[/tab]][[/span]][[/code]][[/html]][[/module]]"
    ),
    Array(8).fill("stray-closer")
  )
})

test("handles nesting and crossed blocks with related opener", () => {
  assert.deepEqual(codes("[[div]][[span]]x[[/span]][[/div]]"), [])
  const result = diagnoseWikitext("[[div]][[span]]x[[/div]][[/span]]")
  assert.deepEqual(
    result.map((issue) => issue.code),
    ["crossed-block"]
  )
  assert.equal(result[0].relatedFrom, 7)
})

test("finds unterminated quotes at terminators and newlines", () => {
  assert.deepEqual(codes('[[div class="x]]'), ["unterminated-attribute-quote"])
  assert.deepEqual(codes('[[div class="x\ntext'), ["unterminated-attribute-quote"])
  assert.deepEqual(codes('[[div class="x"]]'), ["unclosed-block"])
  assert.deepEqual(codes('[[div class="x'), ["unterminated-attribute-quote"])
})

test("suppresses literal regions and finds unterminated comments", () => {
  assert.deepEqual(codes("@@ [[div]] [!-- ** --] [[/div]] @@"), [])
  assert.deepEqual(codes("[!-- [[div]] **"), ["unterminated-comment"])
  assert.deepEqual(codes("[!-- [[div]] --]"), [])
})

test("reports inline markers crossing blocks and blank lines", () => {
  for (const marker of ["**", "//", "__", "##"]) {
    const result = diagnoseWikitext(`${marker}x\n\ny${marker}`)
    assert.equal(result.length, 1)
    assert.equal(result[0].code, "inline-block-crossing")
    assert.equal(result[0].from, 6)
    assert.equal(result[0].relatedFrom, 0)
  }
  assert.deepEqual(codes("**x**\n\nplain"), [])
  assert.deepEqual(codes("**x\n\n** y"), [])
  assert.deepEqual(codes("** x\n\ny**"), [])
  assert.deepEqual(codes("**x\n\ny\n\nz**"), [])
  assert.deepEqual(codes("@@**x@@\n\ny**"), [])
  assert.deepEqual(codes("@<**x>@\n\ny**"), [])
  assert.deepEqual(codes("@@**x\n\ny**"), ["inline-block-crossing"])
})

test("keeps CodeMirror UTF-16 offsets for Japanese and emoji and sorts deterministically", () => {
  const source = "日本😀[[div]]"
  const result = diagnoseWikitext(source)
  assert.equal(result.length, 1)
  assert.equal(result[0].from, "日本😀".length)
  assert.equal(result[0].to, source.length)
  const sorted = diagnoseWikitext("[[/div]][!--")
  assert.deepEqual(
    sorted.map((issue) => issue.code),
    ["stray-closer", "unterminated-comment"]
  )
  assert.deepEqual(
    sorted,
    [...sorted].sort(
      (a, b) => a.from - b.from || a.to - b.to || a.code.localeCompare(b.code)
    )
  )
})

test("treats truncated directive heads at end of input as their named block", () => {
  assert.deepEqual(codes("[[div x"), ["unclosed-block"])
  assert.deepEqual(codes("[[div class=x"), ["unclosed-block"])
  assert.deepEqual(codes("[[/div x"), ["stray-closer"])
})

test("reports code and html blocks whose literal body never closes", () => {
  assert.deepEqual(codes("[[code]] never closed"), ["unclosed-block"])
  assert.deepEqual(codes("[[html]] never closed"), ["unclosed-block"])
})

test("treats CRLF blank lines as inline boundaries", () => {
  const result = diagnoseWikitext("**x\r\n\r\ny**")
  assert.equal(result[0]?.code, "inline-block-crossing")
  assert.equal(result[0]?.relatedFrom, 0)
  assert.deepEqual(codes("a\r\n\r\n[[div]]x[[/div]]"), [])
})

test("stays quiet on URLs, dashes, links, and apostrophes in ordinary articles", () => {
  assert.deepEqual(codes("see http://a.com\n\nand https://b.com/x//y"), [])
  assert.deepEqual(codes("one -- two\n\nthree -- four"), [])
  assert.deepEqual(codes("[[[some page|Devil's Advocate Hub]]]\n\n[[[a|b's]]]"), [])
  assert.deepEqual(codes("[[include component:x\n|caption=The painting's back\n]]"), [])
  assert.deepEqual(codes("[[*user someone]] and [[DATA EXPUNGED]] and [[$ a^2 $]]"), [])
  assert.deepEqual(codes("[[[unclosed link\n[[div]]x[[/div]]"), [])
})

test("matches a module closer with its opener and requires one only for CSS", () => {
  assert.deepEqual(codes('[[module ListPages category="*"]]\n%%title%%\n[[/module]]'), [])
  assert.deepEqual(codes("[[div]]\n[[module ListPages]]\n[[/div]]\n[[/module]]"), [])
  assert.deepEqual(
    codes("[[module CSS]]\n.a::before{content:'[[div]]'}\n[[/MODULE]]"),
    []
  )
  assert.deepEqual(codes("[[module CSS]]\n[[include component:theme-tail]]"), [])
  assert.deepEqual(codes("[[module CSS]]\n.a{}"), ["unclosed-block"])
  assert.deepEqual(codes("[[CODE]]\n[[div]]\n[[/code]]"), [])
})

test("accepts quoted values that span lines or hold nested brackets", () => {
  assert.deepEqual(codes('[[div style="color: red;\n  top: 0;"]]x[[/div]]'), [])
  assert.deepEqual(codes('[[div class="a [[#if {$b} | c | d ]] e"]]x[[/div]]'), [])
  assert.deepEqual(codes('[[div class = "a"]]x[[/div]]'), [])
  const source = '[[collapsible show="a" hide="b]]\nx\n[[/collapsible]]'
  const [issue, ...rest] = diagnoseWikitext(source)
  assert.deepEqual(rest, [])
  assert.equal(issue.code, "unterminated-attribute-quote")
  assert.equal(source.slice(issue.from, issue.to), '"b]]')
})

test("blames the unclosed inner block instead of every closer after it", () => {
  const source = "[[div]]\n[[span]]\n[[/div]]\n[[div]]x[[/div]]"
  const result = diagnoseWikitext(source)
  assert.deepEqual(
    result.map((issue) => [issue.code, source.slice(issue.from, issue.to)]),
    [["unclosed-block", "[[span]]"]]
  )
  assert.deepEqual(codes("[[include more-by:author]]\n[[/div]]\ntext"), [])
  assert.deepEqual(codes("[[include a]]\ntext\n[[/div]]"), ["stray-closer"])
  assert.deepEqual(codes("[[/div]]\n[[include a]]"), ["stray-closer"])
  assert.deepEqual(codes("[[include a\n[[div]]"), ["unclosed-block"])
})

test("save guard covers clean, reentrant, jump, dismissal, and one-shot override", async () => {
  const events: string[] = []
  const guard = createWikitextSaveGuard({
    onJump: () => events.push("jump"),
    onOpen: () => events.push("open"),
    onClose: () => events.push("close")
  })
  const issue = diagnoseWikitext("[[div]]")[0]
  assert.equal(await guard.request([]), true)
  assert.equal(guard.isOpen(), false)
  const blocked = guard.request([issue])
  assert.equal(guard.isOpen(), true)
  assert.equal(await guard.request([issue]), false)
  guard.saveAnyway()
  assert.equal(await blocked, true)
  assert.equal(guard.isOpen(), false)
  guard.saveAnyway()
  guard.jump()

  const dismissed = guard.request([issue])
  guard.dismiss()
  assert.equal(await dismissed, false)
  assert.equal(events.at(-1), "jump")
})
