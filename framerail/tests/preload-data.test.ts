import assert from "node:assert/strict"
import test from "node:test"

import { buildPublicPreloadData } from "../src/lib/server/load/preload-data.ts"

const assertBrowserSerializationIsPublic = (preloadData: unknown) => {
  const serialized = JSON.stringify(preloadData)

  assert.equal(serialized.includes("session_token"), false)
  assert.equal(serialized.includes("secret-session"), false)
  assert.equal(serialized.includes("article_page_cache_key"), false)
  assert.equal(serialized.includes("public_content_cache_fence"), false)
  assert.equal(serialized.includes("anonymous_permission_cache_fence"), false)
}

const fullSiteFixture = () => ({
  site_id: 1,
  created_at: "2020-01-01T00:00:00.000Z",
  updated_at: "2026-12-30T12:34:56.000Z",
  deleted_at: null,
  from_wikidot: true,
  slug: "example-wiki",
  name: "Example Wiki",
  tagline: "Collaborative documentation archive",
  description: "Public fixture representing a full Deepwell SiteModel record",
  locale: "en",
  default_page: "start",
  top_bar_page: "nav:top",
  side_bar_page: "nav:side",
  preferred_domain: "example.wikijump.test",
  layout: "wikidot" as const,
  license: "cc-by-sa-3.0",
  forum_max_nest_level: 5,
  favicon_source: "/local--files/nav:top/favicon.ico",
  ios_icon_source: null,
  windows_tile_source: null,
  settings_revision: 42,
  welcome_page: "system:welcome",
  google_analytics_enabled: false,
  google_analytics_profile: "UA-000000-1",
  show_top_toolbar: false,
  show_bottom_toolbar: false,
  promote_on_other_sites: true,
  educational: false,
  allow_ad_hoc_tags: true,
  page_tags_help_copy: "Separate tags with spaces."
})

const fullSiteSettingsFixture = () => ({
  revision: 42,
  access_policy: "open" as const,
  welcome_page: "system:welcome",
  google_analytics: { enabled: false, profile: "UA-000000-1" },
  toolbars: { top: false, bottom: false, promote: true },
  membership: {
    application_enabled: true,
    password_enabled: false,
    password_configured: true,
    application_passcode_configured: true,
    application_decline_message: "Please read the rules before reapplying.",
    minimum_age: 18,
    application_cooldown_days: 14,
    application_instructions: "Tell us why you want to join our community.",
    required_read_page: "system:join-rules"
  },
  ban_search_enabled: true,
  forum_enabled: true,
  mailto_enabled: false,
  forum_signatures_enabled: true,
  forum_allow_self_delete: false,
  forum_necropost_threshold_days: 365,
  forum_necropost_block: true,
  forum_collapsible_word_limit: 250,
  block_cross_site_includes: false,
  allow_ad_hoc_tags: true,
  page_tags_help_copy: "Separate tags with spaces."
})

const promotedSitesFixture = () => [
  {
    slug: "community",
    name: "Community",
    description: "Public community wiki for collaborative projects",
    internal_score: 999
  },
  {
    slug: "sandbox",
    name: "Sandbox",
    description: "Drafting ground for articles and experiments",
    internal_score: 888
  }
]

const jsonBytes = (value: unknown) =>
  new TextEncoder().encode(JSON.stringify(value)).byteLength

test("public preload data is an allowlisted DTO", () => {
  const response = {
    site: { site_id: 1, name: "Example" },
    site_settings: {
      revision: 0,
      welcome_page: "system:welcome",
      google_analytics: { enabled: false, profile: null },
      toolbars: { top: false, bottom: false, promote: true }
    },
    promoted_sites: [
      { slug: "community", name: "Community", description: "Public site" }
    ],
    site_file_domain: "files.example",
    license_name: "CC BY-SA 3.0",
    license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
    license_kind: "standard" as const,
    license_html: "<p>unused custom license markup</p>",
    user_session: {
      session: { session_token: "secret-session" },
      user: { user_id: 7, email: "private@example.test" }
    },
    article_page_cache_key: "private-cache-key",
    public_content_cache_fence: "private-public-fence",
    anonymous_permission_cache_fence: "private-permission-fence",
    future_internal_field: "must not become public"
  }
  const publicUserSession = { user: { user_id: 7, name: "Public name" } }
  const locales = ["ja", "en"]

  const result = buildPublicPreloadData(
    response as Parameters<typeof buildPublicPreloadData>[0] & typeof response,
    publicUserSession,
    locales
  )

  assert.deepEqual(result, {
    site: { site_id: 1, name: "Example" },
    site_settings: {
      google_analytics: { enabled: false, profile: null },
      toolbars: { top: false, bottom: false }
    },
    promoted_sites: [],
    site_file_domain: response.site_file_domain,
    license_name: response.license_name,
    license_url: response.license_url,
    license_kind: response.license_kind,
    license_html: null,
    user_session: publicUserSession,
    locales
  })
  assert.equal("session" in result.user_session, false)
  assert.equal("article_page_cache_key" in result, false)
  assert.equal("public_content_cache_fence" in result, false)
  assert.equal("anonymous_permission_cache_fence" in result, false)
  assert.equal("future_internal_field" in result, false)
  assertBrowserSerializationIsPublic(result)
})

test("anonymous browser serialization excludes session and cache internals", () => {
  const response = {
    site: { site_id: 1, name: "Example" },
    site_settings: {
      revision: 0,
      welcome_page: "system:welcome",
      google_analytics: { enabled: false, profile: null },
      toolbars: { top: false, bottom: false, promote: true }
    },
    promoted_sites: [],
    site_file_domain: "files.example",
    license_name: "CC BY-SA 3.0",
    license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
    license_kind: "standard" as const,
    license_html: null,
    user_session: null,
    session_token: "secret-session",
    article_page_cache_key: "private-cache-key",
    public_content_cache_fence: "private-public-fence",
    anonymous_permission_cache_fence: "private-permission-fence"
  }

  const result = buildPublicPreloadData(
    response as Parameters<typeof buildPublicPreloadData>[0] & typeof response,
    null,
    ["en"]
  )

  assert.equal(result.user_session, null)
  assertBrowserSerializationIsPublic(result)
})

test("public projection drops admin-only and unused fields with measurable byte reduction", () => {
  const response = {
    site: fullSiteFixture(),
    site_settings: fullSiteSettingsFixture(),
    promoted_sites: promotedSitesFixture(),
    site_file_domain: "example-wiki.wjfiles.localhost",
    license_name: "CC BY-SA 3.0",
    license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
    license_kind: "standard" as const,
    license_html: "<p>Should not serialize for standard license</p>"
  }
  const unprojected = { ...response, user_session: null, locales: ["en"] }
  const projected = buildPublicPreloadData(response, null, ["en"])

  const beforeBytes = jsonBytes(unprojected)
  const afterBytes = jsonBytes(projected)
  const savedBytes = beforeBytes - afterBytes

  assert.ok(
    savedBytes >= 800,
    `expected at least 800 bytes saved, got ${savedBytes} (${beforeBytes} -> ${afterBytes})`
  )

  assert.deepEqual(projected.promoted_sites, [])
  assert.equal(projected.license_html, null)
  assert.deepEqual(projected.site_settings, {
    google_analytics: { enabled: false, profile: null },
    toolbars: { top: false, bottom: false }
  })
  for (const dropped of [
    "created_at",
    "updated_at",
    "deleted_at",
    "preferred_domain",
    "educational",
    "settings_revision",
    "welcome_page",
    "google_analytics_enabled",
    "google_analytics_profile",
    "show_top_toolbar",
    "show_bottom_toolbar",
    "promote_on_other_sites",
    "forum_max_nest_level",
    "allow_ad_hoc_tags"
  ]) {
    assert.equal(dropped in projected.site, false, `site.${dropped} should be omitted`)
  }
  for (const preserved of [
    "site_id",
    "from_wikidot",
    "slug",
    "name",
    "tagline",
    "description",
    "locale",
    "default_page",
    "top_bar_page",
    "side_bar_page",
    "layout",
    "license",
    "favicon_source",
    "ios_icon_source",
    "windows_tile_source",
    "page_tags_help_copy"
  ]) {
    assert.equal(preserved in projected.site, true, `site.${preserved} must be kept`)
  }
})

test("admin projection retains required admin fields while dropping internal-only properties", () => {
  const response = {
    site: fullSiteFixture(),
    site_settings: {
      ...fullSiteSettingsFixture(),
      google_analytics: { enabled: true, profile: "UA-123456-7" },
      toolbars: { top: true, bottom: true, promote: true }
    },
    promoted_sites: [...promotedSitesFixture(), null as unknown],
    site_file_domain: "example-wiki.wjfiles.localhost",
    license_name: "Custom",
    license_url: "https://example.test/license",
    license_kind: "other" as const,
    license_html: "<p>Custom license</p>"
  }

  const unprojected = { ...response, user_session: null, locales: ["en"] }
  const projected = buildPublicPreloadData(response, null, ["en"], {
    includeAdminFields: true
  })

  assert.ok(jsonBytes(projected) < jsonBytes(unprojected))
  assert.equal(projected.license_html, "<p>Custom license</p>")
  assert.deepEqual(projected.promoted_sites, [
    {
      slug: "community",
      name: "Community",
      description: "Public community wiki for collaborative projects"
    },
    {
      slug: "sandbox",
      name: "Sandbox",
      description: "Drafting ground for articles and experiments"
    }
  ])
  assert.deepEqual(projected.site_settings, {
    google_analytics: { enabled: true, profile: "UA-123456-7" },
    toolbars: { top: true, bottom: true, promote: true },
    access_policy: "open",
    ban_search_enabled: true,
    forum_enabled: true,
    mailto_enabled: false,
    forum_signatures_enabled: true,
    block_cross_site_includes: false,
    membership: {
      application_enabled: true,
      password_enabled: false,
      password_configured: true
    }
  })
  assert.equal(projected.site.settings_revision, 42)
  assert.equal(projected.site.welcome_page, "system:welcome")
  for (const dropped of [
    "created_at",
    "updated_at",
    "deleted_at",
    "preferred_domain",
    "educational"
  ]) {
    assert.equal(dropped in projected.site, false, `site.${dropped} should be omitted`)
  }
})

test("projection handles missing optional objects and non-record inputs", () => {
  const analyticsWithoutProfile = buildPublicPreloadData(
    {
      site: { site_id: 2, name: "Analytics" },
      site_settings: {
        google_analytics: { enabled: true }
      },
      promoted_sites: "not-an-array",
      site_file_domain: "files.example",
      license_name: "CC BY-SA 3.0",
      license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
      license_kind: "copyright",
      license_html: "<p>unused</p>"
    },
    null,
    ["en"]
  )
  assert.deepEqual(analyticsWithoutProfile.site_settings, {
    google_analytics: { enabled: true, profile: null }
  })
  assert.deepEqual(analyticsWithoutProfile.promoted_sites, [])
  assert.equal(analyticsWithoutProfile.license_html, null)

  const bottomEnabledNonArray = buildPublicPreloadData(
    {
      site: null,
      site_settings: { toolbars: { bottom: true } },
      promoted_sites: null,
      site_file_domain: "files.example",
      license_name: "CC BY-SA 3.0",
      license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
      license_kind: "standard",
      license_html: null
    },
    null,
    ["en"],
    { includeAdminFields: true }
  )
  assert.equal(bottomEnabledNonArray.site, null)
  assert.deepEqual(bottomEnabledNonArray.promoted_sites, [])

  const nonRecordSettings = buildPublicPreloadData(
    {
      site: [],
      site_settings: null,
      promoted_sites: [],
      site_file_domain: "files.example",
      license_name: "CC BY-SA 3.0",
      license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
      license_kind: "standard",
      license_html: null
    },
    null,
    ["en"]
  )
  assert.deepEqual(nonRecordSettings.site, [])
  assert.equal(nonRecordSettings.site_settings, null)
})
