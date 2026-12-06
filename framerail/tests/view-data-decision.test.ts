import assert from "node:assert/strict"
import test from "node:test"

import {
  resolveCanonicalViewData,
  resolveCanonicalViewMetadata
} from "../src/lib/view-data-decision.ts"

const fixture = (label: string) => ({
  site: { locale: `${label}-locale` },
  license_name: `${label}-license`,
  license_url: `https://${label}.invalid/license`,
  license_kind: "other" as const,
  license_html: `<span>${label}-license</span>`,
  wikidot_snapshot: { source_site: `${label}-source` }
})

const expectType = <T>(value: T): T => value

test("resolution types preserve the selected payload and exact nullness", () => {
  const errorData = { ...fixture("error"), errorPayload: true as const }
  const pageData = { ...fixture("page"), pagePayload: true as const }
  const nullableErrorData: typeof errorData | null = errorData
  const sparseErrorData = { status: 404, message: "Not Found" }

  expectType<typeof errorData>(resolveCanonicalViewData(errorData, undefined))
  expectType<typeof sparseErrorData>(resolveCanonicalViewData(sparseErrorData, pageData))
  expectType<typeof pageData>(resolveCanonicalViewData(null, pageData))
  expectType<null>(resolveCanonicalViewData(null, undefined))
  expectType<typeof errorData | typeof pageData>(
    resolveCanonicalViewData(nullableErrorData, pageData)
  )
  expectType<typeof errorData>(
    resolveCanonicalViewMetadata(errorData, undefined).viewData
  )
})

test("error data consistently wins over retained page data", () => {
  const errorData = fixture("error")
  const pageData = fixture("page")
  assert.equal(resolveCanonicalViewData(errorData, pageData), errorData)
  assert.deepEqual(resolveCanonicalViewMetadata(errorData, pageData), {
    viewData: errorData,
    locale: "error-locale",
    licenseName: "error-license",
    licenseUrl: "https://error.invalid/license",
    licenseKind: "other",
    licenseHtml: "<span>error-license</span>",
    sourceSite: "error-source"
  })
})

test("page data is used when no error data exists", () => {
  const pageData = fixture("page")
  assert.equal(resolveCanonicalViewData(null, pageData), pageData)
  assert.equal(resolveCanonicalViewMetadata(undefined, pageData).locale, "page-locale")
})

test("error-only and null states remain coherent", () => {
  const errorData = fixture("error")
  assert.equal(resolveCanonicalViewData(errorData, undefined), errorData)
  assert.deepEqual(resolveCanonicalViewMetadata(null, undefined), {
    viewData: null,
    locale: undefined,
    licenseName: undefined,
    licenseUrl: undefined,
    licenseKind: undefined,
    licenseHtml: undefined,
    sourceSite: undefined
  })
})

test("an empty error payload remains authoritative instead of reviving retained shell data", () => {
  const pageData = fixture("page")
  const errorData = {}

  assert.equal(resolveCanonicalViewData(errorData, pageData), errorData)
  assert.deepEqual(resolveCanonicalViewMetadata(errorData, pageData), {
    viewData: errorData,
    locale: undefined,
    licenseName: undefined,
    licenseUrl: undefined,
    licenseKind: undefined,
    licenseHtml: undefined,
    sourceSite: undefined
  })
})
