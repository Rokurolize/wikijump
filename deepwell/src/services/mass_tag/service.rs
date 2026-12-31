use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, FromQueryResult, QueryFilter, QueryOrder,
    QuerySelect, Statement, Value,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap, HashSet};
use wikidot_normalize::normalize;

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page};
use crate::services::page::{EditPage, EditPageBody};
use crate::services::{PageRevisionService, PageService, ServiceContext};
use crate::types::{Maybe, Reference};
use crate::utils::get_category_name;

use super::structs::{
    MassTagApplyInput, MassTagApplyOutput, MassTagCriteria, MassTagOperation,
    MassTagPageDiff, MassTagPageSnapshot, MassTagPreviewInput, MassTagPreviewOutput,
};

#[derive(Debug, FromQueryResult)]
struct CandidatePageRow {
    page_id: i64,
    slug: String,
    latest_revision_id: i64,
    tags: Vec<String>,
}

pub fn normalize_tag_value(raw: &str) -> Option<String> {
    let mut tag = raw.trim().to_string();
    normalize(&mut tag);
    if tag.is_empty() { None } else { Some(tag) }
}

pub fn matches_mass_tag_criteria(
    page_id: i64,
    slug: &str,
    current_tags: &[String],
    criteria: &MassTagCriteria,
) -> bool {
    if let Some(allowed_ids) = &criteria.page_ids
        && !allowed_ids.contains(&page_id)
    {
        return false;
    }

    if !criteria.categories.is_empty() {
        let page_category = get_category_name(slug);
        let category_match = criteria.categories.iter().any(|candidate| {
            let mut normalized = candidate.trim().to_string();
            normalize(&mut normalized);
            if normalized.is_empty() {
                normalized = "_default".to_string();
            }
            normalized == page_category
        });
        if !category_match {
            return false;
        }
    }

    let tag_set: HashSet<String> = current_tags
        .iter()
        .filter_map(|tag| normalize_tag_value(tag))
        .collect();

    for required in &criteria.include_tags {
        if let Some(req) = normalize_tag_value(required)
            && !tag_set.contains(&req)
        {
            return false;
        }
    }

    for excluded in &criteria.exclude_tags {
        if let Some(excl) = normalize_tag_value(excluded)
            && tag_set.contains(&excl)
        {
            return false;
        }
    }

    true
}

/// Applies tag renames, removals, and additions in a deterministic order.
/// Returns `None` when the resulting normalized tag set is identical to `current_tags`.
pub fn compute_updated_tags(
    current_tags: &[String],
    operation: &MassTagOperation,
) -> Option<Vec<String>> {
    let mut original_normalized: Vec<String> = Vec::with_capacity(current_tags.len());
    let mut seen_original = HashSet::new();
    for raw in current_tags {
        if let Some(tag) = normalize_tag_value(raw)
            && seen_original.insert(tag.clone())
        {
            original_normalized.push(tag);
        }
    }

    let remove_set: HashSet<String> = operation
        .remove_tags
        .iter()
        .filter_map(|tag| normalize_tag_value(tag))
        .collect();

    let rename_pairs: Vec<(String, String)> = operation
        .rename_tags
        .iter()
        .filter_map(|rule| {
            let from = normalize_tag_value(&rule.from)?;
            let to = normalize_tag_value(&rule.to)?;
            if from == to { None } else { Some((from, to)) }
        })
        .collect();

    let mut next: Vec<String> = Vec::with_capacity(original_normalized.len());
    let mut seen_next = HashSet::new();

    for tag in &original_normalized {
        let mut mapped = tag.clone();
        for (from, to) in &rename_pairs {
            if mapped == *from {
                mapped = to.clone();
                break;
            }
        }
        if remove_set.contains(&mapped) {
            continue;
        }
        if seen_next.insert(mapped.clone()) {
            next.push(mapped);
        }
    }

    for add_raw in &operation.add_tags {
        if let Some(add_tag) = normalize_tag_value(add_raw)
            && !remove_set.contains(&add_tag)
            && seen_next.insert(add_tag.clone())
        {
            next.push(add_tag);
        }
    }

    if next == original_normalized {
        None
    } else {
        Some(next)
    }
}

/// Computes a deterministic lock token covering the exact previewed pages, their revisions,
/// and their current tag sets so that `apply` fails atomically if any page drifted.
pub fn compute_preview_lock_token(
    site_id: i64,
    snapshots: &[MassTagPageSnapshot],
) -> String {
    let mut ordered: Vec<&MassTagPageSnapshot> = snapshots.iter().collect();
    ordered.sort_by_key(|snap| snap.page_id);

    let mut hasher = Sha256::new();
    hasher.update(b"wikijump-mass-tag-lock-v1:");
    hasher.update(site_id.to_be_bytes());
    hasher.update((ordered.len() as u64).to_be_bytes());

    for snap in ordered {
        hasher.update(snap.page_id.to_be_bytes());
        hasher.update(snap.latest_revision_id.to_be_bytes());
        let sorted_tags: BTreeSet<&str> =
            snap.current_tags.iter().map(String::as_str).collect();
        hasher.update((sorted_tags.len() as u64).to_be_bytes());
        for tag in sorted_tags {
            hasher.update((tag.len() as u64).to_be_bytes());
            hasher.update(tag.as_bytes());
        }
    }

    hex::encode(hasher.finalize())
}

#[derive(Debug, Clone)]
pub struct MassTagService;

impl MassTagService {
    pub async fn preview(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        input: MassTagPreviewInput,
    ) -> Result<MassTagPreviewOutput> {
        if input.operation.is_empty() {
            bail!(Error::new(
                "mass tag operation must specify at least one add, remove, or rename action",
                ErrorType::BadRequest,
            ));
        }

        let txn = ctx.transaction();
        let rows = CandidatePageRow::find_by_statement(Statement::from_sql_and_values(
            txn.get_database_backend(),
            r#"
            SELECT p.page_id, p.slug, p.latest_revision_id, pr.tags
            FROM page p
            INNER JOIN page_revision pr ON pr.revision_id = p.latest_revision_id
            WHERE p.site_id = $1 AND p.deleted_at IS NULL
            ORDER BY p.page_id ASC
            "#,
            [Value::from(site_id)],
        ))
        .all(txn)
        .await
        .or_raise(|| {
            Error::new(
                format!("failed to load candidate pages for mass tag preview in site {site_id}"),
                ErrorType::Page,
            )
        })?;

        let mut affected_pages = Vec::new();
        let mut snapshots = Vec::new();

        for row in rows {
            if !matches_mass_tag_criteria(
                row.page_id,
                &row.slug,
                &row.tags,
                &input.criteria,
            ) {
                continue;
            }
            if let Some(after_tags) = compute_updated_tags(&row.tags, &input.operation) {
                snapshots.push(MassTagPageSnapshot {
                    page_id: row.page_id,
                    latest_revision_id: row.latest_revision_id,
                    current_tags: row.tags.clone(),
                });
                affected_pages.push(MassTagPageDiff {
                    page_id: row.page_id,
                    slug: row.slug,
                    latest_revision_id: row.latest_revision_id,
                    before_tags: row.tags,
                    after_tags,
                });
            }
        }

        let lock_token = compute_preview_lock_token(site_id, &snapshots);
        let total_affected = affected_pages.len();

        Ok(MassTagPreviewOutput {
            lock_token,
            affected_pages,
            total_affected,
        })
    }

    pub async fn apply(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        input: MassTagApplyInput,
    ) -> Result<MassTagApplyOutput> {
        if input.operation.is_empty() {
            bail!(Error::new(
                "mass tag operation must specify at least one add, remove, or rename action",
                ErrorType::BadRequest,
            ));
        }

        let mut unique_ids = input.page_ids;
        unique_ids.sort_unstable();
        unique_ids.dedup();

        if unique_ids.is_empty() {
            return Ok(MassTagApplyOutput {
                updated_page_ids: Vec::new(),
                total_updated: 0,
            });
        }

        // Lock every target page row inside the active transaction and verify the
        // preview lock token before mutating any page, guaranteeing all-or-nothing atomicity.
        let mut snapshots = Vec::with_capacity(unique_ids.len());
        let mut planned_edits: Vec<(i64, i64, Vec<String>)> =
            Vec::with_capacity(unique_ids.len());

        let mut locked_pages = Page::find()
            .filter(page::Column::PageId.eq_any(unique_ids.iter().copied()))
            .order_by_asc(page::Column::PageId)
            .lock_exclusive()
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to lock pages for mass tag apply", ErrorType::Page)
            })?
            .into_iter()
            .filter(|page| page.deleted_at.is_none())
            .map(|page| (page.page_id, page))
            .collect::<HashMap<_, _>>();
        let mut latest_revisions =
            PageRevisionService::get_latest_batch(ctx, unique_ids.iter().copied())
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to load latest revisions for mass tag apply",
                        ErrorType::Page,
                    )
                })?;

        for page_id in unique_ids {
            let Some(page) = locked_pages.remove(&page_id) else {
                bail!(Error::new(
                    format!(
                        "page ID {page_id} no longer exists; mass tag lock invalidated"
                    ),
                    ErrorType::MassOperationLockMismatch,
                ));
            };

            if page.site_id != site_id {
                bail!(Error::new(
                    format!("page ID {page_id} does not belong to site ID {site_id}"),
                    ErrorType::PermissionDenied,
                ));
            }

            let latest_rev =
                latest_revisions
                    .remove(&(site_id, page_id))
                    .ok_or_else(|| {
                        Error::new(
                            format!(
                                "failed to load latest revision for page ID {page_id}"
                            ),
                            ErrorType::PageRevisionNotFound,
                        )
                    })?;

            if let Some(after_tags) =
                compute_updated_tags(&latest_rev.tags, &input.operation)
            {
                planned_edits.push((page_id, latest_rev.revision_id, after_tags));
            }
            snapshots.push(MassTagPageSnapshot {
                page_id,
                latest_revision_id: latest_rev.revision_id,
                current_tags: latest_rev.tags,
            });
        }

        let actual_token = compute_preview_lock_token(site_id, &snapshots);
        if actual_token != input.lock_token {
            bail!(Error::new(
                "previewed pages changed before mass tag apply; re-run preview",
                ErrorType::MassOperationLockMismatch,
            ));
        }

        let comments = input
            .revision_comments
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| "Mass tag update".to_string());

        let mut updated_page_ids = Vec::with_capacity(planned_edits.len());
        for (page_id, last_revision_id, next_tags) in planned_edits {
            let outcome = PageService::edit(
                ctx,
                EditPage {
                    site_id,
                    page: Reference::Id(page_id),
                    last_revision_id,
                    revision_comments: comments.clone(),
                    user_id,
                    body: EditPageBody {
                        wikitext: Maybe::Unset,
                        title: Maybe::Unset,
                        alt_title: Maybe::Unset,
                        secondary_title: Maybe::Unset,
                        tags: Maybe::Set(next_tags),
                    },
                    ip_address: input.ip_address,
                    bypass_filter: true,
                    confirm_redirect: true,
                    lease: None,
                    system_writer: true,
                },
            )
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to apply mass tag edit to page ID {page_id}"),
                    ErrorType::Page,
                )
            })?;

            if outcome.is_some() {
                updated_page_ids.push(page_id);
            }
        }

        let total_updated = updated_page_ids.len();
        Ok(MassTagApplyOutput {
            updated_page_ids,
            total_updated,
        })
    }
}

#[cfg(test)]
mod apply_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::SYSTEM_IP_ADDRESS;
    use crate::models::page_revision;
    use crate::services::context::test_state::{
        sample_page, sample_revision, state_with_database,
    };
    use crate::services::mass_tag::TagRenameRule;
    use sea_orm::{DbBackend, DbErr, MockDatabase, TransactionTrait};
    use time::OffsetDateTime;

    #[test]
    fn compute_updated_tags_handles_rename_remove_and_add() {
        let op = MassTagOperation {
            add_tags: vec!["Series-1".to_string(), "euclid".to_string()],
            remove_tags: vec!["deprecated".to_string()],
            rename_tags: vec![TagRenameRule {
                from: "old-tag".to_string(),
                to: "new-tag".to_string(),
            }],
        };
        let current = vec![
            "scp".to_string(),
            "old-tag".to_string(),
            "deprecated".to_string(),
            "euclid".to_string(),
        ];
        let updated = compute_updated_tags(&current, &op).expect("must change tags");
        assert_eq!(updated, vec!["scp", "new-tag", "euclid", "series-1"]);
    }

    #[test]
    fn compute_updated_tags_returns_none_when_no_effective_change() {
        let op = MassTagOperation {
            add_tags: vec!["scp".to_string()],
            remove_tags: vec!["nonexistent".to_string()],
            rename_tags: vec![],
        };
        let current = vec!["scp".to_string(), "safe".to_string()];
        assert!(compute_updated_tags(&current, &op).is_none());
    }

    #[test]
    fn matches_mass_tag_criteria_filters_category_tags_and_page_ids() {
        let criteria = MassTagCriteria {
            categories: vec!["_default".to_string(), "tale".to_string()],
            include_tags: vec!["scp".to_string()],
            exclude_tags: vec!["archived".to_string()],
            page_ids: Some(vec![10, 20]),
        };

        assert!(matches_mass_tag_criteria(
            10,
            "scp-173",
            &["scp".to_string(), "euclid".to_string()],
            &criteria,
        ));
        assert!(!matches_mass_tag_criteria(
            10,
            "scp-173",
            &["scp".to_string(), "archived".to_string()],
            &criteria,
        ));
        assert!(!matches_mass_tag_criteria(
            10,
            "component:theme",
            &["scp".to_string()],
            &criteria,
        ));
        assert!(!matches_mass_tag_criteria(
            99,
            "scp-173",
            &["scp".to_string()],
            &criteria,
        ));
    }

    #[test]
    fn preview_lock_token_is_deterministic_and_detects_drift() {
        let snap_a = vec![
            MassTagPageSnapshot {
                page_id: 2,
                latest_revision_id: 20,
                current_tags: vec!["b".to_string(), "a".to_string()],
            },
            MassTagPageSnapshot {
                page_id: 1,
                latest_revision_id: 10,
                current_tags: vec!["scp".to_string()],
            },
        ];
        let snap_b = vec![
            MassTagPageSnapshot {
                page_id: 1,
                latest_revision_id: 10,
                current_tags: vec!["scp".to_string()],
            },
            MassTagPageSnapshot {
                page_id: 2,
                latest_revision_id: 20,
                current_tags: vec!["a".to_string(), "b".to_string()],
            },
        ];
        let token_a = compute_preview_lock_token(5, &snap_a);
        let token_b = compute_preview_lock_token(5, &snap_b);
        assert_eq!(token_a, token_b);

        let mut drifted = snap_b.clone();
        drifted[0].latest_revision_id = 11;
        assert_ne!(token_a, compute_preview_lock_token(5, &drifted));
    }

    fn page_model(page_id: i64) -> page::Model {
        page::Model {
            page_id,
            ..sample_page()
        }
    }

    fn revision(page_id: i64, tags: &[&str]) -> page_revision::Model {
        page_revision::Model {
            revision_id: page_id * 100,
            page_id,
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            ..sample_revision()
        }
    }

    async fn apply(db: MockDatabase, page_ids: &[i64]) -> (ErrorType, Vec<String>) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let error = MassTagService::apply(
            &ctx,
            1,
            1,
            MassTagApplyInput {
                page_ids: page_ids.to_vec(),
                lock_token: "stale".to_owned(),
                operation: MassTagOperation {
                    add_tags: vec!["new".to_owned()],
                    remove_tags: vec![],
                    rename_tags: vec![],
                },
                revision_comments: None,
                ip_address: SYSTEM_IP_ADDRESS,
            },
        )
        .await
        .unwrap_err();
        drop(ctx);
        transaction.commit().await.unwrap();
        let sent = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql.starts_with("SELECT"))
            .collect();
        (error.error_type.clone(), sent)
    }

    #[tokio::test]
    async fn apply_locks_and_reads_all_pages_with_two_queries() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page_model(11), page_model(12), page_model(13)]])
            .append_query_results([[
                revision(13, &["new"]),
                revision(12, &["a"]),
                revision(11, &[]),
            ]]);
        let (error, sent) = apply(db, &[13, 11, 12, 11]).await;
        assert_eq!(error, ErrorType::MassOperationLockMismatch);
        assert_eq!(sent.len(), 2, "{sent:?}");
        assert!(sent[0].contains("ANY(ARRAY [11,12,13])"), "{}", sent[0]);
        assert!(sent[0].ends_with("FOR UPDATE"), "{}", sent[0]);
        assert!(sent[1].contains("ANY(ARRAY [11,12,13])"), "{}", sent[1]);
    }

    #[tokio::test]
    async fn apply_reports_the_first_unusable_page() {
        let foreign = page::Model {
            site_id: 2,
            ..page_model(12)
        };
        let deleted = page::Model {
            deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
            ..page_model(11)
        };
        let cases = [
            (
                vec![deleted, foreign.clone()],
                ErrorType::MassOperationLockMismatch,
            ),
            (vec![page_model(11), foreign], ErrorType::PermissionDenied),
            (vec![page_model(11)], ErrorType::MassOperationLockMismatch),
            (
                vec![page_model(11), page_model(12)],
                ErrorType::PageRevisionNotFound,
            ),
        ];
        for (pages, expected) in cases {
            let db = MockDatabase::new(DbBackend::Postgres)
                .append_query_results([pages])
                .append_query_results([[revision(11, &[])]]);
            assert_eq!(apply(db, &[11, 12]).await.0, expected);
        }
    }

    #[tokio::test]
    async fn apply_reports_database_errors() {
        let offline = || DbErr::Custom("offline".to_owned());
        let db = MockDatabase::new(DbBackend::Postgres).append_query_errors([offline()]);
        assert_eq!(apply(db, &[11]).await.0, ErrorType::Page);
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[page_model(11)]])
            .append_query_errors([offline()]);
        assert_eq!(apply(db, &[11]).await.0, ErrorType::Page);
    }
}
