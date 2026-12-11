/*
 * services/sandbox_export/service.rs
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

use super::structs::{
    ExecuteSandboxExport, ExportedFragmentSummary, PreviewSandboxExport,
    SandboxAttachmentSummary, SandboxExportBlocker, SandboxExportOutput,
    SandboxExportPreview, SandboxFragmentMapping,
};
use super::validation::{
    SandboxExportReadinessInput, evaluate_sandbox_export_readiness, remap_fragment_slug,
    rewrite_fragment_references_in_wikitext,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::file::{self, Entity as File};
use crate::models::file_revision::{self, Entity as FileRevision};
use crate::models::page::Model as PageModel;
use crate::models::page_revision::Model as PageRevisionModel;
use crate::services::page::{CreatePage, collect_active_fragment_children};
use crate::services::parent::ParentDescription;
use crate::services::{
    PageRevisionService, PageService, ParentService, ServiceContext, SiteService,
    TextService,
};
use crate::types::Reference;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, NotSet, QueryFilter, QueryOrder, Set,
};

#[derive(Debug)]
pub struct SandboxExportService;

struct ExportBundle {
    source_page: PageModel,
    source_revision: PageRevisionModel,
    source_wikitext: String,
    fragments: Vec<(PageModel, PageRevisionModel, String, SandboxFragmentMapping)>,
    attachments: Vec<(file::Model, file_revision::Model)>,
    target_slug: String,
    target_title: String,
    target_tags: Vec<String>,
    target_slug_exists: bool,
    existing_fragment_slugs: Vec<String>,
}

struct CollectBundleInput<'a> {
    source_site_id: i64,
    source_page_ref: Reference<'a>,
    target_site_id: i64,
    raw_target_slug: &'a str,
    target_title_override: Option<String>,
    target_tags_override: Option<Vec<String>>,
    include_fragments: bool,
    include_attachments: bool,
}

async fn collect_export_bundle(
    ctx: &ServiceContext<'_>,
    CollectBundleInput {
        source_site_id,
        source_page_ref,
        target_site_id,
        raw_target_slug,
        target_title_override,
        target_tags_override,
        include_fragments,
        include_attachments,
    }: CollectBundleInput<'_>,
) -> Result<ExportBundle> {
    let make_error =
        || Error::new("failed to prepare sandbox export bundle", ErrorType::Page);
    let txn = ctx.transaction();

    let _source_site = SiteService::get(ctx, Reference::Id(source_site_id))
        .await
        .or_raise(make_error)?;
    let _target_site = SiteService::get(ctx, Reference::Id(target_site_id))
        .await
        .or_raise(make_error)?;

    let source_page = PageService::get(ctx, source_site_id, source_page_ref)
        .await
        .or_raise(make_error)?;
    let source_revision =
        PageRevisionService::get_latest(ctx, source_site_id, source_page.page_id)
            .await
            .or_raise(make_error)?;
    let source_wikitext = TextService::get(ctx, &source_revision.wikitext_hash)
        .await
        .or_raise(make_error)?;

    let mut target_slug = raw_target_slug.trim().to_owned();
    wikidot_normalize::normalize(&mut target_slug);
    PageService::check_slug_is_not_url(&target_slug)?;

    let target_title =
        target_title_override.unwrap_or_else(|| source_revision.title.clone());
    let target_tags =
        target_tags_override.unwrap_or_else(|| source_revision.tags.clone());

    let target_slug_exists = PageService::get_optional(
        ctx,
        target_site_id,
        Reference::Slug(cow!(target_slug.as_str())),
    )
    .await
    .or_raise(make_error)?
    .is_some();

    let mut fragments = Vec::new();
    let mut existing_fragment_slugs = Vec::new();
    if include_fragments {
        let child_pages =
            collect_active_fragment_children(ctx, source_site_id, source_page.page_id)
                .await
                .or_raise(make_error)?;
        for child in child_pages {
            let child_rev =
                PageRevisionService::get_latest(ctx, source_site_id, child.page_id)
                    .await
                    .or_raise(make_error)?;
            let child_wikitext = TextService::get(ctx, &child_rev.wikitext_hash)
                .await
                .or_raise(make_error)?;
            let mapped_slug =
                remap_fragment_slug(&source_page.slug, &child.slug, &target_slug);
            if PageService::get_optional(
                ctx,
                target_site_id,
                Reference::Slug(cow!(mapped_slug.as_str())),
            )
            .await
            .or_raise(make_error)?
            .is_some()
            {
                existing_fragment_slugs.push(mapped_slug.clone());
            }
            let mapping = SandboxFragmentMapping {
                source_page_id: child.page_id,
                source_slug: child.slug.clone(),
                target_slug: mapped_slug,
            };
            fragments.push((child, child_rev, child_wikitext, mapping));
        }
    }

    let mut attachments = Vec::new();
    if include_attachments {
        let mut page_ids = Vec::with_capacity(1 + fragments.len());
        page_ids.push(source_page.page_id);
        for (child, _, _, _) in &fragments {
            page_ids.push(child.page_id);
        }

        let files = File::find()
            .filter(file::Column::SiteId.eq(source_site_id))
            .filter(file::Column::PageId.is_in(page_ids))
            .filter(file::Column::DeletedAt.is_null())
            .all(txn)
            .await
            .or_raise(make_error)?;

        let file_ids = files
            .iter()
            .map(|file_model| file_model.file_id)
            .collect::<Vec<_>>();
        if !file_ids.is_empty() {
            let revisions = FileRevision::find()
                .filter(file_revision::Column::FileId.is_in(file_ids))
                .order_by_desc(file_revision::Column::RevisionNumber)
                .all(txn)
                .await
                .or_raise(make_error)?;
            let mut latest_by_file = std::collections::HashMap::new();
            for rev in revisions {
                latest_by_file.entry(rev.file_id).or_insert(rev);
            }
            for file_model in files {
                if let Some(rev) = latest_by_file.get(&file_model.file_id) {
                    attachments.push((file_model, rev.clone()));
                }
            }
        }
    }

    Ok(ExportBundle {
        source_page,
        source_revision,
        source_wikitext,
        fragments,
        attachments,
        target_slug,
        target_title,
        target_tags,
        target_slug_exists,
        existing_fragment_slugs,
    })
}

impl SandboxExportService {
    pub async fn preview(
        ctx: &ServiceContext<'_>,
        input: PreviewSandboxExport<'_>,
    ) -> Result<SandboxExportPreview> {
        let safeguards = input.safeguards.unwrap_or_default();
        let bundle = collect_export_bundle(
            ctx,
            CollectBundleInput {
                source_site_id: input.source_site_id,
                source_page_ref: input.source_page,
                target_site_id: input.target_site_id,
                raw_target_slug: &input.target_slug,
                target_title_override: input.target_title,
                target_tags_override: input.target_tags,
                include_fragments: input.include_fragments,
                include_attachments: input.include_attachments,
            },
        )
        .await?;

        let fragment_wikitexts = bundle
            .fragments
            .iter()
            .map(|(_, _, wt, _)| wt.as_str())
            .collect::<Vec<_>>();
        let (blockers, warnings) = evaluate_sandbox_export_readiness(
            &SandboxExportReadinessInput {
                source_site_id: input.source_site_id,
                target_site_id: input.target_site_id,
                target_slug: &bundle.target_slug,
                target_title: &bundle.target_title,
                target_tags: &bundle.target_tags,
                main_wikitext: &bundle.source_wikitext,
                fragment_wikitexts: &fragment_wikitexts,
                fragment_count: bundle.fragments.len(),
                attachment_count: bundle.attachments.len(),
                target_slug_exists: bundle.target_slug_exists,
                existing_fragment_slugs: &bundle.existing_fragment_slugs,
                confirm_ready: true,
                is_preview: true,
            },
            &safeguards,
        );

        Ok(SandboxExportPreview {
            ready: blockers.is_empty(),
            source_site_id: input.source_site_id,
            source_page_id: bundle.source_page.page_id,
            source_slug: bundle.source_page.slug,
            target_site_id: input.target_site_id,
            target_slug: bundle.target_slug,
            target_title: bundle.target_title,
            fragments: bundle
                .fragments
                .into_iter()
                .map(|(_, _, _, mapping)| mapping)
                .collect(),
            attachments: bundle
                .attachments
                .into_iter()
                .map(|(file_model, rev)| SandboxAttachmentSummary {
                    source_page_id: file_model.page_id,
                    source_file_id: file_model.file_id,
                    file_name: file_model.name,
                    mime_type: rev.mime,
                    size: rev.size,
                })
                .collect(),
            blockers,
            warnings,
        })
    }

    pub async fn export(
        ctx: &ServiceContext<'_>,
        input: ExecuteSandboxExport<'_>,
    ) -> Result<SandboxExportOutput> {
        let make_error = || {
            Error::new(
                "failed to export sandbox work to target site",
                ErrorType::Page,
            )
        };
        let safeguards = input.safeguards.unwrap_or_default();
        let bundle = collect_export_bundle(
            ctx,
            CollectBundleInput {
                source_site_id: input.source_site_id,
                source_page_ref: input.source_page,
                target_site_id: input.target_site_id,
                raw_target_slug: &input.target_slug,
                target_title_override: input.target_title,
                target_tags_override: input.target_tags,
                include_fragments: input.include_fragments,
                include_attachments: input.include_attachments,
            },
        )
        .await?;

        let fragment_wikitexts = bundle
            .fragments
            .iter()
            .map(|(_, _, wt, _)| wt.as_str())
            .collect::<Vec<_>>();
        let (blockers, _warnings) = evaluate_sandbox_export_readiness(
            &SandboxExportReadinessInput {
                source_site_id: input.source_site_id,
                target_site_id: input.target_site_id,
                target_slug: &bundle.target_slug,
                target_title: &bundle.target_title,
                target_tags: &bundle.target_tags,
                main_wikitext: &bundle.source_wikitext,
                fragment_wikitexts: &fragment_wikitexts,
                fragment_count: bundle.fragments.len(),
                attachment_count: bundle.attachments.len(),
                target_slug_exists: bundle.target_slug_exists,
                existing_fragment_slugs: &bundle.existing_fragment_slugs,
                confirm_ready: input.confirm_ready,
                is_preview: false,
            },
            &safeguards,
        );

        let hard_blockers = blockers
            .into_iter()
            .filter(|blocker| {
                if input.override_warnings_as_staff {
                    matches!(
                        blocker,
                        SandboxExportBlocker::SameSiteNotAllowed
                            | SandboxExportBlocker::TargetSlugAlreadyExists { .. }
                            | SandboxExportBlocker::FragmentTargetSlugAlreadyExists { .. }
                    )
                } else {
                    true
                }
            })
            .collect::<Vec<_>>();
        if !hard_blockers.is_empty() {
            bail!(Error::new(
                format!("sandbox export blocked by safeguards: {hard_blockers:?}"),
                ErrorType::BadRequest,
            ));
        }

        let mappings = bundle
            .fragments
            .iter()
            .map(|(_, _, _, mapping)| mapping.clone())
            .collect::<Vec<_>>();
        let rewritten_main_wikitext =
            rewrite_fragment_references_in_wikitext(&bundle.source_wikitext, &mappings);

        let comment = format!(
            "Exported from sandbox site ID {} page '{}'",
            input.source_site_id, bundle.source_page.slug
        );

        let created_main = PageService::create(
            ctx,
            CreatePage {
                site_id: input.target_site_id,
                wikitext: rewritten_main_wikitext,
                title: bundle.target_title,
                alt_title: bundle.source_revision.alt_title,
                secondary_title: bundle.source_revision.secondary_title,
                tags: bundle.target_tags,
                slug: bundle.target_slug.clone(),
                layout: bundle
                    .source_page
                    .layout
                    .as_deref()
                    .and_then(|value| value.parse().ok()),
                revision_comments: comment.clone(),
                user_id: input.user_id,
                bypass_filter: input.override_warnings_as_staff,
                confirm_redirect: false,
                ip_address: input.ip_address,
            },
        )
        .await
        .or_raise(make_error)?;

        let mut page_id_map = std::collections::HashMap::new();
        page_id_map.insert(bundle.source_page.page_id, created_main.page_id);

        let mut exported_fragments = Vec::with_capacity(bundle.fragments.len());
        for (source_frag, source_frag_rev, source_frag_wikitext, mapping) in
            bundle.fragments
        {
            let rewritten_frag_wikitext =
                rewrite_fragment_references_in_wikitext(&source_frag_wikitext, &mappings);
            let created_frag = PageService::create(
                ctx,
                CreatePage {
                    site_id: input.target_site_id,
                    wikitext: rewritten_frag_wikitext,
                    title: source_frag_rev.title,
                    alt_title: source_frag_rev.alt_title,
                    secondary_title: source_frag_rev.secondary_title,
                    tags: source_frag_rev.tags,
                    slug: mapping.target_slug.clone(),
                    layout: source_frag
                        .layout
                        .as_deref()
                        .and_then(|value| value.parse().ok()),
                    revision_comments: comment.clone(),
                    user_id: input.user_id,
                    bypass_filter: input.override_warnings_as_staff,
                    confirm_redirect: false,
                    ip_address: input.ip_address,
                },
            )
            .await
            .or_raise(make_error)?;

            ParentService::create(
                ctx,
                ParentDescription {
                    site_id: input.target_site_id,
                    parent: Reference::Id(created_main.page_id),
                    child: Reference::Id(created_frag.page_id),
                },
            )
            .await
            .or_raise(make_error)?;

            page_id_map.insert(source_frag.page_id, created_frag.page_id);
            exported_fragments.push(ExportedFragmentSummary {
                source_page_id: source_frag.page_id,
                target_page_id: created_frag.page_id,
                source_slug: mapping.source_slug,
                target_slug: mapping.target_slug,
            });
        }

        let txn = ctx.transaction();
        let mut exported_attachment_count = 0usize;
        let exported_at = now();
        for (source_file, source_file_rev) in bundle.attachments {
            let Some(&target_page_id) = page_id_map.get(&source_file.page_id) else {
                continue;
            };
            let mut active_file: file::ActiveModel = source_file.into();
            active_file.file_id = NotSet;
            active_file.site_id = Set(input.target_site_id);
            active_file.page_id = Set(target_page_id);
            active_file.created_at = Set(exported_at);
            active_file.updated_at = Set(None);
            active_file.deleted_at = Set(None);
            let created_file = active_file.insert(txn).await.or_raise(make_error)?;

            let mut active_rev: file_revision::ActiveModel = source_file_rev.into();
            active_rev.revision_id = NotSet;
            active_rev.file_id = Set(created_file.file_id);
            active_rev.site_id = Set(input.target_site_id);
            active_rev.page_id = Set(target_page_id);
            active_rev.user_id = Set(input.user_id);
            active_rev.revision_number = Set(0);
            active_rev.created_at = Set(exported_at);
            active_rev.comments = Set(comment.clone());
            active_rev.insert(txn).await.or_raise(make_error)?;
            exported_attachment_count += 1;
        }

        Ok(SandboxExportOutput {
            source_site_id: input.source_site_id,
            source_page_id: bundle.source_page.page_id,
            target_site_id: input.target_site_id,
            target_page_id: created_main.page_id,
            target_slug: created_main.slug,
            exported_fragments,
            exported_attachment_count,
        })
    }
}
