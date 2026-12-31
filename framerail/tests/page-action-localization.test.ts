import type { SsrModuleExport } from "./test-types.ts"
import assert from "node:assert/strict"
import { readFile } from "node:fs/promises"
import { after, before, test } from "node:test"

import { buildPageTranslateKeys as buildPageTranslateKeysImplementation } from "../src/lib/server/load/page/page-presentation.ts"
import { createTestViteServer } from "./vite-test-server.ts"

const buildPageTranslateKeys: SsrModuleExport = buildPageTranslateKeysImplementation

let vite: Awaited<ReturnType<typeof createTestViteServer>>
let finalizePreloadData: SsrModuleExport
let getPreloadBackendLocales: SsrModuleExport

before(async () => {
  vite = await createTestViteServer()
  ;({ finalizePreloadData, getPreloadBackendLocales } = await vite.ssrLoadModule(
    "/src/lib/server/load/preload.ts"
  ))
})

after(async () => {
  if (vite) await vite.close()
})

const pageActionKeys = [
  "edit",
  "vote",
  "history",
  "files",
  "options",
  "layout",
  "parents",
  "delete",
  "wiki-page-view-source",
  "wiki-page-action-append",
  "wiki-page-action-edit-sections",
  "wiki-page-action-edit-meta",
  "wiki-page-action-watchers",
  "wiki-page-action-backlinks",
  "wiki-page-action-lock",
  "wiki-page-action-rename-move",
  "wiki-page-file-history",
  "wiki-page-parent",
  "wiki-page-edit",
  "wiki-page-lock"
]

test("page presentation requests every primary and expanded action label", () => {
  const keys = buildPageTranslateKeys(
    {
      type: "found",
      data: {
        page: { created_at: "2026-10-01T00:00:00.000Z" },
        page_revision: { revision_number: 1 }
      }
    },
    {
      licenseName: "CC BY-SA",
      licenseUrl: "https://example.test/license",
      locales: ["ja"],
      now: 0
    }
  )

  for (const key of pageActionKeys) assert.ok(Object.hasOwn(keys, key), key)
})

test("the registration legal disclosure is localized in English and Japanese", async () => {
  const baseEn = await readFile(
    new URL("../../locales/fluent/base/en.ftl", import.meta.url),
    "utf8"
  )
  const baseJa = await readFile(
    new URL("../../locales/fluent/base/ja.ftl", import.meta.url),
    "utf8"
  )

  // The disclosure sentence is composed from localized fragments around two
  // real links, so every locale that renders the registration form defines
  // all five fragments. Latin-script locales own their separator spaces with
  // Fluent string literals, because a bare trailing space in a message is
  // trimmed by the Fluent parser.
  const englishFragments = {
    "register.legal-notice": 'By creating an account you accept our{ " " }',
    "register.legal-terms": "Terms of Service",
    "register.legal-conjunction": '{ " " }and{ " " }',
    "register.legal-privacy": "Privacy Policy",
    "register.legal-suffix": "."
  }
  const japaneseFragments = {
    "register.legal-notice": "アカウントを作成すると、",
    "register.legal-terms": "利用規約",
    "register.legal-conjunction": "および",
    "register.legal-privacy": "プライバシーポリシー",
    "register.legal-suffix": "に同意したものとみなされます。"
  }
  const attributeLines = (source: string, fragments: Record<string, string>) =>
    Object.entries(fragments).map(
      ([key, value]) => `  .${key.slice("register.".length)} = ${value}`
    )
  for (const line of attributeLines(baseEn, englishFragments)) {
    assert.ok(baseEn.includes(`\n${line}\n`), `en: ${line.trim()}`)
  }
  for (const line of attributeLines(baseJa, japaneseFragments)) {
    assert.ok(baseJa.includes(`\n${line}\n`), `ja: ${line.trim()}`)
  }
})

test("English fallback and localized catalogs define the exact page action labels", async () => {
  const baseEn = await readFile(
    new URL("../../locales/fluent/base/en.ftl", import.meta.url),
    "utf8"
  )
  const baseJa = await readFile(
    new URL("../../locales/fluent/base/ja.ftl", import.meta.url),
    "utf8"
  )
  const wikiEn = await readFile(
    new URL("../../locales/fluent/wiki-page/en.ftl", import.meta.url),
    "utf8"
  )
  const wikiJa = await readFile(
    new URL("../../locales/fluent/wiki-page/ja.ftl", import.meta.url),
    "utf8"
  )
  const wikiZhHans = await readFile(
    new URL("../../locales/fluent/wiki-page/zh_Hans.ftl", import.meta.url),
    "utf8"
  )
  const baseKo = await readFile(
    new URL("../../locales/fluent/base/ko.ftl", import.meta.url),
    "utf8"
  )
  const wikiKo = await readFile(
    new URL("../../locales/fluent/wiki-page/ko.ftl", import.meta.url),
    "utf8"
  )
  const basePl = await readFile(
    new URL("../../locales/fluent/base/pl.ftl", import.meta.url),
    "utf8"
  )
  const wikiPl = await readFile(
    new URL("../../locales/fluent/wiki-page/pl.ftl", import.meta.url),
    "utf8"
  )
  const baseVi = await readFile(
    new URL("../../locales/fluent/base/vi.ftl", import.meta.url),
    "utf8"
  )
  const wikiVi = await readFile(
    new URL("../../locales/fluent/wiki-page/vi.ftl", import.meta.url),
    "utf8"
  )

  const baseLabels: Record<string, string> = {
    delete: "削除",
    edit: "編集",
    files: "ファイル",
    history: "履歴",
    layout: "レイアウト",
    options: "オプション",
    parents: "親ページ",
    vote: "評価"
  }
  const pageLabels = {
    "wiki-page-view-source": "ページソース",
    "wiki-page-action-append": "追加",
    "wiki-page-action-edit-sections": "セクションを編集",
    "wiki-page-action-edit-meta": "メタを編集",
    "wiki-page-action-watchers": "ウォッチャー",
    "wiki-page-action-backlinks": "バックリンク",
    "wiki-page-action-lock": "ページロック",
    "wiki-page-action-rename-move": "リネーム"
  }
  for (const key of Object.keys(baseLabels)) {
    assert.match(baseEn, new RegExp(`^${key} = .+$`, "mu"), `en: ${key}`)
    assert.match(baseJa, new RegExp(`^${key} = ${baseLabels[key]}$`, "mu"), `ja: ${key}`)
  }
  for (const [key, label] of Object.entries(pageLabels)) {
    assert.match(wikiEn, new RegExp(`^${key} = .+$`, "mu"), `en: ${key}`)
    assert.match(wikiJa, new RegExp(`^${key} = ${label}$`, "mu"), `ja: ${key}`)
  }
  assert.match(wikiZhHans, /^wiki-page-lock = 锁定页面$/mu)
  assert.match(wikiZhHans, /^ {2}\.permission-only = 仅权限用户$/mu)
  assert.match(wikiZhHans, /^wiki-page-action-lock = 锁定页面$/mu)
  assert.match(wikiZhHans, /^wiki-page-action-rename-move = 移动$/mu)

  const koreanBaseLabels: Record<string, string> = {
    delete: "삭제",
    edit: "편집",
    files: "파일",
    history: "기록",
    layout: "레이아웃",
    options: "옵션",
    parents: "부모 페이지",
    vote: "평가"
  }
  const koreanPageLabels: Record<string, string> = {
    "wiki-page-view-source": "소스 보기",
    "wiki-page-action-append": "추가",
    "wiki-page-action-edit-sections": "섹션 편집",
    "wiki-page-action-edit-meta": "메타 태그 편집",
    "wiki-page-action-watchers": "주시자",
    "wiki-page-action-backlinks": "역링크",
    "wiki-page-action-lock": "페이지 잠금",
    "wiki-page-action-rename-move": "이동"
  }
  for (const [key, label] of Object.entries(koreanBaseLabels)) {
    assert.match(baseKo, new RegExp(`^${key} = ${label}$`, "mu"), `ko: ${key}`)
  }
  for (const [key, label] of Object.entries(koreanPageLabels)) {
    assert.match(wikiKo, new RegExp(`^${key} = ${label}$`, "mu"), `ko: ${key}`)
  }

  const polishBaseLabels: Record<string, string> = {
    delete: "Usuń",
    edit: "Edytuj",
    files: "Pliki",
    history: "Historia",
    layout: "Układ",
    options: "Opcje",
    parents: "Strony nadrzędne",
    vote: "Oceń"
  }
  const polishPageLabels: Record<string, string> = {
    "wiki-page-view-source": "Zobacz źródło",
    "wiki-page-action-append": "Dopisz",
    "wiki-page-action-edit-sections": "Edytuj sekcje",
    "wiki-page-action-edit-meta": "Edytuj metatagi",
    "wiki-page-action-watchers": "Obserwujący",
    "wiki-page-action-backlinks": "Linki zwrotne",
    "wiki-page-action-lock": "Zablokuj stronę",
    "wiki-page-action-rename-move": "Przenieś"
  }
  for (const [key, label] of Object.entries(polishBaseLabels)) {
    assert.match(basePl, new RegExp(`^${key} = ${label}$`, "mu"), `pl: ${key}`)
  }
  for (const [key, label] of Object.entries(polishPageLabels)) {
    assert.match(wikiPl, new RegExp(`^${key} = ${label}$`, "mu"), `pl: ${key}`)
  }

  const vietnameseBaseLabels: Record<string, string> = {
    delete: "Xóa",
    edit: "Chỉnh sửa",
    files: "Tệp",
    history: "Lịch sử",
    layout: "Bố cục",
    options: "Tùy chọn",
    parents: "Trang cha",
    vote: "Đánh giá"
  }
  const vietnamesePageLabels: Record<string, string> = {
    "wiki-page-view-source": "Xem mã nguồn",
    "wiki-page-action-append": "Thêm",
    "wiki-page-action-edit-sections": "Chỉnh sửa các phần",
    "wiki-page-action-edit-meta": "Chỉnh sửa thẻ meta",
    "wiki-page-action-watchers": "Người theo dõi",
    "wiki-page-action-backlinks": "Liên kết ngược",
    "wiki-page-action-lock": "Khóa trang",
    "wiki-page-action-rename-move": "Di chuyển"
  }
  for (const [key, label] of Object.entries(vietnameseBaseLabels)) {
    assert.match(baseVi, new RegExp(`^${key} = ${label}$`, "mu"), `vi: ${key}`)
  }
  for (const [key, label] of Object.entries(vietnamesePageLabels)) {
    assert.match(wikiVi, new RegExp(`^${key} = ${label}$`, "mu"), `vi: ${key}`)
  }
})

test("non-Japanese page locales retain the English fallback after their preferred locale", () => {
  assert.deepEqual(getPreloadBackendLocales(["ja"]), ["ja", "en"])
  assert.deepEqual(getPreloadBackendLocales(["zh-Hans"]), ["zh-Hans", "en"])
})

const foundResponse = {
  type: "found",
  data: {
    page: { created_at: "2026-10-01T00:00:00.000Z" },
    page_revision: { revision_number: 1 }
  }
}

const foundKeysContext = {
  licenseName: "CC BY-SA",
  licenseUrl: "https://example.test/license",
  locales: ["ja"],
  now: 0
}

const EXCLUDED_PAGE_KEYS = new Set([
  "footer-powered-by",
  "footer-license-unless",
  "terms-conditions",
  "privacy",
  "docs",
  "security",
  "spinny-label.active",
  "spinny-label.error",
  "spinny-label.success",
  "spinny-label.warning",
  "message-loading",
  "field-required",
  "hold-to-show-password"
])
const ownsPageKey = (key: string) =>
  !key.startsWith("footer-") && !EXCLUDED_PAGE_KEYS.has(key)

const catalogFor = (key: string) => {
  if (key.startsWith("sheaf-")) return "sheaf"
  return key.startsWith("wiki-page-") ? "wiki-page" : "base"
}

const parseCatalog = (source: string) => {
  const messages = new Map<string, { value: string; attributes: Set<string> }>()
  let current: { value: string; attributes: Set<string> } | null = null
  for (const line of source.split("\n")) {
    const message = /^([A-Za-z][A-Za-z0-9_-]*) = ?(.*)$/.exec(line)
    if (message) {
      current = { value: message[2], attributes: new Set<string>() }
      messages.set(message[1], current)
      continue
    }
    const attribute = /^ {2}\.([A-Za-z0-9_-]+) =/.exec(line)
    if (attribute && current) current.attributes.add(attribute[1])
  }
  return messages
}

test("English and Japanese catalogs define every requested page key", async () => {
  const keys = Object.keys(
    buildPageTranslateKeys(foundResponse, foundKeysContext)
  ).filter(ownsPageKey)
  assert.ok(keys.length > 100, `expected a full page key set, saw ${keys.length}`)

  const sources: Record<string, ReturnType<typeof parseCatalog>> = {}
  for (const catalog of ["base", "wiki-page", "sheaf"]) {
    for (const locale of ["en", "ja"]) {
      sources[`${catalog}/${locale}`] = parseCatalog(
        await readFile(
          new URL(`../../locales/fluent/${catalog}/${locale}.ftl`, import.meta.url),
          "utf8"
        )
      )
    }
  }

  for (const key of keys) {
    const catalog = catalogFor(key)
    const dot = key.indexOf(".")
    const message = dot < 0 ? key : key.slice(0, dot)
    const attribute = dot < 0 ? null : key.slice(dot + 1)
    for (const locale of ["en", "ja"]) {
      const entry = sources[`${catalog}/${locale}`].get(message)
      assert.ok(entry, `${locale}: missing message ${message} (for ${key})`)
      if (attribute) {
        assert.ok(
          entry.attributes.has(attribute),
          `${locale}: ${message} is missing attribute ${attribute}`
        )
      } else {
        assert.ok(entry.value.length > 0, `${locale}: ${message} has no value`)
      }
    }
  }
})

const preloadResponse = (siteLocale: string, userLocales: string[] | null) => ({
  site: { locale: siteLocale },
  site_settings: {},
  promoted_sites: [],
  site_file_domain: "files.example.test",
  license_name: "CC BY-SA",
  license_url: "https://example.test/license",
  license_kind: "standard",
  license_html: null,
  user_session: userLocales ? { user: { locales: userLocales } } : null
})

test("the site language defines the page interface ahead of browser preferences", () => {
  assert.deepEqual(
    finalizePreloadData(preloadResponse("ja", null), ["en-US", "en"]).locales,
    ["ja", "en", "en-US"]
  )
  assert.deepEqual(finalizePreloadData(preloadResponse("en", null), ["ja"]).locales, [
    "en",
    "ja"
  ])
})

test("Japanese catalog defines the revision banner chrome requested for found pages", async () => {
  const keys = buildPageTranslateKeys(foundResponse, foundKeysContext)
  const bannerKeys = [
    "wiki-page-revision-banner.title",
    "wiki-page-revision-banner.page",
    "wiki-page-revision-banner.close"
  ]
  for (const key of bannerKeys) assert.ok(Object.hasOwn(keys, key), key)

  const wikiJa = await readFile(
    new URL("../../locales/fluent/wiki-page/ja.ftl", import.meta.url),
    "utf8"
  )
  assert.match(wikiJa, /^wiki-page-revision-banner =$/mu)
  assert.match(wikiJa, /^ {2}\.title = 過去のリビジョン$/mu)
  assert.match(wikiJa, /^ {2}\.page = ページ$/mu)
  assert.match(wikiJa, /^ {2}\.close = 閉じる$/mu)
})

test("Japanese catalog defines the unimported watchers notice requested for found pages", async () => {
  const keys = buildPageTranslateKeys(foundResponse, foundKeysContext)
  assert.ok(Object.hasOwn(keys, "wiki-page-watchers-unimported"))

  for (const [file, pattern] of [
    [
      "en",
      /^wiki-page-watchers-unimported = The watcher list for this imported page is unavailable because its subscriptions were not imported\.$/mu
    ],
    [
      "ja",
      /^wiki-page-watchers-unimported = インポートされたページのウォッチャー一覧は、購読情報がインポートされていないため利用できません。$/mu
    ]
  ] as [string, RegExp][]) {
    const source = await readFile(
      new URL(`../../locales/fluent/wiki-page/${file}.ftl`, import.meta.url),
      "utf8"
    )
    assert.match(source, pattern, file)
  }
})

test("explicit user locale preferences outrank the site language", () => {
  assert.deepEqual(finalizePreloadData(preloadResponse("ja", ["ko"]), ["en"]).locales, [
    "ko",
    "ja",
    "en"
  ])
})

test("visible page action text remains the anchor accessible name", async () => {
  const pageView = await readFile(
    new URL("../src/routes/(app)/[slug]/[...extra]/PageView.svelte", import.meta.url),
    "utf8"
  )
  const actionKeys = {
    "edit-button": "internationalization?.edit",
    "pagerate-button": "internationalization?.vote",
    "history-button": "internationalization?.history",
    "files-button": "internationalization?.files",
    "more-options-button": "internationalization?.options",
    "edit-append-button": "wiki-page-action-append",
    "edit-sections-button": "wiki-page-action-edit-sections",
    "edit-meta-button": "wiki-page-action-edit-meta",
    "watchers-button": "wiki-page-action-watchers",
    "backlinks-button": "wiki-page-action-backlinks",
    "view-source-button": "wiki-page-view-source",
    "layout-button": "internationalization?.layout",
    "parent-page-button": "internationalization?.parents",
    "lock-page-button": "wiki-page-action-lock",
    "rename-move-button": "wiki-page-action-rename-move",
    "delete-button": "internationalization?.delete"
  }

  for (const [id, labelExpression] of Object.entries(actionKeys)) {
    const literal = pageView.indexOf(`id="${id}"`)
    const start = literal >= 0 ? literal : pageView.indexOf(`: "${id}"}`)
    assert.ok(start >= 0, id)
    const end = pageView.indexOf("</a>", start)
    assert.ok(end >= start, id)
    assert.ok(pageView.slice(start, end).includes(labelExpression), id)
  }
})

test("page translation keys preserve dynamic values, positions, and output ownership", () => {
  const response = {
    type: "found",
    data: {
      page: {
        created_at: "2026-09-20T00:00:00.000Z",
        updated_at: "2026-10-01T00:00:00.000Z"
      },
      page_revision: { revision_number: 37 },
      content_warning_matches: { warned_tags: ["adult", "horror"] }
    }
  }
  const context = {
    licenseName: "Custom License",
    licenseUrl: "https://example.test/custom-license",
    locales: ["ja"],
    now: Date.parse("2026-10-12T00:00:00.000Z")
  }

  const first = buildPageTranslateKeys(response, context)
  const second = buildPageTranslateKeys(response, context)

  assert.notEqual(first, second)
  assert.deepEqual(first, second)
  assert.deepEqual(first["footer-license-unless"], {
    license: "Custom License",
    "license_url": "https://example.test/custom-license"
  })
  assert.deepEqual(first["wiki-page-revision"], { revision: 37 })
  assert.deepEqual(first["wiki-page-content-warning"], {
    tags: "adult, horror"
  })
  assert.equal(first["wiki-page-last-edit"].days, 11)
  assert.equal(typeof first["wiki-page-last-edit"].date, "string")

  const positions = Object.keys(first)
  assert.ok(
    positions.indexOf("wiki-page-revision") < positions.indexOf("wiki-page-last-edit")
  )
  assert.ok(
    positions.indexOf("wiki-page-last-edit") <
      positions.indexOf("wiki-page-content-warning")
  )

  first["wiki-page-revision"] = { revision: 99 }
  assert.deepEqual(second["wiki-page-revision"], { revision: 37 })
})

test("page last-edit dates match direct locale formatting across cache hits", () => {
  const updatedAt = "2026-10-01T00:00:00.000Z"
  const response = {
    type: "found",
    data: {
      page: { created_at: updatedAt },
      page_revision: { revision_number: 1 }
    }
  }

  for (const locales of [["en"], ["ja"], ["en-US", "en"], ["ja-JP-u-ca-japanese"], []]) {
    const context = { ...foundKeysContext, locales }
    const first = buildPageTranslateKeys(response, context)
    const second = buildPageTranslateKeys(response, context)
    const oracle = new Date(updatedAt).toLocaleString(locales)
    assert.equal(first["wiki-page-last-edit"].date, oracle)
    assert.equal(second["wiki-page-last-edit"].date, oracle)
  }
})

test("page last-edit date formatting follows runtime timezone changes", () => {
  const previousTz = process.env.TZ
  const updatedAt = "2026-10-01T00:00:00.000Z"
  const response = {
    type: "found",
    data: {
      page: { created_at: updatedAt },
      page_revision: { revision_number: 1 }
    }
  }
  const context = { ...foundKeysContext, locales: ["en"] }

  try {
    delete process.env.TZ
    const defaultKeys = buildPageTranslateKeys(response, context)
    assert.equal(
      defaultKeys["wiki-page-last-edit"].date,
      new Date(updatedAt).toLocaleString(["en"])
    )

    process.env.TZ = "UTC"
    const utcKeys = buildPageTranslateKeys(response, context)
    assert.equal(
      utcKeys["wiki-page-last-edit"].date,
      new Date(updatedAt).toLocaleString(["en"])
    )

    process.env.TZ = "Asia/Tokyo"
    const tokyoKeys = buildPageTranslateKeys(response, context)
    assert.equal(
      tokyoKeys["wiki-page-last-edit"].date,
      new Date(updatedAt).toLocaleString(["en"])
    )
    assert.notEqual(
      utcKeys["wiki-page-last-edit"].date,
      tokyoKeys["wiki-page-last-edit"].date
    )
  } finally {
    if (previousTz === undefined) delete process.env.TZ
    else process.env.TZ = previousTz
  }
})

test("invalid page timestamps keep the invalid-date result without consulting locales", () => {
  const keys = buildPageTranslateKeys(
    {
      type: "found",
      data: {
        page: { created_at: "not a date" },
        page_revision: { revision_number: 1 }
      }
    },
    { ...foundKeysContext, locales: ["not a locale"] }
  )

  assert.equal(keys["wiki-page-last-edit"].date, "Invalid Date")
})

test("the page last-edit formatter cache is bounded and reuses retained entries", () => {
  const NativeDateTimeFormat = Intl.DateTimeFormat
  const descriptor = Object.getOwnPropertyDescriptor(Intl, "DateTimeFormat")
  assert.ok(descriptor)
  let constructions = 0
  class CountedDateTimeFormat extends NativeDateTimeFormat {
    constructor(...args: ConstructorParameters<typeof NativeDateTimeFormat>) {
      super(...args)
      constructions += 1
    }
  }

  Object.defineProperty(Intl, "DateTimeFormat", {
    ...descriptor,
    value: CountedDateTimeFormat
  })
  try {
    const locales = Array.from({ length: 33 }, (_, index) => `en-x-cache-${index}`)
    for (const locale of locales.slice(0, 32)) {
      buildPageTranslateKeys(foundResponse, { ...foundKeysContext, locales: [locale] })
    }
    assert.equal(constructions, 32)

    buildPageTranslateKeys(foundResponse, { ...foundKeysContext, locales: [locales[0]] })
    assert.equal(constructions, 32)

    buildPageTranslateKeys(foundResponse, {
      ...foundKeysContext,
      locales: [locales[32]]
    })
    assert.equal(constructions, 33)

    buildPageTranslateKeys(foundResponse, { ...foundKeysContext, locales: [locales[1]] })
    assert.equal(constructions, 34)

    buildPageTranslateKeys(foundResponse, { ...foundKeysContext, locales: [locales[0]] })
    assert.equal(constructions, 34)
  } finally {
    Object.defineProperty(Intl, "DateTimeFormat", descriptor)
  }
})

test("page translation keys use creation time and empty warnings when optional data is absent", () => {
  const keys = buildPageTranslateKeys(foundResponse, {
    licenseName: "CC BY-SA",
    licenseUrl: "https://example.test/license",
    locales: ["ja"]
  })

  assert.deepEqual(keys["wiki-page-revision"], { revision: 1 })
  assert.deepEqual(keys["wiki-page-content-warning"], { tags: "" })
  assert.equal(typeof keys["wiki-page-last-edit"].date, "string")
  assert.equal(typeof keys["wiki-page-last-edit"].days, "number")
})

test("unavailable page translation keys keep restore keys without found-page actions", () => {
  for (const type of ["missing", "permissions"]) {
    const keys = buildPageTranslateKeys(
      { type, data: {} },
      {
        licenseName: "Unavailable License",
        licenseUrl: "https://example.test/unavailable-license",
        locales: ["en"],
        now: 0
      }
    )

    assert.deepEqual(keys["footer-license-unless"], {
      license: "Unavailable License",
      "license_url": "https://example.test/unavailable-license"
    })
    assert.deepEqual(keys["wiki-page-deleted"], { datetime: "{$datetime}" })
    assert.ok(Object.hasOwn(keys, "restore"))
    assert.ok(Object.hasOwn(keys, "wiki-page-restore"))
    assert.ok(Object.hasOwn(keys, "wiki-page-create"))
    assert.ok(!Object.hasOwn(keys, "wiki-page-revision"))
    assert.ok(!Object.hasOwn(keys, "edit"))
  }
})
