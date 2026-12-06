import assert from "node:assert/strict"
import { after, before, test } from "node:test"
import { fileURLToPath } from "node:url"

import { createTestViteServer } from "./vite-test-server.ts"

const root = fileURLToPath(new URL("..", import.meta.url))

let previousWorkingDirectory: string
let vite: Awaited<ReturnType<typeof createTestViteServer>>
let pageAttributionKindLabel: (
  kind: string,
  internationalization: Record<string, string> | undefined
) => string
let formatPageAttributionDate: (date: string, locales: string[]) => string
let PageAttributionKind: Record<string, string>

before(async () => {
  previousWorkingDirectory = process.cwd()
  process.chdir(root)
  vite = await createTestViteServer()

  ;({ pageAttributionKindLabel, formatPageAttributionDate } = await vite.ssrLoadModule(
    "/src/lib/page-attributions.ts"
  ))
  ;({ PageAttributionKind } = await vite.ssrLoadModule("/src/lib/types.ts"))
})

after(async () => {
  if (vite) await vite.close()
  if (previousWorkingDirectory) process.chdir(previousWorkingDirectory)
})

const kinds = ["Author", "Rewrite", "Translator", "Maintainer"] as const

const kindKey: Record<(typeof kinds)[number], string> = {
  Author: "wiki-page-attribution-kind.author",
  Rewrite: "wiki-page-attribution-kind.rewrite",
  Translator: "wiki-page-attribution-kind.translator",
  Maintainer: "wiki-page-attribution-kind.maintainer"
}

const fallbackLabel: Record<(typeof kinds)[number], string> = {
  Author: "Author",
  Rewrite: "Rewriter",
  Translator: "Translator",
  Maintainer: "Maintainer"
}

test("pageAttributionKindLabel falls back to English labels when internationalization is missing", () => {
  for (const kind of kinds) {
    assert.equal(
      pageAttributionKindLabel(PageAttributionKind[kind], undefined),
      fallbackLabel[kind]
    )
  }
})

test("pageAttributionKindLabel falls back when the kind key is absent", () => {
  for (const kind of kinds) {
    assert.equal(
      pageAttributionKindLabel(PageAttributionKind[kind], {}),
      fallbackLabel[kind]
    )
  }
})

test("pageAttributionKindLabel uses internationalization overrides for each kind", () => {
  const internationalization: Record<string, string> = {
    "wiki-page-attribution-kind.author": "Auteur",
    "wiki-page-attribution-kind.rewrite": "Réécriture",
    "wiki-page-attribution-kind.translator": "Traducteur",
    "wiki-page-attribution-kind.maintainer": "Mainteneur"
  }

  for (const kind of kinds) {
    assert.equal(
      pageAttributionKindLabel(PageAttributionKind[kind], internationalization),
      internationalization[kindKey[kind]]
    )
  }
})

test("formatPageAttributionDate formats a valid date in UTC with medium style", () => {
  const expected = new Intl.DateTimeFormat("en-US", {
    dateStyle: "medium",
    timeZone: "UTC"
  }).format(new Date("2025-12-11T00:00:00Z"))

  assert.equal(formatPageAttributionDate("2025-12-11", ["en-US"]), expected)
  assert.equal(formatPageAttributionDate("2025-12-11", ["en-US"]), "Dec 11, 2025")
})

test("formatPageAttributionDate preserves the source day across time zones by using UTC", () => {
  const expected = new Intl.DateTimeFormat("en-US", {
    dateStyle: "medium",
    timeZone: "UTC"
  }).format(new Date("2026-01-02T00:00:00Z"))

  assert.equal(formatPageAttributionDate("2026-01-02", ["en-US"]), expected)
})

test("formatPageAttributionDate passes invalid dates through unchanged", () => {
  assert.equal(formatPageAttributionDate("not-a-date", ["en-US"]), "not-a-date")
  assert.equal(formatPageAttributionDate("", ["en-US"]), "")
})
