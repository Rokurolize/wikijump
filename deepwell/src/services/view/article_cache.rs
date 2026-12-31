/*
 * services/view/article_cache.rs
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
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program. If not, see <http://www.gnu.org/licenses/>.
 */

use super::options::PageOptions;
use super::structs::{GetPageView, GetPageViewOutput, is_reserved_admin_slug};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::BlueprintPageService;
use crate::services::ServiceContext;
use crate::services::blueprint::compose_template;
use crate::services::page::PageService;
use crate::services::page_revision::PageRevisionService;
use crate::services::permission::{PermissionCache, PermissionService};
use crate::services::public_cache::PublicContentCache;
use crate::services::render::include_attachment_owners::wikidot_include_directive_ranges;
use crate::services::render::literal_regions::{LargeScanScope, LiteralRegionIndex};
use crate::services::render::{
    DEEPWELL_RENDERER_EPOCH, RenderDependencyClass,
    classify_anonymous_render_dependencies, has_include_from_other_site,
    may_compose_pinned_includes, wikitext_requires_runtime_render,
};
use crate::types::{Reference, parse_layout};
use crate::utils::{split_category, trim_default};
use ftml::data::{PageRef, canonical_include_site};
use ftml::layout::Layout;
use redis::AsyncCommands;
use regex::Regex;
use sea_orm::{DatabaseBackend, FromQueryResult, Statement, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::LazyLock;
use time::OffsetDateTime;

const ARTICLE_VIEW_PAGE_CACHE_PREFIX: &str = "deepwell:article-view:page";

/// Expiry for anonymous article-view cache entries.
///
/// The key embeds the renderer epoch, the revision, the public-content fence,
/// and the permission fence, so every site write, permission change,
/// re-render, and renderer promotion makes the previous entry unreachable but
/// still resident. Without an expiry the cache grows for the life of the
/// volume. The TTL only shortens how long an entry may be served; the fence
/// keys still decide what is current, so it cannot cause stale content.
const ARTICLE_VIEW_PAGE_CACHE_TTL_SECONDS: u64 = 60 * 60;
const ARTICLE_VIEW_LIST_PAGES_CACHE_TTL_SECONDS: u64 = 60;
const CACHE_NEUTRAL_MODULE_NAMES: &[&str] = &[
    "css",
    "rate",
    "preview",
    "overrides",
    "description",
    "header",
];
static MODULE_NAME_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)\[\[\s*module\s+(?P<name>[a-z][a-z0-9_-]*)")
        .expect("article cache module-name regular expression should compile")
});
static RANDOM_LIST_PAGES_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)\[\[\s*module\s+listpages\b[^\]]*\border\s*=\s*["']?random\b"#)
        .expect("article cache random ListPages regular expression should compile")
});
static ARTICLE_INCLUDE_TARGET_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im)^[ \t]*(?P<opening>\[\[[ \t\n]*include[ \t\n]+(?P<target>[^\s|\]]+))",
    )
    .expect("article cache include-target regular expression should compile")
});

pub(super) struct ArticlePageCache;

pub(super) struct ArticlePageCacheMetadata {
    pub cache_key: String,
    pub public_content_cache_fence: String,
    pub anonymous_permission_cache_fence: String,
    pub ttl_seconds: u64,
}

pub(super) struct ArticlePageCacheMetadataInput<'a> {
    pub page_view: &'a GetPageView,
    pub public_content_cache_fence: Option<String>,
}

impl ArticlePageCache {
    pub(super) async fn metadata(
        ctx: &ServiceContext<'_>,
        input: ArticlePageCacheMetadataInput<'_>,
    ) -> Result<Option<ArticlePageCacheMetadata>> {
        let ArticlePageCacheMetadataInput {
            page_view: input,
            public_content_cache_fence,
        } = input;
        if !matches!(input.session_token.as_deref(), None | Some("")) {
            return Ok(None);
        }

        let page_extra = input
            .route
            .as_ref()
            .map_or("", |route| route.extra.as_str());
        if PageOptions::parse(page_extra).rerender {
            return Ok(None);
        }

        #[derive(Debug, FromQueryResult)]
        struct ArticlePageCacheKeyRow {
            page_id: i64,
            site_slug: String,
            page_slug: String,
            page_updated_at: Option<OffsetDateTime>,
            latest_revision_id: Option<i64>,
            from_wikidot: bool,
            page_layout: Option<String>,
            site_layout: Option<String>,
            theme_kind: String,
            theme_builtin_id: Option<i64>,
            theme_external_url: Option<String>,
            theme_custom_css: Option<String>,
            compiled_body_html_hash: Option<Vec<u8>>,
            compiled_body_styles_hash: Option<Vec<u8>>,
            compiled_top_bar_html_hash: Option<Vec<u8>>,
            compiled_side_bar_html_hash: Option<Vec<u8>>,
            revision_tags: Option<Vec<String>>,
            source_contents: Option<String>,
        }

        let page_slug = input.route.as_ref().map(|route| route.slug.clone());
        if page_slug.as_deref().is_some_and(is_reserved_admin_slug) {
            return Ok(None);
        }
        let statement = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            str!(
                "
                SELECT
                    page.page_id,
                    site.slug AS site_slug,
                    page.slug AS page_slug,
                    page.updated_at AS page_updated_at,
                    page.latest_revision_id,
                    page.from_wikidot,
                    page.layout AS page_layout,
                    site.layout AS site_layout,
                    page.theme_kind,
                    page.theme_builtin_id,
                    page.theme_external_url,
                    page.theme_custom_css,
                    revision.compiled_body_html_hash,
                    revision.compiled_body_styles_hash,
                    revision.compiled_top_bar_html_hash,
                    revision.compiled_side_bar_html_hash,
                    revision.tags AS revision_tags,
                    source_text.contents AS source_contents
                FROM site
                JOIN page
                    ON page.site_id = site.site_id
                    AND page.slug = COALESCE($2::text, site.default_page)
                    AND page.deleted_at IS NULL
                LEFT JOIN page_revision AS revision
                    ON revision.revision_id = page.latest_revision_id
                LEFT JOIN text AS source_text
                    ON source_text.hash = revision.wikitext_hash
                WHERE site.site_id = $1
                AND site.deleted_at IS NULL
                "
            ),
            [Value::from(input.site_id), Value::from(page_slug)],
        );

        let row = ArticlePageCacheKeyRow::find_by_statement(statement)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load article page cache key",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let Some(row) = row else {
            return Ok(None);
        };
        let ArticlePageCacheKeyRow {
            page_id,
            site_slug,
            page_slug: row_page_slug,
            page_updated_at: row_page_updated_at,
            latest_revision_id: row_latest_revision_id,
            from_wikidot,
            page_layout,
            site_layout,
            theme_kind,
            theme_builtin_id,
            theme_external_url,
            theme_custom_css,
            compiled_body_html_hash,
            compiled_body_styles_hash,
            compiled_top_bar_html_hash,
            compiled_side_bar_html_hash,
            revision_tags,
            source_contents,
        } = row;
        let Some(latest_revision_id) = row_latest_revision_id else {
            return Ok(None);
        };
        if !from_wikidot {
            return Ok(None);
        }

        let (category, page) = split_category(&row_page_slug);
        let template_source =
            BlueprintPageService::get_page_template(ctx, input.site_id, category, page)
                .await?;

        let own_category_slug = category.unwrap_or("_default");
        let theme_statement = Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            str!(
                "
                SELECT slug, theme_kind, theme_builtin_id, theme_external_url,
                    theme_custom_css, layout
                FROM page_category
                WHERE site_id = $1
                AND slug IN ($2, '_default')
                "
            ),
            [Value::from(input.site_id), Value::from(own_category_slug)],
        );
        let theme_rows = CategoryThemeRow::find_by_statement(theme_statement)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load article page cache theme rows",
                    ErrorType::DatabaseQuery,
                )
            })?;
        let category_fingerprint =
            category_theme_fingerprint(&theme_rows, own_category_slug);
        let own_category_layout = theme_rows
            .iter()
            .find(|row| row.slug == own_category_slug)
            .and_then(|row| row.layout.as_deref());
        let layout = match page_layout
            .as_deref()
            .or(own_category_layout)
            .or(site_layout.as_deref())
        {
            Some(value) => match parse_layout(value) {
                Ok(layout) => layout,
                Err(_) => return Ok(None),
            },
            None => Layout::Wikidot,
        };
        let theme_fingerprint = page_theme_fingerprint(
            &theme_kind,
            theme_builtin_id,
            theme_external_url.as_deref(),
            theme_custom_css.as_deref(),
            &category_fingerprint,
        );
        let template_source_hash = template_source
            .as_deref()
            .map(|source| Sha256::digest(source.as_bytes()).to_vec());

        let effective_source = template_source
            .as_deref()
            .map(|template| {
                compose_template(template, source_contents.as_deref().unwrap_or(""))
            })
            .unwrap_or_else(|| source_contents.clone().unwrap_or_default());
        let has_cross_site_include =
            has_include_from_other_site(&effective_source, &site_slug);
        let cross_site_dependency_fingerprint = if has_cross_site_include {
            resolve_cross_site_include_dependencies(
                ctx,
                input.site_id,
                &site_slug,
                &effective_source,
            )
            .await?
        } else {
            None
        };
        if has_cross_site_include && cross_site_dependency_fingerprint.is_none() {
            return Ok(None);
        }

        let page_updated_at = row_page_updated_at
            .map(|value| value.unix_timestamp_nanos())
            .unwrap_or_default();
        let page_metadata_fingerprint = page_metadata_cache_fingerprint(
            &revision_tags.unwrap_or_default(),
            own_category_slug,
        );
        let public_content_cache_fence = match public_content_cache_fence {
            Some(fence) => fence,
            None => PublicContentCache::cache_fence(ctx, input.site_id).await?,
        };
        let permission_fence =
            PermissionCache::cache_fence(ctx, input.site_id, None).await?;
        let permission_fence = permission_fence.cache_key_fragment();
        let route_slug = input.route.as_ref().map_or("", |route| route.slug.as_str());
        let locales = input.locales.join(",");

        let key_parts = ArticlePageCacheKeyParts {
            site_id: input.site_id,
            page_id,
            latest_revision_id,
            page_updated_at,
            public_content_cache_fence: &public_content_cache_fence,
            permission_fence: &permission_fence,
            template_source_hash: template_source_hash.as_deref(),
            compiled_body_html_hash: compiled_body_html_hash.as_deref(),
            compiled_body_styles_hash: compiled_body_styles_hash.as_deref(),
            compiled_top_bar_html_hash: compiled_top_bar_html_hash.as_deref(),
            compiled_side_bar_html_hash: compiled_side_bar_html_hash.as_deref(),
            route_slug,
            page_extra,
            locales: &locales,
            theme_fingerprint: &theme_fingerprint,
        };
        let cache_key = match cross_site_dependency_fingerprint.as_deref() {
            Some(fingerprint) => {
                build_article_page_cache_key_with_cross_site_dependencies(
                    source_contents.as_deref(),
                    template_source.as_deref(),
                    layout,
                    &site_slug,
                    key_parts,
                    Some(&page_metadata_fingerprint),
                    fingerprint,
                )
            }
            None => build_article_page_cache_key_if_source_eligible(
                source_contents.as_deref(),
                template_source.as_deref(),
                layout,
                &site_slug,
                key_parts,
                Some(&page_metadata_fingerprint),
            ),
        };

        Ok(cache_key.map(|cache_key| ArticlePageCacheMetadata {
            cache_key: cache_key.cache_key,
            public_content_cache_fence,
            anonymous_permission_cache_fence: permission_fence,
            ttl_seconds: cache_key.ttl_seconds,
        }))
    }

    pub(super) async fn get(
        ctx: &ServiceContext<'_>,
        cache_key: &str,
    ) -> Result<Option<GetPageViewOutput>> {
        let mut redis = ctx.redis();
        let cached: Option<String> = redis.get(cache_key).await.or_raise(|| {
            Error::new(
                "failed to read cached article page view",
                ErrorType::RedisQuery,
            )
        })?;

        cached
            .map(|cached| {
                serde_json::from_str(&cached).or_raise(|| {
                    Error::new(
                        "failed to parse cached article page view",
                        ErrorType::RedisQuery,
                    )
                })
            })
            .transpose()
    }

    pub(super) async fn set(
        ctx: &ServiceContext<'_>,
        cache_key: &str,
        page: &GetPageViewOutput,
        ttl_seconds: u64,
    ) -> Result<()> {
        let serialized = serde_json::to_string(page).or_raise(|| {
            Error::new(
                "failed to serialize article page view for cache",
                ErrorType::RedisQuery,
            )
        })?;
        let mut redis = ctx.redis();
        redis
            .set_ex::<_, _, ()>(cache_key, serialized, ttl_seconds)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to write cached article page view",
                    ErrorType::RedisQuery,
                )
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct CrossSiteIncludeDependency {
    site_id: i64,
    page_id: i64,
    revision_id: i64,
    public_content_cache_fence: String,
    permission_cache_fence: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CrossSiteIncludeVisibility {
    site_exists: bool,
    site_blocks_cross_site_includes: bool,
    page_exists: bool,
    latest_revision_id: Option<i64>,
    source_restricted: bool,
    anonymous_can_view: bool,
    source_exists: bool,
}

fn cross_site_include_is_cacheable(status: CrossSiteIncludeVisibility) -> bool {
    status.site_exists
        && !status.site_blocks_cross_site_includes
        && status.page_exists
        && status.latest_revision_id.is_some()
        && !status.source_restricted
        && status.anonymous_can_view
        && status.source_exists
}

/// Resolves every explicitly cross-site include that is visible to an
/// anonymous reader and folds its page revision and invalidation fences into
/// the article key. A missing, deleted, private, restricted, or blocked
/// foreign include keeps the page out of the cache so an old successful
/// render can never be served after that include stops being public.
async fn resolve_cross_site_include_dependencies(
    ctx: &ServiceContext<'_>,
    current_site_id: i64,
    current_site_slug: &str,
    source: &str,
) -> Result<Option<String>> {
    let mut pending = VecDeque::from([(current_site_id, source.to_owned())]);
    let mut visited_sources = HashSet::new();
    let mut dependencies = BTreeMap::<(i64, i64), i64>::new();

    while let Some((source_site_id, source)) = pending.pop_front() {
        let mut seen_targets = HashSet::new();
        for target in article_include_targets(&source) {
            if target.contains("@rev=") {
                return Ok(None);
            }
            let Some(target) = normalize_article_include_target(&target) else {
                return Ok(None);
            };
            let Ok(page_ref) = PageRef::parse_include(&target) else {
                continue;
            };
            let target_key = (
                page_ref
                    .site()
                    .map(canonical_include_site)
                    .unwrap_or_default()
                    .to_ascii_lowercase(),
                trim_default(page_ref.page()).to_owned(),
            );
            if !seen_targets.insert(target_key) {
                continue;
            }
            let target_site = match page_ref.site() {
                Some(site_slug) => {
                    crate::services::SiteService::get_optional(
                        ctx,
                        Reference::from(canonical_include_site(site_slug).as_ref()),
                    )
                    .await?
                }
                None => {
                    if source_site_id == current_site_id {
                        continue;
                    }
                    crate::services::SiteService::get_optional(
                        ctx,
                        Reference::Id(source_site_id),
                    )
                    .await?
                }
            };

            let Some(target_site) = target_site else {
                if is_builtin_cross_site_include(&page_ref) {
                    continue;
                }
                return Ok(None);
            };

            if target_site.site_id == current_site_id {
                continue;
            }
            let page_slug = trim_default(page_ref.page());
            let page = PageService::get_optional(
                ctx,
                target_site.site_id,
                Reference::from(page_slug),
            )
            .await?;
            let anonymous_can_view = match page.as_ref() {
                Some(page) => {
                    PermissionService::check_user_can_view_page(ctx, None, page).await?
                }
                None => false,
            };
            let wikitext = match page.as_ref() {
                Some(page) if anonymous_can_view && !page.source_restricted => {
                    PageRevisionService::get_wikitext_optional(
                        ctx,
                        target_site.site_id,
                        Reference::Id(page.page_id),
                    )
                    .await?
                }
                None => None,
                Some(_) => None,
            };
            let status = CrossSiteIncludeVisibility {
                site_exists: true,
                site_blocks_cross_site_includes: target_site.block_cross_site_includes,
                page_exists: page.is_some(),
                latest_revision_id: page
                    .as_ref()
                    .and_then(|page| page.latest_revision_id),
                source_restricted: page
                    .as_ref()
                    .is_some_and(|page| page.source_restricted),
                anonymous_can_view,
                source_exists: wikitext.is_some(),
            };
            if !cross_site_include_is_cacheable(status) {
                return Ok(None);
            }
            let page = page.expect("cacheable foreign include has a page");
            let revision_id = status
                .latest_revision_id
                .expect("cacheable foreign include has a revision");
            let wikitext = wikitext.expect("cacheable foreign include has source");

            if visited_sources.insert((target_site.site_id, page.page_id)) {
                pending.push_back((target_site.site_id, wikitext));
            }
            dependencies
                .entry((target_site.site_id, page.page_id))
                .or_insert(revision_id);
        }
    }

    let mut resolved = Vec::with_capacity(dependencies.len());
    for ((site_id, page_id), revision_id) in dependencies {
        let (public_content_cache_fence, permission_cache_fence) = tokio::try_join!(
            PublicContentCache::cache_fence(ctx, site_id),
            PermissionCache::cache_fence(ctx, site_id, None),
        )?;
        resolved.push(CrossSiteIncludeDependency {
            site_id,
            page_id,
            revision_id,
            public_content_cache_fence,
            permission_cache_fence: permission_cache_fence.cache_key_fragment(),
        });
    }

    Ok(Some(format_cross_site_dependency_fingerprint(
        current_site_id,
        current_site_slug,
        &resolved,
    )))
}

fn article_include_targets(source: &str) -> Vec<String> {
    let literal_regions = LiteralRegionIndex::new_wikidot_syntax(source);
    let directive_starts = wikidot_include_directive_ranges(source)
        .into_iter()
        .map(|range| range.start)
        .collect::<HashSet<_>>();
    ARTICLE_INCLUDE_TARGET_REGEX
        .captures_iter(source)
        .filter_map(|captures| {
            let opening = captures.name("opening")?;
            if !directive_starts.contains(&opening.start())
                || literal_regions.contains(opening.start())
            {
                return None;
            }
            captures
                .name("target")
                .map(|target| target.as_str().to_owned())
        })
        .collect()
}

fn normalize_article_include_target(target: &str) -> Option<String> {
    if target.contains("@rev=") {
        return None;
    }
    let target = target
        .strip_suffix('}')
        .and_then(|target| target.rsplit_once('{').map(|(base, _)| base))
        .unwrap_or(target);
    let target = if let Some(qualified) = target.strip_prefix(':') {
        if let Some((site, page)) = qualified.split_once(':') {
            let page = page.trim_end_matches(':');
            (!site.is_empty() && !page.is_empty()).then(|| format!(":{site}:{page}"))
        } else {
            None
        }
    } else {
        Some(target.trim_end_matches(':').to_owned())
    }?;
    (!target.is_empty()).then_some(target)
}

fn is_builtin_cross_site_include(page_ref: &PageRef) -> bool {
    let Some(site) = page_ref.site() else {
        return false;
    };
    (site.eq_ignore_ascii_case("snippets")
        && page_ref.page().eq_ignore_ascii_case("html5player"))
        || (site.eq_ignore_ascii_case("drizzles")
            && page_ref.page().eq_ignore_ascii_case("raven"))
        || (site.eq_ignore_ascii_case("crom")
            && page_ref.page().eq_ignore_ascii_case("pixel"))
}

fn format_cross_site_dependency_fingerprint(
    current_site_id: i64,
    current_site_slug: &str,
    dependencies: &[CrossSiteIncludeDependency],
) -> String {
    let mut dependencies = dependencies.to_vec();
    dependencies.sort();
    let mut hasher = Sha256::new();
    hasher.update(current_site_id.to_be_bytes());
    hasher.update(current_site_slug.as_bytes());
    for dependency in dependencies {
        hasher.update(dependency.site_id.to_be_bytes());
        hasher.update(dependency.page_id.to_be_bytes());
        hasher.update(dependency.revision_id.to_be_bytes());
        hasher.update(dependency.public_content_cache_fence.as_bytes());
        hasher.update([0]);
        hasher.update(dependency.permission_cache_fence.as_bytes());
        hasher.update([0]);
    }
    hex::encode(hasher.finalize())
}

fn optional_hash_hex(hash: Option<&[u8]>) -> String {
    hash.map(hex::encode).unwrap_or_default()
}

#[derive(Debug, FromQueryResult)]
struct CategoryThemeRow {
    slug: String,
    theme_kind: String,
    theme_builtin_id: Option<i64>,
    theme_external_url: Option<String>,
    theme_custom_css: Option<String>,
    layout: Option<String>,
}

struct CategoryThemeFingerprintInput<'a> {
    theme_kind: &'a str,
    theme_builtin_id: Option<i64>,
    theme_external_url: Option<&'a str>,
    theme_custom_css: Option<&'a str>,
}

impl CategoryThemeRow {
    fn fingerprint_input(&self) -> CategoryThemeFingerprintInput<'_> {
        let Self {
            slug: _,
            theme_kind,
            theme_builtin_id,
            theme_external_url,
            theme_custom_css,
            layout: _,
        } = self;

        CategoryThemeFingerprintInput {
            theme_kind: theme_kind.as_str(),
            theme_builtin_id: *theme_builtin_id,
            theme_external_url: theme_external_url.as_deref(),
            theme_custom_css: theme_custom_css.as_deref(),
        }
    }
}

fn page_theme_fingerprint(
    theme_kind: &str,
    theme_builtin_id: Option<i64>,
    theme_external_url: Option<&str>,
    theme_custom_css: Option<&str>,
    category_fingerprint: &[u8],
) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(b"page\0");
    hasher.update(theme_kind.as_bytes());
    hasher.update([0]);
    hasher.update(theme_builtin_id.unwrap_or_default().to_be_bytes());
    hasher.update(theme_external_url.unwrap_or("").as_bytes());
    hasher.update([0]);
    hasher.update(theme_custom_css.unwrap_or("").as_bytes());
    hasher.update([0]);
    hasher.update(category_fingerprint);
    hasher.finalize().to_vec()
}

fn category_theme_fingerprint(rows: &[CategoryThemeRow], own_slug: &str) -> Vec<u8> {
    let mut hasher = Sha256::new();
    let mut slugs = vec![own_slug];
    if own_slug != "_default" {
        slugs.push("_default");
    }
    for slug in slugs {
        hasher.update(slug.as_bytes());
        hasher.update([0]);
        match rows.iter().find(|row| row.slug == slug) {
            Some(row) => {
                let CategoryThemeFingerprintInput {
                    theme_kind,
                    theme_builtin_id,
                    theme_external_url,
                    theme_custom_css,
                } = row.fingerprint_input();
                hasher.update(theme_kind.as_bytes());
                hasher.update([0]);
                hasher.update(theme_builtin_id.unwrap_or_default().to_be_bytes());
                hasher.update(theme_external_url.unwrap_or("").as_bytes());
                hasher.update([0]);
                hasher.update(theme_custom_css.unwrap_or("").as_bytes());
                hasher.update([0]);
            }
            None => hasher.update(b"absent\0"),
        }
    }
    hasher.finalize().to_vec()
}

struct ArticlePageCacheKeyParts<'a> {
    site_id: i64,
    page_id: i64,
    latest_revision_id: i64,
    page_updated_at: i128,
    public_content_cache_fence: &'a str,
    permission_fence: &'a str,
    template_source_hash: Option<&'a [u8]>,
    compiled_body_html_hash: Option<&'a [u8]>,
    compiled_body_styles_hash: Option<&'a [u8]>,
    compiled_top_bar_html_hash: Option<&'a [u8]>,
    compiled_side_bar_html_hash: Option<&'a [u8]>,
    route_slug: &'a str,
    page_extra: &'a str,
    locales: &'a str,
    theme_fingerprint: &'a [u8],
}

fn page_metadata_cache_fingerprint(tags: &[String], category_slug: &str) -> Vec<u8> {
    let mut tags = tags.to_vec();
    tags.sort();
    let mut hasher = Sha256::new();
    hasher.update(category_slug.as_bytes());
    hasher.update([0]);
    for tag in tags {
        hasher.update(tag.as_bytes());
        hasher.update([0]);
    }
    hasher.finalize().to_vec()
}

fn format_article_page_cache_key(
    parts: ArticlePageCacheKeyParts<'_>,
    page_metadata_fingerprint: Option<&[u8]>,
) -> String {
    let body_hash = optional_hash_hex(parts.compiled_body_html_hash);
    let styles_hash = optional_hash_hex(parts.compiled_body_styles_hash);
    let top_bar_hash = optional_hash_hex(parts.compiled_top_bar_html_hash);
    let side_bar_hash = optional_hash_hex(parts.compiled_side_bar_html_hash);
    let template_hash = optional_hash_hex(parts.template_source_hash);
    let theme_hash = hex::encode(parts.theme_fingerprint);
    let metadata_suffix = page_metadata_fingerprint
        .map_or_else(String::new, |fingerprint| {
            format!(":metadata={}", hex::encode(fingerprint))
        });

    format!(
        "{ARTICLE_VIEW_PAGE_CACHE_PREFIX}:v{DEEPWELL_RENDERER_EPOCH}:site={}:page={}:rev={}:updated={}:public={}:permission={}:template={}:body={}:styles={}:top={}:side={}:slug={}:extra={}:locales={}:theme={}{metadata_suffix}",
        parts.site_id,
        parts.page_id,
        parts.latest_revision_id,
        parts.page_updated_at,
        parts.public_content_cache_fence,
        parts.permission_fence,
        template_hash,
        body_hash,
        styles_hash,
        top_bar_hash,
        side_bar_hash,
        hex::encode(parts.route_slug),
        hex::encode(parts.page_extra),
        hex::encode(parts.locales),
        theme_hash,
    )
}

struct ArticlePageCacheKeyMaterial {
    cache_key: String,
    ttl_seconds: u64,
}

fn build_article_page_cache_key_if_source_eligible(
    source_contents: Option<&str>,
    template_source: Option<&str>,
    layout: Layout,
    current_site_slug: &str,
    parts: ArticlePageCacheKeyParts<'_>,
    page_metadata_fingerprint: Option<&[u8]>,
) -> Option<ArticlePageCacheKeyMaterial> {
    build_article_page_cache_key_if_source_eligible_impl(
        source_contents,
        template_source,
        layout,
        current_site_slug,
        parts,
        page_metadata_fingerprint,
        false,
    )
}

fn build_article_page_cache_key_with_cross_site_dependencies(
    source_contents: Option<&str>,
    template_source: Option<&str>,
    layout: Layout,
    current_site_slug: &str,
    parts: ArticlePageCacheKeyParts<'_>,
    page_metadata_fingerprint: Option<&[u8]>,
    cross_site_dependency_fingerprint: &str,
) -> Option<ArticlePageCacheKeyMaterial> {
    let mut key = build_article_page_cache_key_if_source_eligible_impl(
        source_contents,
        template_source,
        layout,
        current_site_slug,
        parts,
        page_metadata_fingerprint,
        true,
    )?;
    key.cache_key
        .push_str(&format!(":cross-site={cross_site_dependency_fingerprint}"));
    Some(key)
}

fn build_article_page_cache_key_if_source_eligible_impl(
    source_contents: Option<&str>,
    template_source: Option<&str>,
    layout: Layout,
    current_site_slug: &str,
    parts: ArticlePageCacheKeyParts<'_>,
    page_metadata_fingerprint: Option<&[u8]>,
    allow_cross_site_includes: bool,
) -> Option<ArticlePageCacheKeyMaterial> {
    let source_contents = source_contents?;
    let composed_source =
        template_source.map(|template| compose_template(template, source_contents));
    let effective_source = composed_source.as_deref().unwrap_or(source_contents);
    if may_compose_pinned_includes(effective_source, layout) {
        return None;
    }
    if !allow_cross_site_includes
        && has_include_from_other_site(effective_source, current_site_slug)
    {
        return None;
    }
    let eligibility = anonymous_article_cache_eligibility(effective_source)?;
    let classes = classify_anonymous_render_dependencies(effective_source);
    let page_metadata_fingerprint = classes
        .contains(RenderDependencyClass::PageMetadataDependent)
        .then_some(page_metadata_fingerprint)
        .flatten();

    Some(ArticlePageCacheKeyMaterial {
        cache_key: format_article_page_cache_key(parts, page_metadata_fingerprint),
        ttl_seconds: eligibility.ttl_seconds(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnonymousArticleCacheEligibility {
    Static,
    DynamicListPages,
}

impl AnonymousArticleCacheEligibility {
    fn ttl_seconds(self) -> u64 {
        match self {
            Self::Static => ARTICLE_VIEW_PAGE_CACHE_TTL_SECONDS,
            Self::DynamicListPages => ARTICLE_VIEW_LIST_PAGES_CACHE_TTL_SECONDS,
        }
    }
}

fn anonymous_article_cache_eligibility(
    source: &str,
) -> Option<AnonymousArticleCacheEligibility> {
    let _scans = LargeScanScope::enter();
    let classes = classify_anonymous_render_dependencies(source);
    if classes.contains(RenderDependencyClass::ViewerDependent)
        || classes.contains(RenderDependencyClass::RequestDependent)
        || classes.contains(RenderDependencyClass::UnsupportedUnverified)
    {
        return None;
    }
    if !wikitext_requires_runtime_render(source) {
        return Some(AnonymousArticleCacheEligibility::Static);
    }
    if list_pages_only_cache_shape(source) {
        return Some(AnonymousArticleCacheEligibility::DynamicListPages);
    }
    None
}

fn list_pages_only_cache_shape(source: &str) -> bool {
    if !classify_anonymous_render_dependencies(source)
        .contains(RenderDependencyClass::QueryDependent)
        || RANDOM_LIST_PAGES_REGEX.is_match(source)
    {
        return false;
    }

    let mut saw_list_pages = false;
    for captures in MODULE_NAME_REGEX.captures_iter(source) {
        let name = captures
            .name("name")
            .expect("module-name captures always include the name")
            .as_str()
            .to_ascii_lowercase();
        if name == "listpages" {
            saw_list_pages = true;
        } else if !CACHE_NEUTRAL_MODULE_NAMES.contains(&name.as_str()) {
            return false;
        }
    }
    saw_list_pages
}

#[cfg(test)]
fn anonymous_article_cache_source_eligible(source: &str) -> bool {
    anonymous_article_cache_eligibility(source).is_some()
}

#[cfg(test)]
fn format_article_page_cache_key_if_source_eligible(
    source_contents: Option<&str>,
    template_source: Option<&str>,
    layout: Layout,
    current_site_slug: &str,
    parts: ArticlePageCacheKeyParts<'_>,
    page_metadata_fingerprint: Option<&[u8]>,
) -> Option<String> {
    build_article_page_cache_key_if_source_eligible(
        source_contents,
        template_source,
        layout,
        current_site_slug,
        parts,
        page_metadata_fingerprint,
    )
    .map(|cache_key| cache_key.cache_key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn article_page_cache_optional_hash_hex_handles_missing_hashes() {
        assert_eq!(optional_hash_hex(None), "");
        assert_eq!(optional_hash_hex(Some(&[0x0a, 0xff])), "0aff");
    }

    #[test]
    fn article_page_cache_key_includes_compiled_body_hash() {
        let key = format_article_page_cache_key(
            ArticlePageCacheKeyParts {
                site_id: 7,
                page_id: 11,
                latest_revision_id: 13,
                page_updated_at: 17,
                public_content_cache_fence: "29",
                permission_fence: "site=19,user=23",
                template_source_hash: Some(&[0x89, 0xab]),
                compiled_body_html_hash: Some(&[0x01, 0x23]),
                compiled_body_styles_hash: Some(&[0x34]),
                compiled_top_bar_html_hash: Some(&[0x45]),
                compiled_side_bar_html_hash: Some(&[0x67]),
                route_slug: "start",
                page_extra: "noredirect",
                locales: "en,ja",
                theme_fingerprint: &[0xaa],
            },
            None,
        );

        assert_eq!(
            key,
            format!(
                "deepwell:article-view:page:v{DEEPWELL_RENDERER_EPOCH}:site=7:page=11:rev=13:updated=17:public=29:permission=site=19,user=23:template=89ab:body=0123:styles=34:top=45:side=67:slug=7374617274:extra=6e6f7265646972656374:locales=656e2c6a61:theme=aa"
            ),
        );
    }

    #[test]
    fn article_page_cache_key_changes_with_assigned_template_source() {
        let key = |template_source_hash| {
            format_article_page_cache_key(
                ArticlePageCacheKeyParts {
                    site_id: 7,
                    page_id: 11,
                    latest_revision_id: 13,
                    page_updated_at: 17,
                    public_content_cache_fence: "29",
                    permission_fence: "site=19,user=23",
                    template_source_hash,
                    compiled_body_html_hash: Some(&[0x01, 0x23]),
                    compiled_body_styles_hash: Some(&[0x34]),
                    compiled_top_bar_html_hash: Some(&[0x45]),
                    compiled_side_bar_html_hash: Some(&[0x67]),
                    route_slug: "category:article",
                    page_extra: "",
                    locales: "en",
                    theme_fingerprint: &[0xaa],
                },
                None,
            )
        };

        assert_ne!(key(Some(&[0x01])), key(Some(&[0x02])));
        assert_ne!(key(Some(&[0x01])), key(None));
    }

    #[test]
    fn article_include_targets_extracts_line_directives_only() {
        let targets = article_include_targets(
            "Text [[include :wrong:ignored]]\n[[include :snippets:html5player type=audio]]\n    [[include component:license-box]]",
        );

        assert_eq!(
            targets,
            vec![
                ":snippets:html5player".to_owned(),
                "component:license-box".to_owned(),
            ],
        );
    }

    #[test]
    fn cross_site_dependency_fingerprint_changes_for_revision_and_fences() {
        let dependency = CrossSiteIncludeDependency {
            site_id: 6000495,
            page_id: 42,
            revision_id: 17,
            public_content_cache_fence: "3".to_owned(),
            permission_cache_fence: "site=5,user=7".to_owned(),
        };
        let revision_changed = CrossSiteIncludeDependency {
            revision_id: 18,
            ..dependency.clone()
        };
        let fence_changed = CrossSiteIncludeDependency {
            public_content_cache_fence: "4".to_owned(),
            ..dependency.clone()
        };

        let base = format_cross_site_dependency_fingerprint(
            1,
            "scp-jp",
            std::slice::from_ref(&dependency),
        );
        assert_ne!(
            base,
            format_cross_site_dependency_fingerprint(1, "scp-jp", &[revision_changed]),
        );
        assert_ne!(
            base,
            format_cross_site_dependency_fingerprint(1, "scp-jp", &[fence_changed]),
        );
        let permission_changed = CrossSiteIncludeDependency {
            permission_cache_fence: "site=5,user=8".to_owned(),
            ..dependency
        };
        assert_ne!(
            base,
            format_cross_site_dependency_fingerprint(1, "scp-jp", &[permission_changed]),
        );
    }

    #[test]
    fn public_cross_site_include_builds_a_key_and_revision_changes_it() {
        let key = |dependency_fingerprint| {
            build_article_page_cache_key_with_cross_site_dependencies(
                Some("[[include :other-site:component:license-box]]\nBody."),
                None,
                Layout::Wikidot,
                "current-site",
                ArticlePageCacheKeyParts {
                    site_id: 7,
                    page_id: 11,
                    latest_revision_id: 13,
                    page_updated_at: 17,
                    public_content_cache_fence: "29",
                    permission_fence: "site=19,user=23",
                    template_source_hash: None,
                    compiled_body_html_hash: Some(&[0x01, 0x23]),
                    compiled_body_styles_hash: Some(&[0x34]),
                    compiled_top_bar_html_hash: Some(&[0x45]),
                    compiled_side_bar_html_hash: Some(&[0x67]),
                    route_slug: "start",
                    page_extra: "",
                    locales: "en",
                    theme_fingerprint: &[0xaa],
                },
                None,
                dependency_fingerprint,
            )
            .expect("public foreign include should be cache-eligible")
            .cache_key
        };

        let first = key("foreign-revision-17");
        let second = key("foreign-revision-18");
        assert!(first.contains(":cross-site=foreign-revision-17"));
        assert_ne!(first, second);
    }

    #[test]
    fn foreign_include_visibility_changes_disable_cacheability() {
        let public = CrossSiteIncludeVisibility {
            site_exists: true,
            site_blocks_cross_site_includes: false,
            page_exists: true,
            latest_revision_id: Some(17),
            source_restricted: false,
            anonymous_can_view: true,
            source_exists: true,
        };
        assert!(cross_site_include_is_cacheable(public));

        for unavailable in [
            CrossSiteIncludeVisibility {
                site_exists: false,
                ..public
            },
            CrossSiteIncludeVisibility {
                site_blocks_cross_site_includes: true,
                ..public
            },
            CrossSiteIncludeVisibility {
                page_exists: false,
                ..public
            },
            CrossSiteIncludeVisibility {
                latest_revision_id: None,
                ..public
            },
            CrossSiteIncludeVisibility {
                source_restricted: true,
                ..public
            },
            CrossSiteIncludeVisibility {
                anonymous_can_view: false,
                ..public
            },
            CrossSiteIncludeVisibility {
                source_exists: false,
                ..public
            },
        ] {
            assert!(!cross_site_include_is_cacheable(unavailable));
        }
    }

    #[test]
    fn article_include_target_normalization_preserves_builtin_fallbacks() {
        assert_eq!(
            normalize_article_include_target(":other-site:component:license-box:"),
            Some(":other-site:component:license-box".to_owned()),
        );
        assert_eq!(
            normalize_article_include_target(":snippets:html5player"),
            Some(":snippets:html5player".to_owned()),
        );
        assert!(
            normalize_article_include_target(":other-site:component:box@rev=10")
                .is_none()
        );
        assert!(is_builtin_cross_site_include(
            &PageRef::parse_include(":snippets:html5player").unwrap()
        ));
        assert!(!is_builtin_cross_site_include(
            &PageRef::parse_include(":other-site:component:license-box").unwrap()
        ));
    }

    #[test]
    fn eligible_article_cache_key_changes_with_public_content_cache_fence() {
        let key = |public_content_cache_fence| {
            format_article_page_cache_key_if_source_eligible(
                Some("Cache-safe imported article."),
                None,
                Layout::Wikijump,
                "current-site",
                ArticlePageCacheKeyParts {
                    site_id: 7,
                    page_id: 11,
                    latest_revision_id: 13,
                    page_updated_at: 17,
                    public_content_cache_fence,
                    permission_fence: "site=19,user=23",
                    template_source_hash: None,
                    compiled_body_html_hash: Some(&[0x01, 0x23]),
                    compiled_body_styles_hash: Some(&[0x34]),
                    compiled_top_bar_html_hash: Some(&[0x45]),
                    compiled_side_bar_html_hash: Some(&[0x67]),
                    route_slug: "category:article",
                    page_extra: "",
                    locales: "en",
                    theme_fingerprint: &[0xaa],
                },
                None,
            )
            .expect("static imported article source must remain cache-eligible")
        };

        assert_ne!(key("41"), key("42"));
    }

    #[test]
    fn article_page_cache_key_source_gate_allows_anonymous_safe_sources() {
        for source in [
            "Plain imported page text.\n\n[[div]]Static[[/div]]",
            "[[code]]\n[[module CountPages category=\"news\"]]%%total%%[[/module]]\n[[/code]]",
            "[[module CountPages]][[/module]]",
            "[[*user example]]",
            "[[[empty-label|]]]",
            "[[code]]\n[[module PagesByTag tag=\"alpha\"]]\n[[/code]]",
        ] {
            let key = format_article_page_cache_key_if_source_eligible(
                Some(source),
                None,
                Layout::Wikidot,
                "current-site",
                ArticlePageCacheKeyParts {
                    site_id: 7,
                    page_id: 11,
                    latest_revision_id: 13,
                    page_updated_at: 17,
                    public_content_cache_fence: "29",
                    permission_fence: "site=19,user=23",
                    template_source_hash: None,
                    compiled_body_html_hash: Some(&[0x01, 0x23]),
                    compiled_body_styles_hash: Some(&[0x34]),
                    compiled_top_bar_html_hash: Some(&[0x45]),
                    compiled_side_bar_html_hash: Some(&[0x67]),
                    route_slug: "start",
                    page_extra: "noredirect",
                    locales: "en,ja",
                    theme_fingerprint: &[0xaa],
                },
                Some(&[0xbb]),
            );

            assert_eq!(
                key.as_deref(),
                Some(
                    format!("deepwell:article-view:page:v{DEEPWELL_RENDERER_EPOCH}:site=7:page=11:rev=13:updated=17:public=29:permission=site=19,user=23:template=:body=0123:styles=34:top=45:side=67:slug=7374617274:extra=6e6f7265646972656374:locales=656e2c6a61:theme=aa")
                ).as_deref(),
                "{source}",
            );
        }
    }

    #[test]
    fn article_page_cache_metadata_is_an_input_only_for_conditional_css() {
        let parts = || ArticlePageCacheKeyParts {
            site_id: 7,
            page_id: 11,
            latest_revision_id: 13,
            page_updated_at: 17,
            public_content_cache_fence: "29",
            permission_fence: "site=19,user=23",
            template_source_hash: None,
            compiled_body_html_hash: Some(&[0x01, 0x23]),
            compiled_body_styles_hash: Some(&[0x34]),
            compiled_top_bar_html_hash: Some(&[0x45]),
            compiled_side_bar_html_hash: Some(&[0x67]),
            route_slug: "start",
            page_extra: "",
            locales: "en",
            theme_fingerprint: &[0xaa],
        };
        let conditional =
            "[[module CSS show=\"iftags:+alpha\"]]\n.x { color: red; }\n[[/module]]";
        let boolean = "[[module CSS show=\"true\"]]\n.x { color: red; }\n[[/module]]";
        let key = |source, metadata| {
            format_article_page_cache_key_if_source_eligible(
                Some(source),
                None,
                Layout::Wikijump,
                "current-site",
                parts(),
                metadata,
            )
            .expect("CSS module sources must remain cache-eligible")
        };

        let conditional_a = key(conditional, Some(&[0x01]));
        let conditional_b = key(conditional, Some(&[0x02]));
        assert_ne!(conditional_a, conditional_b);
        assert!(conditional_a.contains(":metadata=01"));
        assert!(conditional_b.contains(":metadata=02"));

        assert_eq!(key(boolean, Some(&[0x01])), key(boolean, Some(&[0x02])),);
        assert!(!key(boolean, Some(&[0x01])).contains(":metadata="));
    }

    #[test]
    fn page_metadata_cache_fingerprint_tracks_tags_and_category() {
        let tags = || vec!["alpha".to_owned(), "beta".to_owned()];
        let base = page_metadata_cache_fingerprint(&tags(), "fragment");
        assert_eq!(
            base,
            page_metadata_cache_fingerprint(
                &["beta".to_owned(), "alpha".to_owned()],
                "fragment",
            ),
        );
        assert_ne!(
            base,
            page_metadata_cache_fingerprint(&["alpha".to_owned()], "fragment"),
        );
        assert_ne!(base, page_metadata_cache_fingerprint(&tags(), "other"));
        assert_ne!(base, page_metadata_cache_fingerprint(&tags(), "_default"));
    }

    #[test]
    fn article_page_cache_key_source_gate_denies_missing_or_unsafe_source() {
        let parts = ArticlePageCacheKeyParts {
            site_id: 7,
            page_id: 11,
            latest_revision_id: 13,
            page_updated_at: 17,
            public_content_cache_fence: "29",
            permission_fence: "site=19,user=23",
            template_source_hash: None,
            compiled_body_html_hash: None,
            compiled_body_styles_hash: None,
            compiled_top_bar_html_hash: None,
            compiled_side_bar_html_hash: None,
            route_slug: "start",
            page_extra: "",
            locales: "en",
            theme_fingerprint: &[0xaa],
        };

        assert_eq!(
            format_article_page_cache_key_if_source_eligible(
                None,
                None,
                Layout::Wikijump,
                "current-site",
                parts,
                None,
            ),
            None
        );

        for source in [
            "[[module CountPages category=\"news\"]]%%total%%[[/module]]",
            "[[module CountPages offset=\"@URL|1\"]][[/module]]",
            "[[module CountPages tags=\"@URL\"]]%%total%%[[/module]]",
            "[[module ListPages order=\"random\"]]%%title%%[[/module]]",
            "Request value @URL|0",
            "[[module UnknownWidget]]",
            "[[module LoggedOut]]\nsecret\n[[/module]]",
            "[[module]]",
            "[[module ChildPages]]",
            "[[module PagesByTag tag=\"alpha\"]]",
            "[[module PagesByTag tag=\"alpha\" limit=\"5\"]]",
        ] {
            let parts = ArticlePageCacheKeyParts {
                site_id: 7,
                page_id: 11,
                latest_revision_id: 13,
                page_updated_at: 17,
                public_content_cache_fence: "29",
                permission_fence: "site=19,user=23",
                template_source_hash: None,
                compiled_body_html_hash: None,
                compiled_body_styles_hash: None,
                compiled_top_bar_html_hash: None,
                compiled_side_bar_html_hash: None,
                route_slug: "start",
                page_extra: "",
                locales: "en",
                theme_fingerprint: &[0xaa],
            };

            assert_eq!(
                format_article_page_cache_key_if_source_eligible(
                    Some(source),
                    None,
                    Layout::Wikijump,
                    "current-site",
                    parts,
                    None,
                ),
                None,
                "{source}",
            );
        }
    }

    #[test]
    fn article_page_cache_key_source_gate_classifies_page_and_template_sources() {
        let parts = || ArticlePageCacheKeyParts {
            site_id: 7,
            page_id: 11,
            latest_revision_id: 13,
            page_updated_at: 17,
            public_content_cache_fence: "29",
            permission_fence: "site=19,user=23",
            template_source_hash: None,
            compiled_body_html_hash: None,
            compiled_body_styles_hash: None,
            compiled_top_bar_html_hash: None,
            compiled_side_bar_html_hash: None,
            route_slug: "category:article",
            page_extra: "",
            locales: "en",
            theme_fingerprint: &[0xaa],
        };
        let request_dependent_list_pages =
            "[[module ListPages offset=\"@URL|1\"]]%%title_linked%%[[/module]]";
        let split_request_dependent_template =
            "[[module ListPages offset=\"@U%%content%%\"]]%%title_linked%%[[/module]]";

        assert!(
            format_article_page_cache_key_if_source_eligible(
                Some("cache-safe page source"),
                Some("cache-safe template\n%%content%%"),
                Layout::Wikijump,
                "current-site",
                parts(),
                None,
            )
            .is_some(),
        );
        assert_eq!(
            format_article_page_cache_key_if_source_eligible(
                Some(request_dependent_list_pages),
                None,
                Layout::Wikijump,
                "current-site",
                parts(),
                None,
            ),
            None,
        );
        assert_eq!(
            format_article_page_cache_key_if_source_eligible(
                Some("cache-safe page source"),
                Some(request_dependent_list_pages),
                Layout::Wikijump,
                "current-site",
                parts(),
                None,
            ),
            None,
        );
        assert_eq!(
            format_article_page_cache_key_if_source_eligible(
                Some("RL|1"),
                Some(split_request_dependent_template),
                Layout::Wikijump,
                "current-site",
                parts(),
                None,
            ),
            None,
        );
    }

    #[test]
    fn article_page_cache_key_gate_denies_pinned_includes_only_under_wikijump_layout() {
        let parts = || ArticlePageCacheKeyParts {
            site_id: 7,
            page_id: 11,
            latest_revision_id: 13,
            page_updated_at: 17,
            public_content_cache_fence: "29",
            permission_fence: "site=19,user=23",
            template_source_hash: None,
            compiled_body_html_hash: None,
            compiled_body_styles_hash: None,
            compiled_top_bar_html_hash: None,
            compiled_side_bar_html_hash: None,
            route_slug: "start",
            page_extra: "",
            locales: "en",
            theme_fingerprint: &[0xaa],
        };
        for source in [
            "[[include component:license-box@rev=0]]\nBody text.",
            "[[include component:license-box]]",
        ] {
            assert_eq!(
                format_article_page_cache_key_if_source_eligible(
                    Some(source),
                    None,
                    Layout::Wikijump,
                    "current-site",
                    parts(),
                    None,
                ),
                None,
            );
            assert!(
                format_article_page_cache_key_if_source_eligible(
                    Some(source),
                    None,
                    Layout::Wikidot,
                    "current-site",
                    parts(),
                    None,
                )
                .is_some(),
            );
        }
        assert_eq!(
            format_article_page_cache_key_if_source_eligible(
                Some("cache-safe page source"),
                Some("[[include component:license-box@rev=0]]\n%%content%%"),
                Layout::Wikijump,
                "current-site",
                parts(),
                None,
            ),
            None,
        );
    }

    #[test]
    fn article_page_cache_key_gate_denies_includes_from_other_sites() {
        let parts = || ArticlePageCacheKeyParts {
            site_id: 7,
            page_id: 11,
            latest_revision_id: 13,
            page_updated_at: 17,
            public_content_cache_fence: "29",
            permission_fence: "site=19,user=23",
            template_source_hash: None,
            compiled_body_html_hash: None,
            compiled_body_styles_hash: None,
            compiled_top_bar_html_hash: None,
            compiled_side_bar_html_hash: None,
            route_slug: "start",
            page_extra: "",
            locales: "en",
            theme_fingerprint: &[0xaa],
        };
        // The key carries only the current site's revision and fences, so a
        // page including content from another site is never eligible, under
        // either layout.
        for layout in [Layout::Wikijump, Layout::Wikidot] {
            assert_eq!(
                format_article_page_cache_key_if_source_eligible(
                    Some("[[include :other-site:component:license-box]]\nBody text."),
                    None,
                    layout,
                    "current-site",
                    parts(),
                    None,
                ),
                None,
            );
        }
        // An include naming the current site, or a plain same-site include,
        // stays eligible.
        for source in [
            "[[include :current-site:component:license-box]]\nBody text.",
            "[[include component:license-box]]\nBody text.",
        ] {
            assert!(
                format_article_page_cache_key_if_source_eligible(
                    Some(source),
                    None,
                    Layout::Wikidot,
                    "current-site",
                    parts(),
                    None,
                )
                .is_some(),
                "{source}",
            );
        }
        // A cross-site include arriving through the template is denied too.
        assert_eq!(
            format_article_page_cache_key_if_source_eligible(
                Some("cache-safe page source"),
                Some("[[include :other-site:component:license-box]]\n%%content%%"),
                Layout::Wikidot,
                "current-site",
                parts(),
                None,
            ),
            None,
        );
    }

    #[test]
    fn article_page_cache_eligibility_allows_anonymous_safe_sources() {
        for source in [
            "Plain imported page text.\n\n[[div]]Static[[/div]]",
            "[[include component:license-box]]",
            "[[code]]\n[[module CountPages category=\"news\"]]%%total%%[[/module]]\n[[/code]]",
            "[[module CountPages]][[/module]]",
            "[[module ListPages category=\"fragment\" order=\"name\" perPage=\"20\"]]%%title%%[[/module]]",
            "[[*user example]]",
            "[[code]]\n[[module PagesByTag tag=\"alpha\"]]\n[[/code]]",
            "[[gallery]]",
            "[[code]]\n[[gallery]]\n[[/code]]",
            "A[[gallery]]B",
        ] {
            assert!(anonymous_article_cache_source_eligible(source), "{source}");
        }
    }

    #[test]
    fn article_page_cache_eligibility_denies_unsafe_or_unverified_sources() {
        for source in [
            "[[module CountPages category=\"news\"]]%%total%%[[/module]]",
            "[[module CountPages offset=\"@URL|1\"]][[/module]]",
            "[[module CountPages tags=\"@URL\"]]%%total%%[[/module]]",
            "[[module ListPages order=\"random\"]]%%title%%[[/module]]",
            "Request value @URL|0",
            "[[module Members]]",
            "[[module NewPage]]",
            "[[module Clone]]",
            "[[module UnknownWidget]]",
            "[[module]]",
            "[[module ChildPages]]",
            "[[module PagesByTag tag=\"alpha\"]]",
            "[[module PagesByTag tag=\"alpha\" limit=\"5\"]]",
            "[[module NextPage by=\"title\"]]%%linked_title%%[[/module]]",
        ] {
            assert!(!anonymous_article_cache_source_eligible(source));
        }
    }

    #[test]
    fn article_page_cache_denies_random_redirect_helpers() {
        let helper = "[[module ListPages category=\"_default\" order=\"random\" limit=\"1\" tag=\"scp\"]]\n[[include :snippets:redirect url=%%link%%]]\n[[/module]]\n";
        assert!(!anonymous_article_cache_source_eligible(helper), "{helper}");
    }

    #[test]
    fn article_page_cache_allows_the_rating_widget_for_anonymous_viewers() {
        for source in ["[[module Rate]]", "Text\n\n[[module Rate]]\n\nmore text"] {
            assert!(anonymous_article_cache_source_eligible(source), "{source}");
        }
        for source in ["[[module Rate]]\n[[module NewPage]]", "[[module NewPage]]"] {
            assert!(!anonymous_article_cache_source_eligible(source), "{source}");
        }
    }

    #[test]
    fn list_pages_cache_eligibility_uses_the_short_dynamic_ttl() {
        assert_eq!(
            anonymous_article_cache_eligibility("plain cache-safe source"),
            Some(AnonymousArticleCacheEligibility::Static),
        );
        assert_eq!(
            anonymous_article_cache_eligibility(
                "[[module ListPages category=\"fragment\" order=\"rating desc\" perPage=\"20\"]]%%title_linked%%[[/module]]",
            ),
            Some(AnonymousArticleCacheEligibility::DynamicListPages),
        );
        assert_eq!(
            AnonymousArticleCacheEligibility::DynamicListPages.ttl_seconds(),
            60,
        );
        assert!(
            AnonymousArticleCacheEligibility::DynamicListPages.ttl_seconds()
                < AnonymousArticleCacheEligibility::Static.ttl_seconds(),
        );
    }

    #[test]
    fn list_pages_cache_eligibility_denies_mixed_or_random_runtime_shapes() {
        for source in [
            "[[module ListPages order=\"random\"]]%%title%%[[/module]]",
            "[[module ListPages]]%%title%%[[/module]]\n[[module TagCloud]]",
            "[[module ListPages]]%%title%%[[/module]]\n[[module CountPages]][[/module]]",
            "[[module ListPages offset=\"@URL|1\"]]%%title%%[[/module]]",
        ] {
            assert_eq!(
                anonymous_article_cache_eligibility(source),
                None,
                "{source}",
            );
        }
    }

    #[test]
    fn article_page_cache_key_changes_with_theme_fingerprint() {
        let key = |theme_fingerprint: &[u8]| {
            format_article_page_cache_key(
                ArticlePageCacheKeyParts {
                    site_id: 7,
                    page_id: 11,
                    latest_revision_id: 13,
                    page_updated_at: 17,
                    public_content_cache_fence: "29",
                    permission_fence: "site=19,user=23",
                    template_source_hash: None,
                    compiled_body_html_hash: Some(&[0x01, 0x23]),
                    compiled_body_styles_hash: Some(&[0x34]),
                    compiled_top_bar_html_hash: Some(&[0x45]),
                    compiled_side_bar_html_hash: Some(&[0x67]),
                    route_slug: "category:article",
                    page_extra: "",
                    locales: "en",
                    theme_fingerprint,
                },
                None,
            )
        };

        assert_ne!(key(&[0x01]), key(&[0x02]));
    }

    #[test]
    fn category_theme_fingerprint_tracks_stored_theme_fields() {
        let row = |slug: &str, kind: &str, url: Option<&str>, css: Option<&str>| {
            CategoryThemeRow {
                slug: slug.to_owned(),
                theme_kind: kind.to_owned(),
                theme_builtin_id: None,
                theme_external_url: url.map(|v| v.to_owned()),
                theme_custom_css: css.map(|v| v.to_owned()),
                layout: None,
            }
        };
        let base = vec![
            row("news", "inherit", None, None),
            row("_default", "built_in", None, None),
        ];
        let base_fp = category_theme_fingerprint(&base, "news");

        assert_eq!(base_fp, category_theme_fingerprint(&base, "news"));

        let kind_changed = vec![
            row(
                "news",
                "external",
                Some("https://example.com/theme.css"),
                None,
            ),
            row("_default", "built_in", None, None),
        ];
        assert_ne!(base_fp, category_theme_fingerprint(&kind_changed, "news"));

        let url_changed = vec![
            row(
                "news",
                "external",
                Some("https://example.com/other.css"),
                None,
            ),
            row("_default", "built_in", None, None),
        ];
        assert_ne!(
            category_theme_fingerprint(&kind_changed, "news"),
            category_theme_fingerprint(&url_changed, "news"),
        );

        let default_css_changed = vec![
            row("news", "inherit", None, None),
            row("_default", "custom", None, Some("body { color: red; }")),
        ];
        assert_ne!(
            base_fp,
            category_theme_fingerprint(&default_css_changed, "news"),
        );

        let default_only = vec![row("_default", "built_in", None, None)];
        assert_eq!(
            category_theme_fingerprint(&default_only, "_default"),
            category_theme_fingerprint(&base, "_default"),
        );

        let inherited_page =
            page_theme_fingerprint("inherit", None, None, None, &base_fp);
        let overridden_page =
            page_theme_fingerprint("built_in", Some(2), None, None, &base_fp);
        assert_eq!(
            inherited_page,
            page_theme_fingerprint("inherit", None, None, None, &base_fp)
        );
        assert_ne!(inherited_page, overridden_page);
    }

    #[tokio::test]
    async fn article_cache_metadata_denies_missing_cross_site_include_pages() {
        use super::super::service::page_text_batch_tests::read_view;
        use sea_orm::{IntoMockRow, Value};
        use std::collections::BTreeMap;

        let key_row = BTreeMap::from([
            ("page_id", Value::from(11_i64)),
            ("site_slug", Value::from("current-site")),
            ("page_slug", Value::from("start")),
            (
                "page_updated_at",
                Value::TimeDateTimeWithTimeZone(Some(OffsetDateTime::UNIX_EPOCH)),
            ),
            ("latest_revision_id", Value::from(13_i64)),
            ("from_wikidot", Value::from(true)),
            ("page_layout", Value::String(None)),
            ("site_layout", Value::String(None)),
            ("theme_kind", Value::from("inherit")),
            ("theme_builtin_id", Value::BigInt(None)),
            ("theme_external_url", Value::String(None)),
            ("theme_custom_css", Value::String(None)),
            ("compiled_body_html_hash", Value::Bytes(None)),
            ("compiled_body_styles_hash", Value::Bytes(None)),
            ("compiled_top_bar_html_hash", Value::Bytes(None)),
            ("compiled_side_bar_html_hash", Value::Bytes(None)),
            (
                "revision_tags",
                Value::Array(sea_orm::sea_query::ArrayType::String, None),
            ),
            (
                "source_contents",
                Value::from("[[include :missing-site:component:license-box]]\nBody."),
            ),
        ])
        .into_mock_row();
        let (metadata, _queries) = read_view(
            [
                vec![key_row],
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ],
            async |ctx| {
                ArticlePageCache::metadata(
                    ctx,
                    ArticlePageCacheMetadataInput {
                        page_view: &GetPageView {
                            site_id: 1,
                            session_token: None,
                            route: None,
                            locales: vec!["en".to_owned()],
                        },
                        public_content_cache_fence: Some("29".to_owned()),
                    },
                )
                .await
            },
        )
        .await;
        assert!(metadata.unwrap().is_none());
    }
}
