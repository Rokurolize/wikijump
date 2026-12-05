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
      routeId: "/(app)/forum/start/[...extra]"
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

test("assembled page titles cover the article routes, including the site root", () => {
  assert.deepEqual(
    [...ASSEMBLED_PAGE_DOCUMENT_TITLE_ROUTES].sort(),
    [...ARTICLE_ROUTES].sort()
  )
})
