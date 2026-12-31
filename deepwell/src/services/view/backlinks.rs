/*
 * services/view/backlinks.rs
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
use crate::models::page::{self, Entity as Page};
use crate::models::page_connection::{self, Entity as PageConnection};
use crate::models::site::{self, Entity as Site};
use crate::services::page::foreign_snapshot_exclusion_sql;
use crate::services::permission::PermissionService;
use crate::services::render::{ViewablePageRef, view_decisions_for_scanned_pages};
use crate::services::{PageRevisionService, PageService, ServiceContext};
use crate::types::{ConnectionType, Reference};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use sea_query::Expr;
use std::collections::{BTreeMap, HashMap};

const MAX_PAGE_BACKLINKS: usize = 500;
const PAGE_BACKLINK_SCAN_BATCH: u64 = MAX_PAGE_BACKLINKS as u64 + 1;

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageBacklinksView<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageBacklinkView {
    pub slug: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site_slug: Option<String>,
}

fn backlinks_scan_saturated(visible_count: usize) -> bool {
    visible_count > MAX_PAGE_BACKLINKS
}

impl ViewService {
    pub async fn backlinks(
        ctx: &ServiceContext<'_>,
        input: GetPageBacklinksView<'_>,
    ) -> Result<Vec<PageBacklinkView>> {
        let make_error =
            || Error::new("failed to get page backlinks view", ErrorType::PageLink);
        let Some(target) = PageService::get_optional(ctx, input.site_id, input.page)
            .await
            .or_raise(make_error)?
        else {
            return Err(
                Error::new("page is not viewable", ErrorType::PermissionDenied).into(),
            );
        };
        let target_is_viewable = PermissionService::check_user_can_view_page(
            ctx,
            ctx.request().user_id,
            &target,
        )
        .await
        .or_raise(make_error)?;
        if !target_is_viewable {
            return Err(
                Error::new("page is not viewable", ErrorType::PermissionDenied).into(),
            );
        }

        let user_id = ctx.request().user_id;
        let mut backlinks = Vec::new();
        let mut category_permissions = BTreeMap::new();
        let mut last_from_page_id: Option<i64> = None;
        loop {
            let mut query = PageConnection::find()
                .select_only()
                .column(page_connection::Column::FromPageId)
                .filter(page_connection::Column::ToPageId.eq(target.page_id))
                .filter(
                    page_connection::Column::ConnectionType
                        .is_in([ConnectionType::Link, ConnectionType::Redirect]),
                )
                .distinct()
                .order_by_asc(page_connection::Column::FromPageId)
                .limit(PAGE_BACKLINK_SCAN_BATCH);
            if let Some(last_from_page_id) = last_from_page_id {
                query = query
                    .filter(page_connection::Column::FromPageId.gt(last_from_page_id));
            }
            let from_page_ids = query
                .into_tuple::<i64>()
                .all(ctx.transaction())
                .await
                .or_raise(make_error)?;
            let scanned = from_page_ids.len() as u64;
            if scanned == 0 {
                break;
            }
            last_from_page_id = from_page_ids.last().copied();

            let mut pages_by_id = Page::find()
                .filter(page::Column::DeletedAt.is_null())
                .filter(page::Column::PageId.is_in(from_page_ids.iter().copied()))
                .filter(Expr::cust(foreign_snapshot_exclusion_sql(
                    "page.page_id",
                    input.site_id,
                )))
                .all(ctx.transaction())
                .await
                .or_raise(make_error)?
                .into_iter()
                .map(|page| (page.page_id, page))
                .collect::<HashMap<_, _>>();
            let ordered_pages = from_page_ids
                .iter()
                .filter_map(|from_page_id| pages_by_id.remove(from_page_id))
                .collect::<Vec<_>>();

            let foreign_site_ids = ordered_pages
                .iter()
                .map(|page| page.site_id)
                .filter(|&site_id| site_id != input.site_id)
                .collect::<std::collections::HashSet<_>>();
            let foreign_site_slugs = if foreign_site_ids.is_empty() {
                HashMap::new()
            } else {
                Site::find()
                    .select_only()
                    .column(site::Column::SiteId)
                    .column(site::Column::Slug)
                    .filter(site::Column::SiteId.is_in(foreign_site_ids))
                    .filter(site::Column::DeletedAt.is_null())
                    .into_tuple::<(i64, String)>()
                    .all(ctx.transaction())
                    .await
                    .or_raise(make_error)?
                    .into_iter()
                    .collect::<HashMap<_, _>>()
            };

            let viewable = view_decisions_for_scanned_pages(
                ctx,
                user_id,
                &ordered_pages
                    .iter()
                    .map(|page| ViewablePageRef {
                        page_id: page.page_id,
                        site_id: page.site_id,
                        page_category_id: Some(page.page_category_id),
                        slug: Some(page.slug.clone()),
                    })
                    .collect::<Vec<_>>(),
                &mut category_permissions,
            )
            .await
            .or_raise(make_error)?;

            let viewable_pages = ordered_pages
                .iter()
                .zip(viewable)
                .filter_map(|(page, can_view)| can_view.then_some(page))
                .collect::<Vec<_>>();
            let mut revisions = PageRevisionService::get_latest_batch(
                ctx,
                viewable_pages.iter().map(|page| page.page_id),
            )
            .await
            .or_raise(make_error)?;

            for page in viewable_pages {
                let revision = revisions
                    .remove(&(page.site_id, page.page_id))
                    .ok_or_else(make_error)?;
                if revision
                    .hidden
                    .iter()
                    .any(|field| field == "title" || field == "slug")
                {
                    continue;
                }
                let site_slug = if page.site_id == input.site_id {
                    None
                } else {
                    match foreign_site_slugs.get(&page.site_id) {
                        Some(slug) => Some(slug.clone()),
                        None => continue,
                    }
                };
                backlinks.push(PageBacklinkView {
                    slug: revision.slug,
                    title: revision.title,
                    site_slug,
                });
                if backlinks_scan_saturated(backlinks.len()) {
                    return Err(Error::new(
                        "page backlinks scan exceeded its public limit",
                        ErrorType::PageLink,
                    )
                    .into());
                }
            }
            if scanned < PAGE_BACKLINK_SCAN_BATCH {
                break;
            }
        }

        backlinks.sort_by(|left, right| {
            left.title
                .to_lowercase()
                .cmp(&right.title.to_lowercase())
                .then_with(|| left.slug.cmp(&right.slug))
        });
        Ok(backlinks)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        GetPageBacklinksView, MAX_PAGE_BACKLINKS, PAGE_BACKLINK_SCAN_BATCH,
        PageBacklinkView, ViewService, backlinks_scan_saturated,
    };
    use crate::error::exn_any_error;
    use crate::error::prelude::{ErrorType, Result};
    use crate::models::{page, page_revision};
    use crate::services::context::test_database::{TestDatabase, row};
    use crate::services::context::test_state::{
        sample_page, sample_revision, sample_site,
    };
    use crate::services::context::{RequestContext, ServiceContext};
    use crate::types::{Action, Reference, Resource};
    use sea_orm::{IntoMockRow, Value};

    #[test]
    fn page_backlinks_limit_counts_visible_rows() {
        assert!(!backlinks_scan_saturated(MAX_PAGE_BACKLINKS));
        assert!(backlinks_scan_saturated(MAX_PAGE_BACKLINKS + 1));
    }

    #[tokio::test]
    async fn backlinks_load_their_revisions_with_one_query() {
        use super::super::service::page_text_batch_tests::read_view;
        use crate::services::render::wikidot_site;
        use std::collections::BTreeMap;

        let linking = |page_id: i64| {
            page::Model {
                page_id,
                ..sample_page()
            }
            .into_mock_row()
        };
        let revision = |page_id: i64, title: &str, hidden: &[&str]| {
            page_revision::Model {
                page_id,
                title: title.to_owned(),
                slug: format!("page-{page_id}"),
                hidden: hidden.iter().map(|field| (*field).to_owned()).collect(),
                ..sample_revision()
            }
            .into_mock_row()
        };
        let read = async |revisions| {
            read_view(
                [
                    vec![sample_page().into_mock_row()],
                    vec![wikidot_site("sample-site", None).into_mock_row()],
                    [11_i64, 12, 13]
                        .map(|id| {
                            BTreeMap::from([("from_page_id", Value::from(id))])
                                .into_mock_row()
                        })
                        .into(),
                    vec![linking(13), linking(11), linking(12)],
                    revisions,
                ],
                async |ctx| {
                    ViewService::backlinks(
                        ctx,
                        GetPageBacklinksView {
                            site_id: 1,
                            page: Reference::Id(10),
                        },
                    )
                    .await
                },
            )
            .await
        };

        let (backlinks, queries) = read(vec![
            revision(13, "Alpha", &[]),
            revision(12, "Secret", &["title"]),
            revision(11, "beta", &[]),
        ])
        .await;
        let titles = backlinks
            .unwrap()
            .into_iter()
            .map(|link| (link.slug, link.title))
            .collect::<Vec<_>>();
        assert_eq!(
            titles,
            [("page-13", "Alpha"), ("page-11", "beta")]
                .map(|(slug, title)| (slug.to_owned(), title.to_owned())),
        );
        let revision_queries = queries
            .iter()
            .filter(|sql| sql.contains(r#"FROM "page_revision""#))
            .collect::<Vec<_>>();
        assert_eq!(revision_queries.len(), 1, "{queries:?}");
        assert!(revision_queries[0].contains(r#""revision_number" DESC"#));

        let (missing, _) = read(vec![revision(11, "beta", &[])]).await;
        assert!(missing.is_err());
    }

    const FIRST_LINKING_PAGE: i64 = 1000;
    const LAST_OF_FIRST_BATCH: i64 =
        FIRST_LINKING_PAGE + PAGE_BACKLINK_SCAN_BATCH as i64 - 1;

    fn linking_page(site_id: i64, page_id: i64) -> page::Model {
        page::Model {
            site_id,
            page_id,
            ..sample_page()
        }
    }

    fn linking_revision(
        site_id: i64,
        page_id: i64,
        title: &str,
        slug: &str,
    ) -> page_revision::Model {
        page_revision::Model {
            site_id,
            page_id,
            title: title.to_owned(),
            slug: slug.to_owned(),
            ..sample_revision()
        }
    }

    fn links_from(page_ids: impl IntoIterator<Item = i64>) -> Vec<sea_orm::MockRow> {
        page_ids
            .into_iter()
            .map(|page_id| row([("0", Value::from(page_id))]))
            .collect()
    }

    fn target_page(linking: TestDatabase) -> TestDatabase {
        linking
            .rows("FROM \"page\"", [sample_page()])
            .rows("FROM \"site\" WHERE \"site\".", [sample_site()])
            .grants([(Resource::Page, Action::View)])
            .request(RequestContext {
                user_id: Some(2),
                site_id: Some(1),
                ..Default::default()
            })
    }

    async fn backlinks(ctx: &ServiceContext<'_>) -> Result<Vec<PageBacklinkView>> {
        ViewService::backlinks(
            ctx,
            GetPageBacklinksView {
                site_id: 1,
                page: Reference::Id(10),
            },
        )
        .await
    }

    #[tokio::test]
    async fn backlinks_are_read_in_batches_and_name_foreign_sites() {
        let after_first_batch = format!("> {LAST_OF_FIRST_BATCH}");
        let runtime = target_page(
            TestDatabase::new()
                .rows(
                    ["FROM \"page_connection\"", after_first_batch.as_str()],
                    links_from([2000]),
                )
                .rows(
                    "FROM \"page_connection\"",
                    links_from(FIRST_LINKING_PAGE..=LAST_OF_FIRST_BATCH),
                )
                .rows(["FROM \"page\"", "IN (2000)"], [linking_page(1, 2000)])
                .rows(
                    ["FROM \"page\"", "IN (1000, "],
                    [
                        linking_page(1, 1001),
                        linking_page(1, 1002),
                        linking_page(2, 1003),
                        linking_page(3, 1004),
                    ],
                )
                .rows(
                    "FROM \"page_revision\"",
                    [
                        linking_revision(1, 1001, "Same", "b"),
                        linking_revision(1, 1002, "same", "a"),
                        linking_revision(2, 1003, "Foreign", "c"),
                        linking_revision(3, 1004, "On a deleted site", "d"),
                        linking_revision(1, 2000, "Zoo", "e"),
                    ],
                )
                .rows(
                    ["FROM \"site\" WHERE \"site\".", "IN ("],
                    [row([
                        ("0", Value::from(2_i64)),
                        ("1", Value::from("other")),
                    ])],
                ),
        )
        .start()
        .await;

        let found = backlinks(&runtime.ctx()).await.unwrap();
        let found = found
            .iter()
            .map(|link| (link.slug.as_str(), link.site_slug.as_deref()))
            .collect::<Vec<_>>();
        assert_eq!(
            found,
            [("c", Some("other")), ("a", None), ("b", None), ("e", None)],
        );
        assert_eq!(runtime.count("FROM \"page_connection\""), 2);

        let failed = runtime.assert_every_failure_is_reported(backlinks).await;
        assert!(failed >= 10, "{failed}");
    }

    #[tokio::test]
    async fn the_scan_ends_when_nothing_follows_a_full_batch() {
        let after_first_batch = format!("> {LAST_OF_FIRST_BATCH}");
        let runtime = target_page(
            TestDatabase::new()
                .rows(
                    ["FROM \"page_connection\"", after_first_batch.as_str()],
                    links_from([]),
                )
                .rows(
                    "FROM \"page_connection\"",
                    links_from(FIRST_LINKING_PAGE..=LAST_OF_FIRST_BATCH),
                )
                .rows(["FROM \"page\"", "IN (1000, "], [linking_page(1, 1001)])
                .rows(
                    "FROM \"page_revision\"",
                    [linking_revision(1, 1001, "Only", "only")],
                ),
        )
        .start()
        .await;
        let found = backlinks(&runtime.ctx()).await.unwrap();
        assert_eq!(
            found,
            [PageBacklinkView {
                slug: "only".to_owned(),
                title: "Only".to_owned(),
                site_slug: None,
            }],
        );
        assert_eq!(runtime.count("FROM \"page_connection\""), 2);
    }

    #[tokio::test]
    async fn too_many_visible_backlinks_are_an_error() {
        let page_ids = FIRST_LINKING_PAGE..=LAST_OF_FIRST_BATCH;
        let runtime = target_page(
            TestDatabase::new()
                .rows("FROM \"page_connection\"", links_from(page_ids.clone()))
                .rows(
                    ["FROM \"page\"", "IN (1000, "],
                    page_ids.clone().map(|page_id| linking_page(1, page_id)),
                )
                .rows(
                    "FROM \"page_revision\"",
                    page_ids.map(|page_id| linking_revision(1, page_id, "Title", "a")),
                ),
        )
        .start()
        .await;
        let error = backlinks(&runtime.ctx()).await.unwrap_err();
        assert!(exn_any_error(&error, |error| {
            matches!(error.error_type, ErrorType::PageLink)
                && error.message.contains("exceeded its public limit")
        }));
    }

    #[tokio::test]
    async fn backlinks_of_a_missing_or_hidden_page_are_denied_alike() {
        let hidden = TestDatabase::new()
            .rows("FROM \"page\"", [sample_page()])
            .rows("FROM \"site\" WHERE \"site\".", [sample_site()]);
        for database in [TestDatabase::new(), hidden] {
            let runtime = database.start().await;
            let error = backlinks(&runtime.ctx()).await.unwrap_err();
            assert!(exn_any_error(&error, |error| {
                matches!(error.error_type, ErrorType::PermissionDenied)
            }));
            assert_eq!(runtime.count("FROM \"page_connection\""), 0);
        }
    }
}
