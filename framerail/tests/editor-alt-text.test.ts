import assert from "node:assert/strict"
import test from "node:test"

import {
  insertAltTextIntoWikitext,
  scanMissingAltText
} from "../src/lib/wikidot/editor-alt-text.ts"

test("detects wikidot and HTML images missing alt text", () => {
  const source = [
    "Intro paragraph",
    "[[image cat.png]]",
    '[[f>image dog.png alt="A sleeping dog"]]',
    '<img src="bird.png">'
  ].join("\n")

  const report = scanMissingAltText(source)
  assert.equal(report.totalMediaCount, 3)
  assert.equal(report.withAltCount, 1)
  assert.equal(report.missingAltItems.length, 2)
  assert.equal(report.allHaveAlt, false)
  assert.equal(report.missingAltItems[0].line, 2)
  assert.equal(report.missingAltItems[1].line, 4)
})

test("inserts alt text cleanly and flips allHaveAlt to true", () => {
  const source = "[[image cat.png]]"
  const report = scanMissingAltText(source)
  assert.equal(report.missingAltItems.length, 1)

  const updated = insertAltTextIntoWikitext(
    source,
    report.missingAltItems[0],
    "Orange tabby cat sitting on a windowsill"
  )
  assert.equal(
    updated,
    '[[image cat.png alt="Orange tabby cat sitting on a windowsill"]]'
  )
  const after = scanMissingAltText(updated)
  assert.equal(after.allHaveAlt, true)
  assert.equal(after.missingAltItems.length, 0)
})
