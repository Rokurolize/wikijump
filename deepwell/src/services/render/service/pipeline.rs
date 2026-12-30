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

use super::super::compat::wikidot_gallery::{
    encode_current_page_image_names, load_current_page_image_names,
    restore_current_page_image_alts,
};
use super::super::runtime_modules::resolve_theme_previewers;
use super::super::url_arguments::wikitext_has_first_attachment_image;
use super::{
    AttributeMap, CodeBlock, CompatCodeBlock, CompatHtmlFragments, CompatTextFragments,
    Config, CorpusRenderDimension, CorpusRenderScope, CorpusRenderStage,
    CorpusRenderTrace, Cow, CrossSiteFileGate, Error, ErrorType, ExnError,
    ExpandedRenderWikitext, FtmlRenderOutput, HtmlOutput, InnerPreparedRenderWikitext,
    Instant, Layout, LegacyActionRegistry, LinkService, MIME_HTML,
    OuterPreparedRenderWikitext, OwnedSemaphorePermit, PageInfo, PageStylesheetLink,
    ParseError, ParsedFtmlRender, Reference, RenderContext, RenderDeadline,
    RenderExpansionOptions, RenderInnerOptions, RenderLifecycle, RenderProtectionBundle,
    RenderService, Result, ResultExt, ServiceContext, SiteModel, SiteService, StageGuard,
    TextBlock, TextBlockService, TextBlockType, TextHash, TextService, UserInfoSnapshot,
    WikidotCompatLinkTitleMap, WikidotHtmlBlockEmission, WikitextMode, WikitextSettings,
    apply_render_time_substitutions, extract_stylesheet_links, ftml,
    install_cross_site_file_gate, k12_hash, mark_comment_wrapped_code_blocks, oneshot,
    persist_hosted_code_blocks, protect_ajax_module_literal_markers,
    resolve_typed_root_recent_threads_runtime_modules,
    resolve_typed_root_site_grid_runtime_modules,
    resolve_unconsumed_wikidot_runtime_modules, restore_compat_text_in_link_targets,
    restore_html_fragments_as_text_in_table_of_contents,
    rewrite_html_blocks_to_srcdoc_iframes, scan_compat_code_blocks,
    select_code_link_allowlist, site_is_wikidot_local_asset_mirror, task, timeout,
    upgrade_wikijump_images_to_figure,
};

pub(in crate::services::render) struct RenderInnerExpandedArgs<'a, 'b, 'c> {
    pub(in crate::services::render) ctx: &'a ServiceContext<'b>,
    pub(in crate::services::render) expanded: ExpandedRenderWikitext,
    pub(in crate::services::render) page_info: &'a PageInfo<'c>,
    pub(in crate::services::render) settings: &'a WikitextSettings,
    pub(in crate::services::render) current_site_id: Option<i64>,
    pub(in crate::services::render) current_page_id: Option<i64>,
    pub(in crate::services::render) viewer_user_id: Option<i64>,
    pub(in crate::services::render) text_block_page_id: Option<i64>,
    pub(in crate::services::render) html_block_owner_slug: Option<String>,
    pub(in crate::services::render) hosted_code_source: Option<Vec<CompatCodeBlock>>,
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
    /// Acquire a render permit, defusing the armed protection bundle
    /// unless the wait succeeds, so its drop guard does not panic in
    /// place of the permit error. The defuse runs from a drop guard
    /// rather than the error arm because the wait can also end by
    /// cancellation: when an outer deadline drops this future (for
    /// example the expansion timeout cancelling a nested render), no
    /// error is returned, but the bundle is still abandoned.
    pub(in crate::services::render) async fn acquire_render_permit_or_defuse(
        ctx: &ServiceContext<'_>,
        deadline: RenderDeadline,
        protection: &mut RenderProtectionBundle,
    ) -> Result<OwnedSemaphorePermit> {
        struct DefuseUnlessAcquired<'a> {
            protection: &'a mut RenderProtectionBundle,
            acquired: bool,
        }

        impl Drop for DefuseUnlessAcquired<'_> {
            fn drop(&mut self) {
                if !self.acquired {
                    self.protection.defuse_in_place();
                }
            }
        }

        let mut guard = DefuseUnlessAcquired {
            protection,
            acquired: false,
        };
        let permit = Self::acquire_render_permit(ctx, deadline).await?;
        guard.acquired = true;
        Ok(permit)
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

        let hosted_code_source = text_block_page_id.and_then(|_| {
            scan_compat_code_blocks(&wikitext).ok().map(|mut blocks| {
                mark_comment_wrapped_code_blocks(&wikitext, &mut blocks);
                blocks
            })
        });
        // Expansion draws on its own allowance, sized by the render
        // queue timeout: the preprocess+render budget was sized for
        // parse and render, and a page whose module expansion
        // legitimately generates megabytes cannot be known from the
        // source size. Charging expansion against that budget made
        // slow-expanding pages exhaust it before parse. The
        // parse/render deadline below still bounds every later stage
        // end to end and widens from the expanded size.
        let render_budget = Self::ftml_compat_render_timeout(ctx.config(), &wikitext, 0);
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
                page_preview: lifecycle == RenderLifecycle::PagePreview,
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
        let deadline = RenderDeadline::new(Self::ftml_compat_render_timeout(
            ctx.config(),
            &wikitext,
            0,
        ));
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
        let stylesheet_links =
            extract_stylesheet_links(&mut expanded.wikitext, settings.enable_page_syntax);
        if !allow_wikidot_styleframe {
            Self::neutralize_untrusted_wikidot_styleframe_embeds(&mut expanded.wikitext);
        }
        // Generated module output is extracted into protection fragments
        // by prepare_outer_render_wikitext, so the outer wikitext can be
        // far smaller than the expanded text the deadline already paid
        // for. Qualify the widened budget from the expanded wikitext as
        // well, or a page whose expansion legitimately generated
        // megabytes exhausts the source-sized budget before parse.
        let expanded_timeout = Self::ftml_compat_render_timeout_with_generated(
            config,
            &expanded.wikitext,
            expanded.wikidot_compat_html.total_bytes(),
            expanded.url_offset_list_pages_content_bytes,
        );
        let mut outer =
            Self::prepare_outer_render_wikitext(expanded, page_info, settings);
        let deadline = deadline
            .with_budget_at_least(expanded_timeout)
            .with_budget_at_least(Self::ftml_compat_render_timeout(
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
            trace.add_us(
                scope,
                CorpusRenderStage::FallbackCheck,
                outer.timings.fallback_check_us,
            );
        }
        if outer.compatibility_fallback {
            let OuterPreparedRenderWikitext {
                wikitext,
                included_pages,
                url_offset_list_pages_content_bytes: _,
                mut protection,
                compatibility_fallback: _,
                timings: _,
            } = outer;
            let fallback_link_titles = {
                let _stage = StageGuard::new(trace, CorpusRenderStage::FallbackTitles);
                if let (Some(site_id), Some(site)) =
                    (current_site_id, current_site.as_ref())
                {
                    match Self::load_wikidot_compat_fallback_link_titles(
                        ctx,
                        site_id,
                        &site.slug,
                        &wikitext,
                        viewer_user_id,
                    )
                    .await
                    .or_raise(make_error)
                    {
                        Ok(titles) => titles,
                        Err(error) => {
                            protection.defuse();
                            return Err(error);
                        }
                    }
                } else {
                    WikidotCompatLinkTitleMap::new()
                }
            };
            let fallback_render_stage =
                StageGuard::new(trace, CorpusRenderStage::FallbackRender);
            // The fallback render is CPU-bound like the parse and render
            // stages, so it draws a permit from the same pool and the same
            // remaining deadline budget instead of running unbounded on
            // the async thread. Nested renders reach this branch from the
            // parent expansion future, which holds no permit, so waiting
            // here cannot deadlock against a parent slot.
            let fallback_permit = match deadline.check("compatibility fallback render") {
                Ok(()) => {
                    Self::acquire_render_permit_or_defuse(ctx, deadline, &mut protection)
                        .await
                }
                Err(error) => Err(error),
            };
            let fallback_permit = match fallback_permit {
                Ok(permit) => permit,
                Err(error) => {
                    protection.defuse();
                    return Err(error);
                }
            };
            let root_page_full_slug = Self::page_info_full_slug(page_info);
            let fallback_owner_slug = html_block_owner_slug.clone();
            let fallback_root_slug =
                (!root_page_full_slug.is_empty()).then_some(root_page_full_slug);
            let fallback_language = page_info.language.to_string();
            let fallback_current_page = settings
                .enable_html_blocks
                .then(|| page_info.page.to_string());
            let fallback_site = current_site.clone();
            let fallback_config = config.clone();
            let fallback_cross_site_files = async_cross_site_files.clone();
            let (fallback_tx, fallback_rx) = oneshot::channel();
            task::spawn_blocking(move || {
                let _permit = fallback_permit;
                let strip_residual = move |html: &str| {
                    Self::strip_residual_markers_if_nested(html, nested)
                };
                let fallback_emission = WikidotHtmlBlockEmission {
                    owner_page_slug: fallback_owner_slug.as_deref(),
                    root_page_slug: fallback_root_slug.as_deref(),
                    page_language: Some(fallback_language.as_str()),
                };
                let _cross_site_file_gate =
                    install_cross_site_file_gate(fallback_cross_site_files.as_ref());
                let fallback_output =
                    Self::render_oversized_wikidot_compatibility_fallback(
                        &wikitext,
                        fallback_site.as_ref(),
                        &fallback_config,
                        fallback_current_page.as_deref(),
                        Some(&fallback_link_titles),
                        fallback_emission,
                    );
                let fallback_result = protection.restore(|protection| {
                        let mut backlinks = ftml::data::Backlinks::new();
                        backlinks.included_pages.extend(included_pages);
                        let native_list_wikipedia_links =
                            protection.take_native_list_wikipedia_links();
                        Self::record_wikidot_wikipedia_backlinks(
                            &mut backlinks,
                            &native_list_wikipedia_links,
                        );
                        let mut wikidot_css_modules =
                            protection.take_css_modules(strip_residual);
                        Self::localize_wikidot_generated_styles(
                            &mut wikidot_css_modules,
                            fallback_site.as_ref(),
                            &fallback_config,
                        );
                        let fallback_html_block_texts: Vec<String> = fallback_output
                            .html_block_texts
                            .iter()
                            .map(|html| {
                                let html = protection.compat_html().restore(html);
                                let html = protection
                                    .compat_html()
                                    .restore_remaining_markers_as_text(&html);
                                let html = Self::localize_wikidot_local_file_urls(
                                    &html,
                                    fallback_site.as_ref(),
                                    &fallback_config,
                                );
                                protection
                                    .restore_compat_text_with_cleanup(&html, strip_residual)
                            })
                            .collect();
                        let fallback_code_blocks: Vec<CodeBlock<'static>> = fallback_output
                            .code_blocks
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
                                    CodeBlock {
                                contents: Cow::Owned(
                                    protection.restore_compat_text_with_cleanup(
                                        &Self::restore_wikidot_code_block_compatibility(
                                            &protection.compat_html().restore_plain(contents),
                                            fallback_site.as_ref(),
                                            &fallback_config,
                                        ),
                                        strip_residual,
                                    ),
                                ),
                                language: language.clone(),
                                name: name.clone(),
                                wikidot_block_open_elements: wikidot_block_open_elements
                                    .clone(),
                                wikidot_label_spans: wikidot_label_spans.clone(),
                                ..code_block.to_owned()
                            }
                                },
                            )
                            .collect();
                        let body = protection.compat_html().restore(&fallback_output.body);
                        let body = protection
                            .compat_html()
                            .restore_remaining_markers_as_text(&body);
                        let body = Self::localize_wikidot_local_file_urls(
                            &body,
                            fallback_site.as_ref(),
                            &fallback_config,
                        );
                        let body = protection
                            .restore_compat_text_with_cleanup(&body, strip_residual);
                        (
                            wikidot_css_modules,
                            fallback_html_block_texts,
                            fallback_code_blocks,
                            body,
                            backlinks,
                        )
                    });
                let _ = fallback_tx.send(fallback_result);
            });
            let timeout_error: ExnError =
                Error::new("fallback timed out", ErrorType::RenderTimeout).into();
            let join_error: ExnError =
                Error::new("join fallback task", ErrorType::Render).into();
            let fallback_outcome = timeout(deadline.remaining(), fallback_rx)
                .await
                .or(Err(timeout_error))?;
            let (
                wikidot_css_modules,
                fallback_html_block_texts,
                fallback_code_blocks,
                body,
                backlinks,
            ) = fallback_outcome.or(Err(join_error))?;
            let mut html_output = HtmlOutput {
                body,
                meta: Vec::new(),
                styles: wikidot_css_modules,
                resource_requirements: Vec::new(),
                backlinks,
            };
            if !Self::resolve_wikidot_embed_video_requirements(&mut html_output) {
                return Err(Error::new(
                    "failed to resolve typed Wikidot embedvideo requirements",
                    ErrorType::Render,
                )
                .into());
            }
            if !Self::resolve_wikidot_social_requirements(
                &mut html_output,
                page_info,
                current_site.as_ref(),
                page_preview,
            ) {
                return Err(Error::new(
                    "failed to resolve typed Wikidot social requirements",
                    ErrorType::Render,
                )
                .into());
            }
            if !Self::resolve_wikidot_gallery_requirements(
                ctx,
                &mut html_output,
                &[],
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
            drop(fallback_render_stage);
            Self::finish_body(&mut html_output.body, page_preview, nested, trace);
            let compiled_hash = Self::persist_or_hash_compiled_text(
                ctx,
                trace,
                &html_output.body,
                persist_compiled_text,
                make_error,
            )
            .await?;
            if let Some(page_id) = text_block_page_id {
                TextBlockService::validate_page_block_counts(
                    fallback_html_block_texts.len(),
                    fallback_code_blocks.len(),
                )
                .or_raise(make_error)?;
                let html_blocks: Vec<TextBlock> = fallback_html_block_texts
                    .iter()
                    .map(|html| TextBlock {
                        text: html,
                        text_type: None,
                        mime: MIME_HTML,
                        name: None,
                    })
                    .collect();

                let _stage = StageGuard::new(trace, CorpusRenderStage::HtmlBlocks);
                TextBlockService::add_blocks(
                    ctx,
                    page_id,
                    TextBlockType::Html,
                    &html_blocks,
                )
                .await
                .or_raise(make_error)?;

                persist_hosted_code_blocks(
                    ctx,
                    page_id,
                    &fallback_code_blocks,
                    hosted_code_source.as_deref(),
                    current_site.as_ref(),
                    false,
                    async_cross_site_files.as_ref(),
                )
                .await
                .or_raise(make_error)?;
            }

            return Ok(RenderInnerOutput {
                theme_previewer_blank,
                theme_previewer_url,
                stylesheet_links,
                html_output,
                errors: Vec::new(),
                compiled_hash,
                expanded_include_count,
                nested_list_pages_suppressed,
            });
        }
        let render_page_info = Self::owned_page_info(page_info);
        let render_html_block_owner_slug = html_block_owner_slug.clone();
        let render_settings = settings.clone();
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
            if parse_settings.layout.legacy() {
                resolve_unconsumed_wikidot_runtime_modules(&mut parsed.tree);
            }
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
        let page_references = parsed.tree.page_references();
        let user_references = parsed.tree.user_references();
        let wants_current_page_images =
            wikitext_has_first_attachment_image(&parsed.prepared.wikitext);
        let mut current_page_image_names = None;
        let page_existence = match current_site_id {
            Some(site_id) => {
                let mut existence = match LinkService::resolve_page_existence(
                    ctx,
                    site_id,
                    &render_page_info.site,
                    &page_references,
                    viewer_user_id,
                )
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
                    match load_current_page_image_names(
                        ctx,
                        site_id,
                        &site.slug,
                        page_id,
                        viewer_user_id,
                    )
                    .await
                    {
                        Ok(Some(images)) => {
                            let encoded = encode_current_page_image_names(&images);
                            existence.set_current_page_images(encoded);
                            current_page_image_names = Some(images);
                        }
                        Ok(None) => {}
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
                match UserInfoSnapshot::load(
                    ctx,
                    &user_references,
                    render_settings.layout,
                )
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
            let mut html_output = parsed.render(
                &render_page_info,
                &render_settings,
                page_existence.as_ref(),
                &user_info,
                code_link_allowlist.as_ref(),
                trace,
            );
            let legacy_action_registry = LegacyActionRegistry::from_resource_requirements(
                &html_output.resource_requirements,
            );
            let wikidot_tabview_ids: Vec<String> = html_output
                .resource_requirements
                .iter()
                .filter_map(|requirement| {
                    requirement
                        .wikidot_tab_view_requirement()
                        .map(|requirement| requirement.id().to_owned())
                })
                .collect();
            let ParsedFtmlRender {
                prepared,
                tree,
                errors,
                wikidot_galleries,
            } = parsed;
            let InnerPreparedRenderWikitext {
                wikitext: _,
                included_pages,
                protection,
                wikidot_embed_iframes,
                image_captions,
                timings: _,
            } = prepared;
            let (html_block_texts, code_blocks) = {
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
                    html_output.body = Self::restore_protected_wikidot_embed_iframes(
                        std::mem::take(&mut html_output.body),
                        &wikidot_embed_iframes,
                    );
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
                            allow_wikidot_styleframe,
                            &wikidot_tabview_ids,
                        );
                    html_output.body = protection
                        .restore_compat_text_with_cleanup(&html_output.body, strip_residual);
                    if render_settings.layout == Layout::Wikidot {
                        legacy_action_registry
                            .remove_renderer_ids_from_wikidot_html(&mut html_output.body);
                    }
                    html_output.backlinks.included_pages.extend(included_pages);
                    let html_block_texts: Vec<String> = tree
                        .html_blocks
                        .iter()
                        .map(|html| {
                            let html = protection.compat_html().restore(html);
                            let html = protection
                                .compat_html()
                                .restore_remaining_markers_as_text(&html);
                            let html = Self::localize_wikidot_local_file_urls(
                                &html,
                                render_current_site.as_ref(),
                                &render_config,
                            );
                            protection
                                .restore_compat_text_with_cleanup(&html, strip_residual)
                        })
                        .collect();
                    if render_settings.layout == Layout::Wikidot
                        && render_settings.enable_html_blocks
                        && !html_block_texts.is_empty()
                    {
                        html_output.body = Self::rewrite_wikidot_html_block_iframe_urls(
                            std::mem::take(&mut html_output.body),
                            &render_page_info,
                            &html_block_texts,
                            render_html_block_owner_slug.as_deref(),
                        );
                    } else if render_settings.layout == Layout::Wikijump {
                        html_output.body = upgrade_wikijump_images_to_figure(
                            std::mem::take(&mut html_output.body),
                            &image_captions,
                        );
                        if render_settings.enable_html_blocks
                            && !html_block_texts.is_empty()
                        {
                            html_output.body = rewrite_html_blocks_to_srcdoc_iframes(
                                std::mem::take(&mut html_output.body),
                                &render_page_info,
                                &html_block_texts,
                            );
                        }
                        html_output.body =
                            apply_render_time_substitutions(&html_output.body);
                    }
                    let code_blocks = restored_code_blocks;
                    (html_block_texts, code_blocks)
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
            html_output,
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

        let embed_video_permit = Self::acquire_render_permit(ctx, deadline).await?;
        let (mut html_output, embed_video_resolved) = timeout(
            deadline.remaining(),
            task::spawn_blocking(move || {
                let _permit = embed_video_permit;
                let mut html_output = html_output;
                let resolved =
                    Self::resolve_wikidot_embed_video_requirements(&mut html_output);
                (html_output, resolved)
            }),
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to resolve typed Wikidot embedvideo requirements due to timeout",
                ErrorType::RenderTimeout,
            )
        })?
        .or_raise(|| {
            Error::new(
                "failed to join Wikidot embedvideo resolution task",
                ErrorType::Render,
            )
        })?;
        if !embed_video_resolved {
            return Err(Error::new(
                "failed to resolve typed Wikidot embedvideo requirements",
                ErrorType::Render,
            )
            .into());
        }
        deadline.check("post-render resolution")?;
        if let Some(image_names) = current_page_image_names.as_deref() {
            restore_current_page_image_alts(&mut html_output.body, image_names);
        }
        if !Self::resolve_wikidot_social_requirements(
            &mut html_output,
            page_info,
            current_site.as_ref(),
            page_preview,
        ) {
            return Err(Error::new(
                "failed to resolve typed Wikidot social requirements",
                ErrorType::Render,
            )
            .into());
        }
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
            html_output.body =
                super::super::cross_origin_images::add_crossorigin_to_external_images(
                    &html_output.body,
                );
            html_output.body =
                super::super::semantic_buttons::replace_javascript_anchors_with_buttons(
                    &html_output.body,
                );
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
                    let contents = Self::restore_wikidot_code_block_compatibility(
                        &protection.compat_html().restore_plain(contents),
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
