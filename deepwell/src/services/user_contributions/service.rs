use super::structs::{
    ContributionSortOrder, ListUserContributionsInput, ListUserContributionsOutput,
    UserContributionItem, UserContributionKind,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::ServiceContext;
use sea_orm::{ConnectionTrait, FromQueryResult, Statement, Value};
use std::cmp::Ordering;
use std::collections::HashSet;
use time::OffsetDateTime;

pub const DEFAULT_CONTRIBUTIONS_LIMIT: u64 = 50;
pub const MAX_CONTRIBUTIONS_LIMIT: u64 = 200;

pub fn extract_slug_category(slug: &str) -> &str {
    slug.split_once(':')
        .map(|(cat, _)| cat)
        .filter(|cat| !cat.is_empty())
        .unwrap_or("_default")
}

fn contribution_page_bounds(input: &ListUserContributionsInput) -> (usize, usize) {
    let offset = usize::try_from(input.offset.unwrap_or(0)).unwrap_or(usize::MAX);
    let limit = usize::try_from(
        input
            .limit
            .unwrap_or(DEFAULT_CONTRIBUTIONS_LIMIT)
            .clamp(1, MAX_CONTRIBUTIONS_LIMIT),
    )
    .unwrap_or(DEFAULT_CONTRIBUTIONS_LIMIT as usize);
    (offset, limit)
}

pub fn filter_and_paginate_contributions(
    mut items: Vec<UserContributionItem>,
    input: &ListUserContributionsInput,
) -> Result<ListUserContributionsOutput> {
    if let (Some(after), Some(before)) = (input.created_after, input.created_before)
        && after > before
    {
        bail!(Error::new(
            "created_after must not be later than created_before",
            ErrorType::BadRequest,
        ));
    }

    let allowed_kinds: Option<HashSet<UserContributionKind>> = if input.kinds.is_empty() {
        None
    } else {
        Some(input.kinds.iter().copied().collect())
    };
    let category_filter = input
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let query_filter = input
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    items.retain(|item| {
        if let Some(site_id) = input.site_id
            && item.site_id != site_id
        {
            return false;
        }
        if let Some(ref kinds) = allowed_kinds
            && !kinds.contains(&item.kind)
        {
            return false;
        }
        if let Some(page_id) = input.page_id
            && item.page_id != Some(page_id)
        {
            return false;
        }
        if let Some(thread_id) = input.forum_thread_id
            && item.forum_thread_id != Some(thread_id)
        {
            return false;
        }
        if let Some(after) = input.created_after
            && item.created_at < after
        {
            return false;
        }
        if let Some(before) = input.created_before
            && item.created_at > before
        {
            return false;
        }
        if let Some(ref expected_cat) = category_filter {
            let Some(ref slug) = item.page_slug else {
                return false;
            };
            if extract_slug_category(slug).to_lowercase() != *expected_cat {
                return false;
            }
        }
        if let Some(ref q) = query_filter {
            let matched = item.comments.to_lowercase().contains(q)
                || item
                    .title
                    .as_deref()
                    .is_some_and(|t| t.to_lowercase().contains(q))
                || item
                    .page_slug
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(q))
                || item
                    .file_name
                    .as_deref()
                    .is_some_and(|f| f.to_lowercase().contains(q));
            if !matched {
                return false;
            }
        }
        true
    });

    items.sort_by(|a, b| {
        let primary = match input.sort_order {
            ContributionSortOrder::NewestFirst => b.created_at.cmp(&a.created_at),
            ContributionSortOrder::OldestFirst => a.created_at.cmp(&b.created_at),
        };
        if primary != Ordering::Equal {
            primary
        } else {
            b.contribution_id.cmp(&a.contribution_id)
        }
    });

    let total_count = items.len();
    let (offset, limit) = contribution_page_bounds(input);

    let page_items: Vec<UserContributionItem> =
        items.into_iter().skip(offset).take(limit).collect();
    let has_more = offset.saturating_add(page_items.len()) < total_count;

    Ok(ListUserContributionsOutput {
        items: page_items,
        total_count,
        has_more,
    })
}

struct ContributionSource {
    kind: UserContributionKind,
    table: &'static str,
    id_column: &'static str,
    columns: &'static str,
}

const PAGE_REVISIONS: ContributionSource = ContributionSource {
    kind: UserContributionKind::PageRevision,
    table: "page_revision",
    id_column: "revision_id",
    columns: "page_id, slug AS page_slug, NULL::BIGINT AS file_id, NULL::TEXT AS file_name, \
              NULL::BIGINT AS forum_thread_id, NULL::BIGINT AS forum_post_id, title",
};

const FILE_REVISIONS: ContributionSource = ContributionSource {
    kind: UserContributionKind::FileRevision,
    table: "file_revision",
    id_column: "revision_id",
    columns: "page_id, NULL::TEXT AS page_slug, file_id, name AS file_name, \
              NULL::BIGINT AS forum_thread_id, NULL::BIGINT AS forum_post_id, NULL::TEXT AS title",
};

const FORUM_POST_REVISIONS: ContributionSource = ContributionSource {
    kind: UserContributionKind::ForumPost,
    table: "forum_post_revision",
    id_column: "forum_post_revision_id",
    columns: "NULL::BIGINT AS page_id, NULL::TEXT AS page_slug, NULL::BIGINT AS file_id, \
              NULL::TEXT AS file_name, forum_thread_id, forum_post_id, title",
};

#[derive(Debug, FromQueryResult)]
struct ContributionRow {
    source_index: i32,
    contribution_id: i64,
    site_id: i64,
    user_id: i64,
    page_id: Option<i64>,
    page_slug: Option<String>,
    file_id: Option<i64>,
    file_name: Option<String>,
    forum_thread_id: Option<i64>,
    forum_post_id: Option<i64>,
    revision_number: i32,
    title: Option<String>,
    comments: String,
    created_at: OffsetDateTime,
    source_total: i64,
}

fn push_value(values: &mut Vec<Value>, value: Value) -> String {
    values.push(value);
    format!("${}", values.len())
}

fn has_text(filter: Option<&str>) -> bool {
    filter.is_some_and(|value| !value.trim().is_empty())
}

fn contribution_sources(input: &ListUserContributionsInput) -> Vec<ContributionSource> {
    let wants = |kind| input.kinds.is_empty() || input.kinds.contains(&kind);
    let mut sources = Vec::new();
    if wants(UserContributionKind::PageRevision) && input.forum_thread_id.is_none() {
        sources.push(PAGE_REVISIONS);
    }
    if wants(UserContributionKind::FileRevision)
        && input.forum_thread_id.is_none()
        && input.category.is_none()
    {
        sources.push(FILE_REVISIONS);
    }
    if wants(UserContributionKind::ForumPost)
        && input.page_id.is_none()
        && input.category.is_none()
    {
        sources.push(FORUM_POST_REVISIONS);
    }
    sources
}

fn contributions_query(
    input: &ListUserContributionsInput,
    sources: &[ContributionSource],
    row_limit: Option<i64>,
) -> (String, Vec<Value>) {
    let mut values = Vec::new();
    let mut conditions = vec![format!(
        "user_id = {}",
        push_value(&mut values, Value::from(input.user_id))
    )];
    for (column, id) in [
        ("site_id", input.site_id),
        ("page_id", input.page_id),
        ("forum_thread_id", input.forum_thread_id),
    ] {
        if let Some(id) = id {
            let parameter = push_value(&mut values, Value::from(id));
            conditions.push(format!("{column} = {parameter}"));
        }
    }
    for (operator, timestamp) in
        [(">=", input.created_after), ("<=", input.created_before)]
    {
        if let Some(timestamp) = timestamp {
            let parameter = push_value(&mut values, Value::from(timestamp));
            conditions.push(format!("created_at {operator} {parameter}"));
        }
    }
    let conditions = conditions.join(" AND ");
    let direction = match input.sort_order {
        ContributionSortOrder::NewestFirst => "DESC",
        ContributionSortOrder::OldestFirst => "ASC",
    };
    let limit = match row_limit {
        Some(limit) => {
            format!("LIMIT {}", push_value(&mut values, Value::from(limit)))
        }
        None => String::new(),
    };

    let queries = sources
        .iter()
        .enumerate()
        .map(|(index, source)| {
            let ContributionSource {
                table,
                id_column,
                columns,
                ..
            } = source;
            format!(
                "(SELECT {index}::INTEGER AS source_index, {id_column} AS contribution_id, \
                         site_id, user_id, {columns}, revision_number, comments, created_at, \
                         COUNT(*) OVER () AS source_total \
                    FROM {table} \
                   WHERE {conditions} \
                   ORDER BY created_at {direction}, {id_column} DESC \
                   {limit})"
            )
        })
        .collect::<Vec<_>>();
    (queries.join(" UNION ALL "), values)
}

#[derive(Debug)]
pub struct UserContributionsService;

impl UserContributionsService {
    pub async fn list(
        ctx: &ServiceContext<'_>,
        input: ListUserContributionsInput,
    ) -> Result<ListUserContributionsOutput> {
        if let (Some(after), Some(before)) = (input.created_after, input.created_before)
            && after > before
        {
            bail!(Error::new(
                "created_after must not be later than created_before",
                ErrorType::BadRequest,
            ));
        }

        let sources = contribution_sources(&input);
        if sources.is_empty() {
            return filter_and_paginate_contributions(Vec::new(), &input);
        }

        let filters_text =
            has_text(input.category.as_deref()) || has_text(input.query.as_deref());
        let (offset, limit) = contribution_page_bounds(&input);
        let row_limit = (!filters_text)
            .then(|| i64::try_from(offset.saturating_add(limit)).unwrap_or(i64::MAX));

        let (sql, values) = contributions_query(&input, &sources, row_limit);
        let txn = ctx.transaction();
        let mut rows = ContributionRow::find_by_statement(
            Statement::from_sql_and_values(txn.get_database_backend(), sql, values),
        )
        .all(txn)
        .await
        .or_raise(|| {
            Error::new(
                format!("failed to list contributions for user ID {}", input.user_id),
                ErrorType::User,
            )
        })?;
        rows.sort_by_key(|row| row.source_index);

        let mut source_totals = vec![0; sources.len()];
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let source_index = row.source_index as usize;
            source_totals[source_index] = row.source_total as usize;
            items.push(UserContributionItem {
                kind: sources[source_index].kind,
                contribution_id: row.contribution_id,
                site_id: row.site_id,
                user_id: row.user_id,
                page_id: row.page_id,
                page_slug: row.page_slug,
                file_id: row.file_id,
                file_name: row.file_name,
                forum_thread_id: row.forum_thread_id,
                forum_post_id: row.forum_post_id,
                revision_number: row.revision_number,
                title: row.title,
                comments: row.comments,
                created_at: row.created_at,
            });
        }

        let mut output = filter_and_paginate_contributions(items, &input)?;
        if !filters_text {
            output.total_count = source_totals.iter().sum();
            output.has_more =
                offset.saturating_add(output.items.len()) < output.total_count;
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::ServerState;
    use crate::services::context::test_state::state_with_database;
    use sea_orm::{
        DatabaseTransaction, DbBackend, DbErr, IntoMockRow, MockDatabase, MockRow,
        TransactionTrait,
    };
    use std::collections::BTreeMap;

    fn db_error() -> DbErr {
        DbErr::Custom("offline".to_owned())
    }

    fn row<const N: usize>(cells: [(&'static str, Value); N]) -> MockRow {
        BTreeMap::from(cells).into_mock_row()
    }

    async fn harness(db: MockDatabase) -> (ServerState, DatabaseTransaction) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction)
    }

    async fn statements(
        state: ServerState,
        transaction: DatabaseTransaction,
    ) -> Vec<String> {
        transaction.commit().await.unwrap();
        state
            .database
            .clone()
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql != "BEGIN" && sql != "COMMIT")
            .collect()
    }
    use time::macros::datetime;

    fn sample_items() -> Vec<UserContributionItem> {
        vec![
            UserContributionItem {
                kind: UserContributionKind::PageRevision,
                contribution_id: 1,
                site_id: 10,
                user_id: 42,
                page_id: Some(100),
                page_slug: Some("scp-173".to_owned()),
                file_id: None,
                file_name: None,
                forum_thread_id: None,
                forum_post_id: None,
                revision_number: 1,
                title: Some("SCP-173".to_owned()),
                comments: "Initial draft".to_owned(),
                created_at: datetime!(2026-12-01 10:00:00 UTC),
            },
            UserContributionItem {
                kind: UserContributionKind::ForumPost,
                contribution_id: 2,
                site_id: 20,
                user_id: 42,
                page_id: None,
                page_slug: None,
                file_id: None,
                file_name: None,
                forum_thread_id: Some(500),
                forum_post_id: Some(501),
                revision_number: 0,
                title: Some("Critique reply".to_owned()),
                comments: "Great pacing".to_owned(),
                created_at: datetime!(2026-12-02 12:00:00 UTC),
            },
            UserContributionItem {
                kind: UserContributionKind::PageRevision,
                contribution_id: 3,
                site_id: 10,
                user_id: 42,
                page_id: Some(101),
                page_slug: Some("theme:black-highlighter".to_owned()),
                file_id: None,
                file_name: None,
                forum_thread_id: None,
                forum_post_id: None,
                revision_number: 2,
                title: Some("Black Highlighter".to_owned()),
                comments: "CSS fix".to_owned(),
                created_at: datetime!(2026-12-03 15:00:00 UTC),
            },
        ]
    }

    fn base_input() -> ListUserContributionsInput {
        ListUserContributionsInput {
            user_id: 42,
            site_id: None,
            kinds: Vec::new(),
            page_id: None,
            forum_thread_id: None,
            category: None,
            query: None,
            created_after: None,
            created_before: None,
            sort_order: ContributionSortOrder::NewestFirst,
            limit: None,
            offset: None,
        }
    }

    #[test]
    fn filters_by_site_kind_category_query_and_date_range() {
        let mut by_site = base_input();
        by_site.site_id = Some(20);
        let out = filter_and_paginate_contributions(sample_items(), &by_site).unwrap();
        assert_eq!(out.total_count, 1);
        assert_eq!(out.items[0].kind, UserContributionKind::ForumPost);

        let mut by_cat = base_input();
        by_cat.category = Some("theme".to_owned());
        let out = filter_and_paginate_contributions(sample_items(), &by_cat).unwrap();
        assert_eq!(out.total_count, 1);
        assert_eq!(out.items[0].contribution_id, 3);

        let mut by_query = base_input();
        by_query.query = Some("PACING".to_owned());
        let out = filter_and_paginate_contributions(sample_items(), &by_query).unwrap();
        assert_eq!(out.total_count, 1);
        assert_eq!(out.items[0].contribution_id, 2);

        let mut by_date = base_input();
        by_date.created_after = Some(datetime!(2026-12-02 00:00:00 UTC));
        by_date.created_before = Some(datetime!(2026-12-02 23:59:59 UTC));
        let out = filter_and_paginate_contributions(sample_items(), &by_date).unwrap();
        assert_eq!(out.total_count, 1);
        assert_eq!(out.items[0].contribution_id, 2);
    }

    #[test]
    fn sorts_paginates_and_rejects_inverted_date_range() {
        let mut asc = base_input();
        asc.sort_order = ContributionSortOrder::OldestFirst;
        asc.limit = Some(2);
        asc.offset = Some(0);
        let out = filter_and_paginate_contributions(sample_items(), &asc).unwrap();
        assert_eq!(out.total_count, 3);
        assert!(out.has_more);
        assert_eq!(
            out.items
                .iter()
                .map(|i| i.contribution_id)
                .collect::<Vec<_>>(),
            vec![1, 2],
        );

        let mut invalid = base_input();
        invalid.created_after = Some(datetime!(2026-12-05 00:00:00 UTC));
        invalid.created_before = Some(datetime!(2026-12-01 00:00:00 UTC));
        assert_eq!(
            filter_and_paginate_contributions(sample_items(), &invalid)
                .unwrap_err()
                .error_type,
            ErrorType::BadRequest,
        );
    }

    #[test]
    fn extract_slug_category_defaults_when_unprefixed() {
        assert_eq!(extract_slug_category("scp-173"), "_default");
        assert_eq!(extract_slug_category("theme:sigma"), "theme");
        assert_eq!(extract_slug_category(":leading"), "_default");
    }

    fn contribution_row(source_index: i32, id: i64, source_total: i64) -> MockRow {
        row([
            ("source_index", Value::from(source_index)),
            ("contribution_id", Value::from(id)),
            ("site_id", Value::from(10i64)),
            ("user_id", Value::from(42i64)),
            ("page_id", Value::from(Some(100i64))),
            ("page_slug", Value::from(Some("theme:sigma"))),
            ("file_id", Value::from(None::<i64>)),
            ("file_name", Value::from(None::<String>)),
            ("forum_thread_id", Value::from(None::<i64>)),
            ("forum_post_id", Value::from(None::<i64>)),
            ("revision_number", Value::from(1i32)),
            ("title", Value::from(Some("Sigma"))),
            ("comments", Value::from("edit")),
            (
                "created_at",
                Value::from(datetime!(2026-12-15 00:00:00 UTC)),
            ),
            ("source_total", Value::from(source_total)),
        ])
    }

    #[tokio::test]
    async fn listing_reads_one_bounded_page_per_source_in_one_statement() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres).append_query_results([[
                contribution_row(2, 3, 7),
                contribution_row(0, 3, 5),
            ]]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);
        let mut input = base_input();
        input.site_id = Some(10);
        input.created_after = Some(datetime!(2026-12-01 00:00:00 UTC));
        input.created_before = Some(datetime!(2026-12-31 00:00:00 UTC));
        input.sort_order = ContributionSortOrder::OldestFirst;
        input.limit = Some(1);
        input.offset = Some(1);

        let output = UserContributionsService::list(&ctx, input).await.unwrap();
        assert_eq!(output.total_count, 12);
        assert!(output.has_more);
        assert_eq!(output.items.len(), 1);
        assert_eq!(output.items[0].kind, UserContributionKind::ForumPost);

        drop(ctx);
        let statements = statements(state, transaction).await;
        assert_eq!(statements.len(), 1);
        assert_eq!(statements[0].matches("LIMIT 2").count(), 3);
        assert_eq!(statements[0].matches("created_at ASC").count(), 3);
    }

    #[tokio::test]
    async fn text_filters_read_every_row_and_count_the_matches() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres).append_query_results([[
                contribution_row(0, 4, 2),
                contribution_row(0, 3, 2),
            ]]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);
        let mut input = base_input();
        input.category = Some("theme".to_owned());

        let output = UserContributionsService::list(&ctx, input).await.unwrap();
        assert_eq!(output.total_count, 2);
        assert_eq!(output.items[0].contribution_id, 4);

        drop(ctx);
        let statements = statements(state, transaction).await;
        assert!(!statements[0].contains("LIMIT"));
        assert!(!statements[0].contains("UNION ALL"));
    }

    #[tokio::test]
    async fn contradictory_filters_need_no_query_and_errors_name_the_user() {
        let (state, transaction) = harness(
            MockDatabase::new(DbBackend::Postgres).append_query_errors([db_error()]),
        )
        .await;
        let ctx = ServiceContext::new(&state, &transaction);
        let mut contradictory = base_input();
        contradictory.page_id = Some(100);
        contradictory.forum_thread_id = Some(500);

        let output = UserContributionsService::list(&ctx, contradictory)
            .await
            .unwrap();
        assert_eq!(output.total_count, 0);

        let error = UserContributionsService::list(&ctx, base_input())
            .await
            .unwrap_err();
        assert!(error.to_string().contains("user ID 42"));
    }
}
