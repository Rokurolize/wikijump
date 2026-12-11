import assert from "node:assert/strict"
import test from "node:test"

import {
  defaultAvatarDataUri,
  defaultAvatarPalette,
  renderDefaultAvatarSvg
} from "../src/lib/default-avatar.ts"

test("generates deterministic colored silhouette bust SVG avatar", () => {
  assert.deepEqual(defaultAvatarPalette("Alice"), defaultAvatarPalette("  alice  "))
  const svg = renderDefaultAvatarSvg("alice", 48)
  assert.ok(svg.includes("<svg"))
  assert.ok(svg.includes('<circle cx="32" cy="24" r="11"'))
  assert.ok(!svg.includes("a16.png"))

  const uri = defaultAvatarDataUri("alice", 48)
  assert.ok(uri.startsWith("data:image/svg+xml;utf8,"))
})
