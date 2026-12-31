import { readFileSync } from "node:fs"
import { registerHooks } from "node:module"
import { fileURLToPath } from "node:url"

import type { Cookies } from "@sveltejs/kit"

import ts from "typescript"

import { registerNodeTestModuleHooks } from "./node-test-module-hooks.ts"

registerNodeTestModuleHooks()
const sourceRoot = fileURLToPath(new URL("../src/", import.meta.url))
registerHooks({
  load(url, context, nextLoad) {
    if (url.startsWith("file:") && url.endsWith(".ts")) {
      const path = fileURLToPath(url)
      if (path.startsWith(sourceRoot)) {
        const source = readFileSync(path, "utf8")
        if (/^\s*export\s+enum\s+[A-Z]/m.test(source)) {
          const output = ts.transpileModule(source, {
            compilerOptions: {
              module: ts.ModuleKind.ESNext,
              target: ts.ScriptTarget.ES2022,
              inlineSourceMap: true,
              inlineSources: true
            },
            fileName: path
          })
          return { format: "module", source: output.outputText, shortCircuit: true }
        }
      }
    }
    return nextLoad(url, context)
  }
})

export interface ArticleResponseOverrides {
  edit: boolean
  hasUserSession: boolean
  pageLockCanEdit: boolean | null
}

const pageOptions = (edit: boolean) => ({
  edit,
  title: null,
  parent: null,
  tags: null,
  no_redirect: false,
  no_render: false,
  debug: false,
  rerender: false,
  comments: false,
  history: false,
  offset: null,
  data: "",
  template: null
})

export const buildArticleResponse = ({
  edit,
  hasUserSession,
  pageLockCanEdit
}: ArticleResponseOverrides) => ({
  site: {
    site_id: 17,
    created_at: "2024-01-01T00:00:00Z",
    updated_at: null,
    deleted_at: null,
    from_wikidot: false,
    slug: "test",
    name: "Test",
    tagline: "",
    description: "",
    locale: "en",
    default_page: "main",
    top_bar_page: null,
    side_bar_page: null,
    preferred_domain: null,
    layout: null,
    license: "cc_by_sa",
    forum_max_nest_level: 3,
    favicon_source: null,
    ios_icon_source: null,
    windows_tile_source: null,
    settings_revision: 1,
    welcome_page: "main",
    google_analytics_enabled: false,
    google_analytics_profile: null,
    show_top_toolbar: true,
    show_bottom_toolbar: true,
    promote_on_other_sites: false,
    educational: false
  },
  site_settings: {
    revision: 1,
    welcome_page: "main",
    google_analytics: { enabled: false, profile: null },
    toolbars: { top: true, bottom: true, promote: false },
    membership: {
      application_enabled: false,
      password_enabled: false,
      password_configured: false
    },
    ban_search_enabled: false,
    forum_enabled: true,
    mailto_enabled: false,
    forum_signatures_enabled: false,
    block_cross_site_includes: false
  },
  promoted_sites: [],
  site_file_domain: "files.test",
  license_name: "CC BY-SA",
  license_url: "https://example.test/license",
  license_kind: "standard",
  license_html: null,
  user_session: hasUserSession
    ? {
        session: {
          session_token: "article-session",
          user_id: 91,
          created_at: "2024-01-01T00:00:00Z",
          expires_at: "2025-01-01T00:00:00Z",
          ip_address: "192.0.2.91",
          user_agent: "forms projection test",
          restricted: false
        },
        user: {
          user_id: 91,
          user_type: "regular",
          created_at: "2024-01-01T00:00:00Z",
          updated_at: null,
          revision: 1,
          deleted_at: null,
          name: "Article User",
          slug: "article-user",
          locales: ["en"]
        }
      }
    : null,
  page: {
    type: "found",
    data: {
      options: pageOptions(edit),
      redirect_page: null,
      compiled_body_html: "<p>body</p>",
      compiled_body_styles: [],
      compiled_top_bar_html: null,
      compiled_side_bar_html: null,
      theme: { type: "inherit" },
      wikitext: "body",
      page: {
        page_id: 23,
        created_at: "2024-01-01T00:00:00Z",
        updated_at: "2024-01-02T00:00:00Z",
        deleted_at: null,
        from_wikidot: false,
        site_id: 17,
        latest_revision_id: 34,
        page_category_id: 5,
        slug: "example",
        discussion_thread_id: null,
        layout: null,
        theme_kind: "inherit",
        theme_builtin_id: null,
        theme_external_url: null,
        theme_custom_css: null,
        rating_disabled: false,
        source_restricted: false,
        history_restricted: false,
        license: null,
        license_other: null
      },
      page_revision: {
        revision_id: 34,
        revision_type: "regular",
        created_at: "2024-01-02T00:00:00Z",
        updated_at: null,
        revision_number: 2,
        page_id: 23,
        site_id: 17,
        user_id: 1,
        from_wikidot: false,
        changes: [],
        wikitext_hash: [],
        compiled_body_html_hash: [],
        compiled_top_bar_html_hash: null,
        compiled_side_bar_html_hash: null,
        compiled_at: "2024-01-02T00:00:00Z",
        compiled_generator: "test",
        comments: "",
        hidden: [],
        title: "Example",
        alt_title: null,
        slug: "example",
        tags: []
      },
      wikidot_snapshot: null,
      wikidot_breadcrumbs: [],
      attributions: [],
      authorship: null,
      page_reading_time: null,
      page_rating: {
        enabled: false,
        permission: "registered",
        visibility: "visible",
        rating_type: "plus"
      },
      page_discussion: { enabled: false },
      data_form: null,
      legacy_actions: [],
      rate_actions: null,
      membership_actions: [],
      meta_tags: [],
      page_lock_status:
        pageLockCanEdit === null
          ? null
          : {
              lock_present: pageLockCanEdit === false,
              can_edit: pageLockCanEdit,
              lock_type: null,
              reason: "",
              expires_at: null
            }
    }
  },
  article_page_cache_key: null,
  public_content_cache_fence: null,
  anonymous_permission_cache_fence: null
})

export const articleRequest = (path = "/example") =>
  new Request(`https://wikijump.test${path}`, {
    headers: {
      "X-Wikijump-Site-Id": "17",
      "X-Wikijump-Site-Slug": "test"
    }
  })

export const articleCookies = (hasUserSession: boolean) =>
  ({
    get: () => (hasUserSession ? "article-session" : undefined)
  }) as unknown as Cookies
