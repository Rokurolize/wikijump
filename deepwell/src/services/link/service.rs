/*
 * services/link/service.rs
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

use super::broken_links::{self, GetBrokenLinks, GetBrokenLinksOutput};
use super::external_backlinks::resolve_external_wiki_backlinks;
use super::missing_files;
use super::resolver::{
    PageExistenceSnapshot, resolve_connection_counts, resolve_page_existence,
};
use super::structs::{
    ForumThreadBacklinkEntry, GetConnectionsFromOutput, GetForumThreadBacklinksOutput,
    GetLinksExternalFromOutput, GetLinksExternalToOutput, GetLinksFromOutput,
    GetLinksToMissingOutput, GetLinksToOutput, GetMissingFilesFromOutput,
    GetMissingFilesToOutput, GetSiteMissingFilesOutput, ToExternalLink,
};
use super::usage_warnings::{
    PageUsageAction, PageUsageAssessment, PageUsageMetrics, PageUsageWarningThresholds,
    evaluate_page_usage_warnings, is_component_or_template_slug,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::forum_thread::{self, Entity as ForumThread};
use crate::models::forum_thread_backlink::{self, Entity as ForumThreadBacklink};
use crate::models::page;
use crate::models::page_connection::{self, Entity as PageConnection};
use crate::models::page_connection_missing::{self, Entity as PageConnectionMissing};
use crate::models::page_file_missing::{self, Entity as PageFileMissing};
use crate::models::page_link::{self, Entity as PageLink, Model as PageLinkModel};
use crate::services::PageService;
use crate::services::ServiceContext;
use crate::types::ConnectionType;
use crate::types::Reference;
use crate::utils::now;
use ftml::data::{Backlinks, PageRef};
use regex::Regex;
use sea_orm::{
    ColumnTrait, Condition, ConnectionTrait, DatabaseBackend, EntityTrait,
    FromQueryResult, JoinType, QueryFilter, QueryOrder, QuerySelect, RelationTrait, Set,
    Statement, Value,
};
use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

static FORUM_THREAD_LINK_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:href=["'][^"']*?)?(?:/|^|\s)forum/t-(?P<id>[0-9]+)(?:[/?#"'\s]|$)"#,
    )
    .expect("forum thread link expression is valid")
});

macro_rules! make_contype_condition {
    ($table_name:ident, $connection_types:expr $(,)?) => {
        $connection_types.map(|connection_types| {
            $table_name::Column::ConnectionType.is_in(connection_types.iter().copied())
        })
    };
}

#[derive(Debug)]
pub struct LinkService;

impl LinkService {
    pub(crate) async fn resolve_page_existence(
        ctx: &ServiceContext<'_>,
        source_site_id: i64,
        source_site_slug: &str,
        page_refs: &[ftml::data::PageRef],
        viewer_user_id: Option<i64>,
    ) -> Result<PageExistenceSnapshot> {
        resolve_page_existence(
            ctx,
            source_site_id,
            source_site_slug,
            page_refs,
            viewer_user_id,
        )
        .await
    }

    pub async fn get_from(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<GetLinksFromOutput> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!("failed to get links from page ID {}", page_id),
                ErrorType::PageLink,
            )
        };

        let (present_result, absent_result, external_result) = join!(
            PageConnection::find()
                .filter(page_connection::Column::FromPageId.eq(page_id))
                .all(txn),
            PageConnectionMissing::find()
                .filter(page_connection_missing::Column::FromPageId.eq(page_id))
                .all(txn),
            PageLink::find()
                .filter(page_link::Column::PageId.eq(page_id))
                .all(txn),
        );

        let (present, absent, external) =
            raise_multiple!(present_result, absent_result, external_result; make_error);

        Ok(GetLinksFromOutput {
            present,
            absent,
            external,
        })
    }

    pub async fn get_connections_from(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        connection_types: Option<&[ConnectionType]>,
    ) -> Result<GetConnectionsFromOutput> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                match connection_types {
                    Some(ctypes) => format!(
                        "failed to get connections from page ID {} (connection types {:?}",
                        page_id, ctypes,
                    ),
                    None => format!(
                        "failed to get connections from page ID {} (all connection types)",
                        page_id,
                    ),
                },
                ErrorType::PageLink,
            )
        };

        let (present_result, absent_result) = join!(
            PageConnection::find()
                .filter(
                    Condition::all()
                        .add(page_connection::Column::FromPageId.eq(page_id))
                        .add_option(make_contype_condition!(
                            page_connection,
                            connection_types,
                        )),
                )
                .all(txn),
            PageConnectionMissing::find()
                .filter(
                    Condition::all()
                        .add(page_connection_missing::Column::FromPageId.eq(page_id))
                        .add_option(make_contype_condition!(
                            page_connection_missing,
                            connection_types,
                        )),
                )
                .all(txn),
        );

        let (present, absent) =
            raise_multiple!(present_result, absent_result; make_error);
        Ok(GetConnectionsFromOutput { present, absent })
    }

    pub async fn get_to(
        ctx: &ServiceContext<'_>,
        page_id: i64,
        connection_types: Option<&[ConnectionType]>,
    ) -> Result<GetLinksToOutput> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!("failed to get links to page ID {}", page_id),
                ErrorType::PageLink,
            )
        };

        let connections = PageConnection::find()
            .filter(
                Condition::all()
                    .add(page_connection::Column::ToPageId.eq(page_id))
                    .add_option(make_contype_condition!(
                        page_connection,
                        connection_types,
                    )),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        Ok(GetLinksToOutput { connections })
    }

    pub async fn get_to_missing(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_slug: &str,
        connection_types: Option<&[ConnectionType]>,
    ) -> Result<GetLinksToMissingOutput> {
        let make_error = || {
            Error::new(
                match connection_types {
                    Some(ctypes) => format!(
                        "failed to get connections to missing site ID {} page '{}' (connection types {:?}",
                        site_id, page_slug, ctypes,
                    ),
                    None => format!(
                        "failed to get connections to missing site ID {} page '{}'  (all connection types)",
                        site_id, page_slug,
                    ),
                },
                ErrorType::PageLink,
            )
        };

        if let Some(page) =
            PageService::get_optional(ctx, site_id, Reference::from(page_slug))
                .await
                .or_raise(make_error)?
        {
            warn!(
                "Requesting missing page connections for page that exists (site id {}, page id {})",
                site_id, page.page_id,
            );
            bail!(Error::new(
                format!(
                    "cannot get missing page connections for page '{}' that exists (site ID {}, page ID {})",
                    page_slug, site_id, page.page_id
                ),
                ErrorType::PageLink
            ));
        }

        Self::get_to_missing_rows(ctx, site_id, page_slug, connection_types).await
    }

    pub async fn get_to_missing_rows(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_slug: &str,
        connection_types: Option<&[ConnectionType]>,
    ) -> Result<GetLinksToMissingOutput> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                match connection_types {
                    Some(ctypes) => format!(
                        "failed to get connections to missing site ID {} page '{}' (connection types {:?}",
                        site_id, page_slug, ctypes,
                    ),
                    None => format!(
                        "failed to get connections to missing site ID {} page '{}'  (all connection types)",
                        site_id, page_slug,
                    ),
                },
                ErrorType::PageLink,
            )
        };

        let connections = PageConnectionMissing::find()
            .filter(
                Condition::all()
                    .add(page_connection_missing::Column::ToSiteId.eq(site_id))
                    .add(page_connection_missing::Column::ToPageSlug.eq(page_slug))
                    .add_option(make_contype_condition!(
                        page_connection_missing,
                        connection_types
                    )),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        Ok(GetLinksToMissingOutput { connections })
    }

    pub async fn get_external_from(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<GetLinksExternalFromOutput> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!("failed to get links from page ID {}", page_id),
                ErrorType::PageLink,
            )
        };

        let links = PageLink::find()
            .filter(page_link::Column::PageId.eq(page_id))
            .all(txn)
            .await
            .or_raise(make_error)?;

        Ok(GetLinksExternalFromOutput { links })
    }

    pub async fn get_external_to(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        url: &str,
    ) -> Result<GetLinksExternalToOutput> {
        let txn = ctx.transaction();

        let make_error = || {
            Error::new(
                format!(
                    "failed to get links to external URL {} on site ID {}",
                    url, site_id
                ),
                ErrorType::PageLink,
            )
        };

        let links = PageLink::find()
            .join(JoinType::InnerJoin, page_link::Relation::Page.def())
            .filter(
                Condition::all()
                    .add(page_link::Column::Url.eq(url))
                    .add(page::Column::SiteId.eq(site_id)),
            )
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(
                |PageLinkModel {
                     created_at,
                     updated_at,
                     page_id,
                     count,
                     ..
                 }| ToExternalLink {
                    created_at,
                    updated_at,
                    page_id,
                    count,
                },
            )
            .collect();

        Ok(GetLinksExternalToOutput { links })
    }

    pub async fn get_page_usage_warnings(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        slug: &str,
        thresholds: PageUsageWarningThresholds,
        actions: Option<&[PageUsageAction]>,
    ) -> Result<PageUsageAssessment> {
        #[derive(Debug, FromQueryResult)]
        struct UsageCountsRow {
            inclusion_count: i64,
            component_usage_count: i64,
            descendant_count: i64,
        }

        let make_error = || {
            Error::new(
                format!("failed to evaluate usage warnings for page ID {page_id}"),
                ErrorType::PageLink,
            )
        };

        let row = UsageCountsRow::find_by_statement(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "WITH RECURSIVE descendants AS ( \
                SELECT pp.child_page_id AS page_id, ARRAY[$1::BIGINT, pp.child_page_id] AS visited \
                FROM page_parent pp \
                JOIN page child_page ON child_page.page_id = pp.child_page_id \
                WHERE pp.parent_page_id = $1 AND child_page.site_id = $2 AND child_page.deleted_at IS NULL \
                UNION ALL \
                SELECT pp.child_page_id AS page_id, d.visited || pp.child_page_id \
                FROM descendants d \
                JOIN page_parent pp ON pp.parent_page_id = d.page_id \
                JOIN page child_page ON child_page.page_id = pp.child_page_id \
                WHERE child_page.site_id = $2 AND child_page.deleted_at IS NULL \
                  AND NOT (pp.child_page_id = ANY(d.visited)) \
            ) \
            SELECT \
                (SELECT COUNT(DISTINCT pc.from_page_id)::BIGINT \
                 FROM page_connection pc \
                 JOIN page src ON src.page_id = pc.from_page_id \
                 WHERE pc.to_page_id = $1 AND pc.from_page_id <> $1 \
                   AND src.site_id = $2 AND src.deleted_at IS NULL \
                   AND pc.connection_type IN ('include-messy', 'include-elements', 'component')) AS inclusion_count, \
                (SELECT COUNT(DISTINCT pc.from_page_id)::BIGINT \
                 FROM page_connection pc \
                 JOIN page src ON src.page_id = pc.from_page_id \
                 WHERE pc.to_page_id = $1 AND pc.from_page_id <> $1 \
                   AND src.site_id = $2 AND src.deleted_at IS NULL \
                   AND pc.connection_type = 'component') AS component_usage_count, \
                (SELECT COUNT(DISTINCT page_id)::BIGINT FROM descendants) AS descendant_count",
            [Value::from(page_id), Value::from(site_id)],
        ))
        .one(ctx.transaction())
        .await
        .or_raise(make_error)?
        .unwrap_or(UsageCountsRow {
            inclusion_count: 0,
            component_usage_count: 0,
            descendant_count: 0,
        });

        let metrics = PageUsageMetrics {
            inclusion_count: u64::try_from(row.inclusion_count).unwrap_or(0),
            component_usage_count: u64::try_from(row.component_usage_count).unwrap_or(0),
            descendant_count: u64::try_from(row.descendant_count).unwrap_or(0),
            is_component_or_template: is_component_or_template_slug(slug),
        };

        Ok(evaluate_page_usage_warnings(
            page_id, slug, metrics, thresholds, actions,
        ))
    }

    pub async fn update(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        backlinks: &Backlinks<'_>,
        redirect_page_ref: Option<PageRef>,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to update links for site ID {} page ID {}",
                    site_id, page_id
                ),
                ErrorType::PageLink,
            )
        };
        let redirect_page_refs = redirect_page_ref.into_iter().collect::<Vec<_>>();
        let external_wiki_page_refs =
            resolve_external_wiki_backlinks(ctx, site_id, &backlinks.external_links)
                .await
                .or_raise(make_error)?;
        let mut batches = vec![
            (
                backlinks.included_pages.as_slice(),
                ConnectionType::IncludeMessy,
            ),
            (backlinks.internal_links.as_slice(), ConnectionType::Link),
        ];
        if !external_wiki_page_refs.is_empty() {
            batches.push((external_wiki_page_refs.as_slice(), ConnectionType::Link));
        }
        if !redirect_page_refs.is_empty() {
            batches.push((redirect_page_refs.as_slice(), ConnectionType::Redirect));
        }
        let mut connection_counts = resolve_connection_counts(ctx, site_id, batches)
            .await
            .or_raise(make_error)?;
        let mut external_links = HashMap::new();

        for url in &backlinks.external_links {
            let entry = external_links.entry(str!(url)).or_insert(0);
            *entry += 1;
        }

        let (result1, result2, result3) = join!(
            update_connections(ctx, page_id, &mut connection_counts.present),
            update_connections_missing(ctx, page_id, &mut connection_counts.missing),
            update_external_links(ctx, page_id, &mut external_links),
        );
        raise_multiple!(result1, result2, result3; make_error);

        Ok(())
    }

    pub async fn update_missing_files(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        site_slug: &str,
        rendered_html: &str,
    ) -> Result<()> {
        missing_files::update_missing_files(
            ctx,
            site_id,
            page_id,
            site_slug,
            rendered_html,
        )
        .await
    }

    pub async fn clear_missing_file_target(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_slug: &str,
        file_name: &str,
    ) -> Result<()> {
        missing_files::clear_missing_file_target(ctx, site_id, page_slug, file_name).await
    }

    pub async fn get_missing_files_from(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<GetMissingFilesFromOutput> {
        let files = PageFileMissing::find()
            .filter(page_file_missing::Column::FromPageId.eq(page_id))
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to get missing files from page ID {page_id}"),
                    ErrorType::PageLink,
                )
            })?;
        Ok(GetMissingFilesFromOutput { files })
    }

    pub async fn get_missing_files_to(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_slug: &str,
        file_name: Option<&str>,
    ) -> Result<GetMissingFilesToOutput> {
        let mut normalized_slug = page_slug.to_owned();
        wikidot_normalize::normalize(&mut normalized_slug);
        let mut condition = Condition::all()
            .add(page_file_missing::Column::ToSiteId.eq(site_id))
            .add(page_file_missing::Column::ToPageSlug.eq(normalized_slug));
        if let Some(file_name) = file_name {
            condition = condition.add(page_file_missing::Column::FileName.eq(file_name));
        }
        let files = PageFileMissing::find()
            .filter(condition)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to get missing files referencing {page_slug} on site ID {site_id}"
                    ),
                    ErrorType::PageLink,
                )
            })?;
        Ok(GetMissingFilesToOutput { files })
    }

    pub async fn get_missing_files_for_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<GetSiteMissingFilesOutput> {
        let files = PageFileMissing::find()
            .filter(page_file_missing::Column::ToSiteId.eq(site_id))
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to get missing files for site ID {site_id}"),
                    ErrorType::PageLink,
                )
            })?;
        Ok(GetSiteMissingFilesOutput { files })
    }

    pub async fn get_broken_links(
        ctx: &ServiceContext<'_>,
        input: GetBrokenLinks<'_>,
    ) -> Result<GetBrokenLinksOutput> {
        broken_links::get_broken_links(ctx, input).await
    }

    pub fn extract_forum_thread_backlink_ids(
        html_body: &str,
        backlinks: &Backlinks<'_>,
    ) -> Vec<i64> {
        let mut thread_ids = BTreeSet::new();
        let mut scan = |text: &str| {
            for captures in FORUM_THREAD_LINK_REGEX.captures_iter(text) {
                if let Some(id_match) = captures.name("id")
                    && let Ok(thread_id) = id_match.as_str().parse::<i64>()
                    && thread_id > 0
                {
                    thread_ids.insert(thread_id);
                }
            }
        };

        scan(html_body);
        for url in &backlinks.external_links {
            scan(url.as_ref());
        }
        for page_ref in &backlinks.internal_links {
            scan(page_ref.page());
        }
        thread_ids.into_iter().collect()
    }

    pub async fn update_forum_thread_backlinks(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        html_body: &str,
        backlinks: &Backlinks<'_>,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to update forum thread backlinks for page ID {page_id} on site ID {site_id}"
                ),
                ErrorType::PageLink,
            )
        };
        let txn = ctx.transaction();
        let candidate_ids = Self::extract_forum_thread_backlink_ids(html_body, backlinks);

        let existing_rows: Vec<(i64, i64)> = ForumThreadBacklink::find()
            .select_only()
            .column(forum_thread_backlink::Column::SiteId)
            .column(forum_thread_backlink::Column::ForumThreadId)
            .filter(forum_thread_backlink::Column::PageId.eq(page_id))
            .into_tuple()
            .all(txn)
            .await
            .or_raise(make_error)?;
        let existing = existing_rows.into_iter().collect::<BTreeSet<_>>();

        let desired_thread_ids = if candidate_ids.is_empty() {
            BTreeSet::new()
        } else {
            let valid_thread_ids: Vec<i64> = ForumThread::find()
                .select_only()
                .column(forum_thread::Column::ForumThreadId)
                .filter(
                    Condition::all()
                        .add(forum_thread::Column::SiteId.eq(site_id))
                        .add(forum_thread::Column::DeletedAt.is_null())
                        .add(forum_thread::Column::ForumThreadId.is_in(candidate_ids)),
                )
                .into_tuple()
                .all(txn)
                .await
                .or_raise(make_error)?;
            valid_thread_ids.into_iter().collect::<BTreeSet<_>>()
        };

        if forum_thread_backlinks_unchanged(&existing, site_id, &desired_thread_ids) {
            return Ok(());
        }

        ForumThreadBacklink::delete_many()
            .filter(forum_thread_backlink::Column::PageId.eq(page_id))
            .exec(txn)
            .await
            .or_raise(make_error)?;

        if desired_thread_ids.is_empty() {
            return Ok(());
        }

        let rows = desired_thread_ids
            .into_iter()
            .map(|forum_thread_id| forum_thread_backlink::ActiveModel {
                site_id: Set(site_id),
                page_id: Set(page_id),
                forum_thread_id: Set(forum_thread_id),
            })
            .collect::<Vec<_>>();
        ForumThreadBacklink::insert_many(rows)
            .exec(txn)
            .await
            .or_raise(make_error)?;
        Ok(())
    }

    pub async fn get_forum_thread_backlinks(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        forum_thread_id: i64,
    ) -> Result<GetForumThreadBacklinksOutput> {
        #[derive(FromQueryResult)]
        struct BacklinkRow {
            page_id: i64,
            slug: String,
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to get backlinks for forum thread ID {forum_thread_id} on site ID {site_id}"
                ),
                ErrorType::PageLink,
            )
        };
        let rows = ForumThreadBacklink::find()
            .select_only()
            .column(page::Column::PageId)
            .column(page::Column::Slug)
            .join(
                JoinType::InnerJoin,
                forum_thread_backlink::Relation::Page.def(),
            )
            .filter(
                Condition::all()
                    .add(forum_thread_backlink::Column::SiteId.eq(site_id))
                    .add(forum_thread_backlink::Column::ForumThreadId.eq(forum_thread_id))
                    .add(page::Column::DeletedAt.is_null()),
            )
            .order_by_asc(page::Column::Slug)
            .into_model::<BacklinkRow>()
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let pages = rows
            .into_iter()
            .map(|row| ForumThreadBacklinkEntry {
                page_id: row.page_id,
                title: row.slug.clone(),
                slug: row.slug,
            })
            .collect();

        Ok(GetForumThreadBacklinksOutput {
            forum_thread_id,
            pages,
        })
    }
}

fn forum_thread_backlinks_unchanged(
    existing: &BTreeSet<(i64, i64)>,
    site_id: i64,
    desired_thread_ids: &BTreeSet<i64>,
) -> bool {
    existing.len() == desired_thread_ids.len()
        && existing.iter().all(|(existing_site_id, thread_id)| {
            *existing_site_id == site_id && desired_thread_ids.contains(thread_id)
        })
}

async fn update_connections(
    ctx: &ServiceContext<'_>,
    from_page_id: i64,
    counts: &mut HashMap<(i64, ConnectionType), i32>,
) -> Result<()> {
    let txn = ctx.transaction();
    let counts_len = counts.len();
    let make_error = || {
        Error::new(
            format!(
                "failed to update connections from page ID {} to {} values",
                from_page_id, counts_len,
            ),
            ErrorType::PageLink,
        )
    };
    let mut to_page_ids = Vec::with_capacity(counts.len());
    let mut connection_types = Vec::with_capacity(counts.len());
    let mut count_values = Vec::with_capacity(counts.len());
    for ((to_page_id, connection_type), count) in counts.iter() {
        to_page_ids.push(*to_page_id);
        connection_types.push(connection_type.to_string());
        count_values.push(*count);
    }
    let values = || {
        vec![
            Value::from(from_page_id),
            Value::from(to_page_ids.clone()),
            Value::from(connection_types.clone()),
            Value::from(count_values.clone()),
        ]
    };
    let unchanged = txn
        .query_one_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r"
            WITH input(to_page_id, connection_type, count) AS (
                SELECT * FROM unnest($2::BIGINT[], $3::connection_type[], $4::INTEGER[])
            ), diff AS (
                (SELECT to_page_id, connection_type, count FROM page_connection
                 WHERE from_page_id = $1
                 EXCEPT
                 SELECT to_page_id, connection_type, count FROM input)
                UNION ALL
                (SELECT to_page_id, connection_type, count FROM input
                 EXCEPT
                 SELECT to_page_id, connection_type, count FROM page_connection
                 WHERE from_page_id = $1)
            )
            SELECT NOT EXISTS(SELECT 1 FROM diff) AS unchanged
            ",
            values(),
        ))
        .await
        .or_raise(make_error)?
        .ok_or_else(make_error)?
        .try_get::<bool>("", "unchanged")
        .or_raise(make_error)?;
    if unchanged {
        return Ok(());
    }

    let mut upsert_values = values();
    upsert_values.push(Value::from(now()));
    txn.execute_raw(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        r"
        INSERT INTO page_connection (
            from_page_id, to_page_id, connection_type, updated_at, count
        )
        SELECT $1, input.to_page_id, input.connection_type, $5, input.count
        FROM unnest($2::BIGINT[], $3::connection_type[], $4::INTEGER[])
            AS input(to_page_id, connection_type, count)
        ON CONFLICT (from_page_id, to_page_id, connection_type)
        DO UPDATE SET count = EXCLUDED.count, updated_at = EXCLUDED.updated_at
        WHERE page_connection.count IS DISTINCT FROM EXCLUDED.count
        ",
        upsert_values,
    ))
    .await
    .or_raise(make_error)?;
    txn.execute_raw(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        r"
        DELETE FROM page_connection AS existing
        WHERE existing.from_page_id = $1
          AND NOT EXISTS (
              SELECT 1
              FROM unnest($2::BIGINT[], $3::connection_type[], $4::INTEGER[])
                  AS input(to_page_id, connection_type, count)
              WHERE input.to_page_id = existing.to_page_id
                AND input.connection_type = existing.connection_type
          )
        ",
        values(),
    ))
    .await
    .or_raise(make_error)?;
    Ok(())
}

async fn update_connections_missing(
    ctx: &ServiceContext<'_>,
    from_page_id: i64,
    counts: &mut HashMap<(i64, String, ConnectionType), i32>,
) -> Result<()> {
    let txn = ctx.transaction();
    let counts_len = counts.len();
    let make_error = || {
        Error::new(
            format!(
                "failed to update missing connections from page ID {} to {} values",
                from_page_id, counts_len,
            ),
            ErrorType::PageLink,
        )
    };
    let mut to_site_ids = Vec::with_capacity(counts.len());
    let mut to_page_slugs = Vec::with_capacity(counts.len());
    let mut connection_types = Vec::with_capacity(counts.len());
    let mut count_values = Vec::with_capacity(counts.len());
    for ((to_site_id, to_page_slug, connection_type), count) in counts.iter() {
        to_site_ids.push(*to_site_id);
        to_page_slugs.push(to_page_slug.clone());
        connection_types.push(connection_type.to_string());
        count_values.push(*count);
    }
    let values = || {
        vec![
            Value::from(from_page_id),
            Value::from(to_site_ids.clone()),
            Value::from(to_page_slugs.clone()),
            Value::from(connection_types.clone()),
            Value::from(count_values.clone()),
        ]
    };
    let unchanged = txn
        .query_one_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r"
            WITH input(to_site_id, to_page_slug, connection_type, count) AS (
                SELECT * FROM unnest($2::BIGINT[], $3::TEXT[], $4::connection_type[], $5::INTEGER[])
            ), diff AS (
                (SELECT to_site_id, to_page_slug, connection_type, count
                 FROM page_connection_missing WHERE from_page_id = $1
                 EXCEPT
                 SELECT to_site_id, to_page_slug, connection_type, count FROM input)
                UNION ALL
                (SELECT to_site_id, to_page_slug, connection_type, count FROM input
                 EXCEPT
                 SELECT to_site_id, to_page_slug, connection_type, count
                 FROM page_connection_missing WHERE from_page_id = $1)
            )
            SELECT NOT EXISTS(SELECT 1 FROM diff) AS unchanged
            ",
            values(),
        ))
        .await
        .or_raise(make_error)?
        .ok_or_else(make_error)?
        .try_get::<bool>("", "unchanged")
        .or_raise(make_error)?;
    if unchanged {
        return Ok(());
    }

    let mut upsert_values = values();
    upsert_values.push(Value::from(now()));
    txn.execute_raw(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        r"
        INSERT INTO page_connection_missing (
            from_page_id, to_site_id, to_page_slug, connection_type, updated_at, count
        )
        SELECT $1, input.to_site_id, input.to_page_slug, input.connection_type,
               $6, input.count
        FROM unnest($2::BIGINT[], $3::TEXT[], $4::connection_type[], $5::INTEGER[])
            AS input(to_site_id, to_page_slug, connection_type, count)
        ON CONFLICT (from_page_id, to_site_id, to_page_slug, connection_type)
        DO UPDATE SET count = EXCLUDED.count, updated_at = EXCLUDED.updated_at
        WHERE page_connection_missing.count IS DISTINCT FROM EXCLUDED.count
        ",
        upsert_values,
    ))
    .await
    .or_raise(make_error)?;
    txn.execute_raw(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        r"
        DELETE FROM page_connection_missing AS existing
        WHERE existing.from_page_id = $1
          AND NOT EXISTS (
              SELECT 1
              FROM unnest($2::BIGINT[], $3::TEXT[], $4::connection_type[], $5::INTEGER[])
                  AS input(to_site_id, to_page_slug, connection_type, count)
              WHERE input.to_site_id = existing.to_site_id
                AND input.to_page_slug = existing.to_page_slug
                AND input.connection_type = existing.connection_type
          )
        ",
        values(),
    ))
    .await
    .or_raise(make_error)?;
    Ok(())
}

async fn update_external_links(
    ctx: &ServiceContext<'_>,
    from_page_id: i64,
    counts: &mut HashMap<String, i32>,
) -> Result<()> {
    let txn = ctx.transaction();
    let make_error = || {
        Error::new(
            format!(
                "failed to update external links from page ID {}",
                from_page_id
            ),
            ErrorType::PageLink,
        )
    };
    let mut urls = Vec::with_capacity(counts.len());
    let mut count_values = Vec::with_capacity(counts.len());
    for (url, count) in counts.iter() {
        urls.push(url.clone());
        count_values.push(*count);
    }
    let values = || {
        vec![
            Value::from(from_page_id),
            Value::from(urls.clone()),
            Value::from(count_values.clone()),
        ]
    };
    let unchanged = txn
        .query_one_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            r"
            WITH input(url, count) AS (
                SELECT * FROM unnest($2::TEXT[], $3::INTEGER[])
            ), diff AS (
                (SELECT url, count FROM page_link WHERE page_id = $1
                 EXCEPT
                 SELECT url, count FROM input)
                UNION ALL
                (SELECT url, count FROM input
                 EXCEPT
                 SELECT url, count FROM page_link WHERE page_id = $1)
            )
            SELECT NOT EXISTS(SELECT 1 FROM diff) AS unchanged
            ",
            values(),
        ))
        .await
        .or_raise(make_error)?
        .ok_or_else(make_error)?
        .try_get::<bool>("", "unchanged")
        .or_raise(make_error)?;
    if unchanged {
        return Ok(());
    }

    let mut upsert_values = values();
    upsert_values.push(Value::from(now()));
    txn.execute_raw(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        r"
        INSERT INTO page_link (page_id, url, updated_at, count)
        SELECT $1, input.url, $4, input.count
        FROM unnest($2::TEXT[], $3::INTEGER[]) AS input(url, count)
        ON CONFLICT (page_id, url)
        DO UPDATE SET count = EXCLUDED.count, updated_at = EXCLUDED.updated_at
        WHERE page_link.count IS DISTINCT FROM EXCLUDED.count
        ",
        upsert_values,
    ))
    .await
    .or_raise(make_error)?;
    txn.execute_raw(Statement::from_sql_and_values(
        DatabaseBackend::Postgres,
        r"
        DELETE FROM page_link AS existing
        WHERE existing.page_id = $1
          AND NOT EXISTS (
              SELECT 1
              FROM unnest($2::TEXT[], $3::INTEGER[]) AS input(url, count)
              WHERE input.url = existing.url
          )
        ",
        values(),
    ))
    .await
    .or_raise(make_error)?;
    Ok(())
}

#[cfg(test)]
mod forum_thread_backlink_tests {
    use super::{LinkService, forum_thread_backlinks_unchanged};
    use ftml::data::Backlinks;
    use std::borrow::Cow;
    use std::collections::BTreeSet;

    #[test]
    fn extracts_deduplicated_forum_thread_ids_from_html_and_links() {
        let html = r#"
            <p>See <a href="/forum/t-12345/tag-suggestions">thread</a>,
            <a href="https://example.wikijump.test/forum/t-67890#post-99">post</a>,
            <a href="/forum/t-12345">duplicate</a>,
            and <a href="/forum/c-55/general">category</a>.</p>
        "#;
        let mut backlinks = Backlinks::default();
        backlinks.external_links.push(Cow::Borrowed(
            "https://scp-wiki.wikidot.com/forum/t-42/discussion",
        ));

        let ids = LinkService::extract_forum_thread_backlink_ids(html, &backlinks);
        assert_eq!(ids, vec![42, 12345, 67890]);
    }

    #[test]
    fn ignores_non_thread_links_and_zero_ids() {
        let html = r#"<a href="/forum/t-0">zero</a> <a href="/scp-173">page</a>"#;
        let ids =
            LinkService::extract_forum_thread_backlink_ids(html, &Backlinks::default());
        assert!(ids.is_empty());
    }

    #[test]
    fn forum_thread_backlink_comparison_detects_exact_set_matches() {
        let desired = BTreeSet::from([11, 22]);
        assert!(forum_thread_backlinks_unchanged(
            &BTreeSet::from([(3, 11), (3, 22)]),
            3,
            &desired,
        ));
        assert!(forum_thread_backlinks_unchanged(
            &BTreeSet::new(),
            3,
            &BTreeSet::new(),
        ));
        assert!(!forum_thread_backlinks_unchanged(
            &BTreeSet::from([(3, 11)]),
            3,
            &desired,
        ));
        assert!(!forum_thread_backlinks_unchanged(
            &BTreeSet::from([(3, 11), (3, 22), (3, 33)]),
            3,
            &desired,
        ));
        assert!(!forum_thread_backlinks_unchanged(
            &BTreeSet::from([(4, 11), (3, 22)]),
            3,
            &desired,
        ));
        assert!(!forum_thread_backlinks_unchanged(
            &BTreeSet::from([(3, 11), (3, 22)]),
            3,
            &BTreeSet::new(),
        ));
    }
}
