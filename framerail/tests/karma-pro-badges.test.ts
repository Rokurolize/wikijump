import assert from "node:assert/strict"
import { existsSync, readFileSync } from "node:fs"
import { resolve } from "node:path"
import test from "node:test"

import {
  PRO_BADGE_SRC,
  clampKarmaLevel,
  karmaBadgeSrc,
  karmaBadgeSrcForLabel,
  karmaLevelFromLabel
} from "../src/lib/karma-pro-badges.ts"
import { loadWikidotUserInfo } from "../src/lib/server/wikidot-user-info.ts"

test("karma and pro badges resolve to separate SVG assets", () => {
  assert.equal(clampKarmaLevel(-3), 0)
  assert.equal(clampKarmaLevel(3.9), 3)
  assert.equal(clampKarmaLevel(99), 5)
  assert.equal(karmaBadgeSrc(0), "/wikijump/badges/karma-0.svg")
  assert.equal(karmaBadgeSrc(4), "/wikijump/badges/karma-4.svg")
  assert.equal(karmaBadgeSrcForLabel("very high"), "/wikijump/badges/karma-4.svg")
  assert.equal(karmaLevelFromLabel("high"), 3)
  assert.equal(PRO_BADGE_SRC, "/wikijump/badges/pro.svg")
  assert.notEqual(karmaBadgeSrc(5), PRO_BADGE_SRC)

  const staticDir = resolve("static")
  for (let level = 0; level <= 5; level += 1) {
    const filePath = resolve(staticDir, `wikijump/badges/karma-${level}.svg`)
    assert.equal(existsSync(filePath), true, `missing ${filePath}`)
    assert.match(readFileSync(filePath, "utf8"), /<svg\b/u)
  }
  const proPath = resolve(staticDir, "wikijump/badges/pro.svg")
  assert.equal(existsSync(proPath), true, `missing ${proPath}`)
  assert.match(readFileSync(proPath, "utf8"), /<svg\b/u)
})

test("loadWikidotUserInfo exposes staff positions and hides karma when disabled on site", async () => {
  const baseUser = {
    user_id: 42,
    user_type: "wikidot" as const,
    name: "StaffUser",
    slug: "staffuser",
    karma: 4,
    is_pro: true,
    is_deleted: false,
    real_name: null,
    gender: null,
    birthday: null,
    location: null,
    biography: null,
    website: null,
    avatar_s3_hash: null,
    created_at: "2020-01-01T00:00:00Z",
    fetched_at: "2020-01-01T00:00:00Z"
  }

  const withKarmaDisabled = await loadWikidotUserInfo({
    siteId: 1,
    locales: ["en"],
    target: "staffuser",
    userView: async () => ({
      type: "user_found",
      data: {
        user: baseUser,
        staff_positions: ["Administrator", "Moderator"],
        karma_enabled: false
      }
    })
  })

  assert.equal(withKarmaDisabled.view, "user_found")
  if (withKarmaDisabled.view === "user_found") {
    assert.equal(withKarmaDisabled.karmaEnabled, false)
    assert.equal(withKarmaDisabled.user.karmaLevel, undefined)
    assert.equal(withKarmaDisabled.user.karma, undefined)
    assert.equal(withKarmaDisabled.user.isPro, true)
    assert.deepEqual(withKarmaDisabled.user.staffPositions, [
      "Administrator",
      "Moderator"
    ])
  }
})
