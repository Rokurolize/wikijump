import assert from "node:assert/strict"
import test from "node:test"

import {
  diagnoseWikitext,
  type WikitextSyntaxDiagnostic
} from "../src/lib/wikidot/wikitext-syntax-diagnostics.ts"
import { createWikitextSaveGuard } from "../src/lib/wikidot/wikitext-save-guard.ts"

const codes = (source: string) => diagnoseWikitext(source).map((issue) => issue.code)
const fixed = (source: string) => {
  const issues = diagnoseWikitext(source).filter((issue) => issue.fix)
  return issues.reduceRight((text, { fix }) => {
    assert.ok(fix)
    return text.slice(0, fix.from) + fix.insert + text.slice(fix.to)
  }, source)
}
const only = (source: string): WikitextSyntaxDiagnostic => {
  const issues = diagnoseWikitext(source)
  assert.equal(issues.length, 1, `${source}: ${JSON.stringify(issues)}`)
  return issues[0]
}
const assertFixes = (
  code: WikitextSyntaxDiagnostic["code"],
  cases: readonly (readonly [string, string])[]
) => {
  for (const [source, expected] of cases) {
    for (const issue of diagnoseWikitext(source)) assert.equal(issue.code, code, source)
    assert.equal(fixed(source), expected)
    assert.deepEqual(codes(expected), [], expected)
  }
}

test("well-formed source has no findings", () => {
  for (const source of [
    "",
    "plain text",
    "[[div]]\nx\n[[/div]]\n[[collapsible]]x[[/collapsible]]",
    '[[div_ class = "a" ]]\n[[span_]]x[[/span]]\n[[/div]]',
    "[[tabview]]\n[[tab One]]\nx\n[[/tab]]\n[[/tabview]]",
    "[[table]][[row]][[cell]]x[[/cell]][[hcell]]y[[/hcell]][[/row]][[/table]]",
    "[[ul]][[li]]x[[/li]][[/ul]]",
    "[[=]]\n[[image a.png width=300px]]\n[[/=]]\n[[>]]\n[[module Rate]]\n[[/>]]",
    "[[code]]\n[[div]] ** @@ [[/collapsible]]\n[[/code]]",
    "[[CODE]]\n[[div]]\n[[/code]]",
    "[[html]]\n<b>[[/div]]\n[[/html]]\n[[embed]]\n<i>\n[[/embed]]",
    "[[module CSS]]\n.a::before{content:'[[div]]'}\n[[/MODULE]]",
    "[[module CSS]]\n[[include component:theme-tail]]",
    '[[module ListPages category="*"]]\n%%title%%\n[[/module]]',
    '[[module ListPages appendLine="[[/table]]"]]\n[[row]]\n[[/row]]\n[[/module]]',
    "[[div]]\n[[module ListPages]]\n[[/div]]\n[[/module]]",
    "[[module CustomModule]]",
    "[[gallery]]",
    "[[footnote]]x[[/footnote]] [[*user someone]] [[user someone]]",
    "[[f>image a.png]] [[=image b.png]] [[f<toc]] [[toc]]",
    "[[# anchor]] [[$ a^2 $]] [[DATA EXPUNGED]] [[data lost]] [[foo]]x[[/foo]]",
    "[[#if {$a} | b | c]] [[ spaced ]] [[STATIC]] [[zzz b c",
    "[[#ifexpr %%rating%% > 0 | + ]]",
    "[[#if {$left} | {$left} ]]",
    '[[div [[iftags -版式]]style="display: none"[[/iftags]]]]\nx\n[[/div]]',
    "@@ [[div]] [!-- ** --] [[/div]] @@ @<**>@",
    "[!-- [[div]] ** --]",
    "see http://a.com\n\nand https://b.com/x//y__z and [https://c.com/d e]",
    "one -- two\n\nthree -- four --struck--",
    "[[[some page|Devil's Advocate Hub]]]\n\n[[[a|b's]]] [[[a|b\nc]]] [[[ ]]]",
    "[[include component:x\n|caption=The painting's back [[*user a]]\n]]",
    "[[include more-by:author]]\n[[/div]]\ntext",
    "[[include x]]\n[[tab a]]\nx\n[[/tab]]",
    '[[div style="color: red;\n  top: 0;"]]\nx\n[[/div]]',
    '[[div class="a [[#if {$b} | c | d ]] e"]]\nx\n[[/div]]',
    '[[size 80%]]x[[/size]] [[a href="/b"]]c[[/a]]',
    "{{[[div]]}} {{[[/div]]}}",
    "**a** //b// __c__ {{d}} ##red|e## ###ff0000|f## ^^g^^ ,,h,, **a\nb**",
    "2**3 and x ** y and C++ and a__b *** // ^^",
    "+ Heading\n++* Hidden\n* item\n** sub\n# one\n> quote\n>> deep\n*emphasis* note\n+1 vote",
    "||a||b||\n||~ c||d _\ne||\n||f [[span]]g[[/span]]",
    "a\r\n\r\n[[div]]\r\nx\r\n[[/div]]"
  ]) {
    assert.deepEqual(diagnoseWikitext(source), [], source)
  }
})

test("reports blocks that never close and closers that never opened", () => {
  for (const tag of ["[[div]]", "[[size 80%]]", "[[footnote]]", "[[span]]", "[[=]]"]) {
    const issue = only(`${tag}`)
    assert.equal(issue.code, "unclosed-block")
    assert.equal(issue.severity, "error")
    assert.deepEqual([issue.from, issue.to], [0, tag.length])
  }
  assert.equal(only("[[size 80%]]x").subject, "[[/size]]")
  assert.deepEqual(codes("[[code]] never closed [[code]] twice"), [
    "unclosed-block",
    "unclosed-block"
  ])
  assert.deepEqual(codes("[[module CSS]]\n.a{}"), ["unclosed-block"])
  assert.deepEqual(codes("[[span a]]\n[[span b]]"), ["unclosed-block", "unclosed-block"])

  const stray = only("text\n[[/collapsible]]")
  assert.equal(stray.code, "stray-closer")
  assert.equal(stray.subject, "[[/collapsible]]")
  assert.deepEqual(codes("[[/div]][[/module]]"), ["stray-closer", "stray-closer"])
  assert.deepEqual(codes("[[/div]]\n[[include a]]"), ["stray-closer"])
  assert.deepEqual(codes("[[include a]]\ntext\n[[/div]]"), ["stray-closer"])
})

test("points a crossed pair back to its opener", () => {
  const crossed = only("[[div]]\n[[span]]x\n[[/div]]\n[[/span]]")
  assert.equal(crossed.code, "crossed-block")
  assert.equal(crossed.subject, "[[/span]]")
  assert.equal(crossed.relatedFrom, 8)
  assert.equal(crossed.severity, "warning")
  assert.deepEqual(codes("[[=]]\n[[span]]x\n[[/=]]\n[[/span]]"), [])
  assert.deepEqual(codes("[[span]]\n[[=]]\nx[[/span]]\n[[/=]]"), [])
  assert.deepEqual(codes("[[div]]\n[[span]]\n[[/div]]\n[[div]]\nx[[/div]]"), [
    "unclosed-block"
  ])
})

test("offers a slash when an opener is repeated where its closer belongs", () => {
  const source = "[[div]]\nx\n[[div]]"
  const issue = only(source)
  assert.equal(issue.code, "missing-slash")
  assert.equal(issue.relatedFrom, 0)
  assertFixes("missing-slash", [[source, "[[div]]\nx\n[[/div]]"]])
})

test("suggests the tag a misspelled name was meant to be", () => {
  assert.equal(only("[[div]]\nx\n[[/dvi]]").severity, "warning")
  assertFixes("misspelled-tag", [
    ["[[dvi]]\nx\n[[/dvi]]", "[[div]]\nx\n[[/div]]"],
    ["[[dvi_]]\nx\n[[/div]]", "[[div_]]\nx\n[[/div]]"],
    ["[[div]]\nx\n[[/dvi]]", "[[div]]\nx\n[[/div]]"],
    [
      '[[colapsable show="a"]]\nx\n[[/colapsable]]',
      '[[collapsible show="a"]]\nx\n[[/collapsible]]'
    ],
    ["[[span]]a[[/spam]]", "[[span]]a[[/span]]"],
    ["[[imge a.png]]", "[[image a.png]]"]
  ])
  assert.deepEqual(codes("[[/dvi]]"), ["misspelled-tag"])
  assert.deepEqual(codes("[[/qqqqqq]] [[dvi]] [[ab]]x[[/ab]]"), [])
})

test("suggests module names and the missing module keyword", () => {
  assertFixes("misspelled-module", [
    ["[[module Rat]]", "[[module Rate]]"],
    ['[[module listpage category="x"]]', '[[module ListPages category="x"]]'],
    ["[[rate]]", "[[module Rate]]"]
  ])
  assert.deepEqual(codes("[[module]]\nx\n[[/module]]"), [])
})

test("finds missing brackets around tags and links", () => {
  assertFixes("missing-bracket", [
    ['[[div class="x"]\ny\n[[/div]]', '[[div class="x"]]\ny\n[[/div]]'],
    ['[[div class="x"\ny\n[[/div]]', '[[div class="x"]]\ny\n[[/div]]'],
    ["[div]]\ny\n[[/div]]", "[[div]]\ny\n[[/div]]"],
    ["[[div]]\ny\n[/div]]", "[[div]]\ny\n[[/div]]"],
    ["[[div]]\ny\n[[/div]", "[[div]]\ny\n[[/div]]"],
    ["[[div]]\ny\n[[/div", "[[div]]\ny\n[[/div]]"],
    ["[[size 80%]a[[/size]]", "[[size 80%]]a[[/size]]"],
    ["[[image a.png", "[[image a.png]]"],
    ["[[[page|text]]", "[[[page|text]]]"],
    ["[[[page|text]", "[[[page|text]]]"],
    ["[[page|text]]]", "[[[page|text]]]"],
    ["[[http://a.com/b|text]]", "[[[http://a.com/b|text]]]"]
  ])
  assert.deepEqual(codes("[[div x"), ["missing-bracket"])
  assert.deepEqual(codes('[[div [[iftags -x]]style="display:none"\nx\n[[/div]]'), [
    "missing-bracket"
  ])
  assert.deepEqual(codes('[[div [[iftags -x]]style="display:none"[[/iftags ]] ]]'), [
    "missing-bracket",
    "malformed-closer",
    "stray-closer"
  ])
  assert.deepEqual(codes("[[module ListPages"), [])
  assert.deepEqual(codes("[[[page|text"), ["missing-bracket"])
  assert.deepEqual(codes("[[[a [b] c]]]"), [])
  assert.deepEqual(codes("[[[page\n**a** ]]]"), [])
  assert.equal(only("see [https://a.com/b text\nnext").subject, "[https://a.com/b text")
  const include = only("[[include component:x\n|a=[[*user b]]\ntext")
  assert.equal(include.code, "missing-bracket")
  assert.equal(include.subject, "[[include component:x")
})

test("normalizes closers and full-width or curly characters", () => {
  assertFixes("malformed-closer", [
    ["[[span]]x[[/span ]]", "[[span]]x[[/span]]"],
    ["[[span]]x[[/ span]]", "[[span]]x[[/span]]"],
    ["[[span]]x[[\\span]]", "[[span]]x[[/span]]"],
    ["[[span]]x[[span/]]", "[[span]]x[[/span]]"]
  ])
  assertFixes("typographic-character", [
    ["［［div］］\nx\n［［/div］］", "[[div]]\nx\n[[/div]]"],
    ["[[div］］\nx\n［［/div]]", "[[div]]\nx\n[[/div]]"],
    ['[[div\u3000class="a"]]\nx\n[[/div]]', '[[div class="a"]]\nx\n[[/div]]'],
    ["[[div class=“a” id=“b”]]\nx\n[[/div]]", '[[div class="a" id="b"]]\nx\n[[/div]]']
  ])
  assert.deepEqual(codes('[[collapsible show="+ “quoted” words"]]x[[/collapsible]]'), [])
})

test("finds quotes that never close and values without quotes", () => {
  const source = '[[collapsible show="a" hide="b]]\nx\n[[/collapsible]]'
  const issue = only(source)
  assert.equal(source.slice(issue.from, issue.to), '"b]]')
  assertFixes("unterminated-attribute-quote", [
    [source, '[[collapsible show="a" hide="b"]]\nx\n[[/collapsible]]']
  ])
  assert.deepEqual(codes('[[div class="x'), ["unterminated-attribute-quote"])
  assert.deepEqual(codes('[[div class="x\ntext'), ["unterminated-attribute-quote"])
  assert.deepEqual(codes('[[module ListPages category="x]]'), [
    "unterminated-attribute-quote"
  ])

  assertFixes("unquoted-attribute", [
    ["[[div class=foo]]\nx\n[[/div]]", '[[div class="foo"]]\nx\n[[/div]]'],
    [
      '[[div class="a" id=b style="c"]]\nx\n[[/div]]',
      '[[div class="a" id="b" style="c"]]\nx\n[[/div]]'
    ]
  ])
  assert.equal(only("[[span style=color: red]]x[[/span]]").fix, undefined)
})

test("explains where a block has to stand", () => {
  assertFixes("text-after-opener", [["[[div]]x\n[[/div]]", "[[div]]\nx\n[[/div]]"]])
  assert.deepEqual(codes("[[=]] x\n[[/=]]"), ["text-after-opener"])
  assert.equal(only("[[tab a]]\nx\n[[/tab]]").code, "misplaced-block")
})

test("reports inline markers that never close or cross a blank line", () => {
  for (const marker of ["**", "//", "__", "^^", ",,"]) {
    const crossing = only(`${marker}x\n\ny${marker}`)
    assert.equal(crossing.code, "inline-block-crossing")
    assert.deepEqual([crossing.from, crossing.relatedFrom], [6, 0])
    const unclosed = only(`a ${marker}x`)
    assert.equal(unclosed.code, "unclosed-inline")
    assert.equal(unclosed.severity, "warning")
    assert.equal(unclosed.from, 2)
  }
  assert.equal(only("##red|x\n\ny##").code, "inline-block-crossing")
  assert.equal(only("a {{x").subject, "{{")
  assert.deepEqual(codes("{{[[div]]}"), [
    "unclosed-inline",
    "text-after-opener",
    "unclosed-block"
  ])
  assert.equal(only("**x\r\n\r\ny**").code, "inline-block-crossing")
  assert.deepEqual(codes("**x\n\n** y"), ["unclosed-inline"])
  assert.deepEqual(codes("**x\n\ny\n\nz**"), ["unclosed-inline"])
  assert.deepEqual(codes("@@**x@@\n\ny [//example.com/a b]"), [])
  assert.deepEqual(codes("a}}\n\nb"), [])
  assert.deepEqual(codes("**x"), ["unclosed-inline"])
  assert.deepEqual(codes("##red|x"), ["unclosed-inline"])
  assert.deepEqual(codes("2**10 and a**b\n\n5 ** 2"), [])
})

test("reports line markers without a space and unfinished table rows", () => {
  assertFixes("missing-space", [
    ["++Title", "++ Title"],
    ["*item\n#item", "* item\n# item"],
    [">quote\n>>2 deep", "> quote\n>> 2 deep"]
  ])
  assertFixes("unfinished-table-row", [
    ["||a||b", "||a||b ||"],
    ["||a||b|\n||c||d||", "||a||b||\n||c||d||"]
  ])
})

test("keeps UTF-16 offsets for Japanese and emoji and sorts by position", () => {
  const issue = only("日本😀[[span]]")
  assert.deepEqual([issue.from, issue.to], [4, 12])
  assert.deepEqual(codes("[[/div]] **x [!-- open"), [
    "stray-closer",
    "unclosed-inline",
    "unterminated-comment"
  ])
  const comment = only("a [!-- [[div]] **")
  assert.deepEqual([comment.from, comment.to], [2, 6])
  assert.deepEqual(codes("@@x"), [])
  assert.deepEqual(codes("@@[[div]]x\n[[/div]]@@"), ["text-after-opener"])
})

test("stays fast on repeated unfinished markup", () => {
  for (const unit of [
    "[[",
    "[[[",
    '[[div x="',
    "[[div ",
    "//a ",
    "@@",
    "#",
    "[[code]]"
  ]) {
    const source = unit.repeat(20_000 / unit.length)
    const start = performance.now()
    diagnoseWikitext(source)
    assert.ok(performance.now() - start < 1000, unit)
  }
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
