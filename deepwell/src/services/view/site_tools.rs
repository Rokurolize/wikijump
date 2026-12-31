/*
 * services/view/site_tools.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::service::ViewService;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::{
    PageDraftPageType, PageDraftService, PageDraftView, PageRevisionService,
    ServiceContext,
};
use crate::types::{Action, Permission, Reference, Resource};
use sea_orm::sea_query::ArrayType;
use sea_orm::{ConnectionTrait, FromQueryResult, Statement, Value};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

const MAX_SITE_TOOLS_PAGES: usize = 2_000;
const SITE_TOOLS_PAGE_SCAN_LIMIT: usize = MAX_SITE_TOOLS_PAGES + 1;
const MAX_SITE_TOOLS_WANTED_LINKS: usize = 10_000;
const SITE_TOOLS_WANTED_LINK_SCAN_LIMIT: usize = MAX_SITE_TOOLS_WANTED_LINKS + 1;

#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct GetSiteToolsPages {
    pub site_id: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteToolsPageView {
    pub slug: String,
    pub title: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteToolsWantedPageView {
    pub slug: String,
    pub sources: Vec<SiteToolsPageView>,
}

#[derive(Debug, FromQueryResult)]
struct SiteToolsPageCandidate {
    page_id: i64,
    page_category_id: i64,
    slug: String,
}

#[derive(Debug, FromQueryResult)]
struct SiteToolsWantedLink {
    to_page_slug: String,
    from_page_id: i64,
    page_category_id: i64,
    from_page_slug: String,
}

#[derive(Debug, FromQueryResult)]
struct SiteToolsLinkedPage {
    to_page_id: i64,
}

fn scan_exceeded(row_count: usize, maximum: usize) -> bool {
    row_count > maximum
}

fn compare_case_folded(left: &str, right: &str) -> Ordering {
    left.to_ascii_lowercase()
        .cmp(&right.to_ascii_lowercase())
        .then_with(|| left.cmp(right))
}

fn compare_pages(left: &SiteToolsPageView, right: &SiteToolsPageView) -> Ordering {
    compare_case_folded(&left.title, &right.title)
        .then_with(|| left.slug.cmp(&right.slug))
}

impl ViewService {
    async fn site_tools_viewable_pages(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        candidates: impl IntoIterator<Item = SiteToolsPageCandidate>,
    ) -> Result<HashMap<i64, SiteToolsPageView>> {
        let make_error = || {
            Error::new(
                "failed to select Site Tools viewable pages",
                ErrorType::PageLink,
            )
        };
        let mut pages = HashMap::new();
        for candidate in candidates {
            // The reserved `_admin` page is gated on Site/Edit, not on
            // the page view grant its category carries.
            let can_view =
                if PermissionService::slug_targets_reserved_admin_page(&candidate.slug) {
                    PermissionService::check_user_can_access_admin(
                        ctx,
                        ctx.request().user_id,
                        site_id,
                    )
                    .await
                    .or_raise(make_error)?
                } else {
                    PermissionService::check_user_can(
                        ctx,
                        &CheckPermissionContext {
                            user_id: ctx.request().user_id,
                            site_id,
                            page_reference: Some(Reference::Id(candidate.page_id)),
                        },
                        Permission {
                            resource_type: Resource::Page,
                            resource_category: Some(Reference::Id(
                                candidate.page_category_id,
                            )),
                            action: Action::View,
                        },
                    )
                    .await
                    .or_raise(make_error)?
                };
            if !can_view {
                continue;
            }

            let revision =
                PageRevisionService::get_latest(ctx, site_id, candidate.page_id)
                    .await
                    .or_raise(make_error)?;
            if revision
                .hidden
                .iter()
                .any(|field| field == "title" || field == "slug")
            {
                continue;
            }
            pages.insert(
                candidate.page_id,
                SiteToolsPageView {
                    slug: revision.slug,
                    title: revision.title,
                },
            );
        }
        Ok(pages)
    }

    pub async fn site_tools_orphaned_pages(
        ctx: &ServiceContext<'_>,
        input: GetSiteToolsPages,
    ) -> Result<Vec<SiteToolsPageView>> {
        let make_error = || {
            Error::new(
                "failed to get Site Tools orphaned pages",
                ErrorType::PageLink,
            )
        };
        let txn = ctx.transaction();
        let candidates =
            SiteToolsPageCandidate::find_by_statement(Statement::from_string(
                txn.get_database_backend(),
                format!(
                    "SELECT p.page_id, p.page_category_id, p.slug FROM page p \
                 WHERE p.site_id = {} AND p.deleted_at IS NULL \
                 ORDER BY p.page_id LIMIT {SITE_TOOLS_PAGE_SCAN_LIMIT}",
                    input.site_id,
                ),
            ))
            .all(txn)
            .await
            .or_raise(make_error)?;
        if scan_exceeded(candidates.len(), MAX_SITE_TOOLS_PAGES) {
            return Err(Error::new(
                "Site Tools orphaned page scan exceeded its public limit",
                ErrorType::PageLink,
            )
            .into());
        }

        let viewable =
            Self::site_tools_viewable_pages(ctx, input.site_id, candidates).await?;
        if viewable.is_empty() {
            return Ok(Vec::new());
        }
        let ids = viewable.keys().copied().map(Value::from).collect();
        let linked =
            SiteToolsLinkedPage::find_by_statement(Statement::from_sql_and_values(
                txn.get_database_backend(),
                format!(
                    "SELECT DISTINCT pc.to_page_id FROM page_connection pc \
                 WHERE pc.to_page_id = ANY($1::BIGINT[]) \
                   AND pc.from_page_id = ANY($1::BIGINT[]) \
                   AND pc.from_page_id <> pc.to_page_id \
                   AND pc.connection_type = 'link' LIMIT {SITE_TOOLS_PAGE_SCAN_LIMIT}",
                ),
                [Value::Array(ArrayType::BigInt, Some(Box::new(ids)))],
            ))
            .all(txn)
            .await
            .or_raise(make_error)?;
        if scan_exceeded(linked.len(), MAX_SITE_TOOLS_PAGES) {
            return Err(Error::new(
                "Site Tools orphaned link scan exceeded its public limit",
                ErrorType::PageLink,
            )
            .into());
        }
        let linked_ids = linked
            .into_iter()
            .map(|row| row.to_page_id)
            .collect::<HashSet<_>>();
        let mut pages = viewable
            .into_iter()
            .filter(|(page_id, _)| !linked_ids.contains(page_id))
            .map(|(_, page)| page)
            .collect::<Vec<_>>();
        pages.sort_by(compare_pages);
        Ok(pages)
    }

    pub async fn site_tools_wanted_pages(
        ctx: &ServiceContext<'_>,
        input: GetSiteToolsPages,
    ) -> Result<Vec<SiteToolsWantedPageView>> {
        let make_error =
            || Error::new("failed to get Site Tools wanted pages", ErrorType::PageLink);
        let txn = ctx.transaction();
        let rows = SiteToolsWantedLink::find_by_statement(Statement::from_string(
            txn.get_database_backend(),
            format!(
                "SELECT pcm.to_page_slug, pcm.from_page_id, p.page_category_id, \
                        p.slug AS from_page_slug \
                 FROM page_connection_missing pcm \
                 JOIN page p ON p.page_id = pcm.from_page_id \
                 WHERE pcm.to_site_id = {} \
                   AND pcm.connection_type = 'link' \
                   AND p.site_id = {} \
                   AND p.deleted_at IS NULL \
                 ORDER BY pcm.to_page_slug, pcm.from_page_id \
                 LIMIT {SITE_TOOLS_WANTED_LINK_SCAN_LIMIT}",
                input.site_id, input.site_id,
            ),
        ))
        .all(txn)
        .await
        .or_raise(make_error)?;
        if scan_exceeded(rows.len(), MAX_SITE_TOOLS_WANTED_LINKS) {
            return Err(Error::new(
                "Site Tools wanted-page scan exceeded its public limit",
                ErrorType::PageLink,
            )
            .into());
        }

        let target_slugs = rows
            .iter()
            .map(|row| row.to_page_slug.clone())
            .collect::<HashSet<_>>();
        let target_slug_values = target_slugs.into_iter().map(Value::from).collect();
        let target_candidates =
            SiteToolsPageCandidate::find_by_statement(Statement::from_sql_and_values(
                txn.get_database_backend(),
                format!(
                    "SELECT page_id, page_category_id, slug FROM page \
                     WHERE site_id = $1 AND deleted_at IS NULL \
                       AND slug = ANY($2::TEXT[]) LIMIT {SITE_TOOLS_PAGE_SCAN_LIMIT}",
                ),
                [
                    Value::from(input.site_id),
                    Value::Array(ArrayType::String, Some(Box::new(target_slug_values))),
                ],
            ))
            .all(txn)
            .await
            .or_raise(make_error)?;
        if scan_exceeded(target_candidates.len(), MAX_SITE_TOOLS_PAGES) {
            return Err(Error::new(
                "Site Tools target-page scan exceeded its public limit",
                ErrorType::PageLink,
            )
            .into());
        }
        let visible_target_slugs =
            Self::site_tools_viewable_pages(ctx, input.site_id, target_candidates)
                .await?
                .into_values()
                .map(|page| page.slug)
                .collect::<HashSet<_>>();

        let candidates = rows
            .iter()
            .map(|row| {
                (
                    row.from_page_id,
                    (row.page_category_id, row.from_page_slug.clone()),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .into_iter()
            .map(
                |(page_id, (page_category_id, slug))| SiteToolsPageCandidate {
                    page_id,
                    page_category_id,
                    slug,
                },
            );
        let viewable =
            Self::site_tools_viewable_pages(ctx, input.site_id, candidates).await?;

        let mut grouped: BTreeMap<String, BTreeMap<i64, SiteToolsPageView>> =
            BTreeMap::new();
        for row in rows {
            if visible_target_slugs.contains(&row.to_page_slug) {
                continue;
            }
            let Some(source) = viewable.get(&row.from_page_id) else {
                continue;
            };
            grouped
                .entry(row.to_page_slug)
                .or_default()
                .insert(row.from_page_id, source.clone());
        }
        let mut targets = grouped
            .into_iter()
            .map(|(slug, sources)| {
                let mut sources = sources.into_values().collect::<Vec<_>>();
                sources.sort_by(compare_pages);
                SiteToolsWantedPageView { slug, sources }
            })
            .collect::<Vec<_>>();
        targets.sort_by(|left, right| compare_case_folded(&left.slug, &right.slug));
        Ok(targets)
    }

    pub async fn site_tools_list_drafts(
        ctx: &ServiceContext<'_>,
        input: GetSiteToolsPages,
    ) -> Result<Vec<PageDraftView>> {
        PageDraftService::list(ctx, input.site_id, PageDraftPageType::All).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::page_revision;
    use crate::services::context::RequestContext;
    use crate::services::context::test_database::{TestDatabase, row};
    use crate::services::context::test_state::{sample_revision, sample_site};
    use sea_orm::MockRow;

    const SITE: GetSiteToolsPages = GetSiteToolsPages { site_id: 1 };

    fn page_row(page_id: i64, slug: &str) -> MockRow {
        row([
            ("page_id", Value::from(page_id)),
            ("page_category_id", Value::from(5_i64)),
            ("slug", Value::from(slug)),
        ])
    }

    fn wanted_link(to_page_slug: &str, from_page_id: i64, from_slug: &str) -> MockRow {
        row([
            ("to_page_slug", Value::from(to_page_slug)),
            ("from_page_id", Value::from(from_page_id)),
            ("page_category_id", Value::from(5_i64)),
            ("from_page_slug", Value::from(from_slug)),
        ])
    }

    fn view(slug: &str, title: &str) -> SiteToolsPageView {
        SiteToolsPageView {
            slug: slug.to_owned(),
            title: title.to_owned(),
        }
    }

    /// A signed-in visitor who may view pages but does not administer the site.
    fn visitor(revisions: &[(i64, &str, &str, &[&str])]) -> TestDatabase {
        let database = TestDatabase::new()
            .request(RequestContext {
                user_id: Some(1),
                site_id: Some(1),
                ..Default::default()
            })
            .rows("FROM \"site\"", [sample_site()])
            .grants([(Resource::Page, Action::View)]);
        revisions
            .iter()
            .fold(database, |database, (page_id, slug, title, hidden)| {
                let page = format!("\"page_id\" = {page_id}");
                let revision = page_revision::Model {
                    page_id: *page_id,
                    slug: (*slug).to_owned(),
                    title: (*title).to_owned(),
                    hidden: hidden.iter().map(|&field| field.to_owned()).collect(),
                    ..sample_revision()
                };
                database.rows(["FROM \"page_revision\"", page.as_str()], [revision])
            })
    }

    #[test]
    fn site_tools_reads_require_complete_bounded_scans() {
        assert!(!scan_exceeded(MAX_SITE_TOOLS_PAGES, MAX_SITE_TOOLS_PAGES,));
        assert!(scan_exceeded(
            MAX_SITE_TOOLS_PAGES + 1,
            MAX_SITE_TOOLS_PAGES,
        ));
        assert!(!scan_exceeded(
            MAX_SITE_TOOLS_WANTED_LINKS,
            MAX_SITE_TOOLS_WANTED_LINKS,
        ));
        assert!(scan_exceeded(
            MAX_SITE_TOOLS_WANTED_LINKS + 1,
            MAX_SITE_TOOLS_WANTED_LINKS,
        ));
    }

    #[tokio::test]
    async fn orphaned_pages_are_the_viewable_pages_nothing_viewable_links_to() {
        let runtime = visitor(&[
            (10, "b", "beta", &[]),
            (11, "a2", "Alpha", &[]),
            (12, "a1", "Alpha", &[]),
            (13, "secret", "Secret", &["title"]),
            (14, "linked", "Linked", &[]),
        ])
        .rows(
            "FROM page p",
            [
                page_row(10, "b"),
                page_row(11, "a2"),
                page_row(12, "a1"),
                page_row(13, "secret"),
                page_row(14, "linked"),
                page_row(15, "_admin"),
            ],
        )
        .rows(
            "FROM page_connection pc",
            [row([("to_page_id", Value::from(14_i64))])],
        )
        .start()
        .await;
        let pages = ViewService::site_tools_orphaned_pages(&runtime.ctx(), SITE)
            .await
            .unwrap();
        assert_eq!(
            pages,
            [view("a1", "Alpha"), view("a2", "Alpha"), view("b", "beta")]
        );
        assert_eq!(
            runtime.count(["FROM \"page_revision\"", "\"page_id\" = 15"]),
            0,
        );
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                ViewService::site_tools_orphaned_pages(ctx, SITE).await
            })
            .await;
        assert!(failed > 10);
    }

    #[tokio::test]
    async fn a_visitor_who_can_view_nothing_gets_no_orphaned_pages() {
        let runtime = visitor(&[])
            .rows("FROM page p", [page_row(15, "_admin")])
            .start()
            .await;
        let pages = ViewService::site_tools_orphaned_pages(&runtime.ctx(), SITE)
            .await
            .unwrap();
        assert!(pages.is_empty());
        assert_eq!(runtime.count("FROM page_connection"), 0);
    }

    #[tokio::test]
    async fn wanted_pages_list_missing_and_unviewable_targets_by_viewable_source() {
        let runtime = visitor(&[
            (10, "b", "beta", &[]),
            (11, "a", "Alpha", &[]),
            (40, "found", "Found", &[]),
            (50, "secret", "Secret", &["slug"]),
        ])
        .rows(
            "FROM page_connection_missing pcm",
            [
                wanted_link("Missing", 10, "b"),
                wanted_link("found", 10, "b"),
                wanted_link("ghost", 15, "_admin"),
                wanted_link("missing", 10, "b"),
                wanted_link("missing", 11, "a"),
                wanted_link("secret", 11, "a"),
            ],
        )
        .rows(
            "slug = ANY(",
            [page_row(40, "found"), page_row(50, "secret")],
        )
        .start()
        .await;
        let wanted = ViewService::site_tools_wanted_pages(&runtime.ctx(), SITE)
            .await
            .unwrap();
        let alpha = view("a", "Alpha");
        let beta = view("b", "beta");
        let expected = [
            ("Missing", vec![beta.clone()]),
            ("missing", vec![alpha.clone(), beta]),
            ("secret", vec![alpha]),
        ]
        .map(|(slug, sources)| SiteToolsWantedPageView {
            slug: slug.to_owned(),
            sources,
        });
        assert_eq!(wanted, expected);
        let failed = runtime
            .assert_every_failure_is_reported(async |ctx| {
                ViewService::site_tools_wanted_pages(ctx, SITE).await
            })
            .await;
        assert!(failed > 10);
    }

    #[tokio::test]
    async fn a_scan_beyond_its_limit_is_an_error_instead_of_a_partial_answer() {
        let too_many_pages = || (0..=2_000).map(|page_id| page_row(page_id, "page"));
        let too_many_links =
            (0..=2_000_i64).map(|page_id| row([("to_page_id", Value::from(page_id))]));
        for (database, message) in [
            (
                visitor(&[]).rows("FROM page p", too_many_pages()),
                "orphaned page scan",
            ),
            (
                visitor(&[(10, "b", "beta", &[])])
                    .rows("FROM page p", [page_row(10, "b")])
                    .rows("FROM page_connection pc", too_many_links),
                "orphaned link scan",
            ),
        ] {
            let runtime = database.start().await;
            let error = ViewService::site_tools_orphaned_pages(&runtime.ctx(), SITE)
                .await
                .unwrap_err();
            assert_eq!(error.error_type, ErrorType::PageLink);
            assert!(error.message.contains(message));
        }
        for (database, message) in [
            (
                visitor(&[]).rows(
                    "FROM page_connection_missing pcm",
                    (0..=10_000).map(|page_id| wanted_link("missing", page_id, "b")),
                ),
                "wanted-page scan",
            ),
            (
                visitor(&[]).rows("slug = ANY(", too_many_pages()),
                "target-page scan",
            ),
        ] {
            let runtime = database.start().await;
            let error = ViewService::site_tools_wanted_pages(&runtime.ctx(), SITE)
                .await
                .unwrap_err();
            assert_eq!(error.error_type, ErrorType::PageLink);
            assert!(error.message.contains(message));
        }
    }

    #[tokio::test]
    async fn drafts_of_every_page_type_are_listed_except_the_admin_page() {
        let existing = |page_id: i64, slug: &str| {
            row([
                ("slug", Value::from(slug)),
                ("title", Value::from("Draft")),
                ("draft_page_id", Value::from(page_id)),
                ("active_page_id", Value::from(page_id)),
                ("page_category_id", Value::from(5_i64)),
                ("active_revision_id", Value::from(20_i64)),
                ("hidden", Value::from(Vec::<String>::new())),
            ])
        };
        let absent = row([
            ("slug", Value::from("new")),
            ("title", Value::from("New")),
            ("draft_page_id", Value::from(None::<i64>)),
            ("active_page_id", Value::from(None::<i64>)),
            ("page_category_id", Value::from(None::<i64>)),
            ("active_revision_id", Value::from(None::<i64>)),
            ("hidden", Value::from(None::<Vec<String>>)),
        ]);
        let runtime = visitor(&[])
            .rows(
                ["FROM page_draft d", "d.site_id = 1"],
                [existing(10, "b"), existing(15, "_admin"), absent],
            )
            .start()
            .await;
        let drafts = ViewService::site_tools_list_drafts(&runtime.ctx(), SITE)
            .await
            .unwrap();
        let listed = drafts
            .iter()
            .map(|draft| (draft.slug.as_str(), draft.title.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(listed, [("b", "Draft"), ("new", "New")]);
    }
}
