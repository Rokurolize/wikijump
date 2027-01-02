/*
 * services/render/service/pipeline.rs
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

use super::super::compat::wikidot_gallery::load_current_page_image_names;
use super::super::resource_handle::DeepwellRenderHandle;
use super::super::runtime_modules::{RateModuleContext, resolve_theme_previewers};
use super::{
    AttributeMap, CodeBlock, CompatHtmlFragments, CompatTextFragments, Config,
    CorpusRenderDimension, CorpusRenderScope, CorpusRenderStage, CorpusRenderTrace, Cow,
    CrossSiteFileGate, Error, ErrorType, ExpandedRenderWikitext, FtmlRenderOutput,
    HostedCodeSourceBlock, HtmlOutput, Instant, Layout, LegacyActionRegistry,
    LinkService, MAX_FTML_PARSE_BYTES, MIME_HTML, OwnedSemaphorePermit, PageInfo,
    PageQueryService, PageRatingType, PageStylesheetLink, ParseError, ParsedFtmlRender,
    ParsedFtmlRenderRestoreParts, Reference, RenderContext, RenderDeadline,
    RenderExpansionOptions, RenderInnerOptions, RenderLifecycle, RenderProtectionBundle,
    RenderService, Result, ResultExt, ScoreService, ServiceContext, SettingsService,
    SiteModel, SiteService, StageGuard, TextBlock, TextBlockService, TextBlockType,
    TextHash, TextService, UserInfoSnapshot, WikitextMode, WikitextSettings,
    apply_render_time_substitutions, extract_stylesheet_links, ftml,
    install_cross_site_file_gate, k12_hash, oneshot, persist_hosted_code_blocks,
    protect_ajax_module_literal_markers,
    resolve_typed_root_recent_threads_runtime_modules,
    resolve_typed_root_site_grid_runtime_modules, restore_compat_text_in_link_targets,
    restore_html_fragments_as_text_in_table_of_contents, scan_hosted_code_blocks,
    select_code_link_allowlist, site_is_wikidot_local_asset_mirror, task, timeout,
    upgrade_wikijump_images_to_figure,
};

fn set_loaded_current_page_images(
    existence: &mut crate::services::PageExistenceSnapshot,
    images: Option<Vec<String>>,
) {
    if let Some(images) = images {
        existence.set_current_page_images(images);
    }
}

pub(in crate::services::render) struct RenderInnerExpandedArgs<'a, 'b, 'c> {
    pub(in crate::services::render) ctx: &'a ServiceContext<'b>,
    pub(in crate::services::render) expanded: ExpandedRenderWikitext,
    pub(in crate::services::render) page_info: &'a PageInfo<'c>,
    pub(in crate::services::render) settings: &'a WikitextSettings,
    pub(in crate::services::render) current_site_id: Option<i64>,
    pub(in crate::services::render) current_category_id: Option<i64>,
    pub(in crate::services::render) current_page_id: Option<i64>,
    pub(in crate::services::render) viewer_user_id: Option<i64>,
    pub(in crate::services::render) text_block_page_id: Option<i64>,
    pub(in crate::services::render) html_block_owner_slug: Option<String>,
    pub(in crate::services::render) hosted_code_source:
        Option<Vec<HostedCodeSourceBlock>>,
    pub(in crate::services::render) allow_wikidot_styleframe: bool,
    pub(in crate::services::render) page_preview: bool,
    pub(in crate::services::render) current_site: Option<SiteModel>,
    pub(in crate::services::render) trace:
        Option<(&'a CorpusRenderTrace, CorpusRenderScope)>,
    pub(in crate::services::render) persist_compiled_text: bool,
    pub(in crate::services::render) trusted_corpus_render: bool,
    pub(in crate::services::render) observed_user_info:
        Option<Vec<ftml::data::UserInfo<'static>>>,
    pub(in crate::services::render) defer_residual_marker_cleanup: bool,
    pub(in crate::services::render) deadline: RenderDeadline,
}

#[derive(Debug)]
pub(in crate::services::render) struct RenderInnerOutput {
    pub(in crate::services::render) theme_previewer_blank: bool,
    pub(in crate::services::render) theme_previewer_url: Option<String>,
    pub(in crate::services::render) stylesheet_links: Vec<PageStylesheetLink>,
    pub(in crate::services::render) html_output: HtmlOutput,
    pub(in crate::services::render) errors: Vec<ParseError>,
    pub(in crate::services::render) compiled_hash: TextHash,
    pub(in crate::services::render) expanded_include_count: usize,
    pub(in crate::services::render) nested_list_pages_suppressed: bool,
}

impl RenderService {
    pub(in crate::services::render) async fn load_rate_module_context(
        ctx: &ServiceContext<'_>,
        current_site_id: Option<i64>,
        current_category_id: Option<i64>,
        current_page_id: Option<i64>,
        page_preview: bool,
        page_info: &PageInfo<'_>,
    ) -> Result<RateModuleContext> {
        let (rating_type, nice_score_easter_egg) =
            match (current_site_id, current_category_id) {
                (Some(site_id), Some(category_id)) => {
                    let rating_settings = SettingsService::get_page_rating_settings(
                        ctx,
                        site_id,
                        category_id,
                    )
                    .await?;
                    (
                        rating_settings.rating_type,
                        rating_settings.nice_score_easter_egg,
                    )
                }
                _ => (PageRatingType::PlusMinus, false),
            };
        let (score, rating_votes) = match (current_page_id, page_preview) {
            (Some(page_id), false) => {
                let inputs = ctx.render_ahead_cache().and_then(|batch| batch.inputs());
                let score = match inputs.and_then(|input| input.scores.get(&page_id)) {
                    Some(score) => *score,
                    None => ScoreService::score(ctx, page_id).await?,
                };
                let votes = match inputs.and_then(|input| input.votes.get(&page_id)) {
                    Some(votes) => *votes,
                    None => PageQueryService::effective_vote_count(ctx, page_id).await?,
                };
                (score, Some(votes))
            }
            _ => (page_info.score, None),
        };
        Ok(RateModuleContext {
            rating_type,
            score,
            rating_votes,
            nice_score_easter_egg,
        })
    }

    /// Acquire a render permit, defusing the armed protection bundle
    /// unless the wait succeeds, so its drop guard does not panic in
    /// place of the permit error or a cancellation of the wait.
    pub(in crate::services::render) async fn acquire_render_permit_or_defuse(
        ctx: &ServiceContext<'_>,
        deadline: RenderDeadline,
        protection: &mut RenderProtectionBundle,
    ) -> Result<OwnedSemaphorePermit> {
        protection
            .await_or_defuse(Self::acquire_render_permit(ctx, deadline))
            .await
    }

    pub(in crate::services::render) async fn render_inner(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        options: RenderInnerOptions<'_>,
    ) -> Result<RenderInnerOutput> {
        tokio::task::yield_now().await;
        let RenderInnerOptions {
            observed_user_info,
            render_context,
            viewer_user_id,
            viewer_identity_is_actual,
            current_page_data_form_values,
            inflight_include_wikitext,
            max_include_expansions,
            include_mode,
            trusted_corpus_render,
            render_cost_budget,
            expanded_include_cache,
            trace,
            persist_compiled_text,
            url,
        } = options;
        let list_pages_pager_route = render_context.list_pages_pager_route();
        let RenderContext {
            current_site_id,
            current_category_id,
            current_page_id,
            text_block_page_id,
            html_block_owner_slug,
            lifecycle,
            suppress_nested_list_pages,
        } = render_context;
        let allow_wikidot_styleframe = matches!(
            lifecycle,
            RenderLifecycle::SavedPage | RenderLifecycle::PagePreview
        );

        if let Some((trace, CorpusRenderScope::Body)) = trace {
            trace.set_dimension(CorpusRenderDimension::SourceBytes, wikitext.len());
        }

        let make_error =
            || Error::new("failed to perform render operation", ErrorType::Render);
        let current_site = {
            let _stage = StageGuard::new(trace, CorpusRenderStage::SiteLoad);
            match current_site_id {
                Some(site_id) => Some(
                    SiteService::get(ctx, Reference::Id(site_id))
                        .await
                        .or_raise(make_error)?,
                ),
                None => None,
            }
        };

        let hosted_code_source =
            text_block_page_id.and_then(|_| scan_hosted_code_blocks(&wikitext).ok());
        // Expansion draws on its own allowance, sized by the render
        // queue timeout: the preprocess+render budget was sized for
        // parse and render, and a page whose module expansion
        // legitimately generates megabytes cannot be known from the
        // source size. Charging expansion against that budget made
        // slow-expanding pages exhaust it before parse. The
        // parse/render deadline below still bounds every later stage
        // end to end and widens from the expanded size.
        let render_budget = Self::ftml_render_timeout(ctx.config(), &wikitext, 0);
        let expansion_deadline =
            RenderDeadline::new(render_budget.max(ctx.config().render_queue_timeout));
        let expansion = Self::expand_render_wikitext(
            ctx,
            wikitext,
            page_info,
            settings,
            RenderExpansionOptions {
                current_site_id,
                current_category_id,
                current_page_id,
                viewer_user_id,
                viewer_identity_is_actual,
                current_page_data_form_values,
                inflight_include_wikitext,
                max_include_expansions,
                include_mode,
                trusted_corpus_render,
                render_cost_budget: render_cost_budget.clone(),
                expanded_include_cache,
                trace,
                url,
                list_pages_pager_route,
                current_site: current_site.clone(),
                page_preview: lifecycle == RenderLifecycle::PagePreview,
                allow_wikidot_styleframe,
                suppress_nested_list_pages,
                view_independent_compiled: persist_compiled_text,
            },
        );
        let expanded = expansion_deadline
            .run(
                Error::new(
                    "failed to expand wikitext due to timeout",
                    ErrorType::RenderTimeout,
                )
                .into(),
                Box::pin(expansion),
            )
            .await?;
        let render_current_page_id = (lifecycle != RenderLifecycle::PagePreview)
            .then_some(current_page_id)
            .flatten();
        Box::pin(Self::render_inner_expanded(RenderInnerExpandedArgs {
            ctx,
            expanded,
            page_info,
            settings,
            current_site_id,
            current_category_id,
            current_page_id: render_current_page_id,
            viewer_user_id,
            text_block_page_id,
            html_block_owner_slug,
            hosted_code_source,
            allow_wikidot_styleframe,
            page_preview: lifecycle == RenderLifecycle::PagePreview,
            current_site,
            trace,
            persist_compiled_text,
            trusted_corpus_render,
            observed_user_info,
            defer_residual_marker_cleanup: suppress_nested_list_pages,
            deadline: RenderDeadline::new(render_budget),
        }))
        .await
    }

    pub(in crate::services::render) async fn render_wikidot_syntax_inner(
        ctx: &ServiceContext<'_>,
        mut wikitext: String,
        page_info: &PageInfo<'_>,
        settings: &WikitextSettings,
        current_site_id: i64,
        viewer_user_id: Option<i64>,
        current_site: SiteModel,
    ) -> Result<RenderInnerOutput> {
        if settings.layout.legacy() {
            Self::trim_wikidot_document_leading_whitespace(&mut wikitext);
        }
        let deadline =
            RenderDeadline::new(Self::ftml_render_timeout(ctx.config(), &wikitext, 0));
        Box::pin(Self::render_inner_expanded(RenderInnerExpandedArgs {
            ctx,
            expanded: ExpandedRenderWikitext {
                theme_previewer_blank: false,
                theme_previewer_url: None,
                wikidot_compat_html: CompatHtmlFragments::new(&wikitext),
                wikidot_compat_text: CompatTextFragments::new(&wikitext),
                wikitext,
                included_pages: Vec::new(),
                expanded_include_count: 0,
                nested_list_pages_suppressed: false,
                url_offset_list_pages_content_bytes: 0,
                runtime_css_insertions: Vec::new(),
            },
            page_info,
            settings,
            current_site_id: Some(current_site_id),
            current_category_id: None,
            current_page_id: None,
            viewer_user_id,
            text_block_page_id: None,
            html_block_owner_slug: None,
            hosted_code_source: None,
            allow_wikidot_styleframe: true,
            page_preview: true,
            current_site: Some(current_site),
            trace: None,
            persist_compiled_text: false,
            trusted_corpus_render: false,
            observed_user_info: None,
            defer_residual_marker_cleanup: false,
            deadline,
        }))
        .await
    }

    pub(in crate::services::render) async fn render_inner_expanded(
        args: RenderInnerExpandedArgs<'_, '_, '_>,
    ) -> Result<RenderInnerOutput> {
        let RenderInnerExpandedArgs {
            ctx,
            expanded,
            page_info,
            settings,
            current_site_id,
            current_category_id,
            current_page_id,
            viewer_user_id,
            text_block_page_id,
            html_block_owner_slug,
            hosted_code_source,
            allow_wikidot_styleframe,
            page_preview,
            current_site,
            trace,
            persist_compiled_text,
            trusted_corpus_render,
            observed_user_info,
            defer_residual_marker_cleanup: nested,
            deadline,
        } = args;
        let config = ctx.config();
        let strip_residual =
            move |html: &str| Self::strip_residual_markers_if_nested(html, nested);
        let make_error =
            || Error::new("failed to perform render operation", ErrorType::Render);
        let render_cross_site_files = match current_site.as_ref() {
            Some(site) if site_is_wikidot_local_asset_mirror(site) => Some(
                Self::load_cross_site_imported_files(ctx, site, &expanded.wikitext)
                    .await
                    .or_raise(make_error)?,
            ),
            _ => None,
        };
        let async_cross_site_files = render_cross_site_files.clone();
        let theme_previewer_blank = expanded.theme_previewer_blank && !page_preview;
        let theme_previewer_url = if page_preview {
            None
        } else {
            expanded.theme_previewer_url.clone()
        };
        let expanded_include_count = expanded.expanded_include_count;
        let nested_list_pages_suppressed = expanded.nested_list_pages_suppressed;
        let mut expanded = expanded;
        let social_ids = expanded.wikidot_compat_html.social_id_allocator();
        let stylesheet_links =
            extract_stylesheet_links(&mut expanded.wikitext, settings.enable_page_syntax);
        // Generated module output is extracted into protection fragments
        // by prepare_outer_render_wikitext, so the outer wikitext can be
        // far smaller than the expanded text the deadline already paid
        // for. Qualify the widened budget from the expanded wikitext as
        // well, or a page whose expansion legitimately generated
        // megabytes exhausts the source-sized budget before parse.
        let expanded_timeout = Self::ftml_render_timeout_with_generated(
            config,
            &expanded.wikitext,
            expanded.wikidot_compat_html.total_bytes(),
            expanded.url_offset_list_pages_content_bytes,
        );
        let mut outer =
            Self::prepare_outer_render_wikitext(expanded, page_info, settings);
        let deadline = deadline
            .with_budget_at_least(expanded_timeout)
            .with_budget_at_least(Self::ftml_render_timeout(
                config,
                &outer.wikitext,
                outer.url_offset_list_pages_content_bytes,
            ));
        if let Some((trace, scope)) = trace {
            trace.add_us(
                scope,
                CorpusRenderStage::Normalization,
                outer.timings.normalization_us,
            );
            trace.add_us(
                scope,
                CorpusRenderStage::OuterProtect,
                outer.timings.outer_protection_us,
            );
        }
        let render_page_info = Self::owned_page_info(page_info);
        let render_html_block_owner_slug = html_block_owner_slug.clone();
        let mut render_settings = settings.clone();
        render_settings.max_parse_bytes = Some(MAX_FTML_PARSE_BYTES);
        let default_max_work_units = (MAX_FTML_PARSE_BYTES as u64).saturating_mul(64);
        render_settings.max_work_units = Some(
            settings
                .max_work_units
                .map_or(default_max_work_units, |requested| {
                    requested.min(default_max_work_units)
                }),
        );
        let render_config = config.clone();
        let render_current_site = current_site.clone();
        let worker_trace = trace.map(|(trace, scope)| (trace.clone(), scope));
        let parse_worker_trace = worker_trace.clone();
        let parser_page_info = render_page_info.clone();
        let parse_settings = render_settings.clone();
        let nav_syntax = ctx
            .render_ahead_cache()
            .filter(|_| {
                parse_settings.mode == WikitextMode::PageNav
                    && persist_compiled_text
                    && !nested
                    && viewer_user_id.is_none()
            })
            .map(|cache| cache.nav_syntax.clone());
        if let Err(error) = deadline.check("wikitext parse") {
            outer.protection.defuse();
            return Err(error);
        }
        let parse_permit =
            Self::acquire_render_permit_or_defuse(ctx, deadline, &mut outer.protection)
                .await?;
        let parse_queued_at = parse_worker_trace.as_ref().map(|_| Instant::now());
        let (parse_tx, mut parse_rx) = oneshot::channel();
        task::spawn_blocking(move || {
            let _permit = parse_permit;
            let trace = parse_worker_trace
                .as_ref()
                .map(|(trace, scope)| (trace, *scope));
            if let (Some((trace, scope)), Some(queued_at)) = (trace, parse_queued_at) {
                trace.record_elapsed(scope, CorpusRenderStage::WorkerQueue, queued_at);
            }
            let mut parsed = match (nav_syntax, current_site_id) {
                (Some(cache), Some(site_id))
                    if parse_settings.layout == Layout::Wikidot =>
                {
                    cache.parse(site_id, outer, &parser_page_info, &parse_settings, trace)
                }
                _ => ParsedFtmlRender::parse(
                    Self::prepare_inner_render_wikitext(outer, &parse_settings),
                    &parser_page_info,
                    &parse_settings,
                    trace,
                ),
            };
            resolve_typed_root_site_grid_runtime_modules(&mut parsed.tree);
            resolve_typed_root_recent_threads_runtime_modules(&mut parsed.tree);
            restore_compat_text_in_link_targets(
                &mut parsed.tree,
                parsed.prepared.protection.compat_text(),
            );
            restore_html_fragments_as_text_in_table_of_contents(
                &mut parsed.tree,
                parsed.prepared.protection.compat_html(),
            );
            if let Err(parsed) = parse_tx.send(parsed) {
                parsed.prepared.protection.defuse();
            }
        });
        let parse_outcome = timeout(deadline.remaining(), &mut parse_rx).await;
        if parse_outcome.is_err() {
            parse_rx.close();
            if let Ok(late) = parse_rx.try_recv() {
                late.prepared.protection.defuse();
            }
        }
        let mut parsed = parse_outcome
            .or_raise(|| {
                Error::new("failed to parse due to timeout", ErrorType::RenderTimeout)
            })?
            .or_raise(|| Error::new("failed to join parse task", ErrorType::Render))?;
        let has_rate_module = parsed
            .tree
            .module_invocations(render_settings.layout)
            .iter()
            .any(|invocation| {
                !invocation.inside_footnote
                    && matches!(invocation.module, ftml::tree::Module::Rate { .. })
            });
        let page_references = parsed.tree.page_references();
        let user_references = parsed.tree.user_references();
        let wants_current_page_images =
            parsed.tree.resources().into_iter().any(|resource| {
                matches!(
                    resource,
                    ftml::tree::ResourceRef::Image(image)
                        if matches!(
                            image.source,
                            ftml::tree::ImageSource::FirstAttachment { .. }
                        )
                )
            });
        let page_existence = match current_site_id {
            Some(site_id) => {
                let mut existence = match parsed
                    .prepared
                    .protection
                    .await_or_defuse(LinkService::resolve_page_existence(
                        ctx,
                        site_id,
                        &render_page_info.site,
                        &page_references,
                        viewer_user_id,
                    ))
                    .await
                    .or_raise(make_error)
                {
                    Ok(existence) => existence,
                    Err(error) => {
                        parsed.prepared.protection.defuse();
                        return Err(error);
                    }
                };
                if wants_current_page_images
                    && let (Some(page_id), Some(site)) = (
                        current_page_id.filter(|page_id| *page_id > 0),
                        current_site.as_ref(),
                    )
                {
                    match parsed
                        .prepared
                        .protection
                        .await_or_defuse(load_current_page_image_names(
                            ctx,
                            site_id,
                            &site.slug,
                            page_id,
                            viewer_user_id,
                        ))
                        .await
                    {
                        Ok(images) => {
                            set_loaded_current_page_images(&mut existence, images)
                        }
                        Err(error) => {
                            parsed.prepared.protection.defuse();
                            return Err(error);
                        }
                    }
                }
                Some(existence)
            }
            None => None,
        };
        let user_info = match observed_user_info {
            Some(users) => UserInfoSnapshot::from_observed(users),
            None => {
                match parsed
                    .prepared
                    .protection
                    .await_or_defuse(UserInfoSnapshot::load(
                        ctx,
                        &user_references,
                        render_settings.layout,
                    ))
                    .await
                {
                    Ok(user_info) => user_info,
                    Err(error) => {
                        parsed.prepared.protection.defuse();
                        return Err(error);
                    }
                }
            }
        };
        let rate_context = if has_rate_module {
            match parsed
                .prepared
                .protection
                .await_or_defuse(Self::load_rate_module_context(
                    ctx,
                    current_site_id,
                    current_category_id,
                    current_page_id,
                    page_preview,
                    &render_page_info,
                ))
                .await
                .or_raise(make_error)
            {
                Ok(rate_context) => Some(rate_context),
                Err(error) => {
                    parsed.prepared.protection.defuse();
                    return Err(error);
                }
            }
        } else {
            None
        };
        let restored_code_blocks = Self::restore_rendered_code_blocks(
            &parsed.tree.code_blocks,
            &parsed.prepared.protection,
            render_current_site.as_ref(),
            &render_config,
            &strip_residual,
        );
        let code_link_allowlist = select_code_link_allowlist(
            &restored_code_blocks,
            hosted_code_source.as_deref(),
            |code| {
                Self::restore_wikidot_code_block_compatibility(
                    code,
                    render_current_site.as_ref(),
                    &render_config,
                )
                .into_owned()
            },
        );
        let render_permit = Self::acquire_render_permit_or_defuse(
            ctx,
            deadline,
            &mut parsed.prepared.protection,
        )
        .await?;
        let render_queued_at = worker_trace.as_ref().map(|_| Instant::now());
        let render_task = task::spawn_blocking(move || {
            let _permit = render_permit;
            let _cross_site_file_gate =
                render_cross_site_files.map(CrossSiteFileGate::install);
            let trace = worker_trace.as_ref().map(|(trace, scope)| (trace, *scope));
            if let (Some((trace, scope)), Some(queued_at)) = (trace, render_queued_at) {
                trace.record_elapsed(scope, CorpusRenderStage::WorkerQueue, queued_at);
            }
            let html_block_texts: Vec<String> = parsed
                .tree
                .html_blocks
                .iter()
                .map(|html| {
                    let html = parsed.prepared.protection.compat_html().restore(html);
                    let html = parsed
                        .prepared
                        .protection
                        .compat_html()
                        .restore_remaining_markers_as_text(&html);
                    let html = Self::localize_wikidot_local_file_urls(
                        &html,
                        render_current_site.as_ref(),
                        &render_config,
                    );
                    parsed
                        .prepared
                        .protection
                        .restore_compat_text_with_cleanup(&html, strip_residual)
                })
                .collect();
            let handle = DeepwellRenderHandle::new_with_social_ids(
                page_existence.as_ref(),
                Some(&user_info),
                render_current_site.as_ref(),
                Some(&render_config),
                allow_wikidot_styleframe,
                page_preview,
                render_html_block_owner_slug.as_deref(),
                &html_block_texts,
                social_ids,
            )
            .with_rate_context(rate_context);
            let mut html_output = parsed.render(
                &render_page_info,
                &render_settings,
                &handle,
                code_link_allowlist.as_ref(),
                trace,
            );
            let legacy_action_registry = LegacyActionRegistry::from_resource_requirements(
                &html_output.resource_requirements,
            );
            let ParsedFtmlRenderRestoreParts {
                included_pages,
                protection,
                image_captions,
                errors,
                wikidot_galleries,
            } = parsed.into_restore_parts();
            let code_blocks = {
                let _stage = StageGuard::new(trace, CorpusRenderStage::HtmlCompat);
                protection.restore(|protection| {
                    let mut wikidot_css_modules = protection.take_css_modules(strip_residual);
                    if !wikidot_css_modules.is_empty() {
                        wikidot_css_modules.append(&mut html_output.styles);
                        Self::localize_wikidot_generated_styles(
                            &mut wikidot_css_modules,
                            render_current_site.as_ref(),
                            &render_config,
                        );
                        html_output.styles = wikidot_css_modules;
                    } else {
                        Self::localize_wikidot_generated_styles(
                            &mut html_output.styles,
                            render_current_site.as_ref(),
                            &render_config,
                        );
                    }
                    let body = protection.compat_html().restore(&html_output.body);
                    html_output.body = protection
                        .compat_html()
                        .restore_remaining_markers_as_text(&body);
                    if render_page_info.page.as_ref() == "_ajax-module-connector" {
                        html_output.body = protect_ajax_module_literal_markers(
                            std::mem::take(&mut html_output.body),
                            protection.compat_text_mut(),
                        );
                    }
                    let native_list_wikipedia_links =
                        protection.take_native_list_wikipedia_links();
                    Self::record_wikidot_wikipedia_backlinks(
                        &mut html_output.backlinks,
                        &native_list_wikipedia_links,
                    );
                    html_output.body =
                        Self::restore_wikidot_render_compatibility_for_context_with_resources(
                            &html_output.body,
                            render_current_site.as_ref(),
                            &render_config,
                        );
                    html_output.body = protection
                        .restore_compat_text_with_cleanup(&html_output.body, strip_residual);
                    if render_settings.layout == Layout::Wikidot {
                        legacy_action_registry
                            .remove_renderer_ids_from_wikidot_html(&mut html_output.body);
                    }
                    html_output.backlinks.included_pages.extend(included_pages);
                    if render_settings.layout == Layout::Wikijump {
                        html_output.body = upgrade_wikijump_images_to_figure(
                            std::mem::take(&mut html_output.body),
                            &image_captions,
                        );
                        html_output.body =
                            apply_render_time_substitutions(&html_output.body);
                    }
                    restored_code_blocks
                })
            };

            FtmlRenderOutput {
                html_output,
                errors,
                html_block_texts,
                code_blocks,
                wikidot_galleries,
            }
        });

        let FtmlRenderOutput {
            mut html_output,
            errors,
            html_block_texts,
            code_blocks,
            wikidot_galleries,
        } = timeout(deadline.remaining(), render_task)
            .await
            .or_raise(|| {
                Error::new("failed to render due to timeout", ErrorType::RenderTimeout)
            })?
            .or_raise(|| Error::new("failed to join render task", ErrorType::Render))?;

        deadline.check("post-render resolution")?;
        if !Self::resolve_wikidot_gallery_requirements(
            ctx,
            &mut html_output,
            &wikidot_galleries,
            current_site_id,
            current_page_id,
            viewer_user_id,
            current_site.as_ref(),
            trusted_corpus_render,
        )
        .await?
        {
            return Err(Error::new(
                "failed to resolve typed Wikidot gallery requirements",
                ErrorType::Render,
            )
            .into());
        }

        {
            let _cross_site_file_gate =
                install_cross_site_file_gate(async_cross_site_files.as_ref());
            Self::localize_wikidot_render_output_file_urls(
                &mut html_output.body,
                &mut html_output.styles,
                current_site.as_ref(),
                config,
            );
        }
        if settings.layout == Layout::Wikijump {
            if let Cow::Owned(body) =
                super::super::cross_origin_images::add_crossorigin_to_external_images(
                    &html_output.body,
                )
            {
                html_output.body = body;
            }
            if let Cow::Owned(body) =
                super::super::semantic_buttons::replace_javascript_anchors_with_buttons(
                    &html_output.body,
                )
            {
                html_output.body = body;
            }
        }

        Self::finish_body(&mut html_output.body, page_preview, nested, trace);

        {
            let _stage = StageGuard::new(trace, CorpusRenderStage::BlocksValidate);
            if text_block_page_id.is_some() {
                TextBlockService::validate_page_block_counts(
                    html_block_texts.len(),
                    code_blocks.len(),
                )
                .or_raise(make_error)?;
            }
        }

        let compiled_hash = Self::persist_or_hash_compiled_text(
            ctx,
            trace,
            &html_output.body,
            persist_compiled_text,
            make_error,
        )
        .await?;

        if let Some(page_id) = text_block_page_id {
            debug_assert_eq!(settings.mode, WikitextMode::Page);

            {
                let _stage = StageGuard::new(trace, CorpusRenderStage::HtmlBlocks);
                let html_blocks: Vec<TextBlock> = html_block_texts
                    .iter()
                    .map(|html| TextBlock {
                        text: html,
                        text_type: None,
                        mime: MIME_HTML,
                        name: None,
                    })
                    .collect();

                TextBlockService::add_blocks(
                    ctx,
                    page_id,
                    TextBlockType::Html,
                    &html_blocks,
                )
                .await
                .or_raise(make_error)?;
            }

            {
                let _stage = StageGuard::new(trace, CorpusRenderStage::CodeBlocks);
                persist_hosted_code_blocks(
                    ctx,
                    page_id,
                    &code_blocks,
                    hosted_code_source.as_deref(),
                    current_site.as_ref(),
                    true,
                    async_cross_site_files.as_ref(),
                )
                .await
                .or_raise(make_error)?;
            }
        }

        Ok(RenderInnerOutput {
            theme_previewer_blank,
            theme_previewer_url,
            stylesheet_links,
            html_output,
            errors,
            compiled_hash,
            expanded_include_count,
            nested_list_pages_suppressed,
        })
    }

    pub(in crate::services::render) fn finish_body(
        body: &mut String,
        page_preview: bool,
        nested: bool,
        trace: Option<(&CorpusRenderTrace, CorpusRenderScope)>,
    ) {
        resolve_theme_previewers(body, page_preview, nested);
        if let Some((trace, CorpusRenderScope::Body)) = trace {
            trace.set_dimension(CorpusRenderDimension::OutputBytes, body.len());
        }
    }

    pub(in crate::services::render) fn restore_rendered_code_blocks(
        code_blocks: &[CodeBlock<'_>],
        protection: &RenderProtectionBundle,
        current_site: Option<&SiteModel>,
        config: &Config,
        strip_residual: &impl Fn(&str) -> String,
    ) -> Vec<CodeBlock<'static>> {
        code_blocks
            .iter()
            .map(
                |code_block @ CodeBlock {
                     contents,
                     language,
                     name,
                     wikidot_block_open_elements,
                     wikidot_label_spans,
                     ..
                 }| {
                    let restored_plain = protection.compat_html().restore_plain(contents);
                    let contents = Self::restore_wikidot_code_block_compatibility(
                        &restored_plain,
                        current_site,
                        config,
                    );
                    let contents = protection
                        .restore_compat_text_with_cleanup(&contents, strip_residual);
                    CodeBlock {
                        contents: Cow::Owned(contents),
                        language: language
                            .as_ref()
                            .map(|language| Cow::Owned(language.to_string())),
                        name: name.as_ref().map(|name| Cow::Owned(name.to_string())),
                        wikidot_block_open_elements: wikidot_block_open_elements
                            .iter()
                            .map(|element| element.to_owned())
                            .collect(),
                        wikidot_label_spans: wikidot_label_spans
                            .iter()
                            .map(AttributeMap::to_owned)
                            .collect(),
                        ..code_block.to_owned()
                    }
                },
            )
            .collect()
    }

    pub(in crate::services::render) async fn persist_or_hash_compiled_text(
        ctx: &ServiceContext<'_>,
        trace: Option<(&CorpusRenderTrace, CorpusRenderScope)>,
        html: &str,
        persist_compiled_text: bool,
        make_error: impl Fn() -> Error,
    ) -> Result<TextHash> {
        let _stage = StageGuard::new(trace, CorpusRenderStage::CompiledText);
        if persist_compiled_text {
            TextService::create_deferred(ctx, html.to_owned()).or_raise(make_error)
        } else {
            Ok(k12_hash(html.as_bytes()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::set_loaded_current_page_images;
    use crate::services::PageExistenceSnapshot;
    use ftml::render::PageExistenceResolver;

    #[test]
    fn loaded_current_page_images_update_the_existence_snapshot() {
        let mut existence = PageExistenceSnapshot::from_pages([]);

        set_loaded_current_page_images(
            &mut existence,
            Some(vec!["first.png".to_owned()]),
        );

        assert_eq!(
            existence.current_page_images(),
            Some(&["first.png".to_owned()][..])
        );
    }
}
