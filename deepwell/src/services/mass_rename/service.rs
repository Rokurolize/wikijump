use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use sha2::{Digest, Sha256};
use wikidot_normalize::normalize;

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page, Model as PageModel};
use crate::models::page_connection::{self, Entity as PageConnection};
use crate::models::site::Model as SiteModel;
use crate::services::page::{EditPage, EditPageBody, MovePage};
use crate::services::{
    PageRevisionService, PageService, ServiceContext, SiteService, TextService,
};
use crate::types::{Maybe, Reference};

use super::rewriter::{WikitextRewriteResult, rewrite_page_references};
use super::structs::{
    MassRenameApplyInput, MassRenameApplyOutput, MassRenamePagePreview,
    MassRenamePreviewInput, MassRenamePreviewOutput,
};

pub fn compute_mass_rename_lock_token(
    site_id: i64,
    target_page_id: i64,
    target_latest_revision_id: i64,
    referencing_revisions: &[(i64, i64)],
) -> String {
    let mut ordered = referencing_revisions.to_vec();
    ordered.sort_unstable();
    ordered.dedup();

    let mut hasher = Sha256::new();
    hasher.update(b"wikijump-mass-rename-lock-v1:");
    hasher.update(site_id.to_be_bytes());
    hasher.update(target_page_id.to_be_bytes());
    hasher.update(target_latest_revision_id.to_be_bytes());
    hasher.update((ordered.len() as u64).to_be_bytes());
    for (page_id, rev_id) in ordered {
        hasher.update(page_id.to_be_bytes());
        hasher.update(rev_id.to_be_bytes());
    }
    hex::encode(hasher.finalize())
}

#[derive(Debug)]
struct PlannedRewrite {
    page_id: i64,
    slug: String,
    latest_revision_id: i64,
    rewritten: WikitextRewriteResult,
}

#[derive(Debug, Clone)]
pub struct MassRenameService;

impl MassRenameService {
    async fn load_referencing_page_ids(
        ctx: &ServiceContext<'_>,
        target_page_id: i64,
    ) -> Result<Vec<i64>> {
        PageConnection::find()
            .select_only()
            .column(page_connection::Column::FromPageId)
            .distinct()
            .filter(page_connection::Column::ToPageId.eq(target_page_id))
            .filter(page_connection::Column::FromPageId.ne(target_page_id))
            .into_tuple()
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to load referencing pages for page ID {target_page_id}"
                    ),
                    ErrorType::Page,
                )
            })
    }

    async fn plan_rewrites(
        ctx: &ServiceContext<'_>,
        site: &SiteModel,
        target_page: &PageModel,
        new_slug: &str,
        lock: bool,
    ) -> Result<Vec<PlannedRewrite>> {
        let ref_ids = Self::load_referencing_page_ids(ctx, target_page.page_id).await?;
        if ref_ids.is_empty() {
            return Ok(Vec::new());
        }

        let mut query = Page::find()
            .filter(page::Column::PageId.eq_any(ref_ids))
            .order_by_asc(page::Column::PageId);
        if lock {
            query = query.lock_exclusive();
        }
        let mut pages = query.all(ctx.transaction()).await.or_raise(|| {
            Error::new(
                format!(
                    "failed to load pages referencing page ID {}",
                    target_page.page_id,
                ),
                ErrorType::Page,
            )
        })?;
        pages.retain(|page| page.deleted_at.is_none() && page.site_id == site.site_id);

        let mut latest_revisions = PageRevisionService::get_latest_batch(
            ctx,
            pages.iter().map(|page| page.page_id),
        )
        .await?;
        let mut sources = Vec::with_capacity(pages.len());
        for page in pages {
            let revision = latest_revisions
                .remove(&(site.site_id, page.page_id))
                .ok_or_else(|| {
                    Error::new(
                        format!("page ID {} has no latest revision", page.page_id),
                        ErrorType::PageRevisionNotFound,
                    )
                })?;
            sources.push((page, revision));
        }
        let wikitexts = TextService::get_all(
            ctx,
            sources
                .iter()
                .map(|(_, revision)| revision.wikitext_hash.as_slice()),
        )
        .await?;

        Ok(sources
            .into_iter()
            .zip(wikitexts)
            .map(|((page, revision), wikitext)| PlannedRewrite {
                page_id: page.page_id,
                slug: page.slug,
                latest_revision_id: revision.revision_id,
                rewritten: rewrite_page_references(
                    &wikitext,
                    &target_page.slug,
                    new_slug,
                    Some(&site.slug),
                ),
            })
            .filter(|plan| plan.rewritten.total_replacements > 0)
            .collect())
    }

    pub async fn preview(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        input: MassRenamePreviewInput<'_>,
    ) -> Result<MassRenamePreviewOutput> {
        let mut new_slug = input.new_slug.trim().to_string();
        normalize(&mut new_slug);
        if new_slug.is_empty() {
            bail!(Error::new(
                "new_slug must not be empty",
                ErrorType::BadRequest,
            ));
        }

        let site = SiteService::get(ctx, Reference::Id(site_id)).await?;
        let target_page = PageService::get(ctx, site_id, input.page).await?;
        let target_latest_revision_id =
            target_page.latest_revision_id.ok_or_else(|| {
                Error::new(
                    format!("page ID {} has no latest revision", target_page.page_id),
                    ErrorType::PageRevisionNotFound,
                )
            })?;

        let plans =
            Self::plan_rewrites(ctx, &site, &target_page, &new_slug, false).await?;
        let lock_pairs = plans
            .iter()
            .map(|plan| (plan.page_id, plan.latest_revision_id))
            .collect::<Vec<_>>();
        let total_replacements = plans
            .iter()
            .map(|plan| plan.rewritten.total_replacements)
            .sum();
        let referencing_pages = plans
            .into_iter()
            .map(|plan| MassRenamePagePreview {
                page_id: plan.page_id,
                slug: plan.slug,
                latest_revision_id: plan.latest_revision_id,
                include_replacements: plan.rewritten.include_replacements,
                link_replacements: plan.rewritten.link_replacements,
                total_replacements: plan.rewritten.total_replacements,
            })
            .collect::<Vec<_>>();

        let lock_token = compute_mass_rename_lock_token(
            site_id,
            target_page.page_id,
            target_latest_revision_id,
            &lock_pairs,
        );
        let total_referencing_pages = referencing_pages.len();

        Ok(MassRenamePreviewOutput {
            target_page_id: target_page.page_id,
            old_slug: target_page.slug,
            new_slug,
            target_latest_revision_id,
            lock_token,
            referencing_pages,
            total_referencing_pages,
            total_replacements,
        })
    }

    pub async fn apply(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        input: MassRenameApplyInput<'_>,
    ) -> Result<MassRenameApplyOutput> {
        let mut new_slug = input.new_slug.trim().to_string();
        normalize(&mut new_slug);
        if new_slug.is_empty() {
            bail!(Error::new(
                "new_slug must not be empty",
                ErrorType::BadRequest,
            ));
        }

        let site = SiteService::get(ctx, Reference::Id(site_id)).await?;
        let target_page = PageService::get(ctx, site_id, input.page.borrow()).await?;
        let old_slug = target_page.slug.clone();
        let target_latest_revision_id =
            target_page.latest_revision_id.ok_or_else(|| {
                Error::new(
                    format!("page ID {} has no latest revision", target_page.page_id),
                    ErrorType::PageRevisionNotFound,
                )
            })?;

        let plans =
            Self::plan_rewrites(ctx, &site, &target_page, &new_slug, true).await?;
        let lock_pairs = plans
            .iter()
            .map(|plan| (plan.page_id, plan.latest_revision_id))
            .collect::<Vec<_>>();
        let planned_rewrites = plans
            .into_iter()
            .map(|plan| {
                (
                    plan.page_id,
                    plan.latest_revision_id,
                    plan.rewritten.updated_wikitext,
                    plan.rewritten.total_replacements,
                )
            })
            .collect::<Vec<_>>();

        if let Some(expected_lock) = &input.lock_token {
            let actual_lock = compute_mass_rename_lock_token(
                site_id,
                target_page.page_id,
                target_latest_revision_id,
                &lock_pairs,
            );
            if actual_lock != *expected_lock {
                bail!(Error::new(
                    "referencing pages changed before mass rename apply; re-run preview",
                    ErrorType::MassOperationLockMismatch,
                ));
            }
        }

        let move_comment = input
            .revision_comments
            .clone()
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| format!("Mass rename '{old_slug}' -> '{new_slug}'"));

        let move_out = PageService::r#move(
            ctx,
            MovePage {
                site_id,
                page: Reference::Id(target_page.page_id),
                last_revision_id: input.last_revision_id,
                new_slug: new_slug.clone(),
                revision_comments: move_comment,
                user_id,
                ip_address: input.ip_address,
            },
        )
        .await?;

        let ref_comment = format!(
            "Update references after mass rename '{old_slug}' -> '{}'",
            move_out.new_slug
        );
        let mut updated_page_ids = Vec::with_capacity(planned_rewrites.len());
        let mut total_replacements = 0usize;

        for (ref_page_id, ref_last_rev_id, updated_wikitext, count) in planned_rewrites {
            let outcome = PageService::edit(
                ctx,
                EditPage {
                    site_id,
                    page: Reference::Id(ref_page_id),
                    last_revision_id: ref_last_rev_id,
                    revision_comments: ref_comment.clone(),
                    user_id,
                    body: EditPageBody {
                        wikitext: Maybe::Set(updated_wikitext),
                        title: Maybe::Unset,
                        alt_title: Maybe::Unset,
                        secondary_title: Maybe::Unset,
                        tags: Maybe::Unset,
                    },
                    ip_address: input.ip_address,
                    bypass_filter: true,
                    confirm_redirect: true,
                    lease: None,
                    system_writer: true,
                },
            )
            .await?;
            if outcome.is_some() {
                updated_page_ids.push(ref_page_id);
                total_replacements += count;
            }
        }

        let total_updated_pages = updated_page_ids.len();
        Ok(MassRenameApplyOutput {
            target_page_id: target_page.page_id,
            old_slug: move_out.old_slug,
            new_slug: move_out.new_slug,
            move_revision_id: move_out.revision_id,
            updated_page_ids,
            total_updated_pages,
            total_replacements,
        })
    }
}

#[cfg(test)]
mod apply_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::SYSTEM_IP_ADDRESS;
    use crate::hash::k12_hash;
    use crate::models::{page_revision, text};
    use crate::services::context::test_state::{
        sample_page, sample_revision, sample_site, state_with_database,
    };
    use sea_orm::{DbBackend, DbErr, MockDatabase, TransactionTrait, Value};
    use std::collections::BTreeMap;
    use time::OffsetDateTime;

    #[test]
    fn mass_rename_lock_token_is_order_independent_and_detects_changes() {
        let t1 = compute_mass_rename_lock_token(1, 10, 100, &[(2, 20), (3, 30)]);
        let t2 = compute_mass_rename_lock_token(1, 10, 100, &[(3, 30), (2, 20)]);
        assert_eq!(t1, t2);

        let t3 = compute_mass_rename_lock_token(1, 10, 100, &[(2, 21), (3, 30)]);
        assert_ne!(t1, t3);
    }

    const TARGET: i64 = 10;

    fn page_model(page_id: i64, slug: &str) -> page::Model {
        page::Model {
            page_id,
            slug: slug.to_owned(),
            latest_revision_id: Some(page_id * 100),
            ..sample_page()
        }
    }

    fn revision(page_id: i64, wikitext: &str) -> page_revision::Model {
        page_revision::Model {
            revision_id: page_id * 100,
            page_id,
            wikitext_hash: k12_hash(wikitext.as_bytes()).to_vec(),
            ..sample_revision()
        }
    }

    fn connections(from_page_ids: &[i64]) -> Vec<BTreeMap<&'static str, Value>> {
        from_page_ids
            .iter()
            .map(|&page_id| BTreeMap::from([("from_page_id", page_id.into())]))
            .collect()
    }

    fn target_db() -> MockDatabase {
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sample_site()]])
            .append_query_results([[page_model(TARGET, "old-name")]])
    }

    fn referencing_db() -> MockDatabase {
        let wikitexts = [
            "[[[old-name]]]",
            "[[include old-name]] [[[old-name | x]]]",
            "no",
        ];
        let deleted = page::Model {
            deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
            ..page_model(14, "deleted")
        };
        let foreign = page::Model {
            site_id: 2,
            ..page_model(15, "foreign")
        };
        target_db()
            .append_query_results([connections(&[15, 14, 13, 12, 11])])
            .append_query_results([[
                page_model(11, "first"),
                page_model(12, "second"),
                page_model(13, "third"),
                deleted,
                foreign,
            ]])
            .append_query_results([[
                revision(13, wikitexts[2]),
                revision(12, wikitexts[1]),
                revision(11, wikitexts[0]),
            ]])
            .append_query_results([wikitexts.map(|wikitext| text::Model {
                hash: k12_hash(wikitext.as_bytes()).to_vec(),
                contents: wikitext.to_owned(),
            })])
    }

    async fn preview(db: MockDatabase) -> (Result<MassRenamePreviewOutput>, usize) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let output = MassRenameService::preview(
            &ctx,
            1,
            MassRenamePreviewInput {
                page: Reference::Id(TARGET),
                new_slug: "New name".to_owned(),
            },
        )
        .await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .filter(|statement| statement.sql.starts_with("SELECT"))
            .count();
        (output, queries)
    }

    #[tokio::test]
    async fn preview_reads_every_referencing_page_with_one_query_per_table() {
        let (output, queries) = preview(referencing_db()).await;
        let output = output.unwrap();
        assert_eq!(output.new_slug, "new-name");
        assert_eq!(output.total_replacements, 3);
        assert_eq!(output.total_referencing_pages, 2);
        let pages = output
            .referencing_pages
            .iter()
            .map(|page| {
                (
                    page.page_id,
                    &*page.slug,
                    page.latest_revision_id,
                    page.include_replacements,
                    page.link_replacements,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            pages,
            [(11, "first", 1100, 0, 1), (12, "second", 1200, 1, 1)]
        );
        assert_eq!(
            output.lock_token,
            compute_mass_rename_lock_token(1, TARGET, 1000, &[(11, 1100), (12, 1200)])
        );
        assert_eq!(queries, 6);
    }

    #[tokio::test]
    async fn preview_without_references_reads_no_pages() {
        let db = target_db().append_query_results([connections(&[])]);
        let (output, queries) = preview(db).await;
        assert!(output.unwrap().referencing_pages.is_empty());
        assert_eq!(queries, 3);
    }

    #[tokio::test]
    async fn preview_reports_unreadable_references() {
        let db = target_db().append_query_errors([DbErr::Custom("offline".to_owned())]);
        let error = preview(db).await.0.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to load referencing pages")
        );

        let db = target_db()
            .append_query_results([connections(&[11])])
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let error = preview(db).await.0.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("failed to load pages referencing")
        );

        let db = target_db()
            .append_query_results([connections(&[11])])
            .append_query_results([[page_model(11, "first")]])
            .append_query_results([Vec::<page_revision::Model>::new()]);
        let error = preview(db).await.0.unwrap_err();
        assert_eq!(error.error_type, ErrorType::PageRevisionNotFound);
    }

    #[tokio::test]
    async fn apply_locks_the_referencing_pages_before_checking_the_token() {
        let database = referencing_db().into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let error = MassRenameService::apply(
            &ctx,
            1,
            1,
            MassRenameApplyInput {
                page: Reference::Id(TARGET),
                new_slug: "new-name".to_owned(),
                last_revision_id: 1000,
                lock_token: Some("stale".to_owned()),
                revision_comments: None,
                ip_address: SYSTEM_IP_ADDRESS,
            },
        )
        .await
        .unwrap_err();
        assert_eq!(error.error_type, ErrorType::MassOperationLockMismatch);
        drop(ctx);
        transaction.commit().await.unwrap();
        let locks = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .filter(|statement| {
                statement
                    .sql
                    .contains("ORDER BY \"page\".\"page_id\" ASC FOR UPDATE")
            })
            .count();
        assert_eq!(locks, 1);
    }
}
