import assert from "node:assert/strict"
import test from "node:test"

import { findInsecureHttpAssetUrls } from "../src/lib/insecure-http-assets.ts"

test("detects insecure http asset URLs and ignores code blocks and https", () => {
  const source = [
    "[[code]]",
    "[[image http://example.com/in-code.png]]",
    "[[/code]]",
    "[[image http://example.com/banner.png]]",
    "[[image https://example.com/safe.png]]",
    "@import url(http://example.com/theme.css);",
    '<audio src="http://example.com/sound.mp3"></audio>'
  ].join("\n")

  const found = findInsecureHttpAssetUrls(source)
  assert.equal(found.length, 3)
  assert.deepEqual(
    found.map((f) => ({ kind: f.kind, line: f.line })),
    [
      { kind: "image", line: 4 },
      { kind: "style", line: 6 },
      { kind: "media", line: 7 }
    ]
  )
})
