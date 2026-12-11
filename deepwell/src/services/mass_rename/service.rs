use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use wikidot_normalize::normalize;

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page_connection::{self, Entity as PageConnection};
use crate::services::page::{EditPage, EditPageBody, MovePage};
use crate::services::{PageRevisionService, PageService, ServiceContext, SiteService};
use crate::types::{Maybe, Reference};

use super::rewriter::rewrite_page_references;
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

#[derive(Debug, Clone)]
pub struct MassRenameService;

impl MassRenameService {
    async fn load_referencing_page_ids(
        ctx: &ServiceContext<'_>,
        target_page_id: i64,
    ) -> Result<Vec<i64>> {
        let txn = ctx.transaction();
        let connections = PageConnection::find()
            .filter(page_connection::Column::ToPageId.eq(target_page_id))
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to load referencing pages for page ID {target_page_id}"
                    ),
                    ErrorType::Page,
                )
            })?;

        let ids: BTreeSet<i64> = connections
            .into_iter()
            .map(|conn| conn.from_page_id)
            .filter(|&id| id != target_page_id)
            .collect();
        Ok(ids.into_iter().collect())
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

        let ref_ids = Self::load_referencing_page_ids(ctx, target_page.page_id).await?;
        let mut referencing_pages = Vec::new();
        let mut lock_pairs = Vec::new();
        let mut total_replacements = 0usize;

        for ref_page_id in ref_ids {
            let Some(ref_page) =
                PageService::get_direct_optional(ctx, ref_page_id, false).await?
            else {
                continue;
            };
            if ref_page.site_id != site_id {
                continue;
            }
            let latest_rev =
                PageRevisionService::get_latest(ctx, site_id, ref_page.page_id).await?;
            let wikitext = PageRevisionService::get_wikitext(
                ctx,
                site_id,
                Reference::Id(latest_rev.revision_id),
            )
            .await?;
            let rewritten = rewrite_page_references(
                &wikitext,
                &target_page.slug,
                &new_slug,
                Some(&site.slug),
            );
            if rewritten.total_replacements > 0 {
                total_replacements += rewritten.total_replacements;
                lock_pairs.push((ref_page.page_id, latest_rev.revision_id));
                referencing_pages.push(MassRenamePagePreview {
                    page_id: ref_page.page_id,
                    slug: ref_page.slug,
                    latest_revision_id: latest_rev.revision_id,
                    include_replacements: rewritten.include_replacements,
                    link_replacements: rewritten.link_replacements,
                    total_replacements: rewritten.total_replacements,
                });
            }
        }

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

        let ref_ids = Self::load_referencing_page_ids(ctx, target_page.page_id).await?;
        let mut lock_pairs = Vec::new();
        let mut planned_rewrites: Vec<(i64, i64, String, usize)> = Vec::new();

        for ref_page_id in ref_ids {
            let Some(ref_page) =
                PageService::get_direct_optional_for_update(ctx, ref_page_id, false)
                    .await?
            else {
                continue;
            };
            if ref_page.site_id != site_id {
                continue;
            }
            let latest_rev =
                PageRevisionService::get_latest(ctx, site_id, ref_page.page_id).await?;
            let wikitext = PageRevisionService::get_wikitext(
                ctx,
                site_id,
                Reference::Id(latest_rev.revision_id),
            )
            .await?;
            let rewritten = rewrite_page_references(
                &wikitext,
                &old_slug,
                &new_slug,
                Some(&site.slug),
            );
            if rewritten.total_replacements > 0 {
                lock_pairs.push((ref_page.page_id, latest_rev.revision_id));
                planned_rewrites.push((
                    ref_page.page_id,
                    latest_rev.revision_id,
                    rewritten.updated_wikitext,
                    rewritten.total_replacements,
                ));
            }
        }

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
mod tests {
    use super::*;

    #[test]
    fn mass_rename_lock_token_is_order_independent_and_detects_changes() {
        let t1 = compute_mass_rename_lock_token(1, 10, 100, &[(2, 20), (3, 30)]);
        let t2 = compute_mass_rename_lock_token(1, 10, 100, &[(3, 30), (2, 20)]);
        assert_eq!(t1, t2);

        let t3 = compute_mass_rename_lock_token(1, 10, 100, &[(2, 21), (3, 30)]);
        assert_ne!(t1, t3);
    }
}
