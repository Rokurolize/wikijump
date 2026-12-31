/*
 * services/link/resolver.rs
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

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::alias::{self, Entity as Alias};
use crate::models::page::{self, Entity as Page};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::models::site::{self, Entity as Site};
use crate::services::ServiceContext;
use crate::services::render::{ViewablePageRef, view_decisions_for_scanned_pages};
use crate::types::{AliasType, ConnectionType};
use crate::utils::trim_default;
use ftml::data::PageRef;
use ftml::render::PageExistenceResolver;
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter, QuerySelect};
use std::collections::{BTreeMap, HashMap, HashSet};

const CROSS_SITE_MISSING_PREFIX: &str = "\u{1f}wikijump-cross-site\u{1f}";

pub(super) struct ResolvedConnectionCounts {
    pub present: HashMap<(i64, ConnectionType), i32>,
    pub missing: HashMap<(i64, String, ConnectionType), i32>,
}

#[derive(Debug, Clone, Hash, PartialEq, Eq)]
struct ReferenceLookup {
    site_slug: Option<String>,
    page_slug: String,
}

impl ReferenceLookup {
    fn from_page_ref(page_ref: &PageRef) -> Self {
        Self {
            site_slug: page_ref.site.clone(),
            page_slug: str!(trim_default(&page_ref.page)),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PageExistenceSnapshot {
    pages: HashMap<(String, String), bool>,
    titles: HashMap<(String, String), String>,
    current_page_images: Option<Vec<String>>,
}

impl PageExistenceSnapshot {
    pub(crate) fn known_page_exists(&self, site: &str, page: &str) -> Option<bool> {
        self.pages
            .get(&(str!(site), str!(trim_default(page))))
            .copied()
    }

    pub(crate) fn set_current_page_images(&mut self, images: Vec<String>) {
        self.current_page_images = Some(images);
    }

    #[cfg(test)]
    pub(crate) fn from_pages(
        pages: impl IntoIterator<Item = ((String, String), bool)>,
    ) -> Self {
        Self {
            pages: pages.into_iter().collect(),
            titles: HashMap::new(),
            current_page_images: None,
        }
    }
}

impl PageExistenceResolver for PageExistenceSnapshot {
    fn current_page_images(&self) -> Option<&[String]> {
        self.current_page_images.as_deref()
    }

    fn page_exists(&self, site: &str, page: &str) -> bool {
        self.known_page_exists(site, page).unwrap_or(false)
    }

    fn page_title(&self, site: &str, page: &str) -> Option<String> {
        self.titles
            .get(&(str!(site), str!(trim_default(page))))
            .cloned()
    }
}

#[derive(Debug, Default)]
struct ReferencePlan {
    counts: HashMap<ReferenceLookup, HashMap<(String, ConnectionType), i32>>,
}

impl ReferencePlan {
    fn from_batches<'a>(
        batches: impl IntoIterator<Item = (&'a [PageRef], ConnectionType)>,
    ) -> Self {
        let mut plan = Self::default();

        for (page_refs, connection_type) in batches {
            for page_ref in page_refs {
                let lookup = ReferenceLookup::from_page_ref(page_ref);
                let original_counts = plan.counts.entry(lookup).or_default();
                let count = original_counts
                    .entry((page_ref.page.clone(), connection_type))
                    .or_insert(0);
                *count += 1;
            }
        }

        plan
    }

    fn explicit_site_slugs(&self) -> HashSet<String> {
        self.counts
            .keys()
            .filter_map(|lookup| lookup.site_slug.clone())
            .collect()
    }

    fn page_slugs_by_site(
        &self,
        source_site_id: i64,
        explicit_sites: &HashMap<String, Option<i64>>,
    ) -> HashMap<i64, HashSet<String>> {
        let mut page_slugs_by_site = HashMap::<_, HashSet<_>>::new();

        for lookup in self.counts.keys() {
            let site_id = match &lookup.site_slug {
                None => Some(source_site_id),
                Some(site_slug) => explicit_sites.get(site_slug).copied().flatten(),
            };
            if let Some(site_id) = site_id {
                page_slugs_by_site
                    .entry(site_id)
                    .or_default()
                    .insert(lookup.page_slug.clone());
            }
        }

        page_slugs_by_site
    }

    fn finish(
        self,
        source_site_id: i64,
        explicit_sites: &HashMap<String, Option<i64>>,
        pages: &HashMap<(i64, String), i64>,
    ) -> ResolvedConnectionCounts {
        let mut present = HashMap::new();
        let mut missing = HashMap::new();

        for (lookup, original_counts) in self.counts {
            let resolved_site_id = match &lookup.site_slug {
                None => Some(source_site_id),
                Some(site_slug) => explicit_sites.get(site_slug).copied().flatten(),
            };

            let Some(resolved_site_id) = resolved_site_id else {
                let site_slug = lookup
                    .site_slug
                    .as_deref()
                    .expect("only explicit sites can fail resolution");
                for ((original_slug, connection_type), count) in original_counts {
                    let missing_slug = format!(
                        "{CROSS_SITE_MISSING_PREFIX}{site_slug}\u{1f}{original_slug}"
                    );
                    *missing
                        .entry((source_site_id, missing_slug, connection_type))
                        .or_insert(0) += count;
                }
                continue;
            };

            match pages.get(&(resolved_site_id, lookup.page_slug)) {
                Some(&page_id) => {
                    for ((_, connection_type), count) in original_counts {
                        *present.entry((page_id, connection_type)).or_insert(0) += count;
                    }
                }
                None => {
                    for ((original_slug, connection_type), count) in original_counts {
                        *missing
                            .entry((resolved_site_id, original_slug, connection_type))
                            .or_insert(0) += count;
                    }
                }
            }
        }

        ResolvedConnectionCounts { present, missing }
    }
}

pub(super) async fn resolve_page_existence(
    ctx: &ServiceContext<'_>,
    source_site_id: i64,
    source_site_slug: &str,
    page_refs: &[PageRef],
    viewer_user_id: Option<i64>,
) -> Result<PageExistenceSnapshot> {
    let lookups = page_refs
        .iter()
        .map(ReferenceLookup::from_page_ref)
        .collect::<HashSet<_>>();
    if lookups.is_empty() {
        return Ok(PageExistenceSnapshot::default());
    }

    let explicit_site_slugs = lookups
        .iter()
        .filter_map(|lookup| lookup.site_slug.clone())
        .collect();
    let explicit_sites = resolve_explicit_sites(ctx, explicit_site_slugs).await?;
    let mut page_slugs_by_site = HashMap::<_, HashSet<_>>::new();
    for lookup in &lookups {
        let site_id = match &lookup.site_slug {
            None => Some(source_site_id),
            Some(site_slug) => explicit_sites.get(site_slug).copied().flatten(),
        };
        if let Some(site_id) = site_id {
            page_slugs_by_site
                .entry(site_id)
                .or_default()
                .insert(lookup.page_slug.clone());
        }
    }
    let pages = resolve_pages(ctx, page_slugs_by_site).await?;
    let refs = pages
        .iter()
        .map(|page| ViewablePageRef {
            page_id: page.page_id,
            site_id: page.site_id,
            page_category_id: Some(page.page_category_id),
            slug: Some(page.slug.clone()),
        })
        .collect::<Vec<_>>();
    let decisions = view_decisions_for_scanned_pages(
        ctx,
        viewer_user_id,
        &refs,
        &mut BTreeMap::new(),
    )
    .await?;
    let pages = pages
        .into_iter()
        .zip(decisions)
        .filter_map(|(page, allowed)| allowed.then_some(page))
        .collect::<Vec<_>>();
    let titles = resolve_latest_titles(ctx, &pages).await?;
    let pages = pages
        .into_iter()
        .map(|page| ((page.site_id, page.slug), page.page_id))
        .collect();

    Ok(finish_page_existence(
        source_site_id,
        source_site_slug,
        lookups,
        &explicit_sites,
        &pages,
        &titles,
    ))
}

#[derive(sea_orm::FromQueryResult)]
struct LinkedPage {
    page_id: i64,
    site_id: i64,
    page_category_id: i64,
    slug: String,
    latest_revision_id: Option<i64>,
}

async fn resolve_latest_titles(
    ctx: &ServiceContext<'_>,
    pages: &[LinkedPage],
) -> Result<HashMap<(i64, String), String>> {
    let mut revision_ids = pages
        .iter()
        .filter_map(|page| page.latest_revision_id)
        .collect::<Vec<_>>();
    let mut titles = HashMap::with_capacity(revision_ids.len());
    if let Some(batch) = ctx.render_ahead_cache()
        && let Ok(cache) = batch.linked_titles.lock()
    {
        revision_ids.retain(|id| {
            if let Some(title) = cache.get(id) {
                titles.insert(*id, title.clone());
                false
            } else {
                true
            }
        });
    }
    if !revision_ids.is_empty() {
        let fresh = PageRevision::find()
            .select_only()
            .column(page_revision::Column::RevisionId)
            .column(page_revision::Column::Title)
            .filter(page_revision::Column::RevisionId.is_in(revision_ids))
            .into_tuple::<(i64, String)>()
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load linked page titles", ErrorType::PageRevision)
            })?;
        if let Some(batch) = ctx.render_ahead_cache()
            && let Ok(mut cache) = batch.linked_titles.lock()
        {
            let capacity = 8192usize.saturating_sub(cache.len());
            cache.extend(
                fresh
                    .iter()
                    .filter(|(_, title)| title.len() <= 1024)
                    .take(capacity)
                    .cloned(),
            );
        }
        titles.extend(fresh);
    }
    Ok(pages
        .iter()
        .filter_map(|page| {
            let title = titles.get(&page.latest_revision_id?)?.trim();
            (!title.is_empty())
                .then(|| ((page.site_id, page.slug.clone()), title.to_owned()))
        })
        .collect())
}

fn finish_page_existence(
    source_site_id: i64,
    source_site_slug: &str,
    lookups: HashSet<ReferenceLookup>,
    explicit_sites: &HashMap<String, Option<i64>>,
    pages: &HashMap<(i64, String), i64>,
    page_titles: &HashMap<(i64, String), String>,
) -> PageExistenceSnapshot {
    let mut titles = HashMap::new();
    let pages = lookups
        .into_iter()
        .map(|lookup| {
            let rendered_site = lookup.site_slug.as_deref().unwrap_or(source_site_slug);
            let resolved_site_id = match &lookup.site_slug {
                None => Some(source_site_id),
                Some(site_slug) => explicit_sites.get(site_slug).copied().flatten(),
            };
            let exists = resolved_site_id.is_some_and(|site_id| {
                pages.contains_key(&(site_id, lookup.page_slug.clone()))
            });
            if let Some(title) = resolved_site_id
                .and_then(|site_id| page_titles.get(&(site_id, lookup.page_slug.clone())))
            {
                titles.insert(
                    (str!(rendered_site), lookup.page_slug.clone()),
                    title.clone(),
                );
            }
            ((str!(rendered_site), lookup.page_slug), exists)
        })
        .collect();
    PageExistenceSnapshot {
        pages,
        titles,
        current_page_images: None,
    }
}

pub(super) async fn resolve_connection_counts<'a>(
    ctx: &ServiceContext<'_>,
    source_site_id: i64,
    batches: impl IntoIterator<Item = (&'a [PageRef], ConnectionType)>,
) -> Result<ResolvedConnectionCounts> {
    let plan = ReferencePlan::from_batches(batches);
    let make_error = || {
        Error::new(
            format!("failed to batch-resolve connections for site ID {source_site_id}"),
            ErrorType::PageLink,
        )
    };

    let explicit_sites = resolve_explicit_sites(ctx, plan.explicit_site_slugs())
        .await
        .or_raise(make_error)?;
    let page_slugs_by_site = plan.page_slugs_by_site(source_site_id, &explicit_sites);
    let pages = resolve_pages(ctx, page_slugs_by_site)
        .await
        .or_raise(make_error)?
        .into_iter()
        .map(|page| ((page.site_id, page.slug), page.page_id))
        .collect();

    Ok(plan.finish(source_site_id, &explicit_sites, &pages))
}

async fn resolve_explicit_sites(
    ctx: &ServiceContext<'_>,
    site_slugs: HashSet<String>,
) -> Result<HashMap<String, Option<i64>>> {
    if site_slugs.is_empty() {
        return Ok(HashMap::new());
    }

    let txn = ctx.transaction();
    let make_error = || Error::new("failed to batch-resolve sites", ErrorType::PageLink);
    let site_slugs = site_slugs.into_iter().collect::<Vec<_>>();
    let aliases = Alias::find()
        .filter(alias::Column::AliasType.eq(AliasType::Site))
        .filter(alias::Column::Slug.is_in(site_slugs.clone()))
        .all(txn)
        .await
        .or_raise(make_error)?;
    let aliases_by_slug = aliases
        .into_iter()
        .map(|alias| (alias.slug, alias.target_id))
        .collect::<HashMap<_, _>>();
    let alias_target_ids = aliases_by_slug.values().copied().collect::<HashSet<_>>();
    let direct_slugs = site_slugs
        .iter()
        .filter(|slug| !aliases_by_slug.contains_key(*slug))
        .cloned()
        .collect::<HashSet<_>>();

    let mut condition = Condition::any();
    if !alias_target_ids.is_empty() {
        condition = condition.add(site::Column::SiteId.is_in(alias_target_ids));
    }
    if !direct_slugs.is_empty() {
        condition = condition.add(
            Condition::all()
                .add(site::Column::Slug.is_in(direct_slugs.clone()))
                .add(site::Column::DeletedAt.is_null()),
        );
    }

    let sites = Site::find()
        .filter(condition)
        .all(txn)
        .await
        .or_raise(make_error)?;
    let sites_by_id = sites
        .iter()
        .map(|site| (site.site_id, site.site_id))
        .collect::<HashMap<_, _>>();
    let sites_by_slug = sites
        .iter()
        .filter(|site| site.deleted_at.is_none() && direct_slugs.contains(&site.slug))
        .map(|site| (site.slug.clone(), site.site_id))
        .collect::<HashMap<_, _>>();

    Ok(site_slugs
        .into_iter()
        .map(|site_slug| {
            let site_id = match aliases_by_slug.get(&site_slug) {
                Some(target_id) => sites_by_id.get(target_id).copied(),
                None => sites_by_slug.get(&site_slug).copied(),
            };
            (site_slug, site_id)
        })
        .collect())
}

async fn resolve_pages(
    ctx: &ServiceContext<'_>,
    page_slugs_by_site: HashMap<i64, HashSet<String>>,
) -> Result<Vec<LinkedPage>> {
    if page_slugs_by_site.is_empty() {
        return Ok(Vec::new());
    }

    let condition = page_slugs_by_site.into_iter().fold(
        Condition::any(),
        |condition, (site_id, page_slugs)| {
            condition.add(Condition::all().add(page::Column::SiteId.eq(site_id)).add(
                sea_query::Expr::cust_with_values(
                    "page.slug = ANY($1::text[])",
                    [Vec::from_iter(page_slugs)],
                ),
            ))
        },
    );
    let pages = Page::find()
        .select_only()
        .columns([
            page::Column::PageId,
            page::Column::SiteId,
            page::Column::PageCategoryId,
            page::Column::Slug,
            page::Column::LatestRevisionId,
        ])
        .filter(condition)
        .filter(page::Column::DeletedAt.is_null())
        .into_model::<LinkedPage>()
        .all(ctx.transaction())
        .await
        .or_raise(|| Error::new("failed to batch-resolve pages", ErrorType::PageLink))?;

    Ok(pages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::RenderAheadCache;
    use crate::services::context::test_database::{TestDatabase, row};
    use crate::services::context::test_state::{sample_page, sample_site};
    use crate::types::{Action, Resource};
    use ftml::data::PageRef;
    use sea_orm::{MockRow, Value};
    use std::sync::Arc;
    use time::OffsetDateTime;

    #[test]
    fn repeated_explicit_references_share_one_lookup_and_keep_count() {
        let mut references = vec![PageRef::page_and_site("test", "target"); 175];
        references.push(PageRef {
            site: Some(str!("test")),
            page: str!("_default:target"),
            extra: None,
        });
        let plan = ReferencePlan::from_batches([(
            references.as_slice(),
            ConnectionType::IncludeMessy,
        )]);

        assert_eq!(plan.explicit_site_slugs(), HashSet::from([str!("test")]));

        let explicit_sites = HashMap::from([(str!("test"), Some(7))]);
        let pages = HashMap::from([((7, str!("target")), 11)]);
        let counts = plan.finish(3, &explicit_sites, &pages);
        assert_eq!(
            counts.present,
            HashMap::from([((11, ConnectionType::IncludeMessy), 176)])
        );
    }

    #[test]
    fn page_existence_snapshot_preserves_reference_site_and_normalizes_page() {
        let refs = [
            PageRef::page_only("local#section"),
            PageRef::page_only("_default:default"),
            PageRef::page_only("deleted"),
            PageRef::page_and_site("alias", "remote/edit"),
            PageRef::page_and_site("missing-site", "remote"),
        ];
        let lookups = refs.iter().map(ReferenceLookup::from_page_ref).collect();
        let explicit_sites =
            HashMap::from([(str!("alias"), Some(9)), (str!("missing-site"), None)]);
        let pages = HashMap::from([
            ((3, str!("local")), 1),
            ((3, str!("default")), 2),
            ((9, str!("remote")), 3),
        ]);

        let snapshot = finish_page_existence(
            3,
            "source",
            lookups,
            &explicit_sites,
            &pages,
            &HashMap::new(),
        );

        assert!(snapshot.page_exists("source", "local"));
        assert!(snapshot.page_exists("source", "_default:default"));
        assert!(!snapshot.page_exists("source", "deleted"));
        assert!(snapshot.page_exists("alias", "remote"));
        assert!(!snapshot.page_exists("missing-site", "remote"));
        assert!(!snapshot.page_exists("source", "unqueried"));
    }
    #[test]
    fn current_page_images_are_unknown_until_they_are_set() {
        let mut snapshot = PageExistenceSnapshot::default();
        assert_eq!(snapshot.current_page_images(), None);
        snapshot.set_current_page_images(vec![str!("statue.jpg")]);
        assert_eq!(
            snapshot.current_page_images(),
            Some(&[str!("statue.jpg")][..])
        );
    }

    fn linked_page(
        page_id: i64,
        site_id: i64,
        slug: &str,
        latest_revision_id: Option<i64>,
    ) -> page::Model {
        page::Model {
            page_id,
            site_id,
            slug: str!(slug),
            latest_revision_id,
            ..sample_page()
        }
    }

    fn title(revision_id: i64, title: &str) -> MockRow {
        row([("0", Value::from(revision_id)), ("1", Value::from(title))])
    }

    fn renamed_site_alias() -> alias::Model {
        alias::Model {
            alias_id: 1,
            alias_type: AliasType::Site,
            created_at: OffsetDateTime::UNIX_EPOCH,
            created_by: 1,
            target_id: 9,
            slug: str!("old-name"),
        }
    }

    fn site(site_id: i64, slug: &str) -> site::Model {
        site::Model {
            site_id,
            slug: str!(slug),
            ..sample_site()
        }
    }

    fn linked_sites() -> TestDatabase {
        TestDatabase::new()
            .rows("FROM \"alias\"", [renamed_site_alias()])
            .rows(
                ["FROM \"site\"", "\"slug\" IN"],
                [site(9, "new-name"), site(8, "direct")],
            )
            .rows("FROM \"site\"", [sample_site()])
            .rows(
                ["FROM \"page\"", "page.slug = ANY"],
                [
                    linked_page(10, 1, "sample", Some(20)),
                    linked_page(11, 1, "_admin", Some(21)),
                    linked_page(12, 9, "remote", None),
                ],
            )
            .rows("FROM \"page_revision\"", [title(20, " Sample title ")])
            .grants([(Resource::Page, Action::View)])
    }

    #[tokio::test]
    async fn linked_pages_exist_only_when_the_reader_may_view_them() {
        let refs = [
            PageRef::page_only("sample"),
            PageRef::page_only("_admin"),
            PageRef::page_and_site("old-name", "remote"),
            PageRef::page_and_site("direct", "absent"),
            PageRef::page_and_site("nowhere", "page"),
        ];
        let runtime = linked_sites().start().await;
        let snapshot =
            resolve_page_existence(&runtime.ctx(), 1, "test-site", &refs, Some(1))
                .await
                .unwrap();

        for (site, page, expected) in [
            ("test-site", "sample", Some(true)),
            ("test-site", "_admin", Some(false)),
            ("old-name", "remote", Some(true)),
            ("direct", "absent", Some(false)),
            ("nowhere", "page", Some(false)),
            ("test-site", "unqueried", None),
        ] {
            assert_eq!(snapshot.known_page_exists(site, page), expected, "{page}");
        }
        assert_eq!(
            snapshot.page_title("test-site", "_default:sample"),
            Some(str!("Sample title"))
        );
        assert_eq!(snapshot.page_title("old-name", "remote"), None);
        assert_eq!(
            runtime.count(["FROM \"page_revision\"", "\"revision_id\" IN (20)"]),
            1
        );

        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                resolve_page_existence(ctx, 1, "test-site", &refs, Some(1)).await
            })
            .await;
        assert!(failed >= 5);
    }

    #[tokio::test]
    async fn a_page_without_links_asks_the_database_nothing() {
        let runtime = TestDatabase::new().start().await;
        let ctx = runtime.ctx();
        let snapshot = resolve_page_existence(&ctx, 1, "test-site", &[], None)
            .await
            .unwrap();
        assert_eq!(snapshot.known_page_exists("test-site", "sample"), None);
        let counts = resolve_connection_counts(&ctx, 1, []).await.unwrap();
        assert_eq!(counts.present, HashMap::new());
        assert_eq!(counts.missing, HashMap::new());
        assert_eq!(runtime.statements(), ["BEGIN"]);
    }

    #[tokio::test]
    async fn connections_are_counted_by_target_page_or_by_missing_slug() {
        let links = [
            PageRef::page_only("sample"),
            PageRef::page_only("sample"),
            PageRef::page_only("gone"),
            PageRef::page_and_site("old-name", "remote"),
            PageRef::page_and_site("direct", "absent"),
            PageRef::page_and_site("nowhere", "lost"),
        ];
        let includes = [PageRef::page_only("sample")];
        let resolve = async |ctx: &ServiceContext<'_>| {
            let batches = [
                (&links[..], ConnectionType::Link),
                (&includes[..], ConnectionType::IncludeMessy),
            ];
            resolve_connection_counts(ctx, 1, batches).await
        };
        let runtime = linked_sites().start().await;
        let counts = resolve(&runtime.ctx()).await.unwrap();

        assert_eq!(
            counts.present,
            HashMap::from([
                ((10, ConnectionType::Link), 2),
                ((10, ConnectionType::IncludeMessy), 1),
                ((12, ConnectionType::Link), 1),
            ])
        );
        let unknown_site_slug = format!("{CROSS_SITE_MISSING_PREFIX}nowhere\u{1f}lost");
        assert_eq!(
            counts.missing,
            HashMap::from([
                ((1, str!("gone"), ConnectionType::Link), 1),
                ((8, str!("absent"), ConnectionType::Link), 1),
                ((1, unknown_site_slug, ConnectionType::Link), 1),
            ])
        );
        assert_eq!(runtime.assert_every_failure_is_reported(resolve).await, 3);
    }

    #[tokio::test]
    async fn an_aliased_site_is_looked_up_by_id_and_any_other_by_live_slug() {
        let runtime = TestDatabase::new()
            .rows(["FROM \"alias\"", "'old-name'"], [renamed_site_alias()])
            .rows(["FROM \"site\"", "\"site_id\" IN (9)"], [site(9, "new")])
            .start()
            .await;
        let ctx = runtime.ctx();
        for (slug, expected) in [("old-name", Some(9)), ("nowhere", None)] {
            let sites = resolve_explicit_sites(&ctx, HashSet::from([str!(slug)]))
                .await
                .unwrap();
            assert_eq!(sites, HashMap::from([(str!(slug), expected)]));
        }
        assert_eq!(runtime.count(["FROM \"site\"", "\"slug\" IN"]), 1);
        assert_eq!(
            runtime.count([
                "FROM \"site\"",
                "\"slug\" IN ('nowhere')",
                "\"deleted_at\" IS NULL",
            ]),
            1
        );
    }

    #[tokio::test]
    async fn links_to_unknown_sites_only_skip_the_page_lookup() {
        let runtime = TestDatabase::new().start().await;
        let links = [PageRef::page_and_site("nowhere", "lost")];
        let batches = [(&links[..], ConnectionType::Link)];
        let counts = resolve_connection_counts(&runtime.ctx(), 1, batches)
            .await
            .unwrap();
        assert_eq!(counts.present, HashMap::new());
        assert_eq!(counts.missing.len(), 1);
        assert_eq!(runtime.count("FROM \"page\""), 0);
    }

    #[tokio::test]
    async fn a_render_batch_remembers_the_titles_it_loads_unless_they_are_huge() {
        let huge = "x".repeat(1025);
        let runtime = TestDatabase::new()
            .rows(
                "FROM \"page_revision\"",
                [title(21, "Fresh"), title(22, &huge), title(23, "  ")],
            )
            .start()
            .await;
        let cache = Arc::new(RenderAheadCache::default());
        cache
            .linked_titles
            .lock()
            .unwrap()
            .insert(20, str!("Cached"));
        let ctx = runtime.ctx().with_render_ahead_cache(Arc::clone(&cache));
        let page = |slug: &str, latest_revision_id| LinkedPage {
            page_id: 10,
            site_id: 1,
            page_category_id: 5,
            slug: str!(slug),
            latest_revision_id,
        };
        let known = HashMap::from([
            ((1, str!("cached")), str!("Cached")),
            ((1, str!("fresh")), str!("Fresh")),
        ]);

        let pages = [
            page("cached", Some(20)),
            page("fresh", Some(21)),
            page("huge", Some(22)),
            page("blank", Some(23)),
            page("unrevised", None),
        ];
        let titles = resolve_latest_titles(&ctx, &pages).await.unwrap();
        let mut expected = known.clone();
        expected.insert((1, str!("huge")), huge);
        assert_eq!(titles, expected);
        assert_eq!(
            *cache.linked_titles.lock().unwrap(),
            HashMap::from([(20, str!("Cached")), (21, str!("Fresh")), (23, str!("  ")),])
        );

        let titles = resolve_latest_titles(&ctx, &pages[..2]).await.unwrap();
        assert_eq!(titles, known);
        assert_eq!(runtime.count("FROM \"page_revision\""), 1);
        assert_eq!(runtime.count("\"revision_id\" IN (21, 22, 23)"), 1);
    }
}
