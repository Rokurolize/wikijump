import assert from "node:assert/strict"
import test from "node:test"

import { ARTICLE_ROUTES } from "../src/lib/server/load/article-route-registry.ts"
import {
  ASSEMBLED_PAGE_DOCUMENT_TITLE_ROUTES,
  assembledPageDocumentTitle
} from "../src/lib/wikidot/assembled-page-document-title.ts"

const imported = {
  pageTitle: "Main",
  siteName: "SCP Foundation",
  importedWikidot: true,
  manageSiteTakeover: false
}

test("the site root and the default page slug share the imported document title", () => {
  assert.equal(
    assembledPageDocumentTitle({ ...imported, routeId: "/(app)" }),
    "Main - SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: "/(app)/[slug]/[...extra]"
    }),
    "Main - SCP Foundation"
  )
})

test("an empty stored title leaves the site name on both the root and the slug", () => {
  for (const routeId of ["/(app)", "/(app)/[slug]/[...extra]"]) {
    assert.equal(
      assembledPageDocumentTitle({
        routeId,
        pageTitle: "",
        siteName: "SCP財団",
        importedWikidot: true,
        manageSiteTakeover: false
      }),
      "SCP財団"
    )
  }
})

test("a missing title or a non-page route stays the site name", () => {
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: "/(app)",
      pageTitle: null
    }),
    "SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: "/(app)/forum/[fallback]/[...extra]"
    }),
    "SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({ ...imported, routeId: null }),
    "SCP Foundation"
  )
})

test("a local assembled page keeps the non-imported separator on the root and the slug", () => {
  const local = { ...imported, importedWikidot: false }
  assert.equal(
    assembledPageDocumentTitle({ ...local, routeId: "/(app)" }),
    "Main | SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...local,
      routeId: "/(app)/[slug]/[...extra]"
    }),
    "Main | SCP Foundation"
  )
})

test("a manage-site takeover uses the site name even on the root", () => {
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: "/(app)",
      manageSiteTakeover: true
    }),
    "SCP Foundation"
  )
})

test("forum routes use the measured document titles and stored names", () => {
  const start = "/(app)/forum/start/[...extra]"
  const category = "/(app)/forum/c-[category=id]/[...name]"
  const thread = "/(app)/forum/t-[thread=id]/[...name]"
  assert.equal(
    assembledPageDocumentTitle({ ...imported, routeId: start }),
    "Forum Categories - SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({ ...imported, routeId: category }),
    "Forum Category - SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: category,
      forumCategoryTitle: "Per page discussions"
    }),
    "Forum Category - SCP Foundation Per page discussions"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: category,
      forumCategoryTitle: "per-page-discussions"
    }),
    "Forum Category - SCP Foundation per-page-discussions"
  )
  assert.equal(
    assembledPageDocumentTitle({ ...imported, routeId: thread }),
    "Thread - SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: thread,
      forumThreadTitle: "National Fog Safety Initiative"
    }),
    "National Fog Safety Initiative - SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: thread,
      forumThreadTitle: "National Fog & Safety"
    }),
    "National Fog & Safety - SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: start,
      pageError: true
    }),
    "SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: start,
      manageSiteTakeover: true
    }),
    "SCP Foundation"
  )
})

test("user info routes use the measured profile titles and leave other routes alone", () => {
  const userInfo = "/(app)/user[x+3a]info/[target]"
  const nativeUser = "/(native)/[x+2d]/user/[slug]"
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: userInfo,
      userInfoDisplayName: "The Administrator"
    }),
    "Wikidot.com: The Administrator"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: userInfo,
      pageTitle: "Main",
      userInfoDisplayName: `The <Administrator> & "owner"`
    }),
    `Wikidot.com: The <Administrator> & "owner"`
  )
  assert.equal(
    assembledPageDocumentTitle({ ...imported, routeId: userInfo }),
    "User Information - Wikidot - Free and Pro Wiki Hosting"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: userInfo,
      userInfoDisplayName: ""
    }),
    "User Information - Wikidot - Free and Pro Wiki Hosting"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: userInfo,
      userInfoDisplayName: "The Administrator",
      pageError: true
    }),
    "SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: userInfo,
      userInfoDisplayName: "The Administrator",
      manageSiteTakeover: true
    }),
    "SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: "/(app)",
      userInfoDisplayName: "The Administrator"
    }),
    "Main - SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: "/(app)/forum/t-[thread=id]/[...name]",
      forumThreadTitle: "National Fog Safety Initiative",
      userInfoDisplayName: "The Administrator"
    }),
    "National Fog Safety Initiative - SCP Foundation"
  )
  assert.equal(
    assembledPageDocumentTitle({
      ...imported,
      routeId: nativeUser,
      pageTitle: "The Administrator",
      userInfoDisplayName: "The Administrator"
    }),
    "SCP Foundation"
  )
})

test("assembled page titles cover the article routes, including the site root", () => {
  assert.deepEqual(
    [...ASSEMBLED_PAGE_DOCUMENT_TITLE_ROUTES].sort(),
    [...ARTICLE_ROUTES].sort()
  )
})
