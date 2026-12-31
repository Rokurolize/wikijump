use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseBackend, EntityTrait,
    QueryFilter, QueryOrder, QuerySelect, Set, Statement, Value,
};
use std::collections::HashSet;
use time::OffsetDateTime;
use wikidot_normalize::normalize;

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page_part::{self, Entity as PagePart, Model as PagePartModel};
use crate::services::{PageService, ServiceContext};
use crate::types::Reference;
use crate::utils::now;

use super::structs::{
    CreatePagePartInput, PagePartListOutput, PagePartSelector, PagePartSummary,
    PagePartView, UpdatePagePartInput,
};

pub fn validate_part_slug(raw: Option<&str>) -> Result<Option<String>> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let mut slug = trimmed.to_string();
    normalize(&mut slug);
    if slug.is_empty() || slug.contains(':') {
        bail!(Error::new(
            format!("invalid page part slug '{raw}'"),
            ErrorType::BadRequest,
        ));
    }
    Ok(Some(slug))
}

pub fn resolve_part_selector<'a>(
    parts: &'a [PagePartModel],
    selector: &PagePartSelector,
) -> Option<&'a PagePartModel> {
    match selector {
        PagePartSelector::Index(idx) => {
            if *idx < 0 {
                return None;
            }
            parts.iter().find(|part| part.part_index == *idx)
        }
        PagePartSelector::Slug(raw_slug) => {
            let mut target = raw_slug.trim().to_string();
            normalize(&mut target);
            if target.is_empty() {
                return None;
            }
            parts
                .iter()
                .find(|part| part.part_slug.as_deref() == Some(target.as_str()))
        }
    }
}

pub fn validate_reorder_plan(
    existing_ids: &[i64],
    requested_order: &[i64],
) -> Result<()> {
    if existing_ids.len() != requested_order.len() {
        bail!(Error::new(
            format!(
                "reorder plan must include all {} parts, received {}",
                existing_ids.len(),
                requested_order.len()
            ),
            ErrorType::BadRequest,
        ));
    }

    let existing_set: HashSet<i64> = existing_ids.iter().copied().collect();
    let mut seen = HashSet::with_capacity(requested_order.len());
    for &id in requested_order {
        if !existing_set.contains(&id) {
            bail!(Error::new(
                format!("page part ID {id} does not belong to this page"),
                ErrorType::PagePartNotFound,
            ));
        }
        if !seen.insert(id) {
            bail!(Error::new(
                format!("duplicate page part ID {id} in reorder plan"),
                ErrorType::BadRequest,
            ));
        }
    }
    Ok(())
}

fn to_view(model: &PagePartModel, total_parts: usize) -> PagePartView {
    let previous_part_index = (model.part_index > 0).then_some(model.part_index - 1);
    let next_part_index =
        ((model.part_index as usize) + 1 < total_parts).then_some(model.part_index + 1);

    PagePartView {
        page_part_id: model.page_part_id,
        page_id: model.page_id,
        part_index: model.part_index,
        total_parts,
        part_slug: model.part_slug.clone(),
        title: model.title.clone(),
        wikitext: model.wikitext.clone(),
        previous_part_index,
        next_part_index,
        created_at: model.created_at,
        updated_at: model.updated_at,
    }
}

#[derive(Debug, Clone)]
pub struct PagePartService;

impl PagePartService {
    async fn load_ordered_parts(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<Vec<PagePartModel>> {
        let txn = ctx.transaction();
        PagePart::find()
            .filter(page_part::Column::PageId.eq(page_id))
            .order_by_asc(page_part::Column::PartIndex)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load parts for page ID {page_id}"),
                    ErrorType::PagePart,
                )
            })
    }

    async fn load_ordered_summaries(
        ctx: &ServiceContext<'_>,
        page_id: i64,
    ) -> Result<Vec<PagePartSummary>> {
        let parts = PagePart::find()
            .select_only()
            .columns([
                page_part::Column::CreatedAt,
                page_part::Column::PageId,
                page_part::Column::PagePartId,
                page_part::Column::PartIndex,
                page_part::Column::PartSlug,
                page_part::Column::Title,
                page_part::Column::UpdatedAt,
            ])
            .filter(page_part::Column::PageId.eq(page_id))
            .order_by_asc(page_part::Column::PartIndex)
            .into_tuple()
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load parts for page ID {page_id}"),
                    ErrorType::PagePart,
                )
            })?;
        Ok(parts
            .into_iter()
            .map(
                |(
                    created_at,
                    page_id,
                    page_part_id,
                    part_index,
                    part_slug,
                    title,
                    updated_at,
                )| PagePartSummary {
                    page_part_id,
                    page_id,
                    part_index,
                    part_slug,
                    title,
                    created_at,
                    updated_at,
                },
            )
            .collect())
    }

    /// Gives each listed part its paired index. PostgreSQL checks the unique
    /// `(page_id, part_index)` constraint row by row within a statement, so
    /// parts that trade places first move to the unused indices from
    /// `first_free_index`.
    async fn set_part_indices(
        ctx: &ServiceContext<'_>,
        part_ids: Vec<i64>,
        indices: Vec<i32>,
        first_free_index: i32,
    ) -> Result<()> {
        let updated_at = now();
        if part_ids.len() > 1 {
            let parked = (first_free_index..).take(part_ids.len()).collect();
            Self::write_part_indices(ctx, part_ids.clone(), parked, updated_at).await?;
        }
        if !part_ids.is_empty() {
            Self::write_part_indices(ctx, part_ids, indices, updated_at).await?;
        }
        Ok(())
    }

    async fn write_part_indices(
        ctx: &ServiceContext<'_>,
        part_ids: Vec<i64>,
        indices: Vec<i32>,
        updated_at: OffsetDateTime,
    ) -> Result<()> {
        let make_error =
            || Error::new("failed to write page part indices", ErrorType::PagePart);
        let expected = part_ids.len() as u64;
        let written = ctx
            .transaction()
            .execute_raw(Statement::from_sql_and_values(
                DatabaseBackend::Postgres,
                "UPDATE page_part \
                 SET part_index = input.part_index, updated_at = $3 \
                 FROM unnest($1::BIGINT[], $2::INTEGER[]) \
                     AS input(page_part_id, part_index) \
                 WHERE page_part.page_part_id = input.page_part_id",
                [
                    Value::from(part_ids),
                    Value::from(indices),
                    Value::from(updated_at),
                ],
            ))
            .await
            .or_raise(make_error)?
            .rows_affected();
        if written != expected {
            bail!(make_error());
        }
        Ok(())
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
    ) -> Result<PagePartListOutput> {
        let page = PageService::get(ctx, site_id, page_ref).await?;
        let parts = Self::load_ordered_summaries(ctx, page.page_id).await?;
        Ok(PagePartListOutput {
            page_id: page.page_id,
            total_parts: parts.len(),
            parts,
        })
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
        selector: &PagePartSelector,
    ) -> Result<PagePartView> {
        let page = PageService::get(ctx, site_id, page_ref).await?;
        let parts = Self::load_ordered_parts(ctx, page.page_id).await?;
        let selected = resolve_part_selector(&parts, selector).ok_or_else(|| {
            Error::new(
                format!(
                    "page part {selector:?} not found for page ID {}",
                    page.page_id
                ),
                ErrorType::PagePartNotFound,
            )
        })?;
        Ok(to_view(selected, parts.len()))
    }

    pub async fn create(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        input: CreatePagePartInput<'_>,
    ) -> Result<PagePartView> {
        let txn = ctx.transaction();
        let page = PageService::get(ctx, site_id, input.page).await?;
        let part_slug = validate_part_slug(input.part_slug.as_deref())?;
        let existing = Self::load_ordered_summaries(ctx, page.page_id).await?;

        if let Some(slug) = &part_slug
            && existing
                .iter()
                .any(|p| p.part_slug.as_deref() == Some(slug.as_str()))
        {
            bail!(Error::new(
                format!(
                    "page part slug '{slug}' already exists on page ID {}",
                    page.page_id
                ),
                ErrorType::PagePartExists,
            ));
        }

        let next_index = first_free_index(&existing);

        let model = page_part::ActiveModel {
            page_id: Set(page.page_id),
            part_index: Set(next_index),
            part_slug: Set(part_slug),
            title: Set(input.title.trim().to_string()),
            wikitext: Set(input.wikitext),
            created_at: Set(now()),
            ..Default::default()
        };

        let inserted = model.insert(txn).await.or_raise(|| {
            Error::new(
                format!("failed to create part for page ID {}", page.page_id),
                ErrorType::PagePart,
            )
        })?;

        Ok(to_view(&inserted, existing.len() + 1))
    }

    pub async fn update(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        input: UpdatePagePartInput<'_>,
    ) -> Result<PagePartView> {
        let txn = ctx.transaction();
        let page = PageService::get(ctx, site_id, input.page).await?;
        let parts = Self::load_ordered_parts(ctx, page.page_id).await?;
        let target = parts
            .iter()
            .find(|part| part.page_part_id == input.page_part_id)
            .cloned()
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "page part ID {} not found for page ID {}",
                        input.page_part_id, page.page_id
                    ),
                    ErrorType::PagePartNotFound,
                )
            })?;

        let mut active: page_part::ActiveModel = target.into();
        if let Some(raw_slug_opt) = input.part_slug {
            let validated = validate_part_slug(raw_slug_opt.as_deref())?;
            if let Some(slug) = &validated
                && parts.iter().any(|p| {
                    p.page_part_id != input.page_part_id
                        && p.part_slug.as_deref() == Some(slug.as_str())
                })
            {
                bail!(Error::new(
                    format!(
                        "page part slug '{slug}' already exists on page ID {}",
                        page.page_id
                    ),
                    ErrorType::PagePartExists,
                ));
            }
            active.part_slug = Set(validated);
        }
        if let Some(title) = input.title {
            active.title = Set(title.trim().to_string());
        }
        if let Some(wikitext) = input.wikitext {
            active.wikitext = Set(wikitext);
        }
        active.updated_at = Set(Some(now()));

        let updated = active.update(txn).await.or_raise(|| {
            Error::new(
                format!("failed to update page part ID {}", input.page_part_id),
                ErrorType::PagePart,
            )
        })?;

        Ok(to_view(&updated, parts.len()))
    }

    pub async fn delete(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
        page_part_id: i64,
    ) -> Result<()> {
        let page = PageService::get(ctx, site_id, page_ref).await?;
        let deleted = PagePart::delete_many()
            .filter(page_part::Column::PageId.eq(page.page_id))
            .filter(page_part::Column::PagePartId.eq(page_part_id))
            .exec(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to delete page part", ErrorType::PagePart))?;
        if deleted.rows_affected == 0 {
            bail!(Error::new(
                format!(
                    "page part ID {page_part_id} not found on page ID {}",
                    page.page_id
                ),
                ErrorType::PagePartNotFound,
            ));
        }

        // Compact remaining part indices to keep 0..N contiguous.
        let remaining = Self::load_ordered_summaries(ctx, page.page_id).await?;
        let first_free_index = first_free_index(&remaining);
        let (part_ids, indices) = remaining
            .iter()
            .zip(0..)
            .filter(|(part, new_idx)| part.part_index != *new_idx)
            .map(|(part, new_idx)| (part.page_part_id, new_idx))
            .unzip();
        Self::set_part_indices(ctx, part_ids, indices, first_free_index).await
    }

    pub async fn reorder(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_ref: Reference<'_>,
        ordered_part_ids: &[i64],
    ) -> Result<PagePartListOutput> {
        let page_id = PageService::get(ctx, site_id, page_ref).await?.page_id;
        let existing = Self::load_ordered_summaries(ctx, page_id).await?;
        let existing_ids: Vec<i64> = existing.iter().map(|p| p.page_part_id).collect();
        validate_reorder_plan(&existing_ids, ordered_part_ids)?;

        Self::set_part_indices(
            ctx,
            ordered_part_ids.to_vec(),
            (0..).take(ordered_part_ids.len()).collect(),
            first_free_index(&existing),
        )
        .await?;

        let parts = Self::load_ordered_summaries(ctx, page_id).await?;
        Ok(PagePartListOutput {
            page_id,
            total_parts: parts.len(),
            parts,
        })
    }
}

fn first_free_index(parts: &[PagePartSummary]) -> i32 {
    parts.last().map_or(0, |last| last.part_index + 1)
}

#[cfg(test)]
mod edit_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::ServerState;
    use crate::services::context::test_state::{sample_page, state_with_database};
    use sea_orm::{
        DatabaseConnection, DatabaseTransaction, DbErr, MockDatabase, MockExecResult,
        TransactionTrait,
    };

    fn sample_part(id: i64, index: i32, slug: Option<&str>) -> PagePartModel {
        PagePartModel {
            page_part_id: id,
            page_id: 42,
            part_index: index,
            part_slug: slug.map(str::to_string),
            title: format!("Part {}", index + 1),
            wikitext: format!("Body {index}"),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
        }
    }

    #[test]
    fn validate_part_slug_normalizes_and_rejects_category_colons() {
        assert_eq!(
            validate_part_slug(Some(" Part 1 ")).unwrap(),
            Some("part-1".to_string())
        );
        assert_eq!(validate_part_slug(Some("   ")).unwrap(), None);
        assert_eq!(validate_part_slug(None).unwrap(), None);
        assert!(validate_part_slug(Some("cat:part")).is_err());
    }

    #[test]
    fn resolve_part_selector_supports_index_and_slug() {
        let parts = vec![
            sample_part(1, 0, Some("prologue")),
            sample_part(2, 1, Some("epilogue")),
        ];
        assert_eq!(
            resolve_part_selector(&parts, &PagePartSelector::Index(1))
                .map(|p| p.page_part_id),
            Some(2)
        );
        assert!(resolve_part_selector(&parts, &PagePartSelector::Index(-1)).is_none());
        assert!(resolve_part_selector(&parts, &PagePartSelector::Index(5)).is_none());
        assert_eq!(
            resolve_part_selector(
                &parts,
                &PagePartSelector::Slug("Prologue".to_string())
            )
            .map(|p| p.page_part_id),
            Some(1)
        );
    }

    #[test]
    fn to_view_computes_prev_and_next_navigation() {
        let first = to_view(&sample_part(1, 0, None), 3);
        assert_eq!(first.previous_part_index, None);
        assert_eq!(first.next_part_index, Some(1));

        let middle = to_view(&sample_part(2, 1, None), 3);
        assert_eq!(middle.previous_part_index, Some(0));
        assert_eq!(middle.next_part_index, Some(2));

        let last = to_view(&sample_part(3, 2, None), 3);
        assert_eq!(last.previous_part_index, Some(1));
        assert_eq!(last.next_part_index, None);
    }

    #[test]
    fn validate_reorder_plan_enforces_exact_permutation() {
        assert!(validate_reorder_plan(&[1, 2, 3], &[3, 1, 2]).is_ok());
        assert!(validate_reorder_plan(&[1, 2, 3], &[1, 2]).is_err());
        assert!(validate_reorder_plan(&[1, 2, 3], &[1, 1, 2]).is_err());
        assert!(validate_reorder_plan(&[1, 2, 3], &[1, 2, 99]).is_err());
    }

    async fn harness(
        db: MockDatabase,
    ) -> (ServerState, DatabaseTransaction, DatabaseConnection) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        (state, transaction, database)
    }

    fn updated_rows(rows_affected: u64) -> MockExecResult {
        MockExecResult {
            last_insert_id: 0,
            rows_affected,
        }
    }

    fn statements(
        transaction: DatabaseTransaction,
        db: DatabaseConnection,
    ) -> Vec<String> {
        drop(transaction);
        db.into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql.contains("page"))
            .collect()
    }

    #[tokio::test]
    async fn reorder_writes_every_index_with_two_updates() {
        let before = [
            sample_part(1, 0, None),
            sample_part(2, 1, None),
            sample_part(3, 2, None),
        ];
        let after = [
            sample_part(3, 0, None),
            sample_part(1, 1, None),
            sample_part(2, 2, None),
        ];
        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_query_results([before.to_vec(), after.to_vec()])
            .append_exec_results([updated_rows(3), updated_rows(3)]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);

        let output = PagePartService::reorder(&ctx, 1, Reference::Id(10), &[3, 1, 2])
            .await
            .unwrap();
        assert_eq!(output.page_id, 10);
        assert_eq!(output.total_parts, 3);
        assert_eq!(
            output
                .parts
                .iter()
                .map(|part| part.page_part_id)
                .collect::<Vec<_>>(),
            [3, 1, 2],
        );

        drop(ctx);
        let statements = statements(transaction, database);
        assert_eq!(statements.len(), 5, "{statements:?}");
        assert!(statements[2].contains("ARRAY [3,1,2]"), "{}", statements[2]);
        assert!(statements[2].contains("ARRAY [3,4,5]"), "{}", statements[2]);
        assert!(statements[3].contains("ARRAY [0,1,2]"), "{}", statements[3]);
        assert!(
            statements.iter().all(|sql| !sql.contains("wikitext")),
            "{statements:?}",
        );
    }

    #[tokio::test]
    async fn reorder_of_an_empty_page_writes_nothing() {
        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_query_results([Vec::<PagePartModel>::new(), Vec::new()]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let output = PagePartService::reorder(&ctx, 1, Reference::Id(10), &[])
            .await
            .unwrap();
        assert!(output.parts.is_empty());
    }

    #[tokio::test]
    async fn reorder_fails_when_a_part_is_not_written() {
        let parts = vec![sample_part(1, 0, None), sample_part(2, 1, None)];
        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_query_results([parts.clone()])
            .append_exec_results([updated_rows(1)]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PagePartService::reorder(&ctx, 1, Reference::Id(10), &[2, 1])
            .await
            .expect_err("a part that vanished should fail the reorder");
        assert_eq!(error.error_type, ErrorType::PagePart);
    }

    #[tokio::test]
    async fn delete_shifts_only_the_parts_after_the_gap() {
        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_query_results([[
                sample_part(1, 0, None),
                sample_part(3, 2, None),
                sample_part(4, 3, None),
            ]])
            .append_exec_results([updated_rows(1), updated_rows(2), updated_rows(2)]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        PagePartService::delete(&ctx, 1, Reference::Id(10), 2)
            .await
            .unwrap();

        drop(ctx);
        let statements = statements(transaction, database);
        assert_eq!(statements.len(), 5, "{statements:?}");
        assert!(statements[3].contains("ARRAY [4,5]"), "{}", statements[3]);
        assert!(statements[4].contains("ARRAY [3,4]"), "{}", statements[4]);
        assert!(statements[4].contains("ARRAY [1,2]"), "{}", statements[4]);
    }

    #[tokio::test]
    async fn delete_moves_a_single_part_with_one_update() {
        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_query_results([[sample_part(1, 0, None), sample_part(3, 2, None)]])
            .append_exec_results([updated_rows(1), updated_rows(1)]);
        let (state, transaction, database) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        PagePartService::delete(&ctx, 1, Reference::Id(10), 2)
            .await
            .unwrap();
        drop(ctx);
        assert_eq!(statements(transaction, database).len(), 4);
    }

    #[tokio::test]
    async fn delete_reports_missing_parts_and_failed_queries() {
        let failure = || DbErr::Custom("part query failed".to_owned());

        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_exec_results([updated_rows(0)]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PagePartService::delete(&ctx, 1, Reference::Id(10), 2)
            .await
            .expect_err("a part of another page should not be deleted");
        assert_eq!(error.error_type, ErrorType::PagePartNotFound);

        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_exec_errors([failure()]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PagePartService::delete(&ctx, 1, Reference::Id(10), 2)
            .await
            .expect_err("a failed delete should be reported");
        assert_eq!(error.error_type, ErrorType::PagePart);

        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_exec_results([updated_rows(1)])
            .append_query_errors([failure()]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let error = PagePartService::delete(&ctx, 1, Reference::Id(10), 2)
            .await
            .expect_err("a failed reload should be reported");
        assert_eq!(error.error_type, ErrorType::PagePart);
    }

    #[tokio::test]
    async fn create_and_list_use_part_summaries() {
        let existing = vec![sample_part(1, 0, Some("one")), sample_part(2, 1, None)];
        let db = MockDatabase::new(DatabaseBackend::Postgres)
            .append_query_results([[sample_page()]])
            .append_query_results([existing.clone(), vec![sample_part(3, 2, None)]])
            .append_query_results([[sample_page()]])
            .append_query_results([existing]);
        let (state, transaction, _) = harness(db).await;
        let ctx = ServiceContext::new(&state, &transaction);
        let created = PagePartService::create(
            &ctx,
            1,
            CreatePagePartInput {
                page: Reference::Id(10),
                part_slug: Some("two".to_owned()),
                title: "Part 3".to_owned(),
                wikitext: "Body 2".to_owned(),
            },
        )
        .await
        .unwrap();
        assert_eq!((created.part_index, created.total_parts), (2, 3));

        let listed = PagePartService::list(&ctx, 1, Reference::Id(10))
            .await
            .unwrap();
        assert_eq!(listed.total_parts, 2);
        assert_eq!(listed.parts[0].part_slug.as_deref(), Some("one"));
    }
}
