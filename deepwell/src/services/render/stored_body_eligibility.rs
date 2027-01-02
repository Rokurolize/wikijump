/*
 * services/render/stored_body_eligibility.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program.  If not, see <http://www.gnu.org/licenses/>.
 */

use super::compat::text_fragments::CompatTextFragments;
use super::include_resolution::{
    expand_malformed_include_targets, may_have_pinned_includes, scan_include_refs,
};
use super::include_variables::prepare_include_source_variables_and_comment_branches;
use super::list_pages::find_list_pages_module_matches_with_delayed_links;
use super::list_pages::scanner::ListPagesModuleMatch;
use super::literal_regions::{LargeScanScope, LiteralRegionIndex};
use super::metacomponent::{
    RootMetacomponentContext, select_included_metacomponent_documentation,
    select_root_metacomponent_documentation,
};
use super::module_arguments::wikidot_module_arguments;
use super::parser_settings::ParserBridgeSettings;
use super::runtime::alternate_source_fullnames;
use super::service::{
    MAX_INCLUDE_EXPANSION_DEPTH, RenderService, corpus_include_expansion_limit,
    has_include_opening_candidate, include_enclosure_flags,
    public_include_expansion_limit, site_is_wikidot_local_asset_mirror,
    site_matches_wikidot_slug,
};
use super::url_arguments::{
    wikitext_has_visibility_sensitive_module, wikitext_reads_url_arguments,
    wikitext_requires_runtime_render,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::site::Model as SiteModel;
use crate::services::page::foreign_snapshot_exclusion_sql;
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::{ServiceContext, SiteService};
use crate::types::{Action, Permission, Reference, Resource};
use crate::utils::trim_default;
use ftml::data::{PageInfo, canonical_include_site};
use ftml::includes::IncludeRef;
use ftml::layout::Layout;
use ftml::settings::{WikitextMode, WikitextSettings};
use regex::Regex;
use sea_orm::{DatabaseBackend, FromQueryResult, Statement, Value};
use sha2::{Digest, Sha256};
use std::cell::LazyCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;
use time::OffsetDateTime;

static MODULE_OPEN_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)\[\[\s*module\b(?P<head>[^\]]*)").unwrap());
static LIST_PAGES_OPEN_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)\[\[\s*module\s+listpages\b").unwrap());
static LIST_PAGES_TOKEN_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"%%([^%\r\n]+)%%").unwrap());
static EMBEDDED_MODULE_OR_INCLUDE_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)\[\[\s*(?:module|include)\b").unwrap());

const STATIC_SELF_LIST_PAGES_TOKENS: &[&str] = &[
    "fullname",
    "name",
    "category",
    "title",
    "title_linked",
    "link",
    "page_unix_name",
    "created_by",
    "created_by_linked",
    "created_by_unix",
];

pub(crate) struct StoredBodyEligibilityInput<'a> {
    pub site: &'a SiteModel,
    pub page_compiled_at: OffsetDateTime,
    pub page_info: &'a PageInfo<'a>,
    pub layout: Layout,
    pub wikitext: &'a str,
    pub viewer_user_id: Option<i64>,
    pub has_module_arguments: bool,
}

struct FrontierItem {
    current_site: SiteModel,
    imported_source_site: Option<String>,
    include: IncludeRef<'static>,
}

#[derive(Debug, FromQueryResult)]
struct IncludeLookupRow {
    page_id: i64,
    site_id: i64,
    slug: String,
    page_category_id: i64,
    source_restricted: bool,
    page_updated_at: Option<OffsetDateTime>,
    page_deleted_at: Option<OffsetDateTime>,
    revision_created_at: Option<OffsetDateTime>,
    wikitext: Option<String>,
}

#[derive(Clone)]
enum CachedLookupPage {
    Live(ResolvedIncludePage),
    Missing {
        latest_deleted_at: Option<OffsetDateTime>,
    },
}

#[derive(Clone)]
struct ResolvedIncludePage {
    page_id: i64,
    site_id: i64,
    page_category_id: i64,
    source_restricted: bool,
    page_updated_at: Option<OffsetDateTime>,
    revision_created_at: Option<OffsetDateTime>,
    wikitext: Option<String>,
}

enum ResolvedTarget {
    Local {
        site: SiteModel,
        slug: String,
        imported_source_site: Option<String>,
    },
    ImportedSnapshot {
        host_site: SiteModel,
        source_site: String,
        slug: String,
    },
    BlockedOrAbsent,
}

impl RenderService {
    pub(crate) async fn included_wikitext_allows_stored_body(
        ctx: &ServiceContext<'_>,
        input: StoredBodyEligibilityInput<'_>,
    ) -> Result<bool> {
        let parser_settings =
            ParserBridgeSettings::for_site(WikitextMode::Page, input.layout, input.site);
        if !parser_settings.should_expand_legacy_includes() {
            return Ok(true);
        }
        let page_settings = parser_settings.wikitext;

        let Some(root_includes) = collect_includes_from_source(
            input.wikitext,
            input.page_info,
            &page_settings,
            0,
        ) else {
            return Ok(false);
        };
        if root_includes.is_empty() {
            return Ok(true);
        }

        let max_include_expansions = if site_is_wikidot_local_asset_mirror(input.site) {
            corpus_include_expansion_limit(ctx.config())
        } else {
            public_include_expansion_limit(ctx.config())
        };

        let mut site_by_slug = HashMap::<String, Option<SiteModel>>::new();
        site_by_slug.insert(input.site.slug.clone(), Some(input.site.clone()));
        let mut local_page_cache = HashMap::<(i64, String), CachedLookupPage>::new();
        let mut snapshot_page_cache =
            HashMap::<(i64, String, String), CachedLookupPage>::new();
        let mut checked_categories = HashSet::<(i64, i64)>::new();
        let mut visited_expansions = HashSet::<(i64, [u8; 32])>::new();

        let mut frontier = root_includes
            .into_iter()
            .map(|include| FrontierItem {
                current_site: input.site.clone(),
                imported_source_site: None,
                include,
            })
            .collect::<Vec<_>>();
        let mut depth = 0usize;
        let mut expanded_count = 0usize;

        while !frontier.is_empty() {
            depth += 1;
            if depth > MAX_INCLUDE_EXPANSION_DEPTH {
                return Ok(false);
            }
            expanded_count = expanded_count.saturating_add(frontier.len());
            if expanded_count > max_include_expansions {
                return Ok(false);
            }

            let mut resolved_items = Vec::with_capacity(frontier.len());
            let mut missing_local = BTreeMap::<i64, BTreeSet<String>>::new();
            let mut missing_snapshots =
                BTreeMap::<(i64, String), BTreeSet<String>>::new();

            for item in frontier {
                let page_ref = item.include.page_ref();
                if page_ref.page().contains("{$")
                    || page_ref.site().is_some_and(|site| site.contains("{$"))
                {
                    return Ok(false);
                }

                let target = resolve_frontier_target(
                    ctx,
                    &item.current_site,
                    item.imported_source_site.as_deref(),
                    page_ref.site(),
                    page_ref.page(),
                    input.page_compiled_at,
                    &mut site_by_slug,
                )
                .await?;

                let Some(target) = target else {
                    return Ok(false);
                };

                match &target {
                    ResolvedTarget::Local { site, slug, .. } => {
                        if !local_page_cache.contains_key(&(site.site_id, slug.clone())) {
                            missing_local
                                .entry(site.site_id)
                                .or_default()
                                .insert(slug.clone());
                        }
                    }
                    ResolvedTarget::ImportedSnapshot {
                        host_site,
                        source_site,
                        slug,
                    } => {
                        let key = (host_site.site_id, source_site.clone(), slug.clone());
                        if !snapshot_page_cache.contains_key(&key) {
                            missing_snapshots
                                .entry((host_site.site_id, source_site.clone()))
                                .or_default()
                                .insert(slug.clone());
                        }
                        if item.imported_source_site.is_some()
                            && page_ref.site().is_none()
                            && !local_page_cache
                                .contains_key(&(host_site.site_id, slug.clone()))
                        {
                            missing_local
                                .entry(host_site.site_id)
                                .or_default()
                                .insert(slug.clone());
                        }
                    }
                    ResolvedTarget::BlockedOrAbsent => {}
                }

                resolved_items.push((item, target));
            }

            for (site_id, slugs) in missing_local {
                load_local_include_pages(ctx, site_id, &slugs, &mut local_page_cache)
                    .await?;
            }
            for ((host_site_id, source_site), slugs) in missing_snapshots {
                load_snapshot_include_pages(
                    ctx,
                    host_site_id,
                    &source_site,
                    &slugs,
                    &mut snapshot_page_cache,
                )
                .await?;
            }

            let mut next_frontier = Vec::new();
            for (item, target) in resolved_items {
                let (next_imported_source_site, lookup) = match target {
                    ResolvedTarget::BlockedOrAbsent => continue,
                    ResolvedTarget::Local {
                        site,
                        slug,
                        imported_source_site,
                    } => {
                        let lookup = local_page_cache
                            .get(&(site.site_id, slug))
                            .cloned()
                            .unwrap_or(CachedLookupPage::Missing {
                                latest_deleted_at: None,
                            });
                        (imported_source_site, lookup)
                    }
                    ResolvedTarget::ImportedSnapshot {
                        host_site,
                        source_site,
                        slug,
                    } => {
                        let snapshot_lookup = snapshot_page_cache
                            .get(&(host_site.site_id, source_site.clone(), slug.clone()))
                            .cloned()
                            .unwrap_or(CachedLookupPage::Missing {
                                latest_deleted_at: None,
                            });
                        match snapshot_lookup {
                            CachedLookupPage::Live(page) => {
                                (Some(source_site), CachedLookupPage::Live(page))
                            }
                            CachedLookupPage::Missing {
                                latest_deleted_at: Some(deleted_at),
                            } if deleted_at > input.page_compiled_at => {
                                return Ok(false);
                            }
                            CachedLookupPage::Missing { .. } => {
                                if !alternate_source_fullnames(&slug).is_empty() {
                                    return Ok(false);
                                }
                                if item.imported_source_site.is_some()
                                    && item.include.page_ref().site().is_none()
                                {
                                    let fallback = local_page_cache
                                        .get(&(host_site.site_id, slug))
                                        .cloned()
                                        .unwrap_or(CachedLookupPage::Missing {
                                            latest_deleted_at: None,
                                        });
                                    (None, fallback)
                                } else {
                                    continue;
                                }
                            }
                        }
                    }
                };

                let page = match lookup {
                    CachedLookupPage::Live(page) => page,
                    CachedLookupPage::Missing { .. } => {
                        if item.include.page_ref().site().is_some() {
                            return Ok(false);
                        }
                        continue;
                    }
                };

                if page.source_restricted {
                    return Ok(false);
                }

                if page
                    .page_updated_at
                    .is_some_and(|updated_at| updated_at > input.page_compiled_at)
                    || !page
                        .revision_created_at
                        .is_some_and(|created_at| created_at <= input.page_compiled_at)
                {
                    return Ok(false);
                }

                let Some(raw_wikitext) = page.wikitext.as_deref() else {
                    return Ok(false);
                };

                let category_key = (page.site_id, page.page_category_id);
                if !checked_categories.contains(&category_key) {
                    if !category_is_identically_viewable(
                        ctx,
                        page.site_id,
                        page.page_category_id,
                        input.viewer_user_id,
                    )
                    .await?
                    {
                        return Ok(false);
                    }
                    checked_categories.insert(category_key);
                }

                let expansion_key =
                    (page.page_id, include_arguments_fingerprint(&item.include));
                if !visited_expansions.insert(expansion_key) {
                    continue;
                }

                let mut prepared = raw_wikitext.to_owned();
                let mut compat_text = CompatTextFragments::new(&prepared);
                if prepare_include_source_variables_and_comment_branches(
                    &mut prepared,
                    &item.include,
                    input.page_info,
                    &mut compat_text,
                )
                .is_err()
                {
                    return Ok(false);
                }
                select_included_metacomponent_documentation(&mut prepared);
                RenderService::normalize_wikidot_multiline_includes(&mut prepared);
                if page_settings.layout.legacy() {
                    expand_malformed_include_targets(
                        &mut prepared,
                        input.page_info.language.as_ref(),
                    );
                }
                RenderService::prepare_wikidot_conditionals_before_include_expansion_with_mode(
                    &mut prepared,
                    input.page_info,
                    &mut compat_text,
                    depth,
                    false,
                );

                if may_have_pinned_includes(&prepared, page_settings.layout) {
                    return Ok(false);
                }
                if !included_source_is_stored_body_safe(
                    &prepared,
                    input.has_module_arguments,
                ) {
                    return Ok(false);
                }

                let child_includes = scan_include_refs(&prepared, &page_settings);

                if include_enclosure_flags(&prepared, &child_includes, depth, false)
                    .into_iter()
                    .any(|enclosed| enclosed)
                {
                    return Ok(false);
                }

                for child in child_includes {
                    next_frontier.push(FrontierItem {
                        current_site: input.site.clone(),
                        imported_source_site: next_imported_source_site.clone(),
                        include: child,
                    });
                }
            }

            frontier = next_frontier;
        }

        Ok(true)
    }
}

fn collect_includes_from_source(
    wikitext: &str,
    page_info: &PageInfo<'_>,
    settings: &WikitextSettings,
    depth: usize,
) -> Option<Vec<IncludeRef<'static>>> {
    if may_have_pinned_includes(wikitext, settings.layout) {
        return None;
    }
    let mut prepared = wikitext.to_owned();
    if depth == 0 {
        select_root_metacomponent_documentation(
            &mut prepared,
            RootMetacomponentContext::from_root_tags(&page_info.tags),
        );
    }
    let mut compat_text = CompatTextFragments::new(&prepared);
    RenderService::normalize_wikidot_multiline_includes(&mut prepared);
    if settings.layout.legacy() {
        expand_malformed_include_targets(&mut prepared, page_info.language.as_ref());
    }
    RenderService::prepare_wikidot_conditionals_before_include_expansion_with_mode(
        &mut prepared,
        page_info,
        &mut compat_text,
        depth,
        false,
    );
    let includes = scan_include_refs(&prepared, settings);
    if includes.is_empty() && has_include_opening_candidate(&prepared) {
        return None;
    }
    if include_enclosure_flags(&prepared, &includes, depth, false)
        .into_iter()
        .any(|enclosed| enclosed)
    {
        return None;
    }
    Some(includes)
}

async fn resolve_frontier_target(
    ctx: &ServiceContext<'_>,
    current_site: &SiteModel,
    imported_source_site: Option<&str>,
    requested_site: Option<&str>,
    requested_page: &str,
    page_compiled_at: OffsetDateTime,
    site_by_slug: &mut HashMap<String, Option<SiteModel>>,
) -> Result<Option<ResolvedTarget>> {
    let slug = trim_default(requested_page).to_owned();
    let canonical_site = requested_site
        .map(canonical_include_site)
        .filter(|site_slug| !site_slug.is_empty())
        .map(std::borrow::Cow::into_owned);

    match canonical_site {
        Some(site_slug) if site_matches_wikidot_slug(current_site, &site_slug) => {
            Ok(Some(ResolvedTarget::Local {
                site: current_site.clone(),
                slug,
                imported_source_site: None,
            }))
        }
        Some(site_slug) => {
            let target_site = if let Some(cached) = site_by_slug.get(&site_slug) {
                cached.clone()
            } else {
                let loaded =
                    SiteService::get_optional(ctx, Reference::from(site_slug.as_str()))
                        .await
                        .or_raise(|| {
                            Error::new(
                                format!("failed to get include site '{site_slug}'"),
                                ErrorType::Site,
                            )
                        })?;
                site_by_slug.insert(site_slug.clone(), loaded.clone());
                loaded
            };

            match target_site {
                Some(site) => {
                    if site
                        .updated_at
                        .is_some_and(|updated_at| updated_at > page_compiled_at)
                    {
                        return Ok(None);
                    }
                    if site.block_cross_site_includes {
                        return Ok(Some(ResolvedTarget::BlockedOrAbsent));
                    }
                    Ok(Some(ResolvedTarget::Local {
                        site,
                        slug,
                        imported_source_site: None,
                    }))
                }
                None => Ok(Some(ResolvedTarget::ImportedSnapshot {
                    host_site: current_site.clone(),
                    source_site: site_slug,
                    slug,
                })),
            }
        }
        None => match imported_source_site {
            Some(source_site) => Ok(Some(ResolvedTarget::ImportedSnapshot {
                host_site: current_site.clone(),
                source_site: source_site.to_owned(),
                slug,
            })),
            None => Ok(Some(ResolvedTarget::Local {
                site: current_site.clone(),
                slug,
                imported_source_site: None,
            })),
        },
    }
}

async fn load_local_include_pages(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    slugs: &BTreeSet<String>,
    cache: &mut HashMap<(i64, String), CachedLookupPage>,
) -> Result<()> {
    if slugs.is_empty() {
        return Ok(());
    }
    let placeholders = (2..=slugs.len() + 1)
        .map(|index| format!("${index}"))
        .collect::<Vec<_>>()
        .join(", ");
    let exclusion = foreign_snapshot_exclusion_sql("page.page_id", site_id);
    let sql = format!(
        "SELECT \
            page.page_id, \
            page.site_id, \
            page.slug, \
            page.page_category_id, \
            page.source_restricted, \
            page.updated_at AS page_updated_at, \
            page.deleted_at AS page_deleted_at, \
            revision.created_at AS revision_created_at, \
            source_text.contents AS wikitext \
         FROM page \
         LEFT JOIN page_revision AS revision \
             ON revision.revision_id = page.latest_revision_id \
         LEFT JOIN text AS source_text \
             ON source_text.hash = revision.wikitext_hash \
         WHERE page.site_id = $1 \
           AND page.slug IN ({placeholders}) \
           AND (page.deleted_at IS NOT NULL OR {exclusion})"
    );
    let mut values = Vec::with_capacity(slugs.len() + 1);
    values.push(Value::from(site_id));
    values.extend(slugs.iter().cloned().map(Value::from));

    let rows = IncludeLookupRow::find_by_statement(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        sql,
        values,
    ))
    .all(ctx.transaction())
    .await
    .or_raise(|| {
        Error::new(
            format!("failed to load include safety pages in site ID {site_id}"),
            ErrorType::DatabaseQuery,
        )
    })?;

    for slug in slugs {
        cache.insert(
            (site_id, slug.clone()),
            CachedLookupPage::Missing {
                latest_deleted_at: None,
            },
        );
    }
    merge_lookup_rows(rows, |row| (row.site_id, row.slug.clone()), cache);
    Ok(())
}

async fn load_snapshot_include_pages(
    ctx: &ServiceContext<'_>,
    host_site_id: i64,
    source_site: &str,
    slugs: &BTreeSet<String>,
    cache: &mut HashMap<(i64, String, String), CachedLookupPage>,
) -> Result<()> {
    if slugs.is_empty() {
        return Ok(());
    }
    let placeholders = (3..=slugs.len() + 2)
        .map(|index| format!("${index}"))
        .collect::<Vec<_>>()
        .join(", ");
    let sql = format!(
        "SELECT \
            page.page_id, \
            page.site_id, \
            snapshot.source_fullname AS slug, \
            page.page_category_id, \
            page.source_restricted, \
            page.updated_at AS page_updated_at, \
            page.deleted_at AS page_deleted_at, \
            revision.created_at AS revision_created_at, \
            source_text.contents AS wikitext \
         FROM wikidot_page_snapshot AS snapshot \
         JOIN page ON page.page_id = snapshot.page_id \
         LEFT JOIN page_revision AS revision \
             ON revision.revision_id = page.latest_revision_id \
         LEFT JOIN text AS source_text \
             ON source_text.hash = revision.wikitext_hash \
         WHERE page.site_id = $1 \
           AND snapshot.source_site = $2 \
           AND snapshot.source_fullname IN ({placeholders})"
    );
    let mut values = Vec::with_capacity(slugs.len() + 2);
    values.push(Value::from(host_site_id));
    values.push(Value::from(source_site.to_owned()));
    values.extend(slugs.iter().cloned().map(Value::from));

    let rows = IncludeLookupRow::find_by_statement(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        sql,
        values,
    ))
    .all(ctx.transaction())
    .await
    .or_raise(|| {
        Error::new(
            format!(
                "failed to load imported cross-site include pages for '{source_site}' in site ID {host_site_id}"
            ),
            ErrorType::DatabaseQuery,
        )
    })?;

    for slug in slugs {
        cache.insert(
            (host_site_id, source_site.to_owned(), slug.clone()),
            CachedLookupPage::Missing {
                latest_deleted_at: None,
            },
        );
    }
    merge_lookup_rows(
        rows,
        |row| (row.site_id, source_site.to_owned(), row.slug.clone()),
        cache,
    );
    Ok(())
}

fn merge_lookup_rows<K: Eq + std::hash::Hash>(
    rows: Vec<IncludeLookupRow>,
    key_fn: impl Fn(&IncludeLookupRow) -> K,
    cache: &mut HashMap<K, CachedLookupPage>,
) {
    for row in rows {
        let key = key_fn(&row);
        if let Some(deleted_at) = row.page_deleted_at {
            if let Some(CachedLookupPage::Missing { latest_deleted_at }) =
                cache.get_mut(&key)
                && latest_deleted_at.is_none_or(|current| deleted_at > current)
            {
                *latest_deleted_at = Some(deleted_at);
            }
            continue;
        }
        cache.insert(
            key,
            CachedLookupPage::Live(ResolvedIncludePage {
                page_id: row.page_id,
                site_id: row.site_id,
                page_category_id: row.page_category_id,
                source_restricted: row.source_restricted,
                page_updated_at: row.page_updated_at,
                revision_created_at: row.revision_created_at,
                wikitext: row.wikitext,
            }),
        );
    }
}

async fn category_is_identically_viewable(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    category_id: i64,
    viewer_user_id: Option<i64>,
) -> Result<bool> {
    let permission = Permission {
        resource_type: Resource::Page,
        resource_category: Some(Reference::Id(category_id)),
        action: Action::View,
    };
    let anonymous_can_view = PermissionService::check_user_can(
        ctx,
        &CheckPermissionContext {
            user_id: None,
            site_id,
            page_reference: None,
        },
        permission.clone(),
    )
    .await?;
    if !anonymous_can_view {
        return Ok(false);
    }
    let Some(user_id) = viewer_user_id else {
        return Ok(true);
    };
    PermissionService::check_user_can(
        ctx,
        &CheckPermissionContext {
            user_id: Some(user_id),
            site_id,
            page_reference: None,
        },
        permission,
    )
    .await
}

fn include_arguments_fingerprint(include: &IncludeRef<'_>) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for (key, value) in include.arguments() {
        hasher.update(key.as_bytes());
        hasher.update([0]);
        hasher.update(value.as_bytes());
        hasher.update([0xff]);
    }
    hasher.finalize().into()
}

pub(super) fn included_source_is_stored_body_safe(
    source: &str,
    has_module_arguments: bool,
) -> bool {
    let _scans = LargeScanScope::enter();
    if wikitext_has_visibility_sensitive_module(source) {
        return false;
    }

    let literals =
        LazyCell::new(|| LiteralRegionIndex::new_wikidot_module_recognition(source));
    if MODULE_OPEN_REGEX.captures_iter(source).any(|captures| {
        let start = captures.get(0).map_or(0, |m| m.start());
        !literals.contains(start)
            && captures
                .name("head")
                .is_some_and(|head| head.as_str().contains("{$"))
    }) {
        return false;
    }

    let stripped = match strip_static_self_list_pages_modules(source) {
        Some(stripped) => stripped,
        None => return false,
    };
    let check_text = stripped.as_deref().unwrap_or(source);
    if wikitext_has_visibility_sensitive_module(check_text)
        || has_module_arguments && wikitext_reads_url_arguments(check_text)
        || wikitext_requires_runtime_render(check_text)
    {
        return false;
    }

    let remaining_literals = if stripped.is_some() {
        Some(LiteralRegionIndex::new_wikidot_module_recognition(
            check_text,
        ))
    } else {
        None
    };
    !LIST_PAGES_OPEN_REGEX.find_iter(check_text).any(|m| {
        !remaining_literals
            .as_ref()
            .unwrap_or_else(|| &*literals)
            .contains(m.start())
    })
}

fn strip_static_self_list_pages_modules(source: &str) -> Option<Option<String>> {
    if !LIST_PAGES_OPEN_REGEX.is_match(source) {
        return Some(None);
    }

    let matches = find_list_pages_module_matches_with_delayed_links(source);
    if matches.is_empty() {
        return Some(None);
    }

    let mut stripped = String::with_capacity(source.len());
    let mut cursor = 0usize;
    let mut removed_any = false;
    for matched in matches {
        if matched.preserve_original || matched.preserve_as_module654 {
            continue;
        }
        if !is_strictly_static_self_list_pages(&matched) {
            return None;
        }
        stripped.push_str(&source[cursor..matched.start]);
        stripped.push(' ');
        cursor = matched.end;
        removed_any = true;
    }
    if !removed_any {
        return Some(None);
    }
    stripped.push_str(&source[cursor..]);
    Some(Some(stripped))
}

fn is_strictly_static_self_list_pages(matched: &ListPagesModuleMatch<'_>) -> bool {
    if !matched
        .original
        .trim_end()
        .to_ascii_lowercase()
        .ends_with("[[/module]]")
    {
        return false;
    }
    if matched.head.to_ascii_lowercase().contains("@url") || matched.head.contains("{$") {
        return false;
    }
    let Some(arguments) = wikidot_module_arguments(matched.head) else {
        return false;
    };

    let mut saw_self_range = false;
    for argument in arguments {
        if argument.op != "=" {
            return false;
        }
        let key = argument.key.to_ascii_lowercase();
        let value = argument.value.trim();
        match key.as_str() {
            "range" => {
                if value != "." {
                    return false;
                }
                saw_self_range = true;
            }
            "separate" => {
                if !matches!(
                    value.to_ascii_lowercase().as_str(),
                    "yes" | "no" | "true" | "false"
                ) {
                    return false;
                }
            }
            "wrapper" => {
                if !matches!(value.to_ascii_lowercase().as_str(), "no" | "false") {
                    return false;
                }
            }
            "limit" | "perpage" => {
                if value.parse::<u32>().ok().is_none_or(|n| n == 0) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    if !saw_self_range {
        return false;
    }

    if EMBEDDED_MODULE_OR_INCLUDE_REGEX.is_match(matched.body)
        || matched.body.contains("[[#")
    {
        return false;
    }

    for captures in LIST_PAGES_TOKEN_REGEX.captures_iter(matched.body) {
        let token = captures
            .get(1)
            .map_or("", |m| m.as_str())
            .trim()
            .to_ascii_lowercase();
        if token.contains("{$")
            || !STATIC_SELF_LIST_PAGES_TOKENS.contains(&token.as_str())
        {
            return false;
        }
    }

    true
}

#[cfg(test)]
mod tests {
    use super::{collect_includes_from_source, included_source_is_stored_body_safe};

    #[tokio::test]
    async fn nested_includes_in_a_fetched_stored_child_are_scanned() {
        use super::{RenderService, StoredBodyEligibilityInput};
        use crate::models::role_permission;
        use crate::services::context::test_database::{TestDatabase, row};
        use crate::services::context::test_state::sample_site;
        use crate::types::{Action, Permission, Resource};
        use sea_orm::Value;
        use std::collections::HashSet;
        use time::OffsetDateTime;

        let mut anonymous_role = crate::services::context::test_state::sample_role();
        anonymous_role.is_virtual = true;
        let database = TestDatabase::new()
            .rows(
                "FROM page",
                [
                    row([
                        ("page_id", Value::from(20_i64)),
                        ("site_id", Value::from(1_i64)),
                        ("slug", Value::from("child")),
                        ("page_category_id", Value::from(1_i64)),
                        ("source_restricted", Value::from(false)),
                        (
                            "page_updated_at",
                            Value::from(Option::<OffsetDateTime>::None),
                        ),
                        (
                            "revision_created_at",
                            Value::from(Some(OffsetDateTime::UNIX_EPOCH)),
                        ),
                        ("wikitext", Value::from("[[include nested]]")),
                    ]),
                    row([
                        ("page_id", Value::from(21_i64)),
                        ("site_id", Value::from(1_i64)),
                        ("slug", Value::from("nested")),
                        ("page_category_id", Value::from(1_i64)),
                        ("source_restricted", Value::from(false)),
                        (
                            "page_updated_at",
                            Value::from(Option::<OffsetDateTime>::None),
                        ),
                        (
                            "revision_created_at",
                            Value::from(Some(OffsetDateTime::UNIX_EPOCH)),
                        ),
                        ("wikitext", Value::from("[[module Search]]")),
                    ]),
                ],
            )
            .rows("FROM \"site\"", [sample_site()])
            .rows("FROM \"role\"", [anonymous_role])
            .rows(
                "FROM \"role_permission\"",
                [role_permission::Model {
                    permission_id: 1,
                    role_id: 7,
                    site_id: 1,
                    resource_type: Resource::Page,
                    resource_category_id: Some(1),
                    action: Action::View,
                }],
            )
            .start()
            .await;
        let ctx = database.ctx();
        let site = sample_site();
        ctx.cache_site_by_id(1, &site);
        ctx.cache_site_allows_view(None, 1, true);
        ctx.cache_category_scoped_permission(1, Resource::Page, 1, Action::View, true);
        ctx.cache_user_permissions_without_page_roles(
            None,
            1,
            &HashSet::from([Permission {
                resource_type: Resource::Page,
                resource_category: Some(crate::types::Reference::Id(1)),
                action: Action::View,
            }]),
        );
        let page_info = ftml::data::PageInfo::dummy();
        let allowed = RenderService::included_wikitext_allows_stored_body(
            &ctx,
            StoredBodyEligibilityInput {
                site: &site,
                page_compiled_at: OffsetDateTime::now_utc(),
                page_info: &page_info,
                layout: ftml::layout::Layout::Wikidot,
                wikitext: "[[include child]]",
                viewer_user_id: None,
                has_module_arguments: false,
            },
        )
        .await
        .unwrap();
        assert!(!allowed);
    }

    #[test]
    fn include_collection_uses_the_shared_ftml_scan() {
        let page_info = ftml::data::PageInfo::dummy();
        let settings = ftml::settings::WikitextSettings::from_mode(
            ftml::settings::WikitextMode::Page,
            ftml::layout::Layout::Wikidot,
        );
        let includes = collect_includes_from_source(
            "[[include child-page]]",
            &page_info,
            &settings,
            0,
        )
        .expect("plain include source should be collectable");

        assert_eq!(includes.len(), 1);
        assert_eq!(includes[0].page_ref().page(), "child-page");
    }

    #[test]
    fn static_self_list_pages_in_license_box_and_series_links_is_safe() {
        let license_box_backend = r#"
[[div class="licensebox"]]
[[module listpages range="."]]
> "%%title_linked%%" by %%created_by%%, from the [https://scpwiki.com SCP Wiki]. Source: https://scpwiki.com/%%fullname%%.
[[/module]]
[[/div]]
"#;
        assert!(included_source_is_stored_body_safe(
            license_box_backend,
            false
        ));
        assert!(included_source_is_stored_body_safe(
            license_box_backend,
            true
        ));

        let series_links = r#"
[[module ListPages separate="no" range="."]]
* **[[[%%name%%-tales-edition|]]]**
[[/module]]
"#;
        assert!(included_source_is_stored_body_safe(series_links, false));
        assert!(included_source_is_stored_body_safe(
            "[[code]]\n[[module ListPages]]\n[[/code]]",
            false,
        ));

        let with_delayed_if = concat!(
            "[[module ListPages range=\".\"]]\n",
            "[[#if {$l} | a | b]]\n",
            "[[/module]]",
        );
        assert!(!included_source_is_stored_body_safe(with_delayed_if, false));
        assert!(super::strip_static_self_list_pages_modules(with_delayed_if).is_none());
    }

    #[test]
    fn dynamic_and_visibility_sensitive_included_sources_are_rejected() {
        for source in [
            concat!("[", "[module PlatformActivity]]"),
            concat!("[", "[module LoggedOut]]anon[[/module]]"),
            concat!(
                "[",
                "[module ListPages range=\".\"]]\n%%rating%%\n[[/module]]"
            ),
            concat!(
                "[",
                "[module ListPages range=\".\"]]\n%%preview%%\n[[/module]]"
            ),
            concat!(
                "[",
                "[module ListPages category=\"*\" created_by=\"=\" order=\"random\" range=\"others\"]]\n%%title_linked%%\n[[/module]]"
            ),
            concat!(
                "[",
                "[module ListPages range=\".\" offset=\"@URL|0\"]]\n%%title%%\n[[/module]]"
            ),
            concat!(
                "[",
                "[module ListPages range=\".\"]]\n[[module Rate]]\n[[/module]]"
            ),
            concat!(
                "[",
                "[module ListPages range=\".\"]]\n[[include component:activity]]\n[[/module]]"
            ),
            concat!("[", "[module {$dynamic_module}]]"),
            concat!("[", "[module CountPages]]%%total%%[[/module]]"),
        ] {
            assert!(
                !included_source_is_stored_body_safe(source, false),
                "expected rejection for: {source}",
            );
        }
    }
}
