import { client } from "."
import type { RequestContext } from "../request-context"

export type TagRelationType =
  "requires" | "conflicts" | "suggests" | "warns_conflict" | "related"

export type TagRuleType =
  | "require_any"
  | "require_all"
  | "forbid_all"
  | "mutually_exclusive"
  | "require_if_present"
  | "max_total_tags"
  | "pattern_match"

export interface SiteTagDefinition {
  site_tag_id: number
  site_id: number
  name: string
  description_wikitext: string
  lock_start_at: string | null
  lock_end_at: string | null
  locked_role_ids: number[]
  created_by: number | null
  created_at: string
  updated_at: string
  usage_count?: number | null
}

export interface SiteTagRelation {
  site_tag_relation_id: number
  site_id: number
  source_tag_id: number
  source_tag_name: string
  target_tag_id: number
  target_tag_name: string
  relation_type: TagRelationType
  note: string
  created_at: string
}

export interface SiteTagRuleDefinition {
  site_tag_rule_id: number
  site_id: number
  name: string
  rule_type: TagRuleType
  category_pattern: string | null
  trigger_tags: string[]
  tags: string[]
  min_count: number | null
  max_count: number | null
  pattern: string | null
  message: string
  enabled: boolean
  priority: number
  created_at: string
  updated_at: string
}

export interface TagApplicationCheckResult {
  allowed: boolean
  violations: Array<Record<string, unknown>>
  warnings: Array<Record<string, unknown>>
}

export type TagMigrationOperation =
  | { op: "rename"; from: string; to: string }
  | { op: "remove"; tag: string }
  | { op: "replace"; from: string; to: string[] }
  | { op: "add_if_present"; when_present: string; add: string }

export interface TagMigrationPagePreview {
  page_id: number
  slug: string
  title: string
  before_tags: string[]
  after_tags: string[]
  added: string[]
  removed: string[]
  violations: Array<Record<string, unknown>>
}

export interface TagMigrationPreview {
  total_pages_scanned: number
  affected_pages_count: number
  affected_pages: TagMigrationPagePreview[]
  has_violations: boolean
}

export interface TagMigrationExecuteResult {
  migrated_page_count: number
  skipped_page_count: number
  updated_catalog_tags: number
  affected_page_ids: number[]
}

export type TagSearchSort =
  | "updated_desc"
  | "updated_asc"
  | "created_desc"
  | "created_asc"
  | "title_asc"
  | "title_desc"

export interface AdvancedTagSearchInput {
  site_id: number
  query?: string
  include_tags?: string[]
  exclude_tags?: string[]
  any_of_tag_groups?: string[][]
  xor_tag_groups?: string[][]
  include_related_tags?: boolean
  authors?: string[]
  categories?: string[]
  created_after?: string
  created_before?: string
  updated_after?: string
  updated_before?: string
  text_query?: string
  sort?: TagSearchSort
  limit?: number
  offset?: number
}

export interface AdvancedTagSearchOutput {
  total: number
  pages: Array<{
    page_id: number
    slug: string
    title: string
    tags: string[]
    author_slug: string | null
    created_at: string
    updated_at: string
  }>
  related_tags: Array<{
    tag: string
    related_to: string
    relation_type: TagRelationType
    note: string
  }>
  expanded_tags: string[]
}

export async function siteTagGet(
  siteId: number,
  name: string,
  requestContext: RequestContext = {}
): Promise<SiteTagDefinition | null> {
  return client.request("site_tag_get", { site_id: siteId, name }, requestContext)
}

export async function siteTagList(
  siteId: number,
  requestContext: RequestContext = {}
): Promise<SiteTagDefinition[]> {
  return client.request("site_tag_list", { site_id: siteId }, requestContext)
}

export async function siteTagListApplicable(
  siteId: number,
  requestContext: RequestContext = {}
): Promise<SiteTagDefinition[]> {
  return client.request("site_tag_list_applicable", { site_id: siteId }, requestContext)
}

export async function siteTagCreate(
  input: {
    site_id: number
    name: string
    description_wikitext?: string
    lock_start_at?: string | null
    lock_end_at?: string | null
    locked_role_ids?: number[]
  },
  requestContext: RequestContext = {}
): Promise<SiteTagDefinition> {
  return client.request("site_tag_create", input, requestContext)
}

export async function siteTagUpdate(
  input: {
    site_id: number
    site_tag_id?: number
    name?: string
    description_wikitext?: string
    lock_start_at?: string | null
    lock_end_at?: string | null
    locked_role_ids?: number[]
  },
  requestContext: RequestContext = {}
): Promise<SiteTagDefinition> {
  return client.request("site_tag_update", input, requestContext)
}

export async function siteTagDelete(
  input: { site_id: number; site_tag_id?: number; name?: string },
  requestContext: RequestContext = {}
): Promise<null> {
  return client.request("site_tag_delete", input, requestContext)
}

export async function siteTagRelations(
  siteId: number,
  requestContext: RequestContext = {}
): Promise<SiteTagRelation[]> {
  return client.request("site_tag_relations", { site_id: siteId }, requestContext)
}

export async function siteTagRelationAdd(
  input: {
    site_id: number
    source_tag: string
    target_tag: string
    relation_type: TagRelationType
    note?: string
  },
  requestContext: RequestContext = {}
): Promise<SiteTagRelation> {
  return client.request("site_tag_relation_add", input, requestContext)
}

export async function siteTagRelationRemove(
  input: {
    site_id: number
    site_tag_relation_id?: number
    source_tag?: string
    target_tag?: string
    relation_type?: TagRelationType
  },
  requestContext: RequestContext = {}
): Promise<null> {
  return client.request("site_tag_relation_remove", input, requestContext)
}

export async function siteTagCheckApplication(
  params: {
    site_id: number
    category?: string
    current_tags?: string[]
    proposed_tags: string[]
    user_role_ids?: number[]
    can_override_locks?: boolean
    now?: string | null
  },
  requestContext: RequestContext = {}
): Promise<TagApplicationCheckResult> {
  return client.request("site_tag_check_application", params, requestContext)
}

export async function siteTagRuleList(
  siteId: number,
  requestContext: RequestContext = {}
): Promise<SiteTagRuleDefinition[]> {
  return client.request("site_tag_rule_list", { site_id: siteId }, requestContext)
}

export async function siteTagRuleCreate(
  params: {
    site_id: number
    name: string
    rule_type: TagRuleType
    category_pattern?: string
    trigger_tags?: string[]
    tags?: string[]
    min_count?: number
    max_count?: number
    pattern?: string
    message?: string
    enabled?: boolean
    priority?: number
  },
  requestContext: RequestContext = {}
): Promise<SiteTagRuleDefinition> {
  return client.request("site_tag_rule_create", params, requestContext)
}

export async function siteTagRuleDelete(
  siteId: number,
  siteTagRuleId: number,
  requestContext: RequestContext = {}
): Promise<void> {
  await client.request(
    "site_tag_rule_delete",
    { site_id: siteId, site_tag_rule_id: siteTagRuleId },
    requestContext
  )
}

export async function siteTagMigrationPreview(
  params: {
    site_id: number
    operations: TagMigrationOperation[]
    category?: string
    page_ids?: number[]
    limit?: number
  },
  requestContext: RequestContext = {}
): Promise<TagMigrationPreview> {
  return client.request("site_tag_migration_preview", params, requestContext)
}

export async function siteTagMigrationExecute(
  params: {
    site_id: number
    operations: TagMigrationOperation[]
    category?: string
    page_ids?: number[]
    comments?: string
    update_tag_catalog?: boolean
  },
  requestContext: RequestContext = {}
): Promise<TagMigrationExecuteResult> {
  return client.request("site_tag_migration_execute", params, requestContext)
}

export async function siteTagSearch(
  params: AdvancedTagSearchInput,
  requestContext: RequestContext = {}
): Promise<AdvancedTagSearchOutput> {
  return client.request("site_tag_search", params, requestContext)
}
