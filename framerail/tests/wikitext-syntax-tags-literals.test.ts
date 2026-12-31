import assert from "node:assert/strict"
import test from "node:test"

import { maskWikitextLiterals } from "../src/lib/wikidot/wikitext-syntax-literals.ts"
import {
  alignmentTags,
  attributeTags,
  closestModule,
  closestName,
  knownTags,
  moduleNamed,
  ownLineTags,
  pairedTags,
  requiredParents
} from "../src/lib/wikidot/wikitext-syntax-tags.ts"

const filler = "\ue000"
const masked = (length: number) => filler.repeat(length)

test("tag tables classify catalog blocks by body and head shape", () => {
  assert.deepEqual(alignmentTags, ["=", "<", ">", "=="])
  assert.deepEqual(ownLineTags, new Set(["=", "<", ">", "==", "div", "note"]))
  assert.deepEqual(requiredParents, {
    tab: ["tabview", "tabs"],
    row: ["table"],
    cell: ["row"],
    hcell: ["row"],
    li: ["ul", "ol"]
  })

  for (const tag of alignmentTags) assert.ok(pairedTags.has(tag))
  assert.ok(pairedTags.has("embed"))
  assert.ok(pairedTags.has("div"))
  assert.ok(pairedTags.has("code"))
  assert.ok(pairedTags.has("gallery"))
  assert.ok(pairedTags.has("tabview"))
  assert.ok(!pairedTags.has("image"))
  assert.ok(!pairedTags.has("audio"))
  assert.ok(!pairedTags.has("module"))

  for (const tag of alignmentTags) assert.ok(knownTags.has(tag))
  assert.ok(knownTags.has("div"))
  assert.ok(knownTags.has("image"))
  assert.ok(knownTags.has("embed"))
  assert.ok(knownTags.has("module"))
  assert.ok(!knownTags.has("missing"))

  assert.ok(attributeTags.has("div"))
  assert.ok(attributeTags.has("code"))
  assert.ok(attributeTags.has("hcell"))
  assert.ok(attributeTags.has("a"))
  assert.ok(!attributeTags.has("toc"))
  assert.ok(!attributeTags.has("f<toc"))
  assert.ok(!attributeTags.has("embed"))
  assert.ok(!attributeTags.has("audio"))
  assert.ok(!attributeTags.has("image"))
  assert.ok(!attributeTags.has("module"))
})

test("moduleNamed resolves runtime and catalog modules case-insensitively", () => {
  assert.equal(moduleNamed("listpages"), "ListPages")
  assert.equal(moduleNamed("LISTPAGES"), "ListPages")
  assert.equal(moduleNamed("css"), "CSS")
  assert.equal(moduleNamed("Comments"), "Comments")
  assert.equal(moduleNamed("lOgGeDoUt"), "LoggedOut")
  assert.equal(moduleNamed("WhoInvited"), "WhoInvited")
  assert.equal(moduleNamed("tagcloud"), "TagCloud")
  assert.equal(moduleNamed("missing"), undefined)
  assert.equal(moduleNamed(""), undefined)
})

test("closestName rejects short names and candidates outside the edit threshold", () => {
  assert.equal(closestName("ab", ["abc"]), undefined)
  assert.equal(closestName("abc", ["a"]), undefined)
  assert.equal(closestName("abc", ["abcdef"]), undefined)
  assert.equal(closestName("abc", ["xyz"]), undefined)
  assert.equal(closestName("abc", ["bxy"]), undefined)
  assert.equal(closestName("abcdef", []), undefined)
  assert.equal(closestName("abcdef", ["abcdeg", "abzzzz"]), "abcdeg")
  assert.equal(closestName("abcdef", ["abzzzz"]), undefined)
})

test("closestName returns the first nearest candidate and handles transpositions", () => {
  assert.equal(closestName("frm", ["form", "from"]), "form")
  assert.equal(closestName("from", ["form"]), "form")
  assert.equal(closestName("spam", ["span"]), "span")
  assert.equal(closestName("div", ["span", "div"]), "div")
  assert.equal(closestName("abc", ["bxy"]), undefined)
})

test("closestModule resolves real names and near-match suggestions", () => {
  assert.equal(closestModule("listpages"), "ListPages")
  assert.equal(closestModule("ListPage"), "ListPages")
  assert.equal(closestModule("CSS"), "CSS")
  assert.equal(closestModule("comments"), "Comments")
  assert.equal(closestModule("zzzzzzzz"), undefined)
  assert.equal(closestModule("ab"), undefined)
})

test("maskWikitextLiterals blanks closed comments and reports unclosed comments", () => {
  assert.deepEqual(maskWikitextLiterals("[!-- hi --]x"), {
    text: `${" ".repeat("[!-- hi --]".length)}x`
  })
  assert.deepEqual(maskWikitextLiterals("a[!--line\nnext--]b"), {
    text: `a${" ".repeat(8)}\n${" ".repeat(7)}b`
  })
  assert.deepEqual(maskWikitextLiterals("[!-- @@ x --] y"), {
    text: `${" ".repeat("[!-- @@ x --] ".length)}y`
  })
  assert.deepEqual(maskWikitextLiterals("a [!-- open"), {
    text: "a".padEnd(11, " "),
    openComment: 2
  })
  assert.deepEqual(maskWikitextLiterals("[!-- first\n[!-- second --]"), {
    text: `${" ".repeat("[!-- first".length)}\n${" ".repeat("[!-- second --]".length)}`
  })
})

test("maskWikitextLiterals masks closed inline literal blocks on a single line", () => {
  assert.deepEqual(maskWikitextLiterals("@@x@@y"), {
    text: `${masked(5)}y`
  })
  assert.deepEqual(maskWikitextLiterals("@<**>@z"), {
    text: `${masked(6)}z`
  })
  assert.deepEqual(maskWikitextLiterals("[[$ a^2 $]]"), {
    text: masked(11)
  })
  assert.deepEqual(maskWikitextLiterals("@@x@@ y\nz"), {
    text: `${masked(5)} y\nz`
  })
  assert.deepEqual(maskWikitextLiterals("pre @<a\nb>@ post"), {
    text: "pre @<a\nb>@ post"
  })
  assert.deepEqual(maskWikitextLiterals("@@a\nb@@"), {
    text: "@@a\nb@@"
  })
  assert.deepEqual(maskWikitextLiterals("[[$a\nb$]]"), {
    text: "[[$a\nb$]]"
  })
  assert.deepEqual(maskWikitextLiterals("a@@unclosed"), {
    text: "a@@unclosed"
  })
  assert.deepEqual(maskWikitextLiterals("a@<unclosed"), {
    text: "a@<unclosed"
  })
  assert.deepEqual(maskWikitextLiterals("a[[$unclosed"), {
    text: "a[[$unclosed"
  })
  assert.deepEqual(maskWikitextLiterals("{{[[div]]}} {{[[/div]]}}"), {
    text: `${masked("{{[[div]]}}".length)} ${masked("{{[[/div]]}}".length)}`
  })
  assert.deepEqual(maskWikitextLiterals("{{[[div]]}"), {
    text: "{{[[div]]}"
  })
})

test("maskWikitextLiterals masks bodies of raw block tags", () => {
  for (const tag of [
    "code",
    "html",
    "embed",
    "embedaudio",
    "embedvideo",
    "form",
    "gallery",
    "math"
  ]) {
    assert.deepEqual(maskWikitextLiterals(`[[${tag}]]body[[/${tag}]]`), {
      text: `[[${tag}]]${masked(4)}[[/${tag}]]`
    })
  }
  assert.deepEqual(maskWikitextLiterals("[[module CSS]]a{}[[/module]]"), {
    text: `[[module CSS]]${masked(3)}[[/module]]`
  })
  assert.deepEqual(maskWikitextLiterals("[[module  css]]xy[[/module]]"), {
    text: `[[module  css]]${masked(2)}[[/module]]`
  })
  assert.deepEqual(maskWikitextLiterals("[[CODE]]body[[/CoDe]]"), {
    text: `[[CODE]]${masked(4)}[[/CoDe]]`
  })
  assert.deepEqual(maskWikitextLiterals('[[code class="x"]]body[[/code]]'), {
    text: `[[code class="x"]]${masked(4)}[[/code]]`
  })
  assert.deepEqual(maskWikitextLiterals("[[code]]a[[code]]b[[/code]]c"), {
    text: `[[code]]${masked(10)}[[/code]]c`
  })
  assert.deepEqual(maskWikitextLiterals("[[code]]a[[code]]b"), {
    text: "[[code]]a[[code]]b"
  })
  assert.deepEqual(maskWikitextLiterals("[[code]]a[[CODE]]b"), {
    text: "[[code]]a[[CODE]]b"
  })
})

test("maskWikitextLiterals masks URL bodies and preserves trailing markup", () => {
  assert.deepEqual(maskWikitextLiterals("http://a.com/x"), {
    text: `http:${masked("//a.com/x".length)}`
  })
  assert.deepEqual(maskWikitextLiterals("ftp://a.com|x"), {
    text: `ftp:${masked("//a.com".length)}|x`
  })
  assert.deepEqual(maskWikitextLiterals("see https://c.com/d e"), {
    text: `see https:${masked("//c.com/d".length)} e`
  })
  assert.deepEqual(maskWikitextLiterals("[https://c.com/d e]"), {
    text: `[https:${masked("//c.com/d".length)} e]`
  })
  assert.deepEqual(maskWikitextLiterals("http://a.com/x__y"), {
    text: `http:${masked("//a.com/x__y".length)}`
  })
  for (const trailing of ["**", "//", "__", "##", "}}", ",,", "^^", "--", '"', "'"]) {
    const source = `http://a.com/x${trailing}`
    assert.deepEqual(maskWikitextLiterals(source), {
      text: `http:${masked(source.length - 5 - trailing.length)}${trailing}`
    })
  }
})

test("maskWikitextLiterals masks multiple tokens while preserving newlines and other text", () => {
  const source = "@@a@@ [!-- b\nc --]\n[[code]]d[[/code]] http://e.com/f** tail"
  const expected =
    `${masked(5)} ${" ".repeat("[!-- b".length)}\n` +
    `${" ".repeat("c --]".length)}\n[[code]]${masked(1)}[[/code]] http:` +
    `${masked("//e.com/f".length)}** tail`
  assert.deepEqual(maskWikitextLiterals(source), { text: expected })
  assert.deepEqual(maskWikitextLiterals("plain text"), { text: "plain text" })
  assert.deepEqual(maskWikitextLiterals(""), { text: "" })
})
