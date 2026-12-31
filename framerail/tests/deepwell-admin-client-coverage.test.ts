import assert from "node:assert/strict"
import { after, afterEach, beforeEach, describe, test } from "node:test"

import type { Layout as LayoutType } from "../src/lib/types.ts"
import { registerPageActionModuleHooks } from "./page-action-module-hooks.ts"

type RequestCall = (
  method: string,
  params: unknown,
  context?: unknown
) => Promise<unknown>

type Call = { method: string; params: unknown; context?: unknown }

const moduleHooks = registerPageActionModuleHooks()
const { client } = await import("../src/lib/server/deepwell/index.ts")
const admin = await import("../src/lib/server/deepwell/admin.ts")
const { Layout } = await import("../src/lib/types.ts")

const rpcClient = client as unknown as { request: RequestCall }
const originalRequest = rpcClient.request
const requestContext = { sessionToken: "admin-client-session", siteId: 17 }
const result = { site_id: 17 }

const assertRequest = async <T>(
  invoke: () => Promise<T>,
  method: string,
  params: unknown,
  response: T = result as T,
  context = requestContext
) => {
  const calls: Call[] = []
  rpcClient.request = async (calledMethod, calledParams, calledContext) => {
    calls.push({ method: calledMethod, params: calledParams, context: calledContext })
    return response as unknown
  }

  assert.strictEqual(await invoke(), response)
  assert.deepEqual(calls, [{ method, params, context }])
}

describe("deepwell admin client wrappers", () => {
  beforeEach(() => {
    rpcClient.request = originalRequest
  })

  afterEach(() => {
    rpcClient.request = originalRequest
  })

  after(() => {
    moduleHooks.deregister()
  })

  test("category navigation, license, and template updates forward their payloads", async () => {
    await assertRequest(
      () =>
        admin.categoryNavigationUpdate(
          {
            siteId: 17,
            categoryId: 23,
            expectedSettingsRevision: 4,
            userId: 31,
            userIpAddr: "192.0.2.10",
            topBarPage: "nav:top",
            sideBarPage: null
          },
          requestContext
        ),
      "category_update",
      {
        site: 17,
        category: 23,
        expected_settings_revision: 4,
        user_id: 31,
        top_bar_page: "nav:top",
        side_bar_page: null,
        ip_address: "192.0.2.10"
      }
    )

    await assertRequest(
      () =>
        admin.categoryLicenseUpdate(
          {
            siteId: 17,
            categoryId: 23,
            expectedSettingsRevision: 5,
            userId: 31,
            userIpAddr: "192.0.2.11",
            license: "cc-by-sa-4.0",
            licenseOther: null
          },
          requestContext
        ),
      "category_update",
      {
        site: 17,
        category: 23,
        expected_settings_revision: 5,
        user_id: 31,
        license: "cc-by-sa-4.0",
        license_other: null,
        ip_address: "192.0.2.11"
      }
    )

    await assertRequest(
      () =>
        admin.categoryTemplateUpdate(
          {
            siteId: 17,
            categoryId: 23,
            expectedSettingsRevision: 6,
            userId: 31,
            userIpAddr: "192.0.2.12",
            templatePageId: 41
          },
          requestContext
        ),
      "category_update",
      {
        site: 17,
        category: 23,
        expected_settings_revision: 6,
        user_id: 31,
        template_page_id: 41,
        ip_address: "192.0.2.12"
      }
    )
  })

  test("category rating updates include hide duration only when provided", async () => {
    const ratingContext = { sessionToken: "admin-client-session", siteId: 17 }

    await assertRequest(
      () =>
        admin.categoryRatingUpdate(
          17,
          23,
          7,
          31,
          "192.0.2.20",
          true,
          "registered",
          "visible",
          "plus",
          ratingContext
        ),
      "category_update",
      {
        site: 17,
        category: 23,
        expected_settings_revision: 7,
        user_id: 31,
        rating_enabled: true,
        rating_permission: "registered",
        rating_visibility: "visible",
        rating_type: "plus",
        ip_address: "192.0.2.20"
      }
    )

    await assertRequest(
      () =>
        admin.categoryRatingUpdate(
          17,
          23,
          7,
          31,
          "192.0.2.21",
          null,
          null,
          null,
          null,
          ratingContext,
          null
        ),
      "category_update",
      {
        site: 17,
        category: 23,
        expected_settings_revision: 7,
        user_id: 31,
        rating_enabled: null,
        rating_permission: null,
        rating_visibility: null,
        rating_type: null,
        rating_hide_duration_seconds: null,
        ip_address: "192.0.2.21"
      }
    )

    await assertRequest(
      () =>
        admin.categoryRatingUpdate(
          17,
          23,
          7,
          31,
          "192.0.2.22",
          false,
          "members",
          "anonymous",
          "stars",
          ratingContext,
          3600
        ),
      "category_update",
      {
        site: 17,
        category: 23,
        expected_settings_revision: 7,
        user_id: 31,
        rating_enabled: false,
        rating_permission: "members",
        rating_visibility: "anonymous",
        rating_type: "stars",
        rating_hide_duration_seconds: 3600,
        ip_address: "192.0.2.22"
      }
    )
  })

  test("category discussion, theme, and autonumber updates forward their payloads", async () => {
    await assertRequest(
      () =>
        admin.categoryDiscussionUpdate(17, 23, 8, 31, "192.0.2.30", true, requestContext),
      "category_update",
      {
        site: 17,
        category: 23,
        expected_settings_revision: 8,
        user_id: 31,
        per_page_discussion: true,
        ip_address: "192.0.2.30"
      }
    )

    const theme = { type: "built_in" as const, id: 12 }
    await assertRequest(
      () => admin.categoryThemeUpdate(17, 23, 8, 31, "192.0.2.31", theme, requestContext),
      "category_update",
      {
        site: 17,
        category: 23,
        expected_settings_revision: 8,
        user_id: 31,
        theme,
        ip_address: "192.0.2.31"
      }
    )

    await assertRequest(
      () =>
        admin.categoryAutonumberUpdate(
          17,
          23,
          8,
          31,
          "192.0.2.32",
          false,
          requestContext
        ),
      "category_update",
      {
        site: 17,
        category: 23,
        expected_settings_revision: 8,
        user_id: 31,
        autonumber_enabled: false,
        ip_address: "192.0.2.32"
      }
    )
  })

  test("site setting wrappers forward scalar and structured updates", async () => {
    await assertRequest(
      () => admin.siteForumNestingUpdate(17, 9, 31, "192.0.2.40", 6, requestContext),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        forum_max_nest_level: 6,
        ip_address: "192.0.2.40"
      }
    )

    const icons = {
      faviconSource: "favicon.png",
      iosIconSource: null,
      windowsTileSource: "tile.png"
    }
    await assertRequest(
      () => admin.siteIconsUpdate(17, 9, 31, "192.0.2.41", icons, requestContext),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        favicon_source: "favicon.png",
        ios_icon_source: null,
        windows_tile_source: "tile.png",
        ip_address: "192.0.2.41"
      }
    )

    await assertRequest(
      () =>
        admin.siteAccessPolicyUpdate(17, 9, 31, "192.0.2.42", "private", requestContext),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        access_policy: "private",
        ip_address: "192.0.2.42"
      }
    )

    await assertRequest(
      () =>
        admin.siteAnalyticsUpdate(
          17,
          9,
          31,
          "192.0.2.43",
          true,
          "G-1234",
          requestContext
        ),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        google_analytics: { enabled: true, profile: "G-1234" },
        ip_address: "192.0.2.43"
      }
    )

    await assertRequest(
      () =>
        admin.siteEducationalUpgrade(
          17,
          9,
          31,
          "192.0.2.44",
          "Example University",
          "Research",
          requestContext
        ),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        educational_upgrade: { organization: "Example University", purpose: "Research" },
        ip_address: "192.0.2.44"
      }
    )

    await assertRequest(
      () =>
        admin.siteToolbarsUpdate(
          17,
          9,
          31,
          "192.0.2.45",
          true,
          false,
          true,
          requestContext
        ),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        toolbars: { top: true, bottom: false, promote: true },
        ip_address: "192.0.2.45"
      }
    )

    await assertRequest(
      () =>
        admin.siteMembershipUpdate(
          17,
          9,
          31,
          "192.0.2.46",
          true,
          true,
          "secret",
          requestContext
        ),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        membership: {
          application_enabled: true,
          password_enabled: true,
          password: "secret"
        },
        ip_address: "192.0.2.46"
      }
    )

    await assertRequest(
      () => admin.siteBanSearchUpdate(17, 9, 31, "192.0.2.47", true, requestContext),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        ban_search_enabled: true,
        ip_address: "192.0.2.47"
      }
    )

    await assertRequest(
      () => admin.siteForumEnabledUpdate(17, 9, 31, "192.0.2.48", false, requestContext),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        forum_enabled: false,
        ip_address: "192.0.2.48"
      }
    )

    await assertRequest(
      () => admin.siteMailtoEnabledUpdate(17, 9, 31, "192.0.2.49", true, requestContext),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        mailto_enabled: true,
        ip_address: "192.0.2.49"
      }
    )

    await assertRequest(
      () =>
        admin.sitePageTagsSettingsUpdate(
          17,
          9,
          31,
          "192.0.2.50",
          true,
          "Tag help",
          requestContext
        ),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        allow_ad_hoc_tags: true,
        page_tags_help_copy: "Tag help",
        ip_address: "192.0.2.50"
      }
    )

    await assertRequest(
      () =>
        admin.sitePageTagsSettingsUpdate(
          17,
          9,
          31,
          "192.0.2.51",
          false,
          null,
          requestContext
        ),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        allow_ad_hoc_tags: false,
        page_tags_help_copy: null,
        ip_address: "192.0.2.51"
      }
    )

    await assertRequest(
      () =>
        admin.siteForumSignaturesEnabledUpdate(
          17,
          9,
          31,
          "192.0.2.52",
          true,
          requestContext
        ),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        forum_signatures_enabled: true,
        ip_address: "192.0.2.52"
      }
    )

    await assertRequest(
      () =>
        admin.siteBlockCrossSiteIncludesUpdate(
          17,
          9,
          31,
          "192.0.2.53",
          true,
          requestContext
        ),
      "site_update",
      {
        site: 17,
        expected_settings_revision: 9,
        user_id: 31,
        block_cross_site_includes: true,
        ip_address: "192.0.2.53"
      }
    )
  })

  test("site updates normalize layout values and forward optional fields", async () => {
    const base = {
      siteId: 17,
      userId: 31,
      userIpAddr: "192.0.2.60",
      name: "Example Site",
      slug: "example",
      tagline: "Tagline",
      description: "Description",
      defaultPage: "home",
      welcomePage: "welcome",
      locale: "en",
      layout: undefined as LayoutType | null | undefined,
      expectedSettingsRevision: 10
    }
    const params = (layout: unknown) => ({
      site: 17,
      expected_settings_revision: 10,
      user_id: 31,
      name: "Example Site",
      slug: "example",
      tagline: "Tagline",
      description: "Description",
      default_page: "home",
      welcome_page: "welcome",
      locale: "en",
      layout,
      ip_address: "192.0.2.60"
    })

    await assertRequest(
      () => admin.siteUpdate({ ...base }, requestContext),
      "site_update",
      params(undefined)
    )

    await assertRequest(
      () => admin.siteUpdate({ ...base, layout: null }, requestContext),
      "site_update",
      params(null)
    )

    await assertRequest(
      () => admin.siteUpdate({ ...base, layout: Layout.WIKIDOT }, requestContext),
      "site_update",
      params("wikidot")
    )

    await assertRequest(
      () => admin.siteUpdate({ ...base, layout: Layout.WIKIJUMP }, requestContext),
      "site_update",
      params("wikijump")
    )

    await assertRequest(
      () =>
        admin.siteUpdate(
          { ...base, layout: "unsupported" as unknown as LayoutType },
          requestContext
        ),
      "site_update",
      params(null)
    )
  })
})
