/*
 * services/render/sitemap.rs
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

use super::service::RenderService;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::ServiceContext;
use crate::services::page::foreign_snapshot_exclusion_sql;
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::types::{Action, Permission, Resource};
use sea_orm::{ConnectionTrait, FromQueryResult, Statement, Value};
use serde::Serialize;
use std::collections::BTreeMap;
use time::OffsetDateTime;

pub const SITEMAP_ENTRIES_PER_SHARD: u64 = 1_000;
#[derive(Debug, FromQueryResult)]
struct SitemapPageRow {
    slug: String,
    last_modified: OffsetDateTime,
}

#[derive(Debug, FromQueryResult)]
struct SitemapCategoryRow {
    page_category_id: i64,
}

#[derive(Debug, FromQueryResult)]
struct SitemapCountRow {
    eligible_count: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct WikidotSitemapEntry {
    pub slug: String,
    #[serde(with = "time::serde::rfc3339")]
    pub last_modified: OffsetDateTime,
}

#[derive(Clone, Debug, Serialize)]
pub struct WikidotSitemapOutput {
    pub entries: Vec<WikidotSitemapEntry>,
    pub shard_count: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AnonymousViewer;

impl AnonymousViewer {
    pub const fn user_id(self) -> Option<i64> {
        None
    }
}

impl RenderService {
    pub async fn wikidot_sitemap(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        shard: u64,
        viewer: AnonymousViewer,
    ) -> Result<Option<WikidotSitemapOutput>> {
        let start = shard
            .saturating_sub(1)
            .checked_mul(SITEMAP_ENTRIES_PER_SHARD)
            .ok_or_else(|| {
                Error::new("sitemap shard number overflow", ErrorType::Render)
            })?;
        let site_viewable = PermissionService::check_user_can(
            ctx,
            &CheckPermissionContext {
                user_id: viewer.user_id(),
                site_id,
                page_reference: None,
            },
            Permission {
                resource_type: Resource::Page,
                resource_category: None,
                action: Action::View,
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                format!("failed to check sitemap visibility for site ID {site_id}"),
                ErrorType::Render,
            )
        })?;
        if !site_viewable {
            return Ok(None);
        }

        let make_error = || {
            Error::new(
                format!("failed to load sitemap entries for site ID {site_id}"),
                ErrorType::Render,
            )
        };
        let categories =
            SitemapCategoryRow::find_by_statement(Statement::from_sql_and_values(
                ctx.transaction().get_database_backend(),
                "SELECT category_id AS page_category_id FROM page_category WHERE site_id = $1",
                [Value::from(site_id)],
            ))
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let candidate_ids = categories
            .iter()
            .map(|category| Some(category.page_category_id))
            .collect::<Vec<_>>();
        let mut category_permissions = BTreeMap::new();
        let decisions = PermissionService::batch_check_page_view_without_page_roles(
            ctx,
            viewer.user_id(),
            site_id,
            &candidate_ids,
            &mut category_permissions,
        )
        .await
        .or_raise(make_error)?;
        let allowed_ids = categories
            .iter()
            .zip(decisions)
            .filter_map(|(category, visible)| {
                visible.then_some(category.page_category_id)
            })
            .collect::<Vec<_>>();
        if allowed_ids.is_empty() {
            return Ok(Some(WikidotSitemapOutput {
                entries: Vec::new(),
                shard_count: (shard == 0).then_some(0),
            }));
        }

        let allowed_sql = allowed_ids
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(",");
        // The sitemap is rendered for an anonymous viewer, who can never
        // hold Site/Edit, so the reserved `_admin` page (stored slug
        // exactly `_admin`) is excluded like on every other anonymous
        // listing surface.
        let where_sql = format!(
            "site_id = $1 AND deleted_at IS NULL AND page_category_id IN ({allowed_sql}) AND LOWER(slug) <> '_admin' AND {}",
            foreign_snapshot_exclusion_sql("page.page_id", site_id),
        );

        if shard == 0 {
            let count = SitemapCountRow::find_by_statement(Statement::from_sql_and_values(
                ctx.transaction().get_database_backend(),
                format!("SELECT COUNT(*)::BIGINT AS eligible_count FROM page WHERE {where_sql}"),
                [Value::from(site_id)],
            ))
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .expect("COUNT aggregate always returns one row");
            let count = u64::try_from(count.eligible_count)
                .expect("a SQL COUNT must not be negative");
            return Ok(Some(WikidotSitemapOutput {
                entries: Vec::new(),
                shard_count: Some(count.div_ceil(SITEMAP_ENTRIES_PER_SHARD)),
            }));
        }

        if start > i64::MAX as u64 {
            return Ok(Some(WikidotSitemapOutput {
                entries: Vec::new(),
                shard_count: None,
            }));
        }
        let rows = SitemapPageRow::find_by_statement(Statement::from_sql_and_values(
            ctx.transaction().get_database_backend(),
            format!(
                "SELECT slug, \
                        COALESCE(updated_at, created_at) AS last_modified \
                 FROM page WHERE {where_sql} \
                 ORDER BY page_id ASC LIMIT {SITEMAP_ENTRIES_PER_SHARD} OFFSET {start}"
            ),
            [Value::from(site_id)],
        ))
        .all(ctx.transaction())
        .await
        .or_raise(make_error)?;
        Ok(Some(WikidotSitemapOutput {
            entries: rows
                .into_iter()
                .map(|row| WikidotSitemapEntry {
                    slug: row.slug,
                    last_modified: row.last_modified,
                })
                .collect(),
            shard_count: None,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::role_permission;
    use crate::services::render::test_support::MockViewer;
    use crate::services::render::wikidot_site;
    use crate::types::AccessPolicy;
    use sea_orm::{DbBackend, DbErr, IntoMockRow, MockDatabase, MockRow};

    fn site_row() -> Vec<MockRow> {
        vec![wikidot_site("sample-site", None).into_mock_row()]
    }

    fn category_rows(ids: &[i64]) -> Vec<MockRow> {
        ids.iter()
            .map(|&id| {
                BTreeMap::from([("page_category_id", Value::from(id))]).into_mock_row()
            })
            .collect()
    }

    /// A category that names who may view it, which excludes anonymous readers.
    fn restricted_category_row(category_id: i64) -> MockRow {
        role_permission::Model {
            permission_id: 1,
            role_id: 9,
            site_id: 1,
            resource_type: Resource::Page,
            resource_category_id: Some(category_id),
            action: Action::View,
        }
        .into_mock_row()
    }

    fn count_row(count: i64) -> Vec<MockRow> {
        vec![BTreeMap::from([("eligible_count", Value::from(count))]).into_mock_row()]
    }

    fn page_row(slug: &str, last_modified: i64) -> MockRow {
        BTreeMap::from([
            ("slug", Value::from(slug)),
            (
                "last_modified",
                OffsetDateTime::from_unix_timestamp(last_modified)
                    .unwrap()
                    .into(),
            ),
        ])
        .into_mock_row()
    }

    async fn sitemap(
        viewer: MockViewer,
        results: impl IntoIterator<Item = Vec<MockRow>>,
        failure: Option<&str>,
        shard: u64,
    ) -> (Result<Option<WikidotSitemapOutput>>, Vec<String>) {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results(results)
            .append_query_errors(failure.map(|text| DbErr::Custom(text.to_owned())));
        viewer
            .run(database, async |ctx| {
                RenderService::wikidot_sitemap(ctx, 1, shard, AnonymousViewer).await
            })
            .await
    }

    #[tokio::test]
    async fn the_index_counts_shards_of_pages_in_open_categories() {
        for (pages, shards) in [(0, 0), (1, 1), (1_000, 1), (1_001, 2), (2_001, 3)] {
            let (output, statements) = sitemap(
                MockViewer::default(),
                [
                    site_row(),
                    category_rows(&[4, 5]),
                    vec![restricted_category_row(5)],
                    count_row(pages),
                ],
                None,
                0,
            )
            .await;
            let output = output.unwrap().unwrap();
            assert_eq!(output.shard_count, Some(shards), "{pages} pages");
            assert!(output.entries.is_empty());
            let count = &statements[3];
            assert!(count.starts_with("SELECT COUNT(*)::BIGINT"), "{count}");
            assert!(count.contains("page_category_id IN (4) "), "{count}");
            assert!(count.contains("deleted_at IS NULL"), "{count}");
            assert!(count.contains("LOWER(slug) <> '_admin'"), "{count}");
        }
    }

    #[tokio::test]
    async fn a_shard_lists_its_own_thousand_pages_with_their_modification_times() {
        for (shard, offset) in [(1, 0), (3, 2_000)] {
            let (output, statements) = sitemap(
                MockViewer::default(),
                [
                    site_row(),
                    category_rows(&[4]),
                    Vec::new(),
                    vec![page_row("alpha", 60), page_row("news:beta", 3_600)],
                ],
                None,
                shard,
            )
            .await;
            assert_eq!(
                serde_json::to_value(output.unwrap()).unwrap(),
                serde_json::json!({
                    "entries": [
                        {"slug": "alpha", "last_modified": "1970-01-01T00:01:00Z"},
                        {"slug": "news:beta", "last_modified": "1970-01-01T01:00:00Z"},
                    ],
                    "shard_count": null,
                }),
            );
            assert!(
                statements[3].ends_with(&format!(
                    "ORDER BY page_id ASC LIMIT 1000 OFFSET {offset}"
                )),
                "{}",
                statements[3],
            );
        }
    }

    #[tokio::test]
    async fn a_site_with_only_restricted_categories_has_an_empty_sitemap() {
        for (shard, shard_count) in [(0, Some(0)), (1, None)] {
            let (output, statements) = sitemap(
                MockViewer::default(),
                [
                    site_row(),
                    category_rows(&[5]),
                    vec![restricted_category_row(5)],
                ],
                None,
                shard,
            )
            .await;
            let output = output.unwrap().unwrap();
            assert_eq!(output.shard_count, shard_count);
            assert!(output.entries.is_empty());
            assert_eq!(statements.len(), 3, "no page was counted or listed");
        }
    }

    #[tokio::test]
    async fn a_site_closed_to_anonymous_readers_has_no_sitemap() {
        let viewer = MockViewer {
            permissions: Vec::new(),
            ..Default::default()
        };
        let (output, statements) = sitemap(viewer, [], None, 0).await;
        assert!(output.unwrap().is_none());
        assert_eq!(statements, Vec::<String>::new());

        let mut private = wikidot_site("sample-site", None);
        private.access_policy = AccessPolicy::Private;
        let (output, _) = sitemap(
            MockViewer::default(),
            [vec![private.into_mock_row()]],
            None,
            0,
        )
        .await;
        assert!(output.unwrap().is_none());
    }

    #[tokio::test]
    async fn shard_numbers_beyond_the_offset_range_stay_harmless() {
        let (error, statements) =
            sitemap(MockViewer::default(), [], None, u64::MAX).await;
        assert!(
            error
                .unwrap_err()
                .to_string()
                .contains("sitemap shard number overflow")
        );
        assert_eq!(statements, Vec::<String>::new());

        let past_bigint = i64::MAX as u64 / SITEMAP_ENTRIES_PER_SHARD + 2;
        let (output, statements) = sitemap(
            MockViewer::default(),
            [site_row(), category_rows(&[4]), Vec::new()],
            None,
            past_bigint,
        )
        .await;
        let output = output.unwrap().unwrap();
        assert!(output.entries.is_empty());
        assert_eq!(output.shard_count, None);
        assert_eq!(statements.len(), 3, "an offset PostgreSQL cannot take");
    }

    #[tokio::test]
    async fn each_failed_query_is_reported_with_the_site() {
        let answered = || [site_row(), category_rows(&[4]), Vec::new()];
        for (shard, successes, message) in [
            (0, 0, "failed to check sitemap visibility for site ID 1"),
            (0, 1, "failed to load sitemap entries for site ID 1"),
            (0, 2, "failed to load sitemap entries for site ID 1"),
            (0, 3, "failed to load sitemap entries for site ID 1"),
            (1, 3, "failed to load sitemap entries for site ID 1"),
        ] {
            let results = answered().into_iter().take(successes);
            let (output, statements) =
                sitemap(MockViewer::default(), results, Some("offline"), shard).await;
            let error = output.unwrap_err();
            assert!(error.to_string().contains(message), "{error}");
            assert_eq!(statements.len(), successes + 1);
        }
    }
}
