import type { Layout, Nullable } from "./common"
import type { PageRatingPermission, PageRatingType, PageRatingVisibility } from "./site"
import type { UserInfo } from "./user"

export interface PageCategoryModel {
  category_id: number
  created_at: string
  updated_at: Nullable<string>
  site_id: number
  slug: string
  layout: Nullable<Layout>
  top_bar_page: Nullable<string>
  side_bar_page: Nullable<string>
  template_page_id: Nullable<number>
  license: Nullable<string>
  license_other: Nullable<string>
  rating_enabled: Nullable<boolean>
  rating_permission: Nullable<PageRatingPermission>
  rating_visibility: Nullable<PageRatingVisibility>
  rating_type: Nullable<PageRatingType>
  rating_hide_duration_seconds?: Nullable<number>
  per_page_discussion: Nullable<boolean>
  settings_revision: number
  theme_kind: "inherit" | "built_in" | "external" | "custom"
  theme_builtin_id: Nullable<number>
  theme_external_url: Nullable<string>
  theme_custom_css: Nullable<string>
  autonumber_enabled: boolean
  autonumber_next: number
}

export interface PageModel {
  page_id: number
  created_at: string
  updated_at: Nullable<string>
  deleted_at: Nullable<string>
  from_wikidot: boolean
  site_id: number
  latest_revision_id: Nullable<number>
  page_category_id: number
  slug: string
  discussion_thread_id: Nullable<number>
  layout: Nullable<Layout>
  theme_kind: "inherit" | "built_in" | "external" | "custom"
  theme_builtin_id: Nullable<number>
  theme_external_url: Nullable<string>
  theme_custom_css: Nullable<string>
  rating_disabled: boolean
  source_restricted: boolean
  history_restricted: boolean
  license: Nullable<string>
  license_other: Nullable<string>
}

export interface PageRevisionModel {
  revision_id: number
  revision_type: PageRevisionType
  created_at: string
  updated_at: Nullable<string>
  revision_number: number
  page_id: number
  site_id: number
  user_id: number
  from_wikidot: boolean
  changes: string[]
  wikitext_hash: number[]
  compiled_body_html_hash: number[]
  compiled_top_bar_html_hash: Nullable<number[]>
  compiled_side_bar_html_hash: Nullable<number[]>
  compiled_at: string
  compiled_generator: string
  comments: string
  hidden: string[]
  title: string
  alt_title: Nullable<string>
  slug: string
  tags: string[]
  override_title?: Nullable<string>
  override_description?: Nullable<string>
  override_header_main?: Nullable<string>
  override_header_sub?: Nullable<string>
}

export interface FileRevisionModel {
  revision_id: number
  revision_type: FileRevisionType
  created_at: string
  revision_number: number
  file_id: number
  page_id: number
  site_id: number
  user_id: number
  author: Nullable<UserInfo>
  name: Nullable<string>
  s3_hash: Nullable<number[]>
  mime: Nullable<string>
  size: Nullable<number>
  changes: string[]
  comments: Nullable<string>
  hidden: string[]
}

export interface PageVoteModel {
  page_vote_id: number
  created_at: string
  deleted_at: Nullable<string>
  disabled_at: Nullable<string>
  disabled_by: Nullable<number>
  from_wikidot: boolean
  page_id: number
  user_id: number
  rating_system: "points" | "stars"
  value: number
}

export interface PageOptions {
  edit: boolean
  title: Nullable<string>
  parent: Nullable<string>
  tags: Nullable<string>
  no_redirect: boolean
  no_render: boolean
  debug: boolean
  rerender: boolean
  comments: boolean
  history: boolean
  offset: Nullable<number>
  data: string
  template: Nullable<number>
}

export interface PageAttribution {
  relation_id: number
  page_id: number
  user_id: number
  created_by: number
  created_at: string
  overwritten_by: Nullable<number>
  overwritten_at: Nullable<string>
  deleted_by: Nullable<number>
  deleted_at: Nullable<string>
  metadata: PageAttributionMetadata
}

export interface PageAttributionMetadata {
  attribution_type: PageAttributionKind
  attribution_date: string
}

export enum PageAttributionKind {
  Author = "author",
  Rewrite = "rewrite",
  Translator = "translator",
  Maintainer = "maintainer"
}

export enum PageLockType {
  Wikidot = "wikidot",
  PermissionOnly = "permission-only",
  AuthorOrPermissionOnly = "author-or-permission-only"
}

export enum PagePane {
  None = "none",
  Append = "append",
  Backlinks = "backlinks",
  File = "file",
  History = "history",
  Tags = "tags",
  Layout = "layout",
  Move = "move",
  Parent = "parent",
  Watchers = "watchers",
  SiteTools = "site-tools",
  Children = "children",
  Vote = "vote",
  Delete = "delete",
  EditMeta = "edit-meta",
  Lock = "lock"
}

export enum PageRevisionType {
  Regular = "regular",
  Rollback = "rollback",
  Undo = "undo",
  Create = "create",
  Delete = "delete",
  Undelete = "undelete",
  Move = "move"
}

export enum FileRevisionType {
  Regular = "regular",
  Rollback = "rollback",
  Create = "create",
  Delete = "delete",
  Undelete = "undelete",
  Move = "move"
}

export enum DeleteOptions {
  Move = "move",
  Delete = "delete"
}
