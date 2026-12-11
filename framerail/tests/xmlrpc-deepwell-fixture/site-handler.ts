import type { IncomingMessage, ServerResponse } from "node:http"
import type { FixtureRpcRequest } from "./context.ts"
import { fixtureState, hasExactKeys, isFixtureSiteId } from "./context.ts"
import { sendRpcError } from "./response.ts"

export const handleSiteRpc = ({
  rpcRequest,
  request,
  response
}: {
  rpcRequest: FixtureRpcRequest
  request?: IncomingMessage
  response?: ServerResponse
}) => {
  let result

  if (
    rpcRequest.method === "preload_view" &&
    (hasExactKeys(rpcRequest.params, ["site_id", "locales"]) ||
      hasExactKeys(rpcRequest.params, ["site_id", "locales", "session_token"])) &&
    isFixtureSiteId(rpcRequest.params?.site_id) &&
    Array.isArray(rpcRequest.params.locales) &&
    (rpcRequest.params.session_token === null ||
      rpcRequest.params.session_token === undefined ||
      [
        "fixture-session-token",
        "fixture-platform-session-token",
        "fixture-authenticated-session-token",
        "fixture-other-session-token",
        "fixture-owner-session-token",
        "fixture-contact-target-session-token",
        "fixture-contact-alpha-session-token",
        "fixture-contact-beta-session-token"
      ].includes(rpcRequest.params.session_token))
  ) {
    const contactSession =
      rpcRequest.params.session_token === "fixture-contact-target-session-token"
        ? {
            user_id: 987658,
            session_id: 987658,
            name: "Profile Action Probe",
            slug: "profile-action-probe"
          }
        : rpcRequest.params.session_token === "fixture-contact-alpha-session-token"
          ? {
              user_id: 987660,
              session_id: 987660,
              name: "Contact Pair Alpha",
              slug: "contact-pair-alpha"
            }
          : rpcRequest.params.session_token === "fixture-contact-beta-session-token"
            ? {
                user_id: 987661,
                session_id: 987661,
                name: "Contact Pair Beta",
                slug: "contact-pair-beta"
              }
            : null

    result = {
      site: {
        site_id: rpcRequest.params.site_id,
        created_at: "2026-01-01T00:00:00Z",
        updated_at: null,
        deleted_at: null,
        from_wikidot: false,
        slug: rpcRequest.params.site_id === 6000006 ? "www" : "scp-wiki",
        name: rpcRequest.params.site_id === 6000006 ? "Wikijump" : "SCP Foundation",
        tagline:
          rpcRequest.params.site_id === 6000006
            ? "Fighting Ozone Pollution"
            : "Secure, Contain, Protect",
        description: "Fixture site",
        locale: "en",
        default_page: "main",
        top_bar_page: null,
        side_bar_page: null,
        preferred_domain: null,
        layout: rpcRequest.params.site_id === 6000006 ? "wikijump" : "wikidot",
        license: "cc-by-sa-3.0",
        forum_max_nest_level: 0,
        favicon_source: null,
        ios_icon_source: null,
        windows_tile_source: null,
        settings_revision: 4,
        welcome_page: "main",
        google_analytics_enabled: false,
        google_analytics_profile: null,
        show_top_toolbar: false,
        show_bottom_toolbar: false
      },
      site_settings: {
        revision: 4,
        welcome_page: "main",
        membership: {
          application_enabled: false,
          password_enabled: false
        },
        google_analytics: { enabled: false, profile: null },
        toolbars: { top: false, bottom: false, promote: true }
      },
      promoted_sites: [],
      site_file_domain: "scp-wiki.wjfiles.localhost",
      license_name: "CC BY-SA 3.0",
      license_url: "https://creativecommons.org/licenses/by-sa/3.0/",
      license_kind: "standard",
      license_html: null,
      user_session:
        rpcRequest.params.session_token === "fixture-owner-session-token"
          ? {
              session_id: 6000009,
              user: {
                user_id: 123,
                user_type: "regular",
                name: "Fixture Page Owner",
                slug: "fixture-page-owner",
                revision: 2,
                locales: ["en"]
              }
            }
          : rpcRequest.params.session_token === "fixture-other-session-token"
            ? {
                session_id: 6000011,
                user: {
                  ...fixtureState.otherAuthenticatedUser,
                  locales: [...fixtureState.otherAuthenticatedUser.locales]
                }
              }
            : rpcRequest.params.session_token === "fixture-authenticated-session-token"
              ? {
                  session_id: 6000008,
                  user: {
                    user_id: 6000008,
                    user_type: "regular",
                    name: "Fixture Member",
                    slug: "fixture-member",
                    revision: fixtureState.authenticatedUser.revision,
                    email_verified_at: fixtureState.authenticatedUser.email_verified_at,
                    forum_signature: fixtureState.authenticatedUser.forum_signature,
                    locales: [...fixtureState.authenticatedUser.locales],
                    color_scheme: fixtureState.authenticatedUser.color_scheme,
                    font_preference: fixtureState.authenticatedUser.font_preference,
                    no_redirect: fixtureState.authenticatedUser.no_redirect,
                    desktop_notifications_enabled:
                      fixtureState.authenticatedUser.desktop_notifications_enabled
                  }
                }
              : contactSession
                ? {
                    session_id: contactSession.session_id,
                    user: {
                      user_id: contactSession.user_id,
                      user_type: "regular",
                      name: contactSession.name,
                      slug: contactSession.slug,
                      revision: 1,
                      email_verified_at: "2026-01-01T00:00:00Z",
                      forum_signature: null,
                      locales: ["en"]
                    }
                  }
                : null
    }
  } else if (
    rpcRequest.method === "admin_view" &&
    hasExactKeys(rpcRequest.params, ["site_id", "locales", "session_token"]) &&
    rpcRequest.params?.site_id === 6000005 &&
    Array.isArray(rpcRequest.params.locales) &&
    ["fixture-session-token", "fixture-platform-session-token"].includes(
      rpcRequest.params.session_token
    )
  ) {
    result = {
      type: "site_found",
      data: {
        is_master_admin: true,
        is_platform_staff:
          rpcRequest.params.session_token === "fixture-platform-session-token",
        categories: [
          {
            category_id: 100,
            created_at: "2026-01-01T00:00:00Z",
            updated_at: null,
            site_id: 6000005,
            slug: "_default",
            layout: null,
            top_bar_page: null,
            side_bar_page: null,
            template_page_id: null,
            license: null,
            license_other: null,
            rating_enabled: null,
            rating_permission: null,
            rating_visibility: null,
            rating_type: null,
            per_page_discussion: null,
            settings_revision: 2,
            theme_kind: "built_in",
            theme_builtin_id: 1,
            theme_external_url: null,
            theme_custom_css: null,
            autonumber_enabled: false,
            autonumber_next: 1
          }
        ],
        page_templates: []
      }
    }
  } else if (
    rpcRequest.method === "admin_view" &&
    hasExactKeys(rpcRequest.params, ["site_id", "locales", "session_token"]) &&
    isFixtureSiteId(rpcRequest.params?.site_id) &&
    Array.isArray(rpcRequest.params.locales) &&
    ["fixture-session-token", "fixture-platform-session-token"].includes(
      rpcRequest.params.session_token
    )
  ) {
    result = {
      type: "site_found",
      data: {
        is_platform_staff:
          rpcRequest.params.session_token === "fixture-platform-session-token",
        categories: [
          {
            category_id: 100,
            created_at: "2026-01-01T00:00:00Z",
            updated_at: null,
            site_id: rpcRequest.params.site_id,
            slug: "_default",
            layout: null,
            top_bar_page: null,
            side_bar_page: null,
            template_page_id: null,
            license: null,
            license_other: null,
            rating_enabled: null,
            rating_permission: null,
            rating_visibility: null,
            rating_type: null,
            per_page_discussion: null,
            settings_revision: 2,
            theme_kind: "built_in",
            theme_builtin_id: 1,
            theme_external_url: null,
            theme_custom_css: null,
            autonumber_enabled: false,
            autonumber_next: 1
          }
        ],
        page_templates: []
      }
    }
  } else if (
    rpcRequest.method === "admin_view" &&
    hasExactKeys(rpcRequest.params, ["site_id", "locales", "session_token"]) &&
    isFixtureSiteId(rpcRequest.params?.site_id) &&
    Array.isArray(rpcRequest.params.locales) &&
    rpcRequest.params.session_token === "fixture-authenticated-session-token"
  ) {
    result = {
      type: "admin_permissions",
      data: { html: "Unauthorized: site manager permissions are required." }
    }
  } else if (
    rpcRequest.method === "admin_view" &&
    (hasExactKeys(rpcRequest.params, ["site_id", "locales"]) ||
      hasExactKeys(rpcRequest.params, ["site_id", "locales", "session_token"])) &&
    isFixtureSiteId(rpcRequest.params?.site_id) &&
    Array.isArray(rpcRequest.params.locales) &&
    (rpcRequest.params.session_token === null ||
      rpcRequest.params.session_token === undefined)
  ) {
    result = {
      type: "admin_permissions",
      data: { html: "Unauthorized: site manager permissions are required." }
    }
  } else if (rpcRequest.method === "filter_list") {
    const scopeSiteId = rpcRequest.params?.site_id ?? null
    let filters = fixtureState.filters.filter((filter) => filter.site_id === scopeSiteId)
    if (rpcRequest.params?.deleted === true) {
      filters = filters.filter((filter) => filter.deleted_at !== null)
    } else if (rpcRequest.params?.deleted === false) {
      filters = filters.filter((filter) => filter.deleted_at === null)
    }
    filters = [...filters].sort((a, b) => b.filter_id - a.filter_id)
    result = { filters, next_cursor: null }
  } else if (rpcRequest.method === "filter_create") {
    const filter = {
      filter_id: fixtureState.nextFilterId++,
      regex: rpcRequest.params.regex,
      description: rpcRequest.params.description,
      site_id: rpcRequest.params.site_id,
      affects_user: rpcRequest.params.affects_user,
      affects_email: rpcRequest.params.affects_email,
      affects_page: rpcRequest.params.affects_page,
      affects_file: rpcRequest.params.affects_file,
      affects_forum: rpcRequest.params.affects_forum,
      affects_message: rpcRequest.params.affects_message ?? false,
      match_kind: rpcRequest.params.match_kind ?? "regex",
      severity: rpcRequest.params.severity ?? "block",
      public_reason: rpcRequest.params.public_reason ?? null,
      created_at: "2026-01-01T00:00:00Z",
      updated_at: null,
      deleted_at: null
    }
    fixtureState.filters.push(filter)
    result = filter
  } else if (rpcRequest.method === "filter_update") {
    const filter = fixtureState.filters.find(
      (entry) => entry.filter_id === rpcRequest.params?.filter_id
    )
    if (!filter) return undefined
    Object.assign(filter, {
      regex: rpcRequest.params.regex,
      description: rpcRequest.params.description,
      affects_user: rpcRequest.params.affects_user,
      affects_email: rpcRequest.params.affects_email,
      affects_page: rpcRequest.params.affects_page,
      affects_file: rpcRequest.params.affects_file,
      affects_forum: rpcRequest.params.affects_forum,
      affects_message:
        rpcRequest.params.affects_message ?? filter.affects_message ?? false,
      match_kind: rpcRequest.params.match_kind ?? filter.match_kind ?? "regex",
      severity: rpcRequest.params.severity ?? filter.severity ?? "block",
      public_reason: rpcRequest.params.public_reason ?? filter.public_reason ?? null,
      updated_at: "2026-01-02T00:00:00Z"
    })
    result = filter
  } else if (
    rpcRequest.method === "filter_delete" ||
    rpcRequest.method === "filter_restore"
  ) {
    const filter = fixtureState.filters.find(
      (entry) => entry.filter_id === rpcRequest.params?.filter_id
    )
    if (!filter) return undefined
    filter.deleted_at =
      rpcRequest.method === "filter_delete" ? "2026-01-03T00:00:00Z" : null
    filter.updated_at = "2026-01-03T00:00:00Z"
    result = filter
  } else if (rpcRequest.method === "report_create") {
    const token = request?.headers?.["x-deepwell-session-token"]
    const actor =
      token === "fixture-authenticated-session-token"
        ? 6000008
        : token === "fixture-session-token" || token === "fixture-platform-session-token"
          ? 123
          : undefined
    if (
      actor === undefined ||
      !hasExactKeys(rpcRequest.params, [
        "object_type",
        "object_id",
        "reason",
        "body",
        "ip_address"
      ]) ||
      rpcRequest.params.object_type !== "user" ||
      rpcRequest.params.object_id === String(actor)
    ) {
      sendRpcError(response!, rpcRequest.id, 4000, "Invalid report target")
      return { responded: true }
    }
    const existing = fixtureState.moderationReviewItems.find(
      (entry) =>
        entry.item_type === "report" &&
        entry.object_type === rpcRequest.params.object_type &&
        entry.object_id === rpcRequest.params.object_id &&
        entry.reporter_user_id === actor &&
        entry.status === "open"
    )
    if (existing) {
      result = { report_id: existing.review_item_id, created: false }
    } else {
      const now = "2026-01-05T00:00:00Z"
      const item = {
        review_item_id: fixtureState.nextModerationReviewItemId++,
        created_at: now,
        updated_at: now,
        resolved_at: null,
        site_id: null,
        item_type: "report",
        object_type: rpcRequest.params.object_type,
        object_id: rpcRequest.params.object_id,
        filter_id: null,
        field: null,
        status: "open",
        resolution_outcome: null,
        resolved_by: null,
        resolution_note: null,
        dedupe_key: `fixture-report-${fixtureState.nextModerationReviewItemId}`,
        occurrence_count: 1,
        reporter_user_id: actor,
        report_reason: rpcRequest.params.reason,
        report_body: rpcRequest.params.body,
        resolution_note_visibility: "reviewer_only"
      }
      fixtureState.moderationReviewItems.push(item)
      result = { report_id: item.review_item_id, created: true }
    }
  } else if (rpcRequest.method === "report_user_flag_get") {
    const token = request?.headers?.["x-deepwell-session-token"]
    const actor =
      token === "fixture-authenticated-session-token"
        ? 6000008
        : token === "fixture-session-token" || token === "fixture-platform-session-token"
          ? 123
          : undefined
    if (actor === undefined) {
      sendRpcError(response!, rpcRequest.id, 4001, "not authenticated")
      return { responded: true }
    }
    result = {
      flagged: fixtureState.moderationReviewItems.some(
        (entry) =>
          entry.item_type === "report" &&
          entry.object_type === "user" &&
          entry.object_id === String(rpcRequest.params?.target_user_id) &&
          entry.reporter_user_id === actor &&
          entry.status === "open"
      )
    }
  } else if (rpcRequest.method === "report_user_flag_retract") {
    const token = request?.headers?.["x-deepwell-session-token"]
    const actor =
      token === "fixture-authenticated-session-token"
        ? 6000008
        : token === "fixture-session-token" || token === "fixture-platform-session-token"
          ? 123
          : undefined
    if (actor === undefined) {
      sendRpcError(response!, rpcRequest.id, 4001, "not authenticated")
      return { responded: true }
    }
    const item = fixtureState.moderationReviewItems.find(
      (entry) =>
        entry.item_type === "report" &&
        entry.object_type === "user" &&
        entry.object_id === String(rpcRequest.params?.target_user_id) &&
        entry.reporter_user_id === actor &&
        entry.status === "open"
    )
    if (item) {
      item.status = "resolved"
      item.resolution_outcome = "reporter_retracted"
      item.resolved_by = actor
      item.resolved_at = "2026-01-05T00:00:30Z"
      item.updated_at = "2026-01-05T00:00:30Z"
    }
    result = { retracted: item !== undefined }
  } else if (
    rpcRequest.method === "forum_structure_get" &&
    rpcRequest.params?.site_id === 6000005
  ) {
    result = []
  } else if (rpcRequest.method === "moderation_review_list") {
    let items = fixtureState.moderationReviewItems.filter(
      (item) =>
        (rpcRequest.params?.site_id ?? null) === null ||
        item.site_id === rpcRequest.params.site_id
    )
    if (rpcRequest.params?.status) {
      items = items.filter((item) => item.status === rpcRequest.params.status)
    }
    const omitDedupeKey = <T extends { dedupe_key?: unknown }>(entry: T) => {
      const copy = { ...entry }
      delete copy.dedupe_key
      return copy
    }
    result = {
      items: items.map(omitDedupeKey),
      next_cursor: null
    }
  } else if (rpcRequest.method === "moderation_review_get") {
    const item = fixtureState.moderationReviewItems.find(
      (entry) => entry.review_item_id === rpcRequest.params?.review_item_id
    )
    if (!item) return undefined
    const projected = { ...item }
    delete (projected as { dedupe_key?: unknown }).dedupe_key
    result = {
      item: projected,
      incidences: fixtureState.moderationReviewIncidences.filter(
        (incidence) => incidence.review_item_id === item.review_item_id
      )
    }
  } else if (rpcRequest.method === "moderation_review_resolve") {
    const item = fixtureState.moderationReviewItems.find(
      (entry) => entry.review_item_id === rpcRequest.params?.review_item_id
    )
    if (!item) return undefined
    item.status = "resolved"
    item.resolution_outcome = rpcRequest.params.outcome
    item.resolution_note = rpcRequest.params.resolution_note
    item.resolved_at = "2026-01-05T00:01:00Z"
    item.updated_at = "2026-01-05T00:01:00Z"
    item.resolved_by = 123
    const projected = { ...item }
    delete (projected as { dedupe_key?: unknown }).dedupe_key
    result = projected
  } else if (
    rpcRequest.method === "site_domain" &&
    Array.isArray(rpcRequest.params) &&
    rpcRequest.params[0] === 6000005
  ) {
    result = "scp-wiki.wikijump.localhost"
  } else if (
    rpcRequest.method === "custom_domain_list" &&
    hasExactKeys(rpcRequest.params, ["site_id"]) &&
    rpcRequest.params.site_id === 6000005
  ) {
    result = []
  } else if (
    rpcRequest.method === "list_site_roles" &&
    hasExactKeys(rpcRequest.params, ["site_id"]) &&
    rpcRequest.params.site_id === 6000005
  ) {
    result = fixtureState.memberManagement.roles
  } else if (
    rpcRequest.method === "get_decorated_role_permissions" &&
    rpcRequest.params?.site_id === 6000005
  ) {
    result = []
  } else if (rpcRequest.method === "platform_settings_get") {
    result = {
      settings: {
        allow_registration_config: true,
        allow_registration_override: null,
        effective_allow_registration: true,
        registration_mode: "open",
        active_passcode_count: 0,
        registration_challenge_required_override: null,
        effective_registration_challenge_required: false
      },
      passcodes: []
    }
  } else if (
    rpcRequest.method === "audit_log_list" &&
    typeof rpcRequest.params?.query === "object" &&
    rpcRequest.params.query !== null
  ) {
    const query = rpcRequest.params.query
    let events = fixtureState.audit.events.filter(
      (event) => query.scope !== "site" || event.site_id === query.site_id
    )
    if (typeof query.event_type === "string" && query.event_type !== "") {
      events = events.filter((event) => event.event_type === query.event_type)
    }
    if (typeof query.event_type_prefix === "string" && query.event_type_prefix !== "") {
      events = events.filter((event) =>
        event.event_type.startsWith(query.event_type_prefix)
      )
    }
    if (typeof query.cursor === "number") {
      events = events.filter((event) => event.event_id < query.cursor)
    }
    events = events.sort((left, right) => right.event_id - left.event_id)
    if (
      request?.headers?.["x-deepwell-session-token"] === "fixture-platform-session-token"
    ) {
      events = events.map((event) => ({
        ...event,
        ip_address: "192.0.2.123",
        redacted_fields: event.redacted_fields.filter(
          (field: string) => field !== "ip_address"
        )
      }))
    }
    const limit = typeof query.limit === "number" ? query.limit : 50
    const page = events.slice(0, limit)
    result = {
      events: page,
      next_cursor: events.length > limit ? page[page.length - 1]?.event_id : null
    }
  } else if (
    rpcRequest.method === "audit_monitor_create" &&
    typeof rpcRequest.params?.name === "string" &&
    typeof rpcRequest.params?.query === "object"
  ) {
    const monitor = {
      monitor_id: fixtureState.audit.nextMonitorId++,
      site_id: rpcRequest.params.query.site_id ?? null,
      name: rpcRequest.params.name,
      query: rpcRequest.params.query,
      created_by: 123,
      created_at: "2026-01-04T00:03:00Z",
      updated_at: "2026-01-04T00:03:00Z"
    }
    fixtureState.audit.monitors.push(monitor)
    fixtureState.audit.events.unshift({
      event_id: 1000 + monitor.monitor_id,
      event_type: "audit_monitor.create",
      created_at: "2026-01-04T00:03:00Z",
      site_id: monitor.site_id,
      page_id: null,
      actor_user_id: 123,
      subject_user_id: null,
      ip_address: null,
      metadata: { monitor_id: monitor.monitor_id, name: monitor.name },
      metadata_redacted: false,
      redacted_fields: ["ip_address"]
    })
    result = monitor
  } else if (
    rpcRequest.method === "audit_monitor_list" &&
    rpcRequest.params?.scope === "site"
  ) {
    result = fixtureState.audit.monitors
      .filter((monitor) => monitor.deleted_at === undefined)
      .filter((monitor) => monitor.site_id === rpcRequest.params.site_id)
      .sort((left, right) => right.monitor_id - left.monitor_id)
  } else if (
    rpcRequest.method === "audit_monitor_delete" &&
    typeof rpcRequest.params?.monitor_id === "number"
  ) {
    const monitor = fixtureState.audit.monitors.find(
      (entry) => entry.monitor_id === rpcRequest.params.monitor_id
    )
    if (!monitor) return undefined
    monitor.deleted_at = "2026-01-04T00:04:00Z"
    fixtureState.audit.events.unshift({
      event_id: 2000 + monitor.monitor_id,
      event_type: "audit_monitor.delete",
      created_at: "2026-01-04T00:04:00Z",
      site_id: monitor.site_id,
      page_id: null,
      actor_user_id: 123,
      subject_user_id: null,
      ip_address: null,
      metadata: { monitor_id: monitor.monitor_id, name: monitor.name },
      metadata_redacted: false,
      redacted_fields: ["ip_address"]
    })
    result = monitor
  } else if (
    rpcRequest.method === "site_ban_get" &&
    hasExactKeys(rpcRequest.params, ["site_id", "user_id"]) &&
    rpcRequest.params.site_id === 6000005
  ) {
    result =
      fixtureState.siteBans.rows.find(
        (ban) => ban.from_id === rpcRequest.params.user_id && ban.deleted_at === null
      ) ?? null
  } else if (
    rpcRequest.method === "site_ban_set" &&
    rpcRequest.params?.site_id === 6000005
  ) {
    fixtureState.siteBans.requests.push({ headers: {}, params: rpcRequest.params })
    const userId = rpcRequest.params.user_id
    const existing = fixtureState.siteBans.rows.find(
      (ban) => ban.from_id === userId && ban.deleted_at === null
    )
    if (existing) {
      existing.overwritten_at = "2026-01-04T00:00:00Z"
    }
    fixtureState.siteBans.rows.push({
      relation_id: fixtureState.siteBans.nextRelationId++,
      relation_type: "site-ban",
      dest_type: "site",
      dest_id: 6000005,
      from_type: "user",
      from_id: userId,
      metadata: rpcRequest.params.metadata,
      created_by: rpcRequest.params.created_by,
      created_at: "2026-01-04T00:00:00Z",
      overwritten_by: null,
      overwritten_at: null,
      deleted_by: null,
      deleted_at: null
    })
    result = null
  } else if (
    rpcRequest.method === "site_ban_set_batch" &&
    rpcRequest.params?.site_id === 6000005 &&
    Array.isArray(rpcRequest.params.user_ids)
  ) {
    fixtureState.siteBans.requests.push({ headers: {}, params: rpcRequest.params })
    const fixtureUserIds = new Set([123, 6000008, 6000009, 6000010, 6000101, 6000102])
    const results = rpcRequest.params.user_ids.map((userId: number) => {
      if (userId === 0) return { user_id: userId, outcome: "invalid" }
      if (!fixtureUserIds.has(userId)) return { user_id: userId, outcome: "not_found" }
      const existing = fixtureState.siteBans.rows.find(
        (ban) => ban.from_id === userId && ban.deleted_at === null
      )
      if (existing) return { user_id: userId, outcome: "already_banned" }
      fixtureState.siteBans.rows.push({
        relation_id: fixtureState.siteBans.nextRelationId++,
        relation_type: "site-ban",
        dest_type: "site",
        dest_id: 6000005,
        from_type: "user",
        from_id: userId,
        metadata: rpcRequest.params.metadata,
        created_by: rpcRequest.params.created_by,
        created_at: "2026-01-04T00:00:00Z",
        overwritten_by: null,
        overwritten_at: null,
        deleted_by: null,
        deleted_at: null
      })
      return { user_id: userId, outcome: "banned" }
    })
    result = { site_id: 6000005, results }
  } else if (
    rpcRequest.method === "site_ban_remove" &&
    rpcRequest.params?.site_id === 6000005
  ) {
    fixtureState.siteBans.requests.push({ headers: {}, params: rpcRequest.params })
    const ban = fixtureState.siteBans.rows.find(
      (entry) => entry.from_id === rpcRequest.params.user_id && entry.deleted_at === null
    )
    if (!ban) return undefined
    ban.deleted_by = rpcRequest.params.removed_by
    ban.deleted_at = "2026-01-04T00:01:00Z"
    result = ban
  } else if (
    rpcRequest.method === "member_list" &&
    hasExactKeys(rpcRequest.params, [
      "site_id",
      "user_id",
      "search",
      "offset",
      "limit"
    ]) &&
    rpcRequest.params.site_id === 6000005
  ) {
    const search =
      typeof rpcRequest.params.search === "string"
        ? rpcRequest.params.search.trim().toLowerCase()
        : ""
    const numericSearch = /^-?\d+$/.test(search) ? Number(search) : null
    const allMembers = fixtureState.memberManagement.members
      .filter(
        (member) =>
          rpcRequest.params.user_id === null ||
          member.user_id === rpcRequest.params.user_id
      )
      .filter((member) => {
        if (!search) return true
        const slug = member.user_slug?.toLowerCase() ?? ""
        const name = member.user_name?.toLowerCase() ?? ""
        return (
          member.user_id === numericSearch ||
          slug === search ||
          slug.startsWith(search) ||
          name.includes(search)
        )
      })
    result = {
      members: allMembers.slice(
        rpcRequest.params.offset,
        rpcRequest.params.offset + rpcRequest.params.limit
      ),
      total: allMembers.length,
      offset: rpcRequest.params.offset,
      limit: rpcRequest.params.limit
    }
  } else if (
    rpcRequest.method === "user_role_grant" &&
    rpcRequest.params?.site_id === 6000005
  ) {
    fixtureState.memberManagement.requests.push({
      headers: {},
      params: rpcRequest.params
    })
    const role = fixtureState.memberManagement.roles.find(
      (entry) => entry.role_id === rpcRequest.params.role_id
    )
    const member = fixtureState.memberManagement.members.find(
      (entry) => entry.user_id === rpcRequest.params.user_id
    )
    if (!role || !member) return undefined
    if (!member.roles.some((entry) => entry.role_id === role.role_id)) {
      member.roles.push({
        role_id: role.role_id,
        name: role.name,
        assigned_at: "2026-01-03T00:00:00Z",
        expires_at: null
      })
    }
    result = {
      user_id: member.user_id,
      role_id: role.role_id,
      site_id: 6000005,
      assigned_at: "2026-01-03T00:00:00Z",
      assigned_by: rpcRequest.params.assigning_user_id,
      expires_at: null,
      deleted_at: null
    }
  } else if (
    rpcRequest.method === "user_role_revoke" &&
    rpcRequest.params?.site_id === 6000005
  ) {
    fixtureState.memberManagement.requests.push({
      headers: {},
      params: rpcRequest.params
    })
    const member = fixtureState.memberManagement.members.find(
      (entry) => entry.user_id === rpcRequest.params.user_id
    )
    if (!member) return undefined
    const role = member.roles.find((entry) => entry.role_id === rpcRequest.params.role_id)
    member.roles = member.roles.filter(
      (entry) => entry.role_id !== rpcRequest.params.role_id
    )
    result = role
      ? {
          user_id: member.user_id,
          role_id: role.role_id,
          site_id: 6000005,
          assigned_at: role.assigned_at,
          assigned_by: 123,
          expires_at: role.expires_at,
          deleted_at: "2026-01-03T00:00:00Z"
        }
      : undefined
  } else if (
    rpcRequest.method === "member_remove" &&
    rpcRequest.params?.site_id === 6000005
  ) {
    fixtureState.memberManagement.requests.push({
      headers: {},
      params: rpcRequest.params
    })
    const member = fixtureState.memberManagement.members.find(
      (entry) => entry.user_id === rpcRequest.params.user_id
    )
    fixtureState.memberManagement.members = fixtureState.memberManagement.members.filter(
      (entry) => entry.user_id !== rpcRequest.params.user_id
    )
    result = member
      ? {
          relation_id: 9000 + member.user_id,
          relation_type: "site-member",
          dest_type: "site",
          dest_id: 6000005,
          from_type: "user",
          from_id: member.user_id,
          metadata: { accepted: member.accepted },
          created_by: 123,
          created_at: member.joined_at,
          overwritten_by: null,
          overwritten_at: null,
          deleted_by: rpcRequest.params.removed_by,
          deleted_at: "2026-01-03T00:00:00Z"
        }
      : undefined
  } else if (
    rpcRequest.method === "category_get_all" &&
    rpcRequest.params?.site === "scp-wiki"
  ) {
    result = [{ slug: "_default" }, { slug: "nav" }]
  } else if (
    rpcRequest.method === "membership_application_list" &&
    hasExactKeys(rpcRequest.params, ["site_id"]) &&
    isFixtureSiteId(rpcRequest.params.site_id)
  ) {
    result = []
  } else if (
    rpcRequest.method === "site_create" &&
    hasExactKeys(rpcRequest.params, [
      "slug",
      "name",
      "tagline",
      "description",
      "default_page",
      "layout",
      "license",
      "locale",
      "ip_address"
    ]) &&
    typeof rpcRequest.params.slug === "string" &&
    typeof rpcRequest.params.name === "string" &&
    typeof rpcRequest.params.tagline === "string" &&
    typeof rpcRequest.params.description === "string" &&
    typeof rpcRequest.params.locale === "string" &&
    typeof rpcRequest.params.ip_address === "string"
  ) {
    fixtureState.siteCreateRequests.push({
      slug: rpcRequest.params.slug,
      name: rpcRequest.params.name,
      tagline: rpcRequest.params.tagline,
      description: rpcRequest.params.description,
      default_page: rpcRequest.params.default_page,
      layout: rpcRequest.params.layout,
      license: rpcRequest.params.license,
      locale: rpcRequest.params.locale,
      ip_address: rpcRequest.params.ip_address
    })
    fixtureState.lastCreatedSiteSlug = rpcRequest.params.slug
    result = {
      site_id: 6000099,
      site_user_id: 6000100,
      slug: rpcRequest.params.slug
    }
  } else if (
    rpcRequest.method === "site_domain" &&
    Array.isArray(rpcRequest.params) &&
    rpcRequest.params[0] === 6000099
  ) {
    result = `${fixtureState.lastCreatedSiteSlug ?? "newsite-journey"}.localhost`
  } else if (
    rpcRequest.method === "site_get" &&
    hasExactKeys(rpcRequest.params, ["site"]) &&
    ["scp-wiki", "www", "missing-site"].includes(rpcRequest.params.site)
  ) {
    fixtureState.pageReadRequests.siteGet.push(rpcRequest.params)
    result =
      rpcRequest.params.site === "scp-wiki"
        ? { site_id: 6000005 }
        : rpcRequest.params.site === "www"
          ? { site_id: 6000006 }
          : null
  } else if (
    rpcRequest.method === "translate" &&
    hasExactKeys(rpcRequest.params, [
      "locales",
      "messages",
      "strip_message_keys",
      "allow_missing"
    ]) &&
    Array.isArray(rpcRequest.params.locales) &&
    typeof rpcRequest.params.messages === "object" &&
    rpcRequest.params.messages !== null &&
    Array.isArray(rpcRequest.params.strip_message_keys)
  ) {
    const isJapanese = rpcRequest.params.locales.some((locale: string) =>
      `${locale}`.toLowerCase().startsWith("ja")
    )
    const authLabels: Record<string, string> = isJapanese
      ? {
          "error-api.GENERIC": "Something went wrong with your request.",
          "error-form.password-mismatch": "パスワードが一致しません。",
          "error-form.password-too-short": "パスワードは15文字以上で入力してください。",
          "register.legal-notice": "アカウントを作成すると、",
          "register.legal-terms": "利用規約",
          "register.legal-conjunction": "および",
          "register.legal-privacy": "プライバシーポリシー",
          "register.legal-suffix": "に同意したものとみなされます。",
          settings: "設定",
          "user-display-preferences.color-scheme": "配色",
          "user-display-preferences.color-scheme-system": "システムに従う",
          "user-display-preferences.color-scheme-light": "ライト",
          "user-display-preferences.color-scheme-dark": "ダーク",
          "user-display-preferences.font": "フォント",
          "user-display-preferences.font-default": "既定",
          "user-display-preferences.font-open-dyslexic": "OpenDyslexic",
          "user-display-preferences.font-open-dyslexic-note":
            "このインストールには OpenDyslexic は同梱されていません。",
          "chrome-locale-switcher.label": "表示言語",
          "chrome-locale-switcher.switch": "言語を切り替える",
          "wiki-auth-verify-email": "メールアドレスの確認",
          "password-recovery": "パスワードの復旧",
          "reset-password": "パスワードを再設定",
          "account-settings.heading": "アカウントのセキュリティ",
          "account-settings.email-verified": "メールアドレスは確認済みです。",
          "account-settings.email-not-verified": "メールアドレスは未確認です。",
          "account-settings.password-reset-note":
            "パスワードを忘れた場合は、パスワード再設定用のリンクを要求できます。",
          "account-settings.contacts-note": "連絡先と連絡先リクエストを管理します。",
          contacts: "連絡先",
          "contacts.list": "連絡先",
          "contacts.list-empty": "連絡先はまだありません。",
          "contacts.incoming": "受信リクエスト",
          "contacts.incoming-empty": "受信した連絡先リクエストはありません。",
          "contacts.outgoing": "送信リクエスト",
          "contacts.outgoing-empty": "送信した連絡先リクエストはありません。",
          "contacts.accept": "承認",
          "contacts.decline": "拒否",
          "contacts.cancel": "リクエストを取り消す",
          "contacts.remove": "削除",
          "contacts.add": "連絡先に追加",
          "contacts.request-sent": "連絡先リクエストを送信しました",
          "contacts.request-received": "連絡先リクエストを受信しました",
          "contacts.existing": "連絡先に登録済みです",
          "contacts.imported-unavailable":
            "このユーザーにはローカルアカウントがないため、連絡先を利用できません。",
          "contacts.error": "連絡先の操作を完了できませんでした。",
          "account-settings.delete-account": "アカウントの削除",
          "account-settings.delete-account-warning":
            "アカウントの削除は取り消せません。あなたのウィキは引き続き運営されます。確認リンクをアカウントのメールアドレス宛に送信します。リンクを開き、パスワードで確認してください。"
        }
      : {
          "error-api.GENERIC": "Something went wrong with your request.",
          settings: "Settings",
          "user-display-preferences.color-scheme": "Color scheme",
          "user-display-preferences.color-scheme-system": "Follow system",
          "user-display-preferences.color-scheme-light": "Light",
          "user-display-preferences.color-scheme-dark": "Dark",
          "user-display-preferences.font": "Font",
          "user-display-preferences.font-default": "Default",
          "user-display-preferences.font-open-dyslexic": "OpenDyslexic",
          "user-display-preferences.font-open-dyslexic-note":
            "OpenDyslexic is not bundled in this installation.",
          "chrome-locale-switcher.label": "Display language",
          "chrome-locale-switcher.switch": "Switch language",
          "wiki-auth-verify-email": "Verify Email",
          "password-recovery": "Password Recovery",
          "reset-password": "Reset Password",
          "account-settings.heading": "Account security",
          "account-settings.email-verified": "Your email address is verified.",
          "account-settings.email-not-verified": "Your email address is not verified.",
          "account-settings.password-reset-note":
            "Request a password reset link if you have forgotten your password.",
          "account-settings.contacts-note": "Manage your contacts and contact requests.",
          contacts: "Contacts",
          "contacts.list": "Contacts",
          "contacts.list-empty": "No contacts yet.",
          "contacts.incoming": "Incoming requests",
          "contacts.incoming-empty": "No incoming contact requests.",
          "contacts.outgoing": "Outgoing requests",
          "contacts.outgoing-empty": "No outgoing contact requests.",
          "contacts.accept": "Accept",
          "contacts.decline": "Decline",
          "contacts.cancel": "Cancel request",
          "contacts.remove": "Remove",
          "contacts.add": "Add to contacts",
          "contacts.request-sent": "Contact request sent",
          "contacts.request-received": "Contact request received",
          "contacts.existing": "In your contacts",
          "contacts.imported-unavailable":
            "Contacts are unavailable because this user does not have a local account.",
          "contacts.error": "The contact action could not be completed.",
          "account-settings.delete-account": "Delete account",
          "account-settings.delete-account-warning":
            "Deleting your account is permanent. Your wikis will stay hosted. We will email a confirmation link to your account address. Follow it, then confirm with your password.",
          specifier: "Email or Username",
          password: "Password",
          "password.placeholder": "Enter password...",
          "confirm-password": "Confirm Password",
          "mfa-code": "MFA code",
          "register.legal-notice": "By creating an account you accept our ",
          "register.legal-terms": "Terms of Service",
          "register.legal-conjunction": " and ",
          "register.legal-privacy": "Privacy Policy",
          "register.legal-suffix": ".",
          "user-profile-info.remove-avatar": "Remove profile image",
          "user-profile-info.remove-avatar-pending":
            "The profile image will be removed when you save.",
          "user-profile-info.keep-avatar": "Keep profile image"
        }
    const basePageActionLabels: Record<string, string> = isJapanese
      ? {
          delete: "削除",
          edit: "編集",
          files: "ファイル",
          history: "履歴",
          layout: "レイアウト",
          options: "オプション",
          parents: "親ページ",
          vote: "評価",
          "forum-post-permalink-copied":
            "フォーラム投稿のリンクをクリップボードにコピーしました。"
        }
      : {
          delete: "Delete",
          edit: "Edit",
          files: "Files",
          history: "History",
          layout: "Layout",
          options: "Options",
          parents: "Parents",
          vote: "Vote",
          "forum-post-permalink-copied": "Copied post link to clipboard."
        }
    const pageActionLabels: Record<string, string> = isJapanese
      ? {
          "wiki-page-view-source": "ページソース",
          "wiki-page-action-append": "追加",
          "wiki-page-action-edit-sections": "セクションを編集",
          "wiki-page-action-edit-meta": "メタを編集",
          "wiki-page-action-watchers": "ウォッチャー",
          "wiki-page-action-backlinks": "バックリンク",
          "wiki-page-action-lock": "ページロック",
          "wiki-page-action-rename-move": "リネーム"
        }
      : {
          "wiki-page-view-source": "View Source",
          "wiki-page-action-append": "Append",
          "wiki-page-action-edit-sections": "Edit Sections",
          "wiki-page-action-edit-meta": "Edit Meta",
          "wiki-page-action-watchers": "Watchers",
          "wiki-page-action-backlinks": "Backlinks",
          "wiki-page-action-lock": "Lock Page",
          "wiki-page-action-rename-move": "Move"
        }
    const pageLabels: Record<string, string> = isJapanese
      ? {
          "wiki-page-layout": "ページレイアウト",
          "wiki-page-source": "ページソース",
          "wiki-page-meta-tag-name": "メタタグ名",
          "wiki-page-meta-tag-content": "メタタグの内容",
          "wiki-page-children": "子ページ",
          "wiki-page-children.no-children": "このページに子ページはありません。"
        }
      : {
          "wiki-page-layout": "Page layout",
          "wiki-page-source": "Page source",
          "wiki-page-meta-tag-name": "Meta tag name",
          "wiki-page-meta-tag-content": "Meta tag content",
          "wiki-page-children": "Page children",
          "wiki-page-children.no-children": "No children for this page."
        }
    const voteLabels: Record<string, string> = isJapanese
      ? {
          "wiki-page-vote": "ページの評価",
          "wiki-page-vote.description": "このページの内容を評価してみましょう。",
          "wiki-page-vote.set": "投票する",
          "wiki-page-vote.remove": "投票を取り消す",
          "wiki-page-vote.list": "投票者一覧",
          "wiki-page-vote.score": "評価",
          "wiki-page-vote.like": "好き",
          "wiki-page-vote.dislike": "好きじゃない",
          "wiki-page-vote.cancel": "投票を取り消す",
          "wiki-page-vote.who-rated": "誰がこのページに評価したかを閲覧",
          "wiki-page-vote.user": "ユーザー"
        }
      : {
          "wiki-page-vote": "Page rating",
          "wiki-page-vote.description": "Simply rate contents of this page.",
          "wiki-page-vote.set": "Cast vote",
          "wiki-page-vote.remove": "Cancel vote",
          "wiki-page-vote.list": "List votes",
          "wiki-page-vote.score": "Rating",
          "wiki-page-vote.like": "I like it",
          "wiki-page-vote.dislike": "I don't like it",
          "wiki-page-vote.cancel": "Cancel my vote",
          "wiki-page-vote.who-rated": "Look who rated this page",
          "wiki-page-vote.user": "User"
        }
    const auditLabels: Record<string, string> = {
      "admin-audit.heading": "Audit log",
      "admin-audit.empty": "No audit events match this query.",
      "admin-audit.event": "Event",
      "admin-audit.time": "Time",
      "admin-audit.actor": "Actor",
      "admin-audit.subject": "Subject",
      "admin-audit.site": "Site",
      "admin-audit.page": "Page",
      "admin-audit.ip-address": "IP address",
      "admin-audit.metadata": "Metadata",
      "admin-audit.redacted": "Redacted",
      "admin-audit.filter-event-type": "Event type or prefix",
      "admin-audit.apply-filter": "Apply filter",
      "admin-audit.clear-filter": "Clear filter",
      "admin-audit.next": "Next",
      "admin-audit.monitors-heading": "Saved audit monitors",
      "admin-audit.monitor-name": "Monitor name",
      "admin-audit.monitor-event-type": "Exact event type (optional)",
      "admin-audit.monitor-event-prefix": "Event type prefix (optional)",
      "admin-audit.monitor-save": "Save monitor",
      "admin-audit.monitor-delete": "Delete",
      "admin-audit.monitor-apply": "Apply",
      "admin-audit.monitors-empty": "No audit monitors are saved."
    }
    const adminMemberLabels: Record<string, string> = {
      "admin-members.heading": "Members",
      "admin-members.empty": "This site has no members.",
      "admin-members.user": "User",
      "admin-members.joined": "Joined",
      "admin-members.join-state": "Join state",
      "admin-members.roles": "Roles",
      "admin-members.staff-designation": "designation only",
      "admin-members.actions": "Actions",
      "admin-members.join-state-created-site": "Created the site",
      "admin-members.join-state-self-joined": "Self-joined",
      "admin-members.join-state-password": "Joined by password",
      "admin-members.join-state-accepted": "Accepted application",
      "admin-members.join-state-invitation": "Accepted invitation",
      "admin-members.join-state-imported": "Imported membership",
      "admin-members.save-roles": "Save roles",
      "admin-members.remove-member": "Remove member",
      "admin-members.remove-reason": "Removal reason",
      "admin-members.no-assignable-roles": "No assignable roles are configured.",
      "admin-members.role-expires": "expires",
      "admin-members.showing": "Showing",
      "admin-members.previous": "Previous",
      "admin-members.next": "Next",
      "admin-members.deleted-user": "Deleted user",
      "admin-members.search-label": "Search members",
      "admin-members.search-help":
        "Match a user ID exactly, a user slug exactly or by prefix, or text in a display name.",
      "admin-members.search-submit": "Search",
      "admin-members.search-clear": "Clear",
      "admin-members.empty-search": "No members match this search.",
      "admin-blocks.batch-heading": "Batch blocks",
      "admin-blocks.batch-description":
        "Block multiple users from this site in one operation. The result for each user is shown below.",
      "admin-blocks.user-ids": "User IDs",
      "admin-blocks.user-ids-help":
        "Enter up to 100 unique user IDs, one per line or separated by spaces or commas.",
      "admin-blocks.reason": "Reason",
      "admin-blocks.expires": "Expires on (optional)",
      "admin-blocks.submit": "Block users",
      "admin-blocks.results-heading": "Batch results",
      "admin-blocks.user": "User",
      "admin-blocks.outcome": "Outcome",
      "admin-blocks.outcome-banned": "Blocked",
      "admin-blocks.outcome-already-banned": "Already blocked",
      "admin-blocks.outcome-not-found": "User not found",
      "admin-blocks.outcome-not-permitted": "Not permitted",
      "admin-blocks.outcome-invalid": "Invalid user ID",
      "admin-filters.heading": "Content filters",
      "admin-filters.description": "Manage content-filter rules for this site.",
      "admin-filters.scope-site": "Site rules",
      "admin-filters.scope-platform": "Platform rules",
      "admin-filters.create": "Create filter",
      "admin-filters.regex": "Regular expression",
      "admin-filters.description-label": "Description",
      "admin-filters.types": "Applies to",
      "admin-filters.case-sensitive": "Case-sensitive",
      "admin-filters.actions": "Actions",
      "admin-filters.update": "Update",
      "admin-filters.delete": "Delete",
      "admin-filters.restore": "Restore",
      "admin-filters.active": "Active",
      "admin-filters.deleted": "Deleted",
      "admin-filters.empty": "No filters",
      "admin-filters.id": "ID",
      "admin-filters.user": "Users",
      "admin-filters.email": "Email addresses",
      "admin-filters.page": "Pages",
      "admin-filters.file": "File names",
      "admin-filters.forum": "Forum content",
      "admin-filters.message": "Direct messages",
      "admin-filters.match-kind": "Match kind",
      "admin-filters.match-kind-regex": "Regular expression",
      "admin-filters.match-kind-substring": "Literal text",
      "admin-filters.severity": "Severity",
      "admin-filters.severity-block": "Block",
      "admin-filters.severity-flag": "Flag for review",
      "admin-filters.public-reason": "Public reason",
      "admin-slug-rules.heading": "Slug rules",
      "admin-slug-rules.description":
        "Restrict which page slugs can be created on this site.",
      "admin-slug-rules.pattern": "Pattern",
      "admin-slug-rules.kind": "Kind",
      "admin-slug-rules.kind-blacklist": "Blacklist",
      "admin-slug-rules.kind-whitelist": "Whitelist",
      "admin-slug-rules.note": "Note",
      "admin-slug-rules.create": "Add rule",
      "admin-slug-rules.delete": "Delete",
      "admin-slug-rules.empty": "No slug rules",
      "admin-slug-rules.id": "ID",
      "admin-slug-rules.actions": "Actions",
      "admin-review.heading": "Moderation review",
      "admin-review.description": "Review content held for moderator attention.",
      "admin-review.empty": "No open review items.",
      "admin-review.item": "Review item",
      "admin-review.type": "Type",
      "admin-review.reporter": "Reporter",
      "admin-review.reason": "Reason",
      "admin-review.report-body": "Report body",
      "admin-review.object": "Object",
      "admin-review.field": "Field",
      "admin-review.submitted-value": "Submitted content",
      "admin-review.occurrences": "Occurrences",
      "admin-review.public-reason": "Public reason",
      "admin-review.outcome": "Outcome",
      "admin-review.outcome-action-taken": "Action taken",
      "admin-review.outcome-no-action": "No action needed",
      "admin-review.outcome-invalid-spam": "Invalid or spam",
      "admin-review.note": "Resolution note",
      "admin-review.resolve": "Resolve"
    }
    const labels = {
      ...authLabels,
      ...basePageActionLabels,
      ...pageActionLabels,
      ...adminMemberLabels,
      ...auditLabels
    }
    result = Object.fromEntries(
      Object.keys(rpcRequest.params.messages).map((key) => [
        key,
        labels[key] ?? pageLabels[key] ?? voteLabels[key] ?? key
      ])
    )
  } else {
    return undefined
  }

  return { result }
}
