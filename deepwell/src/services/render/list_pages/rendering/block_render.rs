use super::super::ListPagesBatchDisplays;
use super::super::pagination::{ListPagesPagerArgs, ListPagesPagerRoute};
use super::super::rendering_support::{
    ListPagesBlockRenderArgs, ListPagesContentSectionEntry, ListPagesContentSectionKey,
    ListPagesSelectedContentArgs, list_pages_canonical_query_debug,
    list_pages_scan_cache_key, list_pages_scan_target, list_pages_slice_rows,
    list_pages_total_match_key, list_pages_total_only_scan_cache_key,
};
use super::{
    BTreeMap, BTreeSet, CachedListPagesRows, CategoriesSelector, ColumnTrait,
    ComparisonOperation, CompatHtmlFragments, Cow, DEFAULT_LISTPAGES_PER_PAGE,
    DateSelector, DateTimeResolution, EntityTrait, Error, ErrorType,
    FinishOrDeferListPagesDelayedOutputParams, FoundPageFields, FoundPages,
    IncludeExpansion, IncludedCategories, ListPagesArguments, ListPagesBlockRenderResult,
    ListPagesContentGeometry, ListPagesOutputShape, ListPagesPageContext,
    ListPagesRenderDiagnosticsInput, ListPagesRenderedBlock,
    ListPagesSubstitutionContext, ListPagesSummaryDerivation,
    ListPagesSummaryDerivationKey, MAX_LISTPAGES_RENDER_LIMIT,
    MAX_LISTPAGES_RENDER_SCAN_ROWS, OrderProperty, PageCategory, PageInfo,
    PageParentSelector, PageQuery, PageQueryService, PageRevisionService, PageService,
    PaginationSelector, PermissionService, PrepareDelayedListPagesRowParams, QueryFilter,
    Reference, RenderRuntime, RenderService, ResolvedListPagesAuthors, Result, ResultExt,
    ScoreSelector, ScoreValue, SiteService, TagCondition,
    append_list_pages_delayed_occurrences, append_list_pages_runtime_text_ranges,
    escape_html_text, finish_or_defer_list_pages_delayed_output_with_modes,
    has_include_opening_candidate, has_list_pages_module_opening_candidate,
    is_list_pages_visible_tag, list_pages_ajax_box_opening, list_pages_ajax_identity,
    list_pages_body_uses_first_image, list_pages_content_block_sections,
    list_pages_content_body_traits, list_pages_content_query_target,
    list_pages_created_by_slug, list_pages_feed_info_html,
    list_pages_feed_only_render_result, list_pages_first_paragraph,
    list_pages_fragment_supports_ajax_pagination, list_pages_parent_fullname,
    list_pages_render_diagnostics, list_pages_row_markup_bytes,
    list_pages_row_scan_target, list_pages_runtime_container_open,
    list_pages_runtime_row_container_close, list_pages_runtime_row_container_open,
    list_pages_source_has_module_opening, list_pages_template_has_block_section,
    list_pages_template_starts_with_inline_anchor, list_pages_unknown_link_target_slugs,
    load_list_pages_child_counts, load_list_pages_data_form_definitions,
    load_list_pages_first_images, load_list_pages_parent_displays,
    native_numbered_list_content, neutralize_authored_markers, page_category,
    page_query_cap_requires_original_module, parse_static_wikidot_data_form_values,
    prepare_delayed_list_pages_row_with_budget, push_list_pages_generated_output,
    push_list_pages_generated_output_with_cost, push_list_pages_pager,
    push_list_pages_trailing_runtime_blocks, render_list_pages_block_content_source,
    render_list_pages_default_summary_source, render_list_pages_selected_content_source,
    render_page_query_uses_single_scan, resolve_list_pages_first_image,
    seal_zero_row_list_pages_wrapper, seed_random_list_pages_order,
    select_list_pages_matched_rows, should_render_current_page_list_pages_row,
    wikidot_content_section, wikidot_content_section_by_selector,
};
use crate::hash::k12_hash;
use crate::services::blueprint::BlueprintPageService;
use crate::services::render::wikitext_may_compose_visibility_sensitive_module;
use crate::services::view::{
    VIEWER_SAFE_TIMEOUT_FALLBACK_HTML, viewer_safe_compiled_body_with_budget,
};

const MAX_VIEWER_SAFE_PREVIEW_RERENDERS: usize = 8;

fn list_pages_total_query<'a>(
    query: &PageQuery<'a>,
    exact_visible_tags: bool,
) -> PageQuery<'a> {
    let mut total_query = query.clone();
    total_query.pagination.limit = Some(u64::from(MAX_LISTPAGES_RENDER_SCAN_ROWS));
    total_query.fields = FoundPageFields {
        page_category_id: true,
        slug: true,
        tags: exact_visible_tags,
        ..FoundPageFields::default()
    };
    total_query
}

impl RenderService {
    pub(in crate::services::render) async fn render_list_pages_block(
        args: ListPagesBlockRenderArgs<'_, '_, '_, '_>,
    ) -> Result<ListPagesBlockRenderResult> {
        let ListPagesBlockRenderArgs {
            ctx,
            page_context,
            pager_route,
            module_offset,
            module_block_position,
            compat_html,
            page_info,
            page_preview,
            settings,
            arguments,
            template,
            include_budget,
            render_cost_budget,
            expanded_include_cache,
            mut prefetched_pages,
            prefetched_displays,
            content_cache,
            listing_cache,
            expansion_budget,
            permission_cache,
            score_filter_cache,
            author_resolution_cache,
            compat_text,
        } = args;
        let ListPagesPageContext {
            site_id: current_site_id,
            page_id: current_page_identity,
            viewer_user_id,
            url,
        } = page_context;
        let current_page_id = current_page_identity.unwrap_or(0);
        let initial_remaining_include_expansions = include_budget.remaining;
        let lp_prof = std::env::var_os("WJ_LP_PROFILE").is_some();
        let lp_prof_total = std::time::Instant::now();
        let mut arguments = arguments;
        let feed_info = list_pages_feed_info_html(page_info, &arguments);
        if arguments.rss_only
            && let Some(feed_info) = feed_info
        {
            return Ok(list_pages_feed_only_render_result(
                feed_info,
                expansion_budget,
            ));
        }
        seed_random_list_pages_order(
            ctx,
            current_site_id,
            current_page_identity,
            url,
            &mut arguments,
            template,
        )
        .await?;
        let ListPagesArguments {
            current_page_only,
            category_selector_present,
            category_all,
            include_current_category,
            categories,
            excluded_categories,
            mut any_tags,
            mut all_tags,
            default_tags,
            no_tags,
            untagged,
            same_visible_tags,
            exact_visible_tags,
            authors,
            author_filter_present,
            order,
            reverse,
            limit,
            count_pages_explicit_limit: _,
            count_pages_per_page,
            url_attr_prefix,
            tag_target,
            offset,
            offset_origin: _,
            offset_beyond_render_window,
            exclude_current_page,
            relative_range,
            page_type,
            page_parent,
            static_parent_fullname,
            mut creation_date,
            mut update_date,
            creation_date_current_page,
            update_date_current_page,
            mut score,
            score_equals_current_page,
            mut votes,
            votes_equals_current_page,
            slug,
            name_pattern,
            fullname_selector_present,
            data_form_fields,
            prepend_line,
            append_line,
            separate,
            wrapper,
            wrapper_present: _,
            rss_title: _,
            rss_description: _,
            rss_home: _,
            rss_limit: _,
            rss_only: _,
            rss_path: _,
            exclude_current_page_author,
            unsupported_author_filter: _,
            unsupported_list_pages_filter: _,
            link_to,
            unsupported_score_filter: _,
            unsupported_count_pages_filter: _,
            sites,
        } = arguments;
        any_tags.extend(default_tags);
        let current_visible_tags = page_info
            .tags
            .iter()
            .filter(|tag| is_list_pages_visible_tag(tag))
            .map(|tag| tag.to_string())
            .collect::<BTreeSet<_>>();
        if same_visible_tags {
            any_tags.extend(current_visible_tags.iter().cloned().map(Cow::Owned));
        }
        if exact_visible_tags {
            all_tags.extend(current_visible_tags.iter().cloned().map(Cow::Owned));
        }
        let current_page_date_missing = current_page_identity.is_none()
            && (creation_date_current_page || update_date_current_page);
        if let Some(current_page_id) = current_page_identity
            && (creation_date_current_page || update_date_current_page)
        {
            let page = PageService::get_direct(ctx, current_page_id, false)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to load current page dates for ListPages render",
                        ErrorType::Render,
                    )
                })?;
            if creation_date_current_page {
                creation_date = DateSelector::Span {
                    timestamp: page.created_at,
                    resolution: DateTimeResolution::Day,
                    comparison: ComparisonOperation::Equal,
                };
            }
            if update_date_current_page {
                update_date = DateSelector::Span {
                    timestamp: page.updated_at.unwrap_or(page.created_at),
                    resolution: DateTimeResolution::Day,
                    comparison: ComparisonOperation::Equal,
                };
            }
        }
        if score_equals_current_page && current_page_identity.is_some() {
            score.push(ScoreSelector {
                score: page_info.score,
                comparison: ComparisonOperation::Equal,
            });
        }
        let mut votes_equal_current_zero_votes = false;
        if votes_equals_current_page && let Some(current_page_id) = current_page_identity
        {
            let current_votes =
                PageQueryService::effective_vote_count(ctx, current_page_id)
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to load current page vote count for ListPages render",
                            ErrorType::Render,
                        )
                    })?;
            if current_votes == 0 {
                votes_equal_current_zero_votes = true;
            } else {
                votes.push(ScoreSelector {
                    score: ftml::data::ScoreValue::Integer(current_votes),
                    comparison: ComparisonOperation::Equal,
                });
            }
        }
        let current_page_full_slug = Self::page_info_full_slug(page_info);
        let link_to_references = link_to
            .iter()
            .filter_map(|slug| {
                let slug = if slug.as_ref() == "." {
                    current_page_identity?;
                    current_page_full_slug.as_str()
                } else {
                    slug.as_ref()
                };
                Some(Reference::Slug(Cow::Borrowed(slug)))
            })
            .collect::<Vec<_>>();
        let link_to_references = if link_to_references.is_empty() {
            Vec::new()
        } else {
            let target_pages =
                PageService::get_pages(ctx, current_site_id, &link_to_references).await?;
            if target_pages.is_empty()
                && let Some(target) = link_to.iter().find(|slug| slug.as_ref() != ".")
            {
                let html = format!(
                    r#"<div class="error-block">Linked page {} does not exist</div>"#,
                    escape_html_text(target),
                );
                if !expansion_budget.try_consume_generated_output_bytes(html.len()) {
                    return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                        "missing link target error exceeds generated-output budget",
                    ));
                }
                let output = compat_html.push_block_html(html);
                return Ok(ListPagesBlockRenderResult::Expanded(Box::new(
                    ListPagesRenderedBlock {
                        expansion: IncludeExpansion {
                            wikitext: output,
                            included_pages: Vec::new(),
                            expanded_include_count: 0,
                        },
                        pending_delayed: None,
                        runtime_css_insertions: Vec::new(),
                    },
                )));
            }
            let mut viewable_target_ids = Vec::new();
            for target in target_pages {
                let can_view = PermissionService::check_user_can_view_page(
                    ctx,
                    viewer_user_id,
                    &target,
                )
                .await?;
                if can_view {
                    viewable_target_ids.push(Reference::Id(target.page_id));
                }
            }
            viewable_target_ids
        };
        let link_to_has_no_viewable_targets =
            link_to.iter().any(|slug| slug.as_ref() != ".")
                && link_to_references.is_empty();
        let static_parent_references = static_parent_fullname
            .as_ref()
            .map(|parent| [Reference::Slug(Cow::Borrowed(parent.as_ref()))]);
        let page_parent = static_parent_references.as_ref().map_or_else(
            || {
                if current_page_identity.is_none()
                    && matches!(page_parent, PageParentSelector::DifferentParents)
                {
                    PageParentSelector::All
                } else {
                    page_parent
                }
            },
            |parents| PageParentSelector::HasParents(parents.to_vec()),
        );
        let (category_all, include_current_category) = if category_selector_present {
            (category_all, include_current_category)
        } else {
            (false, true)
        };
        let categories = if include_current_category && !category_all {
            Self::categories_with_current_page_category(categories, page_info)
        } else {
            categories
        };
        // The current-page-only shortcut below bypasses the page query, so
        // it must apply the category selector itself: with an explicit
        // category that does not contain the current page's category,
        // range="." yields no row even though the current page exists.
        let current_page_matches_category_selector =
            Self::current_page_matches_category_selector(
                category_all,
                &categories,
                &excluded_categories,
                page_info,
            );
        let zero_page_size = count_pages_per_page == Some(0);
        let per_page = count_pages_per_page
            .unwrap_or(DEFAULT_LISTPAGES_PER_PAGE)
            .clamp(1, MAX_LISTPAGES_RENDER_LIMIT);
        let url_page = url.page_for_prefix(url_attr_prefix.as_deref());
        let offset = if let Some(raw_offset) = offset_beyond_render_window {
            if url_page.unwrap_or(1) > 1 {
                (raw_offset % per_page) as u32
            } else {
                u32::MAX
            }
        } else {
            offset
        };
        let query_limit = list_pages_row_scan_target(
            if relative_range.is_some() {
                None
            } else {
                limit
            },
            offset,
            exclude_current_page,
        );
        let wants_content = template.uses_content();
        let wants_summary = template.uses_first_paragraph();
        let wants_first_paragraph = wants_summary;
        let wants_full_default_summary = template.is_default_template()
            && !(template.default_summary_first_paragraph() && page_info.page.is_empty());
        // The selection and body context for the %%content%% geometry
        // rules (live probe rounds 1-11): which occurrences render as
        // blocks is decided per occurrence by the geometry helper, and
        // the block sections are rendered once per row below.
        let (body_has_section_variable, body_has_non_content_variable) =
            list_pages_content_body_traits(template.body());
        let content_geometry = ListPagesContentGeometry {
            fullname_selection: fullname_selector_present,
            exact_selection: slug.is_some(),
            category_selector_present,
            body_has_section_variable,
            body_has_non_content_variable,
        };
        let content_block_sections =
            list_pages_content_block_sections(template.body(), content_geometry);
        let wants_preview = template.uses_preview();
        let wants_size = template.uses_size();
        let wants_first_image = list_pages_body_uses_first_image(template.body());
        let included_categories = if category_all {
            IncludedCategories::All
        } else {
            IncludedCategories::List(&categories)
        };

        let wants_created_by = template.uses_created_by();
        let wants_created_by_unix = template.uses_created_by_unix();
        let wants_created_at = template.uses_created_at();
        let wants_updated_by = template.uses_updated_by();
        let wants_updated_at = template.uses_updated_at();
        let wants_rating_votes = template.uses_rating_votes();
        let wants_site_domain = template.uses_site_domain();
        let wants_parent_metadata = template.uses_parent_metadata();
        let wants_revisions = template.uses_revisions();
        let orders_by_revisions = matches!(
            order.as_ref().map(|order| &order.property),
            Some(OrderProperty::Revisions)
        );
        let needs_revision_count = wants_revisions || orders_by_revisions;
        let wants_children = template.uses_children();
        let resolved_authors = Self::resolve_list_pages_authors_cached(
            ctx,
            current_site_id,
            current_page_id,
            &authors,
            author_filter_present,
            exclude_current_page_author,
            author_resolution_cache,
        )
        .await?;
        let mut resolved_cross_site_ids: Vec<i64> = Vec::new();
        if !sites.is_empty() {
            const MAX_CROSS_SITE_TARGETS: usize = 16;
            for site_slug in sites.iter().take(MAX_CROSS_SITE_TARGETS) {
                let target_id = if site_slug.as_ref() == "." {
                    Some(current_site_id)
                } else {
                    SiteService::get(
                        ctx,
                        Reference::Slug(Cow::Borrowed(site_slug.as_ref())),
                    )
                    .await
                    .ok()
                    .map(|site| site.site_id)
                };
                if let Some(site_id) = target_id
                    && !resolved_cross_site_ids.contains(&site_id)
                {
                    resolved_cross_site_ids.push(site_id);
                }
            }
        }
        let cross_site_empty = !sites.is_empty() && resolved_cross_site_ids.is_empty();
        let single_queried_site_id = if resolved_cross_site_ids.len() == 1 {
            Some(resolved_cross_site_ids[0])
        } else {
            None
        };
        let multi_site_ids = if resolved_cross_site_ids.len() > 1 {
            Some(resolved_cross_site_ids)
        } else {
            None
        };
        let mut query_fields = template.fields();
        query_fields.tags = true;
        query_fields.slug |= wants_first_image;
        query_fields.revision_count |= needs_revision_count;
        let query = PageQuery {
            current_page_id,
            current_site_id,
            queried_site_id: single_queried_site_id,
            page_type,
            categories: CategoriesSelector {
                included_categories,
                excluded_categories: &excluded_categories,
            },
            tags: TagCondition {
                any_present: &any_tags,
                all_present: &all_tags,
                none_present: &no_tags,
                untagged,
            },
            page_parent,
            contains_outgoing_links: &link_to_references,
            creation_date,
            update_date,
            author: resolved_authors.as_selector(),
            score: &score,
            votes: &votes,
            offset: 0,
            name: name_pattern,
            slug,
            slugs: &[],
            data_form_fields: &data_form_fields,
            order: order.clone(),
            candidate_limit: if data_form_fields.is_empty()
                && !matches!(
                    order.as_ref().map(|order| &order.property),
                    Some(OrderProperty::Score | OrderProperty::DataFormFieldName { .. })
                ) {
                None
            } else {
                Some(u64::from(MAX_LISTPAGES_RENDER_SCAN_ROWS))
            },
            pagination: PaginationSelector {
                limit: Some(MAX_LISTPAGES_RENDER_LIMIT),
                per_page: PaginationSelector::default().per_page,
                reversed: false,
            },
            fields: query_fields,
        };
        let query_target =
            if wants_content && !render_page_query_uses_single_scan(order.clone()) {
                list_pages_content_query_target(
                    query_limit,
                    per_page,
                    expansion_budget.remaining_content_rows(),
                    offset,
                    exclude_current_page,
                    true,
                )
            } else {
                query_limit
            };
        let scan_target = list_pages_scan_target(query_target);
        let listing_cache_key = format!(
            "{viewer_user_id:?}|{query_target}|{}",
            list_pages_canonical_query_debug(&query)
        );
        let scan_cache_key = if template.uses_only_total()
            && relative_range.is_none()
            && !exclude_current_page
        {
            list_pages_total_only_scan_cache_key(viewer_user_id, &query, scan_target)
        } else {
            list_pages_scan_cache_key(viewer_user_id, &query, scan_target)
        };
        let total_match_key = list_pages_total_match_key(
            viewer_user_id,
            &query,
            exact_visible_tags,
            &current_visible_tags,
            relative_range,
            current_page_id,
            exclude_current_page,
        );
        if lp_prof {
            eprintln!(
                "WJ_LP_PROF pre_query_us={}",
                lp_prof_total.elapsed().as_micros()
            );
        }
        let mut list_pages_metadata = None;
        let missing_current_page_for_selector = current_page_identity.is_none()
            && (current_page_only
                || exclude_current_page_author
                || score_equals_current_page
                || votes_equals_current_page);
        let current_page_excluded_by_author =
            current_page_only && exclude_current_page_author;
        let rows_are_complete_without_query = zero_page_size
            || current_page_date_missing
            || votes_equal_current_zero_votes
            || missing_current_page_for_selector
            || current_page_excluded_by_author
            || (same_visible_tags && current_visible_tags.is_empty())
            || current_page_only
            || prefetched_pages.is_some()
            || link_to_has_no_viewable_targets;
        let scan_target_usize = scan_target.min(usize::MAX as u64) as usize;
        let mut row_scan_exhausted = false;
        let pages = if zero_page_size
            || current_page_date_missing
            || votes_equal_current_zero_votes
            || missing_current_page_for_selector
            || current_page_excluded_by_author
            || (same_visible_tags && current_visible_tags.is_empty())
            || link_to_has_no_viewable_targets
            || cross_site_empty
        {
            FoundPages { pages: Vec::new() }
        } else if let Some(ref target_site_ids) = multi_site_ids {
            let mut merged_rows = Vec::new();
            for &target_site_id in target_site_ids {
                let mut site_query = query.clone();
                site_query.queried_site_id = Some(target_site_id);
                let found = RenderRuntime::for_viewer(ctx, viewer_user_id)
                    .find_viewable_list_pages_rows(
                        site_query,
                        scan_target_usize,
                        permission_cache,
                        Some(score_filter_cache),
                    )
                    .await?;
                merged_rows.extend(found.pages.pages);
            }
            row_scan_exhausted = merged_rows.len() < scan_target_usize;
            crate::services::page_query::merge_cross_site_found_pages(
                merged_rows,
                order.as_ref(),
                scan_target_usize,
            )
        } else if current_page_only
            && should_render_current_page_list_pages_row(current_page_only, limit, offset)
        {
            let pages = Self::current_page_list_pages_row(
                ctx,
                current_site_id,
                current_page_id,
                page_info,
                &query.fields,
            )
            .await?;
            if current_page_matches_category_selector
                && (data_form_fields.is_empty()
                    || Self::current_page_matches_data_form_fields(
                        ctx,
                        current_site_id,
                        current_page_id,
                        &data_form_fields,
                    )
                    .await?)
            {
                pages
            } else {
                FoundPages { pages: Vec::new() }
            }
        } else if current_page_only {
            FoundPages { pages: Vec::new() }
        } else if let Some(pages) = prefetched_pages.take() {
            pages
        } else if let Some(cached) = listing_cache.rows(&scan_cache_key) {
            list_pages_metadata = Some((
                cached.metadata.clone(),
                cached.view_permission_filtering_applied,
            ));
            row_scan_exhausted = cached.scan_exhausted;
            cached.pages
        } else {
            let found = RenderRuntime::for_viewer(ctx, viewer_user_id)
                .find_viewable_list_pages_rows(
                    query.clone(),
                    scan_target_usize,
                    permission_cache,
                    Some(score_filter_cache),
                )
                .await?;
            if page_query_cap_requires_original_module(&found.metadata) {
                return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                    "page-query scan cap exceeded",
                ));
            }
            row_scan_exhausted =
                found.scan_complete && found.pages.pages.len() < scan_target_usize;
            list_pages_metadata = Some((
                found.metadata.clone(),
                found.view_permission_filtering_applied,
            ));
            listing_cache.cache_rows(
                scan_cache_key.clone(),
                CachedListPagesRows {
                    pages: found.pages.clone(),
                    metadata: found.metadata.clone(),
                    view_permission_filtering_applied: found
                        .view_permission_filtering_applied,
                    scan_exhausted: row_scan_exhausted,
                },
            );
            found.pages
        };
        if lp_prof {
            eprintln!(
                "WJ_LP_PROF through_query_us={}",
                lp_prof_total.elapsed().as_micros()
            );
        }
        if let Some((metadata, view_permission_filtering_applied)) = list_pages_metadata {
            let diagnostics =
                list_pages_render_diagnostics(ListPagesRenderDiagnosticsInput {
                    metadata,
                    view_permission_filtering_applied,
                    post_query_exclusion_applied: exclude_current_page,
                    post_query_offset_applied: offset > 0,
                    requested_limit: per_page,
                    query_limit,
                });
            debug!("ListPages render diagnostics: {diagnostics:?}");
        }
        let all_matched_pages = select_list_pages_matched_rows(
            pages.pages,
            exact_visible_tags,
            &current_visible_tags,
            relative_range,
            current_page_id,
            exclude_current_page,
        );
        let total_matched = all_matched_pages.len();
        let exact_total_from_scan = if template.uses_total()
            && !rows_are_complete_without_query
        {
            if row_scan_exhausted {
                Some(total_matched)
            } else if let Some(total) = listing_cache.exact_total(&total_match_key) {
                Some(total)
            } else {
                let total = {
                    let total_query = list_pages_total_query(&query, exact_visible_tags);
                    let target_count = MAX_LISTPAGES_RENDER_SCAN_ROWS as usize;
                    let found = if relative_range.is_none() {
                        RenderRuntime::for_viewer(ctx, viewer_user_id)
                            .find_viewable_count_pages_rows_unordered(
                                total_query,
                                target_count,
                                permission_cache,
                            )
                            .await?
                    } else {
                        RenderRuntime::for_viewer(ctx, viewer_user_id)
                            .find_viewable_count_pages_rows(
                                total_query,
                                target_count,
                                permission_cache,
                            )
                            .await?
                    };
                    if page_query_cap_requires_original_module(&found.metadata)
                        || !found.sample.is_complete()
                    {
                        return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                            "exact total scan incomplete",
                        ));
                    }
                    select_list_pages_matched_rows(
                        found.sample.into_pages().pages,
                        exact_visible_tags,
                        &current_visible_tags,
                        relative_range,
                        current_page_id,
                        exclude_current_page,
                    )
                    .len()
                };
                listing_cache.cache_exact_total(total_match_key.clone(), total);
                Some(total)
            }
        } else {
            None
        };
        let offset = if u64::from(offset) > 1_000 && (offset as usize) > total_matched {
            if url_page.unwrap_or(1) > 1 {
                offset % (per_page as u32)
            } else {
                u32::MAX
            }
        } else {
            offset
        };
        let selected_pages = list_pages_slice_rows(all_matched_pages, offset, limit);
        let total_selected = selected_pages.len();
        let page_count = (total_selected as u64).div_ceil(per_page).max(1);
        let page = u64::from(url_page.unwrap_or(1)).clamp(1, page_count);
        let url_page_skip = usize::try_from((page - 1) * per_page).unwrap_or(usize::MAX);
        let mut pages = selected_pages
            .into_iter()
            .skip(url_page_skip)
            .take(per_page as usize)
            .collect::<Vec<_>>();
        if reverse {
            pages.reverse();
        }
        let exact_total = exact_total_from_scan
            .or_else(|| rows_are_complete_without_query.then_some(total_matched));
        if template.uses_total() && exact_total.is_none() {
            return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                "exact total unavailable",
            ));
        }
        let rendered_rows = pages.len();
        let total = exact_total.unwrap_or(rendered_rows);
        let body = template.body();
        let first_images = if wants_first_image && separate {
            load_list_pages_first_images(ctx, &pages).await?
        } else {
            BTreeMap::new()
        };
        if wants_content && !expansion_budget.can_expand_content_rows(rendered_rows) {
            return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                "selected content rows exceed remaining budget",
            ));
        }
        if wants_content
            && rendered_rows > 0
            && !expansion_budget.try_start_content_module()
        {
            return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                "content-module budget exhausted",
            ));
        }
        let wants_data_form_values = template.uses_data_form();
        if wants_content || wants_data_form_values {
            let mut missing_by_site = BTreeMap::<i64, Vec<i64>>::new();
            for page in &pages {
                let cache_key = (page.site_id, page.page_id);
                if !content_cache.wikitext.contains_key(&cache_key) {
                    missing_by_site
                        .entry(page.site_id)
                        .or_default()
                        .push(page.page_id);
                }
            }
            for (site_id, page_ids) in missing_by_site {
                let loaded = PageRevisionService::get_wikitext_optional_batch(
                    ctx, site_id, &page_ids,
                )
                .await?;
                content_cache.wikitext.extend(
                    loaded
                        .into_iter()
                        .map(|(page_id, wikitext)| ((site_id, page_id), wikitext)),
                );
            }
        }
        let category_ids = pages
            .iter()
            .filter_map(|page| page.page_category_id)
            .collect::<BTreeSet<_>>();
        let category_cache_key = format!("{listing_cache_key}|{category_ids:?}");
        let categories =
            if let Some(categories) = listing_cache.categories(&category_cache_key) {
                categories
            } else if category_ids.is_empty() {
                Vec::new()
            } else {
                let categories = PageCategory::find()
                    .filter(page_category::Column::CategoryId.is_in(category_ids))
                    .all(ctx.transaction())
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to load ListPages page categories",
                            ErrorType::Render,
                        )
                    })?;
                listing_cache.cache_categories(category_cache_key, categories.clone());
                categories
            };
        let category_slugs = categories
            .iter()
            .map(|category| (category.category_id, category.slug.clone()))
            .collect::<BTreeMap<_, _>>();
        if wants_preview {
            let page_template_keys = pages
                .iter()
                .map(|page| {
                    (
                        page.page_id,
                        (
                            page.site_id,
                            page.page_category_id
                                .and_then(|category_id| category_slugs.get(&category_id))
                                .cloned(),
                        ),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            let mut template_unsafe = BTreeMap::new();
            for (site_id, category) in page_template_keys.values() {
                let key = (*site_id, category.clone());
                if template_unsafe.contains_key(&key) {
                    continue;
                }
                let template = BlueprintPageService::get_page_template(
                    ctx,
                    key.0,
                    key.1.as_deref(),
                    "",
                )
                .await?;
                let template_is_unsafe = template.is_some_and(|wikitext| {
                    wikitext_may_compose_visibility_sensitive_module(&wikitext)
                });
                template_unsafe.insert(key, template_is_unsafe);
            }
            let mut rerenders_left = MAX_VIEWER_SAFE_PREVIEW_RERENDERS
                .saturating_sub(content_cache.viewer_safe_preview_renders);
            let mut missing_by_site = BTreeMap::<i64, Vec<i64>>::new();
            for page in &pages {
                let cache_key = (page.site_id, page.page_id);
                if !content_cache.compiled_body_html.contains_key(&cache_key) {
                    missing_by_site
                        .entry(page.site_id)
                        .or_default()
                        .push(page.page_id);
                }
            }
            for (site_id, page_ids) in missing_by_site {
                let loaded = PageRevisionService::get_compiled_body_html_with_wikitext_optional_batch(
                    ctx, site_id, &page_ids,
                )
                .await?;
                for (page_id, (compiled_html, wikitext)) in loaded {
                    let template_key = page_template_keys.get(&page_id);
                    let composition_unsafe = wikitext
                        .as_deref()
                        .is_some_and(wikitext_may_compose_visibility_sensitive_module)
                        || template_key
                            .and_then(|key| template_unsafe.get(key))
                            .copied()
                            .unwrap_or(false);
                    let safe_html = match (compiled_html, composition_unsafe) {
                        (Some(stored_body), true) if rerenders_left > 0 => {
                            rerenders_left -= 1;
                            content_cache.viewer_safe_preview_renders += 1;
                            let page_revision =
                                PageRevisionService::get_latest(ctx, site_id, page_id)
                                    .await?;
                            Some(
                                viewer_safe_compiled_body_with_budget(
                                    ctx,
                                    site_id,
                                    page_id,
                                    &page_revision,
                                    wikitext.as_deref(),
                                    viewer_user_id,
                                    stored_body,
                                    Some(render_cost_budget.clone()),
                                )
                                .await?,
                            )
                        }
                        (Some(_), true) => {
                            Some(VIEWER_SAFE_TIMEOUT_FALLBACK_HTML.to_owned())
                        }
                        (compiled_html, _) => compiled_html,
                    };
                    content_cache
                        .compiled_body_html
                        .insert((site_id, page_id), safe_html);
                }
            }
        }
        if wants_size {
            let mut missing_by_site = BTreeMap::<i64, Vec<i64>>::new();
            for page in &pages {
                let cache_key = (page.site_id, page.page_id);
                if !content_cache.wikitext_scalar_count.contains_key(&cache_key) {
                    missing_by_site
                        .entry(page.site_id)
                        .or_default()
                        .push(page.page_id);
                }
            }
            for (site_id, page_ids) in missing_by_site {
                let loaded =
                    PageRevisionService::get_wikitext_scalar_count_optional_batch(
                        ctx, site_id, &page_ids,
                    )
                    .await?;
                content_cache.wikitext_scalar_count.extend(
                    loaded.into_iter().map(|(page_id, scalar_count)| {
                        ((site_id, page_id), scalar_count)
                    }),
                );
            }
            if pages.iter().any(|page| {
                content_cache
                    .wikitext_scalar_count
                    .get(&(page.site_id, page.page_id))
                    .copied()
                    .flatten()
                    .is_none()
            }) {
                return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                    "selected page source size unavailable",
                ));
            }
        }
        let data_form_definitions = if wants_data_form_values {
            load_list_pages_data_form_definitions(ctx, &categories).await?
        } else {
            BTreeMap::new()
        };
        let use_listing_display_cache = prefetched_displays.is_none();
        let mut cached_batch = if use_listing_display_cache {
            listing_cache
                .displays(&listing_cache_key)
                .unwrap_or_default()
        } else {
            ListPagesBatchDisplays::default()
        };
        if use_listing_display_cache
            && (wants_created_by || wants_updated_by)
            && cached_batch.user_displays.is_empty()
        {
            cached_batch.user_displays =
                Self::load_wikidot_user_displays(ctx, &pages).await?;
        }
        let user_displays = prefetched_displays
            .map(|displays| displays.user_displays.clone())
            .unwrap_or_else(|| cached_batch.user_displays.clone());
        if let ResolvedListPagesAuthors::NotAny {
            user_ids,
            wikidot_snapshot_names,
        } = &resolved_authors
            && user_ids.is_empty()
            && wikidot_snapshot_names.is_empty()
            && current_page_identity.is_some()
        {
            return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                "excluded current-page author cannot be resolved",
            ));
        }
        if wants_site_domain && page_info.site.is_empty() {
            return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                "site domain unavailable",
            ));
        }
        let wants_comments = template.uses_comments();
        let wants_commented_by = template.uses_commented_by();
        let wants_commented_at = template.uses_commented_at();
        let wants_snapshot_displays = wants_created_by
            || template.uses_title()
            || wants_updated_by
            || wants_created_at
            || wants_updated_at
            || wants_comments
            || wants_commented_by
            || wants_commented_at
            || wants_rating_votes
            || wants_parent_metadata;
        if use_listing_display_cache
            && wants_snapshot_displays
            && cached_batch.snapshot_displays.is_empty()
        {
            cached_batch.snapshot_displays =
                Self::load_list_pages_snapshot_displays(ctx, &pages).await?;
        }
        let snapshot_displays = prefetched_displays
            .map(|displays| displays.snapshot_displays.clone())
            .unwrap_or_else(|| cached_batch.snapshot_displays.clone());
        let wants_rating = template.uses_rating();
        let wants_rating_percent = template.uses_rating_percent();
        let wants_runtime_displays = wants_comments
            || wants_commented_by
            || wants_commented_at
            || wants_rating
            || wants_rating_percent
            || wants_rating_votes;
        if use_listing_display_cache
            && wants_runtime_displays
            && cached_batch.runtime_displays.is_empty()
        {
            cached_batch.runtime_displays =
                Self::load_list_pages_runtime_displays(ctx, &pages).await?;
        }
        if use_listing_display_cache {
            listing_cache.cache_displays(listing_cache_key.clone(), cached_batch.clone());
        }
        let runtime_displays = prefetched_displays
            .map(|displays| displays.runtime_displays.clone())
            .unwrap_or_else(|| cached_batch.runtime_displays.clone());
        if wants_created_by_unix
            && pages.iter().any(|page| {
                list_pages_created_by_slug(page, &user_displays, &snapshot_displays)
                    .is_none()
            })
        {
            return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                "imported creating author's Unix name unavailable",
            ));
        }
        let child_counts = if wants_children {
            match load_list_pages_child_counts(ctx, viewer_user_id, &pages).await? {
                Some(counts) => counts,
                None => {
                    return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                        "child permission scan exceeded its safety bound",
                    ));
                }
            }
        } else {
            BTreeMap::new()
        };
        if needs_revision_count && pages.iter().any(|page| page.revision_count.is_none())
        {
            return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                "revision count unavailable",
            ));
        }
        let relational_parent_displays = if wants_parent_metadata {
            load_list_pages_parent_displays(ctx, viewer_user_id, &pages).await?
        } else {
            BTreeMap::new()
        };
        let separate_zero_row_once_only_lines = pages.is_empty()
            && !separate
            && prepend_line.as_deref().is_some_and(|line| !line.is_empty())
            && append_line.as_deref().is_some_and(|line| !line.is_empty());
        let separate_zero_row_sections = pages.is_empty()
            && !separate
            && template
                .head_section()
                .is_some_and(|section| !section.is_empty())
            && template
                .foot_section()
                .is_some_and(|section| !section.is_empty());
        let site_title = if template.uses_site_title() {
            Some(
                SiteService::get(ctx, Reference::Id(current_site_id))
                    .await?
                    .name,
            )
        } else {
            None
        };
        let mut pager = String::new();
        push_list_pages_pager(ListPagesPagerArgs {
            output: &mut pager,
            page_info,
            route: pager_route,
            url,
            url_attr_prefix: url_attr_prefix.as_deref(),
            offset: u32::try_from(url_page_skip).unwrap_or(u32::MAX),
            per_page,
            total_selected,
        });
        let seal_zero_row_wrapper = wrapper
            && pages.is_empty()
            && pager.is_empty()
            && feed_info.is_none()
            && [
                prepend_line.as_deref(),
                template.head_section(),
                template.foot_section(),
                append_line.as_deref(),
            ]
            .into_iter()
            .flatten()
            .all(|source| !has_include_opening_candidate(source));
        let mut output = String::new();
        let mut box_open_marker: Option<String> = None;
        if wrapper && !seal_zero_row_wrapper {
            let opening =
                list_pages_runtime_container_open(compat_html, "list-pages-box");
            if !push_list_pages_generated_output_with_cost(
                &mut output,
                &format!("{opening}\n\n"),
                "[[div class=\"list-pages-box\"]]\n".len(),
                expansion_budget,
            ) {
                return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                    "wrapper opening exceeds generated-output budget",
                ));
            }
            box_open_marker = Some(opening);
        }
        let mut ajax_eligible =
            list_pages_fragment_supports_ajax_pagination(template.body())
                && template
                    .head_section()
                    .is_none_or(list_pages_fragment_supports_ajax_pagination)
                && template
                    .foot_section()
                    .is_none_or(list_pages_fragment_supports_ajax_pagination)
                && prepend_line
                    .as_deref()
                    .is_none_or(list_pages_fragment_supports_ajax_pagination)
                && append_line
                    .as_deref()
                    .is_none_or(list_pages_fragment_supports_ajax_pagination);
        let mut included_pages = Vec::new();
        let mut runtime_css_insertions = Vec::new();
        let mut delayed_occurrences = Vec::new();
        let mut delayed_runtime_text_ranges = Vec::new();
        let mut delayed_html_fragments = Vec::new();
        if !separate
            && let Some(prepend_line) = prepend_line
            && (!push_list_pages_generated_output(
                &mut output,
                &prepend_line,
                expansion_budget,
            ) || !push_list_pages_generated_output(
                &mut output,
                "\n",
                expansion_budget,
            ))
        {
            return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                "prepend line exceeds generated-output budget",
            ));
        }
        if !separate
            && let Some(head) = template.head_section()
            && (!push_list_pages_generated_output(&mut output, head, expansion_budget)
                || !push_list_pages_generated_output(
                    &mut output,
                    template.head_row_separator(),
                    expansion_budget,
                ))
        {
            return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                "head section exceeds generated-output budget",
            ));
        }
        let render_generated_html =
            template.output_shape() == ListPagesOutputShape::TableRows;
        let unknown_link_target_slugs = list_pages_unknown_link_target_slugs(body);
        let numbered_link_titles = if body
            .lines()
            .any(|line| native_numbered_list_content(line).is_some())
            || wants_data_form_values
            || !unknown_link_target_slugs.is_empty()
        {
            let mut fallback_source = body.to_owned();
            for slug in &unknown_link_target_slugs {
                fallback_source.push_str("\n[[[");
                fallback_source.push_str(slug);
                fallback_source.push_str("|runtime target]]]");
            }
            if wants_data_form_values {
                for page in &pages {
                    if let Some(wikitext) = content_cache
                        .wikitext
                        .get(&(page.site_id, page.page_id))
                        .and_then(Option::as_deref)
                    {
                        fallback_source.push('\n');
                        fallback_source.push_str(wikitext);
                    }
                }
            }
            Some(
                RenderService::load_wikidot_compat_fallback_link_titles(
                    ctx,
                    current_site_id,
                    page_info.site.as_ref(),
                    &fallback_source,
                    viewer_user_id,
                )
                .await?,
            )
        } else {
            None
        };
        if lp_prof {
            eprintln!(
                "WJ_LP_PROF pre_rows_us={}",
                lp_prof_total.elapsed().as_micros()
            );
        }
        for (index, page) in pages.iter().enumerate() {
            let cache_key = (page.site_id, page.page_id);
            let page_wikitext = if wants_content || wants_data_form_values {
                content_cache
                    .wikitext
                    .get(&cache_key)
                    .cloned()
                    .unwrap_or_default()
            } else {
                None
            };
            let data_form_values = if wants_data_form_values {
                page_wikitext
                    .as_deref()
                    .map(parse_static_wikidot_data_form_values)
                    .unwrap_or_default()
            } else {
                BTreeMap::new()
            };
            if wants_content && page_wikitext.is_some() && page.site_id != current_site_id
            {
                return Err(Error::new(
                    format!(
                        "ListPages content row page ID {} belongs to site ID {}, not current site ID {}",
                        page.page_id, page.site_id, current_site_id,
                    ),
                    ErrorType::Render,
                )
                .into());
            }
            let selected_page_info = page_wikitext.as_deref().map(|_| {
                list_pages_selected_page_info(
                    page,
                    &category_slugs,
                    page_info,
                    wants_full_default_summary && page_preview,
                )
            });
            let (
                rendered_page_summary,
                rendered_page_first_paragraph,
                mut rendered_page_styles,
                summary_nested_list_pages_suppressed,
                first_paragraph_nested_list_pages_suppressed,
            ) = if wants_first_paragraph {
                match page_wikitext.as_deref() {
                    Some(wikitext) => {
                        let selected_page_info = selected_page_info
                            .as_ref()
                            .expect("selected page info is built for loaded wikitext");
                        let max_include_expansions = include_budget.remaining;
                        let derivation_key = ListPagesSummaryDerivationKey {
                            site_id: page.site_id,
                            page_id: page.page_id,
                            slug: page.slug.clone().unwrap_or_default(),
                            title: page.title.clone(),
                            alt_title: page.alt_title.clone(),
                            category_slug: page
                                .page_category_id
                                .and_then(|category_id| category_slugs.get(&category_id))
                                .cloned(),
                            score_bits: page.score.unwrap_or(0.0).to_bits(),
                            tags: page.tags.clone().unwrap_or_default(),
                            full_default_summary: wants_full_default_summary,
                            default_summary_first_paragraph: template
                                .default_summary_first_paragraph(),
                            default_template: template.is_default_template(),
                            summary_value: template.uses_summary_value(),
                            first_paragraph_value: template.uses_first_paragraph_value(),
                            page_preview,
                            remaining_include_expansions: max_include_expansions,
                            trusted_corpus_render: include_budget.trusted_corpus_render,
                        };
                        if let Some(derivation) =
                            content_cache.summary_derivations.get(&derivation_key)
                        {
                            let derivation = derivation.clone();
                            for operation in &derivation.cost_charges {
                                render_cost_budget.charge(1, operation).map_err(
                                    |error| {
                                        Error::new(error.to_string(), ErrorType::Render)
                                    },
                                )?;
                            }
                            render_cost_budget
                                .charge_expanded_bytes(
                                    derivation.expanded_byte_charge,
                                    "cached selected-content render",
                                )
                                .map_err(|error| {
                                    Error::new(error.to_string(), ErrorType::Render)
                                })?;
                            include_budget.consume(derivation.expanded_include_count);
                            included_pages
                                .extend(derivation.included_pages.iter().cloned());
                            (
                                derivation.summary,
                                derivation.first_paragraph,
                                derivation.styles,
                                false,
                                false,
                            )
                        } else {
                            let mut rendered_page_styles = Vec::new();
                            let mut cost_charges: Vec<&'static str> = Vec::new();
                            let mut expanded_include_count = 0usize;
                            let mut expanded_byte_charge = 0usize;
                            let mut derivation_included_pages = Vec::new();
                            let mut summary_nested_list_pages_suppressed = false;
                            let mut first_paragraph_nested_list_pages_suppressed = false;
                            // No full-content render runs for %%content%%:
                            // live Wikidot substitutes the listed page's raw
                            // wikitext (LISTPAGES-DEEP D7, #3774), so a render
                            // of the content could only consume the caller's
                            // include budget and register backlinks for
                            // includes that never execute, and could fail the
                            // whole render once that phantom consumption
                            // exhausts the budget. The summary fallback reads
                            // the raw section text instead, exactly as the
                            // delayed substitution path already does.
                            let summary_source = wants_summary.then(|| {
                                let summary = wikidot_content_section(wikitext, Some(1));
                                if wants_full_default_summary
                                    && template.default_summary_first_paragraph()
                                {
                                    // Live Wikidot's default template
                                    // summarizes a row by its first
                                    // paragraph only, not the complete
                                    // first content section (sandbox probes
                                    // `muse-probe-lpfail-dt-index` and
                                    // `muse-probe-lpfail-dt2-index`). An
                                    // explicit empty [[body]] section keeps
                                    // the complete first content section.
                                    list_pages_first_paragraph(&summary).to_owned()
                                } else {
                                    Self::suppress_rate_modules_in_list_pages_content(
                                        summary, settings,
                                    )
                                }
                            });
                            let first_paragraph = summary_source
                                .as_deref()
                                .map(|summary| {
                                    list_pages_first_paragraph(
                                        summary.trim_start_matches(['\r', '\n']),
                                    )
                                })
                                .unwrap_or_default();
                            let derivation_gates_apply = !template.is_default_template();
                            let skip_summary_render = derivation_gates_apply
                                && !template.uses_summary_value()
                                && summary_source.as_deref().is_some_and(|summary| {
                                    !list_pages_source_has_module_opening(summary)
                                });
                            let skip_first_paragraph_render = derivation_gates_apply
                                && !template.uses_first_paragraph_value()
                                && !list_pages_source_has_module_opening(first_paragraph)
                                && summary_source.as_deref() != Some(first_paragraph);
                            let rendered_summary = if skip_summary_render {
                                render_cost_budget
                                    .charge(1, "selected-content render")
                                    .map_err(|error| {
                                    Error::new(error.to_string(), ErrorType::Render)
                                })?;
                                cost_charges.push("selected-content render");
                                None
                            } else if let Some(summary) = summary_source.as_deref() {
                                let mut rendered = if wants_full_default_summary {
                                    render_list_pages_default_summary_source(
                                        ListPagesSelectedContentArgs {
                                            ctx,
                                            wikitext: summary,
                                            page_info: if page_preview {
                                                page_info
                                            } else {
                                                selected_page_info
                                            },
                                            settings,
                                            current_site_id,
                                            current_category_id: 0,
                                            current_page_id: page.page_id,
                                            viewer_user_id,
                                            max_include_expansions: include_budget
                                                .remaining,
                                            trusted_corpus_render: include_budget
                                                .trusted_corpus_render,
                                            render_cost_budget: render_cost_budget
                                                .clone(),
                                            expanded_include_cache:
                                                expanded_include_cache.clone(),
                                            url,
                                        },
                                        page_preview,
                                    )
                                    .await?
                                } else {
                                    render_list_pages_selected_content_source(
                                        ListPagesSelectedContentArgs {
                                            ctx,
                                            wikitext: summary,
                                            page_info: selected_page_info,
                                            settings,
                                            current_site_id,
                                            current_category_id: page
                                                .page_category_id
                                                .unwrap_or(0),
                                            current_page_id: page.page_id,
                                            viewer_user_id,
                                            max_include_expansions,
                                            trusted_corpus_render: include_budget
                                                .trusted_corpus_render,
                                            render_cost_budget: render_cost_budget
                                                .clone(),
                                            expanded_include_cache:
                                                expanded_include_cache.clone(),
                                            url,
                                        },
                                    )
                                    .await?
                                };
                                summary_nested_list_pages_suppressed =
                                    rendered.nested_list_pages_suppressed;
                                expanded_byte_charge += rendered
                                    .expanded_bytes_charged
                                    .max(rendered.body.len());
                                cost_charges.push(if wants_full_default_summary {
                                    "default-summary render"
                                } else {
                                    "selected-content render"
                                });
                                expanded_include_count += rendered.expanded_include_count;
                                include_budget.consume(rendered.expanded_include_count);
                                derivation_included_pages
                                    .extend(rendered.included_pages.iter().cloned());
                                included_pages.extend(rendered.included_pages);
                                rendered_page_styles.append(&mut rendered.styles);
                                Some(rendered.body)
                            } else {
                                None
                            };
                            let rendered_first_paragraph = if skip_first_paragraph_render
                            {
                                render_cost_budget
                                    .charge(1, "selected-content render")
                                    .map_err(|error| {
                                    Error::new(error.to_string(), ErrorType::Render)
                                })?;
                                cost_charges.push("selected-content render");
                                None
                            } else if !skip_summary_render
                                && summary_source
                                    .as_deref()
                                    .is_some_and(|summary| summary == first_paragraph)
                            {
                                first_paragraph_nested_list_pages_suppressed =
                                    summary_nested_list_pages_suppressed;
                                rendered_summary.clone()
                            } else {
                                let mut rendered =
                                    render_list_pages_selected_content_source(
                                        ListPagesSelectedContentArgs {
                                            ctx,
                                            wikitext: first_paragraph,
                                            page_info: selected_page_info,
                                            settings,
                                            current_site_id,
                                            current_category_id: page
                                                .page_category_id
                                                .unwrap_or(0),
                                            current_page_id: page.page_id,
                                            viewer_user_id,
                                            max_include_expansions,
                                            trusted_corpus_render: include_budget
                                                .trusted_corpus_render,
                                            render_cost_budget: render_cost_budget
                                                .clone(),
                                            expanded_include_cache:
                                                expanded_include_cache.clone(),
                                            url,
                                        },
                                    )
                                    .await?;
                                first_paragraph_nested_list_pages_suppressed =
                                    rendered.nested_list_pages_suppressed;
                                expanded_byte_charge += rendered
                                    .expanded_bytes_charged
                                    .max(rendered.body.len());
                                cost_charges.push("selected-content render");
                                expanded_include_count += rendered.expanded_include_count;
                                include_budget.consume(rendered.expanded_include_count);
                                derivation_included_pages
                                    .extend(rendered.included_pages.iter().cloned());
                                included_pages.extend(rendered.included_pages);
                                rendered_page_styles.append(&mut rendered.styles);
                                Some(rendered.body)
                            };
                            content_cache.summary_derivations.insert(
                                derivation_key,
                                ListPagesSummaryDerivation {
                                    summary: rendered_summary.clone(),
                                    first_paragraph: rendered_first_paragraph.clone(),
                                    styles: rendered_page_styles.clone(),
                                    included_pages: derivation_included_pages,
                                    expanded_include_count,
                                    expanded_byte_charge,
                                    cost_charges,
                                },
                            );
                            (
                                rendered_summary,
                                rendered_first_paragraph,
                                rendered_page_styles,
                                summary_nested_list_pages_suppressed,
                                first_paragraph_nested_list_pages_suppressed,
                            )
                        }
                    }
                    None => (None, None, Vec::new(), false, false),
                }
            } else {
                (None, None, Vec::new(), false, false)
            };
            let mut page_block_content = BTreeMap::new();
            let mut block_content_nested_list_pages_suppressed = false;
            if !content_block_sections.is_empty()
                && let (Some(wikitext), Some(selected_page_info)) =
                    (page_wikitext.as_deref(), selected_page_info.as_ref())
            {
                for section in &content_block_sections {
                    let section_source =
                        wikidot_content_section_by_selector(wikitext, section.as_ref());
                    let current_category_id = page.page_category_id.unwrap_or(0);
                    let max_include_expansions = include_budget.remaining;
                    let section_key = ListPagesContentSectionKey {
                        page_id: page.page_id,
                        page_revision_id: page.page_revision_id,
                        section: section.clone(),
                        section_source_hash: k12_hash(section_source.as_bytes()),
                        selected_page_hash: k12_hash(
                            format!("{selected_page_info:?}").as_bytes(),
                        ),
                        render_inputs_hash: k12_hash(
                            format!(
                                "{current_site_id}|{current_category_id}|{viewer_user_id:?}|{:?}|{settings:?}|{url:?}",
                                include_budget.trusted_corpus_render,
                            )
                            .as_bytes(),
                        ),
                        max_include_expansions,
                    };
                    let (
                        body,
                        mut styles,
                        section_included_pages,
                        expanded_include_count,
                    ) = if let Some(entry) =
                        content_cache.content_sections.get(&section_key)
                    {
                        let entry = entry.clone();
                        for operation in &entry.cost_charges {
                            render_cost_budget.charge(1, operation).map_err(|error| {
                                Error::new(error.to_string(), ErrorType::Render)
                            })?;
                        }
                        render_cost_budget
                            .charge_expanded_bytes(
                                entry.expanded_byte_charge,
                                "cached block-content render",
                            )
                            .map_err(|error| {
                                Error::new(error.to_string(), ErrorType::Render)
                            })?;
                        (
                            entry.body,
                            entry.styles,
                            entry.included_pages,
                            entry.expanded_include_count,
                        )
                    } else {
                        let rendered = render_list_pages_block_content_source(
                            ListPagesSelectedContentArgs {
                                ctx,
                                wikitext: &section_source,
                                page_info: selected_page_info,
                                settings,
                                current_site_id,
                                current_category_id,
                                current_page_id: page.page_id,
                                viewer_user_id,
                                max_include_expansions,
                                trusted_corpus_render: include_budget
                                    .trusted_corpus_render,
                                render_cost_budget: render_cost_budget.clone(),
                                expanded_include_cache: expanded_include_cache.clone(),
                                url,
                            },
                        )
                        .await?;
                        block_content_nested_list_pages_suppressed |=
                            rendered.nested_list_pages_suppressed;
                        content_cache.content_sections.insert(
                            section_key,
                            ListPagesContentSectionEntry {
                                body: rendered.body.clone(),
                                styles: rendered.styles.clone(),
                                included_pages: rendered.included_pages.clone(),
                                expanded_include_count: rendered.expanded_include_count,
                                expanded_byte_charge: rendered
                                    .expanded_bytes_charged
                                    .max(rendered.body.len()),
                                cost_charges: vec!["block-content render"],
                            },
                        );
                        (
                            rendered.body,
                            rendered.styles,
                            rendered.included_pages,
                            rendered.expanded_include_count,
                        )
                    };
                    include_budget.consume(expanded_include_count);
                    included_pages.extend(section_included_pages);
                    rendered_page_styles.append(&mut styles);
                    page_block_content.insert(section.clone(), body);
                }
            }
            let stop_after_row = summary_nested_list_pages_suppressed
                || first_paragraph_nested_list_pages_suppressed
                || block_content_nested_list_pages_suppressed;
            let substitution_context = ListPagesSubstitutionContext {
                authored_limit: limit,
                page_preview,
                site: page_info.site.as_ref(),
                site_title: site_title.as_deref().unwrap_or_default(),
                category: page
                    .page_category_id
                    .and_then(|category_id| category_slugs.get(&category_id))
                    .map(String::as_str)
                    .unwrap_or_default(),
                tag_target: tag_target.as_deref(),
                user_displays: &user_displays,
                snapshot_displays: &snapshot_displays,
                runtime_displays: &runtime_displays,
                page_wikitext: page_wikitext.as_deref(),
                content_geometry,
                page_block_content: Some(&page_block_content),
                page_rendered_content: None,
                page_rendered_summary: rendered_page_summary.as_deref(),
                page_rendered_summary_is_block: wants_full_default_summary,
                default_summary_first_paragraph:
                    template.default_summary_first_paragraph()
                        && page_info.page.is_empty(),
                fallback_link_titles: numbered_link_titles.as_ref(),
                page_rendered_first_paragraph: rendered_page_first_paragraph
                    .as_deref(),
                page_stored_preview: page.preview.as_deref(),
                page_compiled_body_html: wants_preview
                    .then(|| {
                        content_cache
                            .compiled_body_html
                            .get(&cache_key)
                            .and_then(Option::as_deref)
                    })
                    .flatten(),
                page_wikitext_scalar_count: wants_size.then(|| {
                    content_cache
                        .wikitext_scalar_count
                        .get(&cache_key)
                        .copied()
                        .flatten()
                        .expect("size-backed ListPages rows were validated before substitution")
                }),
                page_parent_fullname: list_pages_parent_fullname(
                    page,
                    &snapshot_displays,
                    &relational_parent_displays,
                ),
                page_parent_display: relational_parent_displays.get(&page.page_id),
                page_child_count: wants_children
                    .then(|| child_counts.get(&page.page_id).copied().unwrap_or(0)),
                page_revision_count: wants_revisions.then(|| {
                    page.revision_count.expect(
                        "revision-backed ListPages rows were validated before substitution",
                    )
                }),
                data_form_values: &data_form_values,
                data_form_definition: page
                    .page_category_id
                    .and_then(|category_id| data_form_definitions.get(&category_id)),
                render_generated_html,
            };
            let uses_star_rating = runtime_displays
                .get(&page.page_id)
                .is_some_and(|display| display.rating_type == "stars");
            let row_body = if wants_first_image {
                resolve_list_pages_first_image(
                    body,
                    page.slug.as_deref(),
                    separate
                        .then(|| first_images.get(&(page.site_id, page.page_id)))
                        .flatten()
                        .map(String::as_str),
                )
            } else {
                Cow::Borrowed(body)
            };
            let prepared_row = prepare_delayed_list_pages_row_with_budget(
                PrepareDelayedListPagesRowParams {
                    template,
                    body: row_body.as_ref(),
                    page,
                    index: index + offset as usize + url_page_skip + 1,
                    total,
                    context: &substitution_context,
                    outer_page_tags: &page_info.tags,
                    compat_text,
                    uses_star_rating,
                    numbered_link_titles: numbered_link_titles.as_ref(),
                    render_cost_budget: Some(render_cost_budget),
                },
            )?;
            if let Some(fragments) = prepared_row.html_fragments {
                delayed_html_fragments.push(fragments);
            }
            let logical_body_bytes = prepared_row.logical_body_bytes;
            let rendered_body = prepared_row.body;
            if ajax_eligible
                && !list_pages_fragment_supports_ajax_pagination(&rendered_body)
            {
                ajax_eligible = false;
            }
            let generated_row_open = if separate {
                format!("{}\n\n", list_pages_runtime_row_container_open(compat_html),)
            } else {
                String::new()
            };
            let generated_row_close = if separate {
                let last_wrapped_row = wrapper && index + 1 == pages.len();
                let marker = list_pages_runtime_row_container_close(compat_html);
                if last_wrapped_row {
                    format!("\n\n{marker}\n")
                } else if !wrapper && !pager.is_empty() && index + 1 == pages.len() {
                    format!("\n\n{marker}")
                } else {
                    format!("\n\n{marker}\n")
                }
            } else {
                String::new()
            };
            let row_markup_bytes = list_pages_row_markup_bytes(
                separate,
                &generated_row_open,
                &generated_row_close,
            );
            let Some(rendered_row_bytes) = logical_body_bytes
                .and_then(|body_bytes| body_bytes.checked_add(row_markup_bytes))
            else {
                return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                    "logical rendered row byte count overflowed",
                ));
            };
            if !expansion_budget.try_consume_generated_output_bytes(rendered_row_bytes) {
                return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                    "rendered rows exceed generated-output budget",
                ));
            }
            if !rendered_page_styles.is_empty() {
                let marker = compat_text.push("");
                runtime_css_insertions.push(
                    crate::services::render::compat::preparation::RuntimeCssInsertion {
                        marker,
                        styles: rendered_page_styles,
                    },
                );
            }
            if separate {
                output.push_str(&generated_row_open);
            }
            let rendered_body_start = output.len();
            output.push_str(&rendered_body);
            if !append_list_pages_delayed_occurrences(
                &mut delayed_occurrences,
                prepared_row.generated_slots,
                rendered_body_start,
                rendered_body.len(),
            ) {
                return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                    "generated slot source range escaped its substituted row",
                ));
            }
            if !append_list_pages_runtime_text_ranges(
                &mut delayed_runtime_text_ranges,
                prepared_row.runtime_text_ranges,
                rendered_body_start,
                rendered_body.len(),
            ) {
                return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                    "runtime scalar source range escaped its substituted row",
                ));
            }
            if separate {
                output.push_str(&generated_row_close);
            } else {
                output.push('\n');
            }
            if stop_after_row {
                break;
            }
        }
        if lp_prof {
            eprintln!(
                "WJ_LP_PROF post_rows_us={}",
                lp_prof_total.elapsed().as_micros()
            );
        }
        if !separate
            && let Some(foot) = template.foot_section()
            && ((separate_zero_row_sections
                && !push_list_pages_generated_output(
                    &mut output,
                    "\n",
                    expansion_budget,
                ))
                || !push_list_pages_generated_output(&mut output, foot, expansion_budget)
                || !push_list_pages_generated_output(&mut output, "\n", expansion_budget))
        {
            return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                "foot section exceeds generated-output budget",
            ));
        }
        if !separate && let Some(append_line) = append_line {
            let mut append_line = append_line;
            neutralize_authored_markers(&mut append_line);
            if (separate_zero_row_once_only_lines
                && !push_list_pages_generated_output(&mut output, "\n", expansion_budget))
                || !push_list_pages_generated_output(
                    &mut output,
                    &append_line,
                    expansion_budget,
                )
                || !push_list_pages_generated_output(&mut output, "\n", expansion_budget)
            {
                return Ok(ListPagesBlockRenderResult::PreserveOriginal(
                    "append line exceeds generated-output budget",
                ));
            }
        }
        if let Err(reason) = push_list_pages_trailing_runtime_blocks(
            &mut output,
            pager,
            feed_info,
            wrapper && !seal_zero_row_wrapper,
            !separate,
            compat_html,
            expansion_budget,
        ) {
            return Ok(ListPagesBlockRenderResult::PreserveOriginal(reason));
        }
        if seal_zero_row_wrapper {
            output = seal_zero_row_list_pages_wrapper(
                &output,
                page_info,
                settings,
                compat_html,
            )?;
        }
        if !seal_zero_row_wrapper
            && ajax_eligible
            && pager_route == ListPagesPagerRoute::SavedPage
            && !page_info.page.is_empty()
            && let Some(marker) = box_open_marker
            && let Some(current_page_id) = current_page_identity
        {
            let identity = list_pages_ajax_identity(
                current_site_id,
                current_page_id,
                module_offset,
                page_info.page.as_ref(),
                url_attr_prefix.as_deref(),
            );
            compat_html.replace_list_pages_box_open(
                &marker,
                list_pages_ajax_box_opening(&identity),
            );
        }
        if wants_content {
            expansion_budget.consume_content_rows(rendered_rows);
        }
        let defer_for_include_expansion = has_include_opening_candidate(&output)
            || has_list_pages_module_opening_candidate(&output)
            || delayed_html_fragments
                .iter()
                .any(CompatHtmlFragments::has_exact_fragments);
        let block_output = module_block_position
            || wrapper
            || separate
            || render_generated_html
            || template.is_default_template()
            || list_pages_template_has_block_section(template);
        let list_pages_inline = wrapper
            && !separate
            && list_pages_template_starts_with_inline_anchor(template);
        let list_pages_page_existence = if output.contains("[[[") {
            Some(
                RenderService::resolve_list_pages_page_existence(
                    ctx,
                    current_site_id,
                    page_info.site.as_ref(),
                    &output,
                    viewer_user_id,
                )
                .await?,
            )
        } else {
            None
        };
        let (output, pending_delayed, sealed_styles) =
            finish_or_defer_list_pages_delayed_output_with_modes(
                FinishOrDeferListPagesDelayedOutputParams {
                    output,
                    delayed_occurrences,
                    runtime_text_ranges: delayed_runtime_text_ranges,
                    delayed_html_fragments,
                    defer_for_include_expansion,
                    page_info,
                    settings,
                    compat_html,
                    compat_text,
                    block_output,
                    list_pages_inline,
                    page_existence: list_pages_page_existence.as_ref(),
                },
            )?;
        let output = if sealed_styles.is_empty() {
            output
        } else {
            // The immediate seal extracted this output's CSS modules;
            // re-emit them as a runtime CSS insertion anchored at the
            // start of the sealed fragment.
            let marker = compat_text.push("");
            runtime_css_insertions.push(
                crate::services::render::compat::preparation::RuntimeCssInsertion {
                    marker: marker.clone(),
                    styles: sealed_styles,
                },
            );
            format!("{marker}{output}")
        };
        if lp_prof {
            eprintln!(
                "WJ_LP_PROF block_total_us={}",
                lp_prof_total.elapsed().as_micros()
            );
        }
        Ok(ListPagesBlockRenderResult::Expanded(Box::new(
            ListPagesRenderedBlock {
                expansion: IncludeExpansion {
                    wikitext: output,
                    included_pages,
                    expanded_include_count: initial_remaining_include_expansions
                        .saturating_sub(include_budget.remaining),
                },
                pending_delayed,
                runtime_css_insertions,
            },
        )))
    }
}

fn list_pages_selected_page_info(
    page: &crate::services::page_query::FoundPageRow,
    category_slugs: &BTreeMap<i64, String>,
    page_info: &PageInfo<'_>,
    zero_score: bool,
) -> PageInfo<'static> {
    let category = page
        .page_category_id
        .and_then(|category_id| category_slugs.get(&category_id));
    let full_slug = page.slug.as_deref().unwrap_or_default();
    let page_name = full_slug
        .rsplit_once(':')
        .map_or(full_slug, |(_, name)| name);
    PageInfo {
        page: Cow::Owned(page_name.to_owned()),
        category: category.map(|category| Cow::Owned(category.to_owned())),
        site: Cow::Owned(page_info.site.to_string()),
        title: Cow::Owned(page.title.as_deref().unwrap_or(full_slug).to_owned()),
        alt_title: page
            .alt_title
            .as_deref()
            .map(|title| Cow::Owned(title.to_owned())),
        score: if zero_score {
            ScoreValue::Integer(0)
        } else {
            ScoreValue::Float(page.score.unwrap_or(0.0).into())
        },
        tags: page
            .tags
            .as_deref()
            .unwrap_or_default()
            .iter()
            .map(|tag| Cow::Owned(tag.to_owned()))
            .collect(),
        language: Cow::Owned(page_info.language.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::page_query::{AuthorSelector, PageTypeSelector};
    use time::OffsetDateTime;

    #[test]
    fn total_query_keeps_the_resolved_author_and_selection_predicate() {
        let user_ids = [42, 43];
        let snapshot_names = [Cow::Borrowed("artex-hunter-a")];
        let query = PageQuery {
            current_page_id: 7,
            current_site_id: 1,
            queried_site_id: None,
            page_type: PageTypeSelector::Normal,
            categories: CategoriesSelector {
                included_categories: IncludedCategories::All,
                excluded_categories: &[],
            },
            tags: TagCondition {
                any_present: &[],
                all_present: &[],
                none_present: &[],
                untagged: false,
            },
            page_parent: PageParentSelector::All,
            contains_outgoing_links: &[],
            creation_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            update_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            author: AuthorSelector::Any {
                user_ids: &user_ids,
                wikidot_snapshot_names: &snapshot_names,
            },
            score: &[],
            votes: &[],
            offset: 9,
            name: None,
            slug: None,
            slugs: &[],
            data_form_fields: &[],
            order: None,
            candidate_limit: None,
            pagination: PaginationSelector::default(),
            fields: FoundPageFields::default(),
        };

        let total_query = list_pages_total_query(&query, false);

        assert_eq!(total_query.author, query.author);
        assert_eq!(total_query.offset, query.offset);
        assert_eq!(total_query.categories, query.categories);
        assert_eq!(total_query.tags, query.tags);
        assert_eq!(total_query.page_parent, query.page_parent);
        assert_eq!(total_query.name, query.name);
        assert_eq!(total_query.slug, query.slug);
        assert_eq!(total_query.slugs, query.slugs);
        assert_eq!(total_query.score, query.score);
        assert_eq!(total_query.votes, query.votes);
        assert_eq!(total_query.creation_date, query.creation_date);
        assert_eq!(total_query.update_date, query.update_date);
        assert_eq!(
            total_query.pagination.limit,
            Some(u64::from(MAX_LISTPAGES_RENDER_SCAN_ROWS))
        );
        assert!(total_query.fields.page_category_id);
        assert!(total_query.fields.slug);
        assert!(!total_query.fields.title);
    }
}
