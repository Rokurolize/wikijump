import assert from "node:assert/strict"
import test from "node:test"

import { diagnoseWikitext } from "../src/lib/wikidot/wikitext-syntax-diagnostics.ts"
import {
  describeWikitextIssue,
  wikitextGuardSummary,
  wikitextInterfaceText,
  wikitextLineAt,
  wikitextMessageLocale
} from "../src/lib/wikidot/wikitext-syntax-messages.ts"

const samples = [
  "[[span]]",
  "[[/span]]",
  "[[size 1]]\n[[span]]x[[/size]][[/span]]",
  '[[div class="x]]',
  "**x\n\ny**",
  "[!-- x",
  "[[span]",
  "[[[a|b]]",
  "[[a|b]]]",
  "[https://a.com/b c",
  "[[include a\n|b=c|",
  "[[span]]\n[[span]]",
  "[[dvi]]\nx\n[[/dvi]]",
  "[[module Rat]]",
  "[[span]]x[[/span ]]",
  "［［span］］x[[/span]]",
  '[[span\u3000class="a"]]x[[/span]]',
  "[[span class=a]]x[[/span]]",
  "[[div]]x\n[[/div]]",
  "[[tab a]]\nx\n[[/tab]]",
  "a {{x",
  "||a||b",
  "+Title",
  "*item",
  ">quote"
]
const messagesFor = (source: string, locale: "en" | "ja") =>
  diagnoseWikitext(source).map((issue) => describeWikitextIssue(issue, source, locale))

test("every kind of finding is explained in English and Japanese", () => {
  const codes = new Set<string>()
  for (const source of samples) {
    const issues = diagnoseWikitext(source)
    assert.ok(issues.length > 0, source)
    for (const issue of issues) codes.add(issue.code)
    const english = messagesFor(source, "en")
    const japanese = messagesFor(source, "ja")
    for (const [index, { title, help }] of english.entries()) {
      assert.doesNotMatch(`${title} ${help}`, /undefined|[ぁ-ん]/u)
      assert.match(japanese[index].title, /[ぁ-ん]/u)
      assert.match(japanese[index].help, /。$/u)
      assert.doesNotMatch(`${japanese[index].title}${japanese[index].help}`, /undefined/u)
    }
  }
  assert.equal(codes.size, 18)
})

test("messages name the tag, the line, and the way to fix it", () => {
  assert.deepEqual(messagesFor("[[size 1]]\n[[span]]x[[/size]][[/span]]", "ja"), [
    {
      title: "[[/span]]の順番が入れ替わっているようです",
      help: "2行目の[[span]]より先に、外側のタグが閉じられています。あとから開いたタグを先に閉じてください。"
    }
  ])
  assert.deepEqual(messagesFor("[[tab a]]\nx\n[[/tab]]", "en"), [
    {
      title: "[[tab]] seems to be in the wrong place",
      help: "Put [[tab]] between [[tabview]] and [[/tabview]]."
    }
  ])
  assert.match(messagesFor("[[[a|b]]", "en")[0].help, /\[\[\[page-name\|link text\]\]\]/u)
  assert.match(messagesFor("[https://a.com/b c", "en")[0].title, /external link/u)
  assert.match(messagesFor("[[include a\n|b=c|", "en")[0].title, /This tag/u)
})

test("the interface text follows the first requested language", () => {
  assert.equal(wikitextMessageLocale(["ja-JP", "en"]), "ja")
  assert.equal(wikitextMessageLocale(["en", "ja"]), "en")
  assert.equal(wikitextMessageLocale([]), "en")
  assert.equal(wikitextMessageLocale(undefined), "en")
  assert.equal(wikitextInterfaceText("ja").line(3), "3行目")
  assert.equal(wikitextInterfaceText("en").line(3), "Line 3")
  assert.match(wikitextGuardSummary(1, "en"), /^1 possible mistake found\. .* it\.$/u)
  assert.match(wikitextGuardSummary(2, "en"), /^2 possible mistakes found\. .* them\.$/u)
  assert.match(wikitextGuardSummary(2, "ja"), /^間違いかもしれない箇所が2件あります。/u)
  assert.equal(wikitextLineAt("a\nb\nc", 4), 3)
})
