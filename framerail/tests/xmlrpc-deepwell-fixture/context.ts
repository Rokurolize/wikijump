import type { IncomingMessage } from "node:http"
import type { JSONRPCParams } from "json-rpc-2.0"

import { pages } from "./data.ts"

export type RpcParams = JSONRPCParams

export type FixtureRpcRequest = {
  id?: number | string | null
  method: string
  params?: JSONRPCParams
}

export type FixtureFile = {
  content: Buffer
  file_created_at: string
  file_id: number
  file_updated_at: string | null
  mime: string
  name: string
  revision_comments: string
  revision_created_at: string
  revision_id: number
  revision_type?: string
  revision_user_id: number
  size: number
  size_with_data?: number
}

export type RecordedRpcRequest = {
  headers: Record<string, string | string[] | undefined>
  params: unknown
}

export const createAuthenticatedUser = () => ({
  user_id: 6000008,
  user_type: "regular",
  created_at: "2026-01-01T00:00:00Z",
  updated_at: null,
  revision: 2,
  deleted_at: null,
  from_wikidot: false,
  name: "Fixture Member",
  slug: "fixture-member",
  name_changes_left: 0,
  last_name_change_added_at: "2026-01-01T00:00:00Z",
  last_renamed_at: null,
  email: "fixture-member@example.test",
  email_verified_at: "2026-01-01T00:00:00Z" as string | null,
  email_validation_info: null,
  email_validation_at: null,
  password: "",
  multi_factor_secret: null,
  multi_factor_recovery_codes: null,
  locales: ["en"],
  color_scheme: "system" as "system" | "light" | "dark",
  font_preference: "default" as "default" | "open-dyslexic",
  no_redirect: false,
  desktop_notifications_enabled: false,
  avatar_s3_hash: [17, 34, 51],
  forum_signature: null,
  real_name: null,
  gender: null,
  birthday: null,
  location: null,
  biography: null,
  website: null,
  user_page: null
})

export const createOtherAuthenticatedUser = () => ({
  ...createAuthenticatedUser(),
  user_id: 6000010,
  name: "Fixture Member Other",
  slug: "fixture-member-other",
  email: "fixture-member-other@example.test"
})

export const fixtureState = {
  authenticatedUser: createAuthenticatedUser(),
  otherAuthenticatedUser: createOtherAuthenticatedUser(),
  lastPageTagsSelectRequest: null as RecordedRpcRequest | null,
  lastPageSelectParams: null as RpcParams | null,
  pageReadRequests: {
    backlinksView: [],
    watchersView: [],
    forumPostSelect: [],
    forumPostPageSummary: [],
    forumPostGet: [],
    forumPostSourceGet: [],
    pageGet: [],
    pageGetDirect: [],
    pageLifecycleIdentity: [],
    pageRevisionDiff: [],
    pageRevisionGet: [],
    pageView: [],
    pageRedirectStatus: [],
    pageViewPermission: [],
    pageSelect: [],
    parentDirectMetadata: [],
    parentRelationshipsGet: [],
    childGetAll: [],
    siteGet: [],
    voteList: [],
    pageGetScore: []
  } as Record<string, unknown[]>,
  pagePreviewRequests: [] as RecordedRpcRequest[],
  forumModuleRequests: [] as {
    headers: Record<string, string | string[] | undefined>
    params: RpcParams
  }[],
  pendingPageRevisionDiffResponse: null as
    null | ((outcome?: "success" | "failure") => void),
  propertiesFailure: null as null | {
    step: "content" | "parent" | "theme"
    code: number
  },
  articleReadRequests: {
    articleView: [],
    articleViewCacheMetadata: []
  } as Record<string, unknown[]>,
  pageWriteRequests: {
    login: [],
    pageCreate: [],
    pageEdit: [],
    pageEditLockAcquire: [],
    pageEditLockRelease: [],
    pageDraftSave: [],
    pageDraftRemove: [],
    pageRollback: [],
    pageMove: [],
    pageTheme: [],
    parentGetAll: [],
    parentUpdate: [],
    sessionGet: [],
    userGet: [],
    userEdit: [],
    voteSet: [],
    voteRemove: []
  } as Record<string, (RecordedRpcRequest | { paramKeys: string[] })[]>,
  userCreateRequests: [] as Record<string, unknown>[],
  emailVerifyIssueRequests: [] as Record<string, unknown>[],
  registrationChallengeRequired: false,
  registrationChallenges: {} as Record<
    string,
    {
      answer: string
      ipAddress: string
      consumed: boolean
      expired: boolean
    }
  >,
  registrationProofs: {} as Record<
    string,
    {
      ipAddress: string
      consumed: boolean
    }
  >,
  nextUserCreateError: null as null | { code: number; message: string },
  siteCreateRequests: [] as Record<string, unknown>[],
  filters: [
    {
      filter_id: 9101,
      regex: "fixture-blocked-title",
      description: "Fixture site filter",
      site_id: 6000005,
      affects_user: false,
      affects_email: false,
      affects_page: true,
      affects_file: false,
      affects_forum: false,
      affects_message: false,
      match_kind: "regex",
      severity: "block",
      public_reason: null,
      created_at: "2026-01-01T00:00:00Z",
      updated_at: null,
      deleted_at: null
    },
    {
      filter_id: 9201,
      regex: "platform-only-filter",
      description: "Fixture platform filter",
      site_id: null,
      affects_user: false,
      affects_email: false,
      affects_page: true,
      affects_file: false,
      affects_forum: false,
      affects_message: false,
      match_kind: "regex",
      severity: "block",
      public_reason: null,
      created_at: "2026-01-01T00:00:00Z",
      updated_at: null,
      deleted_at: null
    },
    {
      filter_id: 9301,
      regex: "fixture-flagged-term",
      description: "Fixture flag filter",
      site_id: 6000005,
      affects_user: false,
      affects_email: false,
      affects_page: true,
      affects_file: false,
      affects_forum: false,
      affects_message: false,
      match_kind: "substring",
      severity: "flag",
      public_reason: "Fixture public flag reason",
      created_at: "2026-01-01T00:00:00Z",
      updated_at: null,
      deleted_at: null
    }
  ] as Record<string, JSONRPCParams>[],
  nextFilterId: 9102,
  moderationReviewItems: [] as Record<string, JSONRPCParams>[],
  moderationReviewIncidences: [] as Record<string, JSONRPCParams>[],
  nextModerationReviewItemId: 9701,
  nextModerationReviewIncidenceId: 9801,
  filterAuditEvents: [] as Record<string, JSONRPCParams>[],
  audit: {
    nextMonitorId: 801,
    monitors: [] as JSONRPCParams[],
    events: [
      {
        event_id: 902,
        event_type: "filter.violation",
        created_at: "2026-01-04T00:02:00Z",
        site_id: 6000005,
        page_id: null,
        actor_user_id: 6000008,
        subject_user_id: null,
        ip_address: null,
        metadata: {
          filter_id: 44,
          field: "wikitext",
          filter_scope: "site:6000005",
          regex_redacted: true,
          description_redacted: true,
          submitted_value_redacted: true
        },
        metadata_redacted: true,
        redacted_fields: ["ip_address", "regex", "description", "submitted-value"]
      },
      {
        event_id: 901,
        event_type: "page.edit",
        created_at: "2026-01-04T00:01:00Z",
        site_id: 6000005,
        page_id: 3000173,
        actor_user_id: 123,
        subject_user_id: null,
        ip_address: null,
        metadata: { revision_id: 9000173 },
        metadata_redacted: false,
        redacted_fields: ["ip_address"]
      },
      {
        event_id: 900,
        event_type: "page.edit",
        created_at: "2026-01-04T00:00:00Z",
        site_id: 6000005,
        page_id: 3000001,
        actor_user_id: 6000008,
        subject_user_id: null,
        ip_address: null,
        metadata: { revision_id: 9000001 },
        metadata_redacted: false,
        redacted_fields: ["ip_address"]
      }
    ] as JSONRPCParams[]
  },
  siteBans: {
    nextRelationId: 9601,
    requests: [] as RecordedRpcRequest[],
    rows: [
      {
        relation_id: 9600,
        relation_type: "site-ban",
        dest_type: "site",
        dest_id: 6000005,
        from_type: "user",
        from_id: 6000102,
        metadata: { banned_until: null, reason: "Fixture pre-existing batch ban" },
        created_by: 123,
        created_at: "2026-01-03T00:00:00Z",
        overwritten_by: null,
        overwritten_at: null,
        deleted_by: null,
        deleted_at: null
      }
    ] as Record<string, JSONRPCParams>[]
  },
  memberManagement: {
    roles: [
      {
        role_id: 701,
        site_id: 6000005,
        name: "Moderator",
        description: "Moderates fixture members",
        from_wikidot: false,
        is_virtual: false,
        parent_role_id: null,
        revision: 1,
        created_at: "2026-01-01T00:00:00Z",
        updated_at: null,
        deleted_at: null
      },
      {
        role_id: 702,
        site_id: 6000005,
        name: "Member",
        description: "Ordinary fixture member",
        from_wikidot: false,
        is_virtual: false,
        parent_role_id: null,
        revision: 1,
        created_at: "2026-01-01T00:00:00Z",
        updated_at: null,
        deleted_at: null
      },
      {
        role_id: 703,
        site_id: 6000005,
        name: "staff",
        description: "Staff designation marker without inherent permissions",
        from_wikidot: false,
        is_virtual: false,
        parent_role_id: 702,
        revision: 1,
        created_at: "2026-01-01T00:00:00Z",
        updated_at: null,
        deleted_at: null
      }
    ],
    members: [
      {
        user_id: 123,
        user_name: "Rokurokubi",
        user_slug: "rokurokubi",
        joined_at: "2026-01-01T00:00:00Z",
        accepted: { cause: "created_site" },
        roles: []
      },
      {
        user_id: 6000008,
        user_name: "Fixture Member",
        user_slug: "fixture-member",
        joined_at: "2026-01-02T00:00:00Z",
        accepted: { cause: "self_joined" },
        roles: [
          {
            role_id: 702,
            name: "Member",
            assigned_at: "2026-01-02T00:00:00Z",
            expires_at: null
          }
        ]
      },
      {
        user_id: 6000009,
        user_name: "Search Target",
        user_slug: "search-target",
        joined_at: "2026-01-03T00:00:00Z",
        accepted: { cause: "self_joined" },
        roles: [
          {
            role_id: 702,
            name: "Member",
            assigned_at: "2026-01-03T00:00:00Z",
            expires_at: null
          }
        ]
      }
    ],
    requests: [] as RecordedRpcRequest[]
  },
  lastCreatedSiteSlug: null as string | null,
  fileRequests: {
    blobUpload: [],
    fileCreate: [],
    fileEdit: [],
    fileGet: [],
    fileRestore: [],
    pageGetFiles: []
  } as Record<string, RecordedRpcRequest[]>,
  pendingUploads: {} as Record<string, Buffer>,
  filesByPageId: {} as Record<number, Record<string, FixtureFile>>,
  deletedFilesByPageId: {} as Record<number, Record<string, FixtureFile>>,
  counters: {
    nextPageId: 4000000,
    nextRevisionId: 9100000,
    nextFileId: 5000000,
    nextPendingBlobId: 1,
    nextEditLockId: 7000000
  },
  editLocks: {} as Record<
    string,
    {
      lock_id: number
      secret: string
      user_id: number
      mode: string
      section_index: number | null
      base_revision_id: number
    }
  >,
  pageDrafts: {} as Record<
    string,
    {
      site_id: number
      user_id: number
      page_id: number | null
      slug: string
      title: string
      wikitext: string
      comments: string
    }
  >,
  ratingScores: {
    3000341: 3,
    3000342: 0
  } as Record<number, number>,
  voteValues: {} as Record<number, number>,
  contactRelations: [] as {
    relation_id: number
    relation_type: "contact" | "request"
    dest_id: number
    from_id: number
    created_at: string
  }[],
  nextContactRelationId: 8_100_000
}

export const isFixtureSiteId = (siteId: number) =>
  siteId === 6000005 || siteId === 6000006

const MIN_I64 = -(1n << 63n)
const MAX_I64 = (1n << 63n) - 1n

export const isSignedI64String = (value: string): boolean => {
  if (!/^-?\d+$/.test(value)) return false
  const parsed = BigInt(value)
  return parsed >= MIN_I64 && parsed <= MAX_I64
}

export const hasExactKeys = (value: unknown, keys: string[]) => {
  return (
    typeof value === "object" &&
    value !== null &&
    !Array.isArray(value) &&
    Object.keys(value).sort().join("\n") === keys.slice().sort().join("\n")
  )
}

export const pageById = (pageId: number) =>
  Object.values(pages).find((page) => page.page_id === pageId) ?? null

export const toFileResultWithoutData = (file: FixtureFile) => toFileResult(file, false)

export const toFileResult = (file: FixtureFile, includeData: boolean) => {
  const result: Record<string, unknown> = {
    file_id: file.file_id,
    file_created_at: file.file_created_at,
    file_updated_at: file.file_updated_at,
    revision_id: file.revision_id,
    revision_created_at: file.revision_created_at,
    revision_user_id: file.revision_user_id,
    name: file.name,
    mime: file.mime,
    size:
      includeData && file.size_with_data !== undefined ? file.size_with_data : file.size,
    revision_comments: file.revision_comments
  }
  if (file.revision_type !== undefined) result.revision_type = file.revision_type
  if (includeData) result.data = Array.from(file.content)
  return result
}

export const createFixtureFile = (
  name: string,
  content: Buffer,
  revisionComments: string,
  userId: number,
  updated: boolean
): FixtureFile => ({
  file_id: fixtureState.counters.nextFileId++,
  file_created_at: "2026-06-29T00:02:00Z",
  file_updated_at: updated ? "2026-06-29T00:03:00Z" : null,
  revision_id: fixtureState.counters.nextRevisionId++,
  revision_created_at: updated ? "2026-06-29T00:03:00Z" : "2026-06-29T00:02:00Z",
  revision_user_id: userId,
  name,
  content,
  mime: "text/plain",
  size: content.length,
  revision_comments: revisionComments
})

export const updateFixtureFile = (
  file: FixtureFile,
  content: Buffer,
  revisionComments: string,
  userId: number
) => {
  file.content = content
  file.file_updated_at = "2026-06-29T00:03:00Z"
  file.revision_id = fixtureState.counters.nextRevisionId++
  file.revision_created_at = "2026-06-29T00:03:00Z"
  file.revision_user_id = userId
  file.size = content.length
  file.revision_comments = revisionComments
}

fixtureState.filesByPageId[3000173] = {
  "xmlrpc-read-limit-at-cap.txt": {
    file_id: 5_600_000,
    file_created_at: "2026-08-13T00:00:00Z",
    file_updated_at: null,
    revision_id: 9_600_000,
    revision_created_at: "2026-08-13T00:00:00Z",
    revision_user_id: 123,
    name: "xmlrpc-read-limit-at-cap.txt",
    content: Buffer.from("at cap"),
    mime: "text/plain",
    size: 6_000_000,
    revision_comments: "synthetic read-limit boundary metadata"
  },
  "xmlrpc-read-limit-over-cap.txt": {
    file_id: 5_600_001,
    file_created_at: "2026-08-13T00:00:00Z",
    file_updated_at: null,
    revision_id: 9_600_001,
    revision_created_at: "2026-08-13T00:00:00Z",
    revision_user_id: 123,
    name: "xmlrpc-read-limit-over-cap.txt",
    content: Buffer.from("over cap"),
    mime: "text/plain",
    size: 6_000_001,
    revision_comments: "synthetic read-limit boundary metadata"
  },
  "xmlrpc-read-limit-race.txt": {
    file_id: 5_600_002,
    file_created_at: "2026-08-13T00:00:00Z",
    file_updated_at: null,
    revision_id: 9_600_002,
    revision_created_at: "2026-08-13T00:00:00Z",
    revision_user_id: 123,
    name: "xmlrpc-read-limit-race.txt",
    content: Buffer.from("changed after metadata read"),
    mime: "text/plain",
    size: 6_000_000,
    size_with_data: 6_000_001,
    revision_comments: "synthetic read-limit race metadata"
  }
}

fixtureState.filesByPageId[3000340] = {
  "theme-lab-visual-fixture_日本語長名_320px_readability_and_download_controls.txt": {
    file_id: 5_600_003,
    file_created_at: "2026-09-24T00:00:00Z",
    file_updated_at: null,
    revision_id: 9_600_003,
    revision_created_at: "2026-09-24T00:00:00Z",
    revision_user_id: 123,
    name: "theme-lab-visual-fixture_日本語長名_320px_readability_and_download_controls.txt",
    content: Buffer.from("run-owned long Japanese filename visual fixture"),
    mime: "text/plain",
    size: 49,
    revision_comments: "responsive Files pane visual regression fixture"
  }
}

fixtureState.deletedFilesByPageId[3000340] = {
  "files-restore-race-deleted-a.txt": {
    file_id: 5_600_010,
    file_created_at: "2026-10-01T00:00:00Z",
    file_updated_at: null,
    revision_id: 9_600_010,
    revision_created_at: "2026-10-01T00:00:00Z",
    revision_user_id: 123,
    name: "files-restore-race-deleted-a.txt",
    revision_type: "delete",
    content: Buffer.from("deleted fixture a"),
    mime: "text/plain",
    size: 17,
    revision_comments: "files restore race deleted fixture"
  },
  "files-restore-race-deleted-b.txt": {
    file_id: 5_600_011,
    file_created_at: "2026-10-01T00:00:00Z",
    file_updated_at: null,
    revision_id: 9_600_011,
    revision_created_at: "2026-10-01T00:00:00Z",
    revision_user_id: 123,
    name: "files-restore-race-deleted-b.txt",
    revision_type: "delete",
    content: Buffer.from("deleted fixture b"),
    mime: "text/plain",
    size: 17,
    revision_comments: "files restore race deleted fixture"
  }
}

export const requestContextHeaders = (request: IncomingMessage) => ({
  page: request.headers["x-deepwell-page"],
  sessionToken: request.headers["x-deepwell-session-token"],
  siteId: request.headers["x-deepwell-site-id"]
})

export const resetRequestGroups = (requestGroups: Record<string, unknown[]>) => {
  for (const requests of Object.values(requestGroups)) requests.length = 0
}

export type FixtureState = typeof fixtureState
