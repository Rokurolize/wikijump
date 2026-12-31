use super::super::batch_cache::load_list_pages_site_categories;
use super::super::rendering_support::{
    ListPagesBlockRenderArgs, ListPagesExpansionArgs, ListPagesGeneratedIncludesArgs,
    ListPagesNestedExpansionArgs, ListPagesRenderPlan, exact_votes_matches_all,
    fetch_exact_scores_bulk, list_pages_canonical_query_debug, list_pages_scan_target,
    list_pages_total_match_key, superset_score_selectors,
};
use super::{
    AuthorizedPageSelector, BTreeMap, BTreeSet, CategoriesSelector, CompatHtmlFragments,
    Cow, DEFAULT_LISTPAGES_PER_PAGE, FoundPageFields, FoundPages, IncludeExpansion,
    IncludedCategories, ListPagesArgumentError, ListPagesBatchDisplayRequirements,
    ListPagesBlock, ListPagesBlockPlan, ListPagesBlockRenderResult,
    ListPagesContentCache, ListPagesExpansion, ListPagesExpansionOptions,
    ListPagesListingCache, ListPagesPageContext, ListPagesTemplatePlan,
    MAX_LISTPAGES_RENDER_LIMIT, MAX_LISTPAGES_RENDER_SCAN_ROWS,
    MAX_NESTED_LISTPAGES_DEPTH, MAX_NESTED_LISTPAGES_MODULES_PER_PASS, OrderProperty,
    PageParentSelector, PageQuery, PageQueryScoreFilterCache, PaginationSelector,
    PendingDelayedListPagesOutput, Reference, RenderRuntime, RenderService, Result,
    SealPendingListPagesDelayedOutputsParams, ServiceContext, TagCondition,
    collect_list_pages_css_yield_openers, current_data_form_list_pages_head,
    escape_html_text, exact_name_list_pages_batch_key,
    expand_list_pages_generated_includes,
    find_list_pages_module_matches_with_delayed_links_budgeted,
    has_list_pages_module_opening_candidate, k12_hash,
    list_pages_argument_error_with_parent_precedence,
    list_pages_body_has_standalone_count_pages_opening,
    list_pages_body_inline_count_pages_legacy_tail,
    list_pages_body_is_no_visible_tracking_markup,
    list_pages_body_starts_with_preparsed_block, list_pages_body_uses_first_image,
    list_pages_content_query_target,
    list_pages_head_has_current_data_form_query_selector,
    list_pages_html_encoded_head_owns_script_tail, list_pages_module_in_block_position,
    list_pages_module654_literal, list_pages_raw_footnote_prefix_end,
    list_pages_row_scan_target, list_pages_runtime_head_can_execute,
    list_pages_static_category_preflight, list_pages_static_parent_fullname_with_url,
    load_current_page_data_form_context, page_query_cap_requires_original_module,
    parse_list_pages_arguments_with_url, prepare_list_pages_rendered_block,
    preserve_list_pages_module_matches, protect_ajax_module_literal_markers,
    push_source_without_css_yield_openers, raw_module_close_end,
    render_page_query_uses_single_scan, restore_pending_nested_list_pages,
    seal_pending_list_pages_delayed_outputs, union_found_page_fields,
    unsupported_list_pages_replacement, url_offset_list_pages_content_bytes,
};
use crate::services::PageQueryService;

fn list_pages_template_with_total_only_default_fallback(
    mut template: ListPagesTemplatePlan,
    wrapper_present: bool,
) -> ListPagesTemplatePlan {
    if !wrapper_present && template.uses_only_total() {
        template = ListPagesTemplatePlan::compile("")
            .expect("the default ListPages template compiles");
    }
    template
}

impl RenderService {
    pub(in crate::services::render) async fn expand_list_pages_nested(
        args: ListPagesNestedExpansionArgs<'_, '_, '_, '_>,
    ) -> Result<ListPagesExpansion> {
        let ListPagesNestedExpansionArgs {
            call,
            expansion_budget,
            seen,
            depth,
        } = args;
        let ListPagesExpansionArgs {
            ctx,
            wikitext,
            page_info,
            settings,
            compat_html,
            include_source_cache,
            compat_text,
            options,
        } = call;
        tokio::task::yield_now().await;
        let ListPagesExpansionOptions {
            current_site_id,
            current_page_id,
            current_page_data_form_values,
            page_preview,
            viewer_user_id,
            mut include_budget,
            render_cost_budget,
            url,
            pager_route,
        } = options;
        let Some(current_site_id) = current_site_id else {
            return Ok(ListPagesExpansion {
                wikitext,
                included_pages: Vec::new(),
                expanded_include_count: 0,
                url_offset_content_bytes: 0,
                runtime_css_insertions: Vec::new(),
            });
        };
        let requested_current_page_id = current_page_id;

        if !settings.enable_page_syntax {
            return Ok(ListPagesExpansion {
                wikitext,
                included_pages: Vec::new(),
                expanded_include_count: 0,
                url_offset_content_bytes: 0,
                runtime_css_insertions: Vec::new(),
            });
        }

        if !has_list_pages_module_opening_candidate(&wikitext) {
            return Ok(ListPagesExpansion {
                wikitext,
                included_pages: Vec::new(),
                expanded_include_count: 0,
                url_offset_content_bytes: 0,
                runtime_css_insertions: Vec::new(),
            });
        }

        if !seen.insert(k12_hash(wikitext.as_bytes())) {
            return Ok(ListPagesExpansion {
                wikitext,
                included_pages: Vec::new(),
                expanded_include_count: 0,
                url_offset_content_bytes: 0,
                runtime_css_insertions: Vec::new(),
            });
        }

        let current_data_form_context = load_current_page_data_form_context(
            ctx,
            current_site_id,
            requested_current_page_id,
            page_info,
            current_page_data_form_values.clone(),
        )
        .await?;
        let expanded_include_cache = include_source_cache.expanded_includes.clone();

        let initial_remaining_include_expansions = include_budget.remaining;
        let current_category = Self::page_info_category_slug(page_info);
        let unsupported_plan = |module_source: &str, body: &str| {
            let replacement = unsupported_list_pages_replacement(module_source, body);
            if replacement == module_source {
                ListPagesBlockPlan::PreserveOriginal("unsupported template shape")
            } else {
                ListPagesBlockPlan::Static(replacement)
            }
        };
        let unsafe_unknown_tracking_template = |template: &ListPagesTemplatePlan| {
            // Use the effective authored body (after section extraction,
            // before the in-page nested-module-pair rule empties `body`):
            // fail-closed tracking detection must see the markup the author
            // actually wrote, including a sectioned [[body]] image.
            template.has_unknown_variables()
                && list_pages_body_is_no_visible_tracking_markup(
                    template.effective_body(),
                )
        };
        let fail_closed_unknown_tracking_plan =
            |compat_html: &mut CompatHtmlFragments| {
                ListPagesBlockPlan::Static(
                    compat_html.push_block_html(
                        r#"<div class="list-pages-box"></div>"#.to_owned(),
                    ),
                )
            };
        let module_matches = find_list_pages_module_matches_with_delayed_links_budgeted(
            &wikitext,
            &render_cost_budget,
        );
        let css_yield_openers = collect_list_pages_css_yield_openers(&wikitext);
        let mut css_yield_opener_index = 0usize;
        let module_source_bytes = module_matches.iter().fold(0usize, |total, module| {
            total.saturating_add(module.original.len())
        });
        if !expansion_budget.try_consume_modules(module_matches.len())
            || !expansion_budget.try_consume_module_source_bytes(module_source_bytes)
        {
            let preserved = preserve_list_pages_module_matches(
                &wikitext,
                &module_matches,
                compat_text,
            );
            return Ok(ListPagesExpansion {
                wikitext: preserved,
                included_pages: Vec::new(),
                expanded_include_count: 0,
                url_offset_content_bytes: 0,
                runtime_css_insertions: Vec::new(),
            });
        }
        if depth > 0 && module_matches.len() > MAX_NESTED_LISTPAGES_MODULES_PER_PASS {
            return Ok(ListPagesExpansion {
                wikitext,
                included_pages: Vec::new(),
                expanded_include_count: 0,
                url_offset_content_bytes: 0,
                runtime_css_insertions: Vec::new(),
            });
        }
        let static_parent_references = module_matches
            .iter()
            .filter_map(|module| {
                let head = current_data_form_list_pages_head(
                    module.head,
                    current_data_form_context.as_ref(),
                );
                list_pages_runtime_head_can_execute(head.as_ref())
                    .then(|| {
                        list_pages_static_parent_fullname_with_url(head.as_ref(), url)
                    })
                    .flatten()
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|parent| Reference::Slug(Cow::Owned(parent)))
            .collect::<Vec<_>>();
        let mut authorized_selector = AuthorizedPageSelector::new(ctx, viewer_user_id);
        let existing_static_parents = authorized_selector
            .resolve_models(current_site_id, &static_parent_references)
            .await?
            .into_iter()
            .map(|page| page.slug)
            .collect::<BTreeSet<_>>();
        let needs_static_category_existence = module_matches.iter().any(|module| {
            let head = current_data_form_list_pages_head(
                module.head,
                current_data_form_context.as_ref(),
            );
            list_pages_static_category_preflight(head.as_ref()).is_some()
        });
        let existing_category_slugs = if needs_static_category_existence {
            Some(
                load_list_pages_site_categories(ctx, current_site_id)
                    .await?
                    .into_iter()
                    .map(|category| category.slug)
                    .collect::<BTreeSet<_>>(),
            )
        } else {
            None
        };
        let blocks = module_matches
            .into_iter()
            .map(|module| {
                let preserve_original = module.preserve_original;
                let preserve_as_module654 = module.preserve_as_module654;
                let consume_empty_tail = module.consume_empty_tail;
                let resolved_head = current_data_form_list_pages_head(
                    module.head,
                    current_data_form_context.as_ref(),
                );
                let head = resolved_head.as_ref();
                let unresolved_current_data_form_query = current_data_form_context
                    .is_none()
                    && list_pages_head_has_current_data_form_query_selector(head);
                let static_category_preflight =
                    list_pages_static_category_preflight(head);
                let body_was_preparsed =
                    list_pages_body_starts_with_preparsed_block(module.body);
                let html_encoded_head_owns_script_tail =
                    list_pages_html_encoded_head_owns_script_tail(head, module.body);
                let body_is_empty = module.body.trim().is_empty();
                let raw_footnote_prefix_end = (body_is_empty
                    && module.end == module.body_start)
                    .then(|| {
                        list_pages_raw_footnote_prefix_end(
                            head,
                            &wikitext[module.body_start..],
                        )
                    })
                    .flatten()
                    .map(|end| module.body_start + end);
                // Live Wikidot never pairs a ListPages module with a
                // body written on the opener's own line: the module
                // renders bodyless with the default template and the
                // tail is discarded (sandbox probes
                // `muse-probe-lpfail-attach-index` and
                // `muse-probe-lpfail-n19`). A single-line body in a
                // match is exactly that shape; bodies that begin on
                // the following line start with a newline here.
                let body_on_opener_line =
                    !module.body.is_empty() && !module.body.contains('\n');
                let body = if body_was_preparsed
                    || html_encoded_head_owns_script_tail
                    || body_on_opener_line
                {
                    ""
                } else {
                    module.body
                };
                let compile_template = |source: &str| {
                    // The AJAX module connector reveals nested modules and
                    // renders them recursively (live Wikidot oracle), unlike
                    // an in-page ListPages block whose nested-module body is
                    // empty (LISTPAGES-DEEP D8). Keep the body in the AJAX
                    // path so the nested pass can execute.
                    let preserve_nested_modules =
                        page_info.page.as_ref() == "_ajax-module-connector";
                    let mut template = ListPagesTemplatePlan::compile_with_options(
                        source,
                        preserve_nested_modules,
                    )?;
                    if body_was_preparsed {
                        template.use_full_default_summary();
                    }
                    Some(template)
                };
                let zero_row_runtime_output = parse_list_pages_arguments_with_url(
                    head, url,
                )
                .is_some_and(|arguments| {
                    arguments
                        .rss_title
                        .as_deref()
                        .is_some_and(|title| !title.is_empty())
                        || !arguments.separate
                            && (arguments.prepend_line.is_some()
                                || arguments.append_line.is_some()
                                || compile_template(body).is_some_and(|template| {
                                    template.head_section().is_some()
                                        || template.foot_section().is_some()
                                }))
                });
                let static_categories_prove_empty = !zero_row_runtime_output
                    && static_category_preflight.as_ref().is_some_and(
                        |(categories, _)| {
                            existing_category_slugs.as_ref().is_some_and(|existing| {
                                categories
                                    .iter()
                                    .all(|category| !existing.contains(category))
                            })
                        },
                    );
                let module_end = if html_encoded_head_owns_script_tail {
                    module.end
                } else if body_was_preparsed {
                    module.body_start
                } else if let Some(end) = raw_footnote_prefix_end {
                    end
                } else if unresolved_current_data_form_query
                    && module.end == module.body_start
                {
                    raw_module_close_end(&wikitext, module.body_start)
                        .unwrap_or(module.end)
                } else if body_is_empty && !consume_empty_tail {
                    module.body_start
                } else if body_is_empty
                    && consume_empty_tail
                    && module.end == module.body_start
                {
                    raw_module_close_end(&wikitext, module.body_start)
                        .unwrap_or(module.end)
                } else {
                    module.end
                };
                let leaves_raw_closer = module_end == module.body_start
                    && (body_was_preparsed || body_is_empty);
                let module_original = if leaves_raw_closer {
                    &wikitext[module.start..module.body_start]
                } else {
                    module.original
                };
                let head_can_execute = list_pages_runtime_head_can_execute(head);
                let feed_only_plan = head_can_execute
                    .then(|| parse_list_pages_arguments_with_url(head, url))
                    .flatten()
                    .filter(|arguments| {
                        arguments.rss_only
                            && arguments
                                .rss_title
                                .as_deref()
                                .is_some_and(|title| !title.is_empty())
                    })
                    .and_then(|arguments| {
                        compile_template("").map(|template| {
                            ListPagesBlockPlan::Render(Box::new(ListPagesRenderPlan {
                                arguments,
                                template,
                                batch_key: None,
                                legacy_tail: None,
                            }))
                        })
                    });
                let missing_static_parent =
                    list_pages_static_parent_fullname_with_url(head, url)
                        .filter(|parent| !existing_static_parents.contains(parent));
                let plan = if preserve_as_module654 {
                    ListPagesBlockPlan::Static(compat_text.push_escaped_html_text(
                        &list_pages_module654_literal(module_original),
                    ))
                } else if preserve_original {
                    ListPagesBlockPlan::PreserveOriginal(
                        "unclosed inline-raw documentation example",
                    )
                } else if let Some(plan) = feed_only_plan {
                    plan
                } else if let Some(error) =
                    list_pages_argument_error_with_parent_precedence(
                        head,
                        requested_current_page_id.is_some(),
                        url,
                        missing_static_parent,
                    )
                {
                    let message = match error {
                        ListPagesArgumentError::Message(message) => message.to_owned(),
                        ListPagesArgumentError::MissingParent(parent) => format!(
                            "Parent page {} does not exist",
                            escape_html_text(&parent),
                        ),
                    };
                    ListPagesBlockPlan::Static(compat_html.push_block_html(format!(
                        r#"<div class="error-block">{message}</div>"#,
                    )))
                } else if static_categories_prove_empty {
                    let replacement = if static_category_preflight
                        .as_ref()
                        .is_some_and(|(_, wrapper)| *wrapper)
                    {
                        compat_html.push_block_html(
                            r#"<div class="list-pages-box"></div>"#.to_owned(),
                        )
                    } else {
                        String::new()
                    };
                    ListPagesBlockPlan::Static(replacement)
                } else if unresolved_current_data_form_query
                    && let Some(mut arguments) =
                        parse_list_pages_arguments_with_url(head, url)
                {
                    if zero_row_runtime_output {
                        arguments.limit = Some(0);
                        arguments.unsupported_author_filter = false;
                        arguments.unsupported_list_pages_filter = false;
                        arguments.unsupported_score_filter = false;
                        match compile_template(body) {
                            Some(template)
                                if unsafe_unknown_tracking_template(&template) =>
                            {
                                fail_closed_unknown_tracking_plan(compat_html)
                            }
                            Some(template) => {
                                let template =
                                    list_pages_template_with_total_only_default_fallback(
                                        template,
                                        arguments.wrapper_present,
                                    );
                                ListPagesBlockPlan::Render(Box::new(
                                    ListPagesRenderPlan {
                                        arguments,
                                        template,
                                        batch_key: None,
                                        legacy_tail: None,
                                    },
                                ))
                            }
                            None => unsupported_plan(module_original, body),
                        }
                    } else {
                        let replacement = if arguments.wrapper {
                            compat_html.push_block_html(
                                r#"<div class="list-pages-box"></div>"#.to_owned(),
                            )
                        } else {
                            String::new()
                        };
                        ListPagesBlockPlan::Static(replacement)
                    }
                } else if !head_can_execute {
                    ListPagesBlockPlan::PreserveOriginal(
                        "head, parent, or page-type selector is not executable",
                    )
                } else if let Some(arguments) =
                    parse_list_pages_arguments_with_url(head, url)
                {
                    if !zero_row_runtime_output
                        && (arguments.limit == Some(0)
                            || arguments.count_pages_per_page == Some(0)
                            || arguments.current_page_only
                                && requested_current_page_id.is_none())
                    {
                        let replacement = if arguments.wrapper {
                            compat_html.push_block_html(
                                r#"<div class="list-pages-box"></div>"#.to_owned(),
                            )
                        } else {
                            String::new()
                        };
                        ListPagesBlockPlan::Static(replacement)
                    } else if arguments.unsupported_author_filter
                        || arguments.unsupported_list_pages_filter
                        || arguments.unsupported_score_filter
                    {
                        ListPagesBlockPlan::PreserveOriginal(
                            "unsupported author, query, or score selector",
                        )
                    } else if let Some(legacy_tail) =
                        list_pages_body_inline_count_pages_legacy_tail(body)
                    {
                        compile_template("").map_or_else(
                            || unsupported_plan(module_original, body),
                            |template| {
                                ListPagesBlockPlan::Render(Box::new(
                                    ListPagesRenderPlan {
                                        arguments,
                                        template,
                                        batch_key: None,
                                        legacy_tail: Some(legacy_tail),
                                    },
                                ))
                            },
                        )
                    } else if list_pages_body_has_standalone_count_pages_opening(body) {
                        let template = ListPagesTemplatePlan::empty_row();
                        let batch_key = exact_name_list_pages_batch_key(
                            head,
                            &template,
                            &arguments,
                            current_category.as_ref(),
                        );
                        ListPagesBlockPlan::Render(Box::new(ListPagesRenderPlan {
                            arguments,
                            template,
                            batch_key,
                            legacy_tail: None,
                        }))
                    } else if let Some(template) = compile_template(body) {
                        if unsafe_unknown_tracking_template(&template) {
                            fail_closed_unknown_tracking_plan(compat_html)
                        } else {
                            let template =
                                list_pages_template_with_total_only_default_fallback(
                                    template,
                                    arguments.wrapper_present,
                                );
                            let batch_key = exact_name_list_pages_batch_key(
                                head,
                                &template,
                                &arguments,
                                current_category.as_ref(),
                            );
                            ListPagesBlockPlan::Render(Box::new(ListPagesRenderPlan {
                                arguments,
                                template,
                                batch_key,
                                legacy_tail: None,
                            }))
                        }
                    } else {
                        unsupported_plan(module_original, body)
                    }
                } else {
                    unsupported_plan(module_original, body)
                };
                ListPagesBlock {
                    start: module.start,
                    end: module_end,
                    plan,
                }
            })
            .collect::<Vec<_>>();

        let mut expanded = String::with_capacity(wikitext.len());
        let mut included_pages = Vec::new();
        let mut runtime_css_insertions = Vec::new();
        let mut pending_delayed_outputs = Vec::<PendingDelayedListPagesOutput>::new();
        let mut url_offset_content_bytes = 0usize;
        let mut content_cache = ListPagesContentCache::default();
        let mut listing_cache = ListPagesListingCache::default();
        let mut permission_cache = BTreeMap::new();
        let mut score_filter_cache = PageQueryScoreFilterCache::default();
        let mut author_resolution_cache = BTreeMap::new();
        let mut prefetched_by_block_idx = Self::prefetch_shared_score_votes_groups(
            ctx,
            current_site_id,
            requested_current_page_id,
            viewer_user_id,
            page_info,
            url,
            &blocks,
            expansion_budget.remaining_content_rows(),
            &mut listing_cache,
            &mut permission_cache,
            &mut score_filter_cache,
            &mut author_resolution_cache,
        )
        .await?;
        let mut cursor = 0;
        let mut blocks = blocks.into_iter().enumerate().peekable();

        while let Some((block_idx, block)) = blocks.next() {
            let batch_key = match &block.plan {
                ListPagesBlockPlan::Render(plan) => plan.batch_key.clone(),
                _ => None,
            };
            if let Some(batch_key) = batch_key {
                let mut batch = vec![block];
                while batch.len() < MAX_LISTPAGES_RENDER_LIMIT as usize
                    && blocks.peek().is_some_and(|(_, next)| {
                        matches!(
                            &next.plan,
                            ListPagesBlockPlan::Render(plan)
                                if plan.batch_key.as_ref() == Some(&batch_key)
                        )
                    })
                {
                    batch.push(blocks.next().unwrap().1);
                }

                let mut unique_slugs = BTreeSet::new();
                let mut fields = FoundPageFields::default();
                let mut display_requirements =
                    ListPagesBatchDisplayRequirements::default();
                for block in &batch {
                    let ListPagesBlockPlan::Render(plan) = &block.plan else {
                        unreachable!();
                    };
                    let arguments = &plan.arguments;
                    let template = &plan.template;
                    unique_slugs.insert(arguments.slug.as_ref().unwrap().to_string());
                    let mut block_fields = template.fields();
                    block_fields.revision_count |= matches!(
                        arguments.order.as_ref().map(|order| &order.property),
                        Some(OrderProperty::Revisions)
                    );
                    union_found_page_fields(&mut fields, &block_fields);
                    display_requirements.include(template);
                }
                let slugs = unique_slugs
                    .iter()
                    .map(|slug| Cow::Borrowed(slug.as_str()))
                    .collect::<Vec<_>>();
                let prefetched = Self::load_exact_name_list_pages_batch(
                    ctx,
                    ListPagesPageContext {
                        site_id: current_site_id,
                        page_id: requested_current_page_id,
                        viewer_user_id,
                        url,
                    },
                    &batch_key,
                    &slugs,
                    fields,
                    &mut permission_cache,
                )
                .await?;
                let prefetched_displays = if let Some(prefetched) = prefetched.as_ref() {
                    let prefetched_rows =
                        prefetched.values().flatten().cloned().collect::<Vec<_>>();
                    Some(
                        Self::load_list_pages_batch_displays(
                            ctx,
                            &prefetched_rows,
                            display_requirements,
                        )
                        .await?,
                    )
                } else {
                    None
                };

                for block in batch {
                    push_source_without_css_yield_openers(
                        &mut expanded,
                        &wikitext,
                        cursor..block.start,
                        &css_yield_openers,
                        &mut css_yield_opener_index,
                    );
                    let ListPagesBlockPlan::Render(plan) = block.plan else {
                        unreachable!();
                    };
                    let ListPagesRenderPlan {
                        arguments,
                        template,
                        legacy_tail,
                        ..
                    } = *plan;
                    let offset_origin = arguments.offset_origin;
                    let uses_content = template.uses_content();
                    let slug = arguments.slug.as_ref().unwrap().to_string();
                    let prefetched_pages =
                        prefetched.as_ref().map(|prefetched| FoundPages {
                            pages: prefetched.get(&slug).cloned().unwrap_or_default(),
                        });
                    let rendered = Box::pin(Self::render_list_pages_block(
                        ListPagesBlockRenderArgs {
                            ctx,
                            page_context: ListPagesPageContext {
                                site_id: current_site_id,
                                page_id: requested_current_page_id,
                                viewer_user_id,
                                url,
                            },
                            pager_route,
                            module_offset: block.start,
                            module_block_position: list_pages_module_in_block_position(
                                &wikitext,
                                block.start,
                                block.end,
                            ),
                            compat_html,
                            page_info,
                            page_preview,
                            settings,
                            arguments,
                            template: &template,
                            include_budget: &mut include_budget,
                            render_cost_budget: &render_cost_budget,
                            expanded_include_cache: expanded_include_cache.clone(),
                            prefetched_pages,
                            prefetched_displays: prefetched_displays.as_ref(),
                            content_cache: &mut content_cache,
                            listing_cache: &mut listing_cache,
                            expansion_budget,
                            permission_cache: &mut permission_cache,
                            score_filter_cache: &mut score_filter_cache,
                            author_resolution_cache: &mut author_resolution_cache,
                            compat_text,
                        },
                    ))
                    .await?;
                    match rendered {
                        ListPagesBlockRenderResult::Expanded(rendered) => {
                            let boundaries = (
                                &wikitext[cursor..block.start],
                                legacy_tail.as_deref().unwrap_or(&wikitext[block.end..]),
                            );
                            let Some(IncludeExpansion {
                                wikitext: replacement,
                                included_pages: replacement_included_pages,
                                expanded_include_count: _,
                            }) = prepare_list_pages_rendered_block(
                                *rendered,
                                boundaries,
                                expansion_budget,
                                compat_html,
                                compat_text,
                                &mut pending_delayed_outputs,
                                &mut runtime_css_insertions,
                            )
                            else {
                                expanded.push_str(&compat_text.push_escaped_html_text(
                                    &wikitext[block.start..block.end],
                                ));
                                cursor = block.end;
                                continue;
                            };
                            url_offset_content_bytes = url_offset_content_bytes
                                .saturating_add(url_offset_list_pages_content_bytes(
                                    offset_origin,
                                    uses_content,
                                    &replacement,
                                ));
                            expanded.push_str(&replacement);
                            if let Some(legacy_tail) = legacy_tail {
                                expanded.push_str(&legacy_tail);
                            }
                            included_pages.extend(replacement_included_pages);
                        }
                        ListPagesBlockRenderResult::PreserveOriginal(reason) => {
                            debug!(
                                "ListPages preserved original for {:?}: {reason}",
                                page_info.title,
                            );
                            expanded.push_str(&compat_text.push_escaped_html_text(
                                &wikitext[block.start..block.end],
                            ));
                        }
                    }
                    cursor = block.end;
                }
                continue;
            }

            push_source_without_css_yield_openers(
                &mut expanded,
                &wikitext,
                cursor..block.start,
                &css_yield_openers,
                &mut css_yield_opener_index,
            );
            let mut f9_skip_tail = 0usize;
            match block.plan {
                ListPagesBlockPlan::Static(replacement) => {
                    expanded.push_str(&replacement);
                }
                ListPagesBlockPlan::PreserveOriginal(reason) => {
                    debug!(
                        "ListPages preserved original for {:?}: {reason}",
                        page_info.title,
                    );
                    expanded.push_str(
                        &compat_text
                            .push_escaped_html_text(&wikitext[block.start..block.end]),
                    );
                    if reason == "unclosed inline-raw documentation example"
                        && wikitext[block.end..].starts_with("@@\n@@[[div")
                    {
                        expanded.push(' ');
                        // The `@@\n@@` documentation opener collapses live;
                        // the documented [[div ...]] that follows stays
                        // literal. Escape the opener into compat text so
                        // ftml cannot execute it as a block, and advance the
                        // cursor past it so the main loop does not re-emit it.
                        let tail = &wikitext[block.end..];
                        let doc = &tail["@@\n@@".len()..];
                        if let Some(close) = doc.find("]]") {
                            expanded.push_str(
                                &compat_text.push_escaped_html_text(&doc[..close + 2]),
                            );
                            f9_skip_tail = "@@\n@@".len() + close + 2;
                        }
                    }
                }
                ListPagesBlockPlan::Render(plan) => {
                    let ListPagesRenderPlan {
                        arguments,
                        template,
                        legacy_tail,
                        ..
                    } = *plan;
                    let offset_origin = arguments.offset_origin;
                    let uses_content = template.uses_content();
                    let rendered = Box::pin(Self::render_list_pages_block(
                        ListPagesBlockRenderArgs {
                            ctx,
                            page_context: ListPagesPageContext {
                                site_id: current_site_id,
                                page_id: requested_current_page_id,
                                viewer_user_id,
                                url,
                            },
                            pager_route,
                            module_offset: block.start,
                            module_block_position: list_pages_module_in_block_position(
                                &wikitext,
                                block.start,
                                block.end,
                            ),
                            compat_html,
                            page_info,
                            page_preview,
                            settings,
                            arguments,
                            template: &template,
                            include_budget: &mut include_budget,
                            render_cost_budget: &render_cost_budget,
                            expanded_include_cache: expanded_include_cache.clone(),
                            prefetched_pages: prefetched_by_block_idx.remove(&block_idx),
                            prefetched_displays: None,
                            content_cache: &mut content_cache,
                            listing_cache: &mut listing_cache,
                            expansion_budget,
                            permission_cache: &mut permission_cache,
                            score_filter_cache: &mut score_filter_cache,
                            author_resolution_cache: &mut author_resolution_cache,
                            compat_text,
                        },
                    ))
                    .await?;
                    match rendered {
                        ListPagesBlockRenderResult::Expanded(rendered) => {
                            let boundaries = (
                                &wikitext[cursor..block.start],
                                legacy_tail.as_deref().unwrap_or(&wikitext[block.end..]),
                            );
                            let Some(IncludeExpansion {
                                wikitext: replacement,
                                included_pages: replacement_included_pages,
                                expanded_include_count: _,
                            }) = prepare_list_pages_rendered_block(
                                *rendered,
                                boundaries,
                                expansion_budget,
                                compat_html,
                                compat_text,
                                &mut pending_delayed_outputs,
                                &mut runtime_css_insertions,
                            )
                            else {
                                expanded.push_str(&compat_text.push_escaped_html_text(
                                    &wikitext[block.start..block.end],
                                ));
                                cursor = block.end;
                                continue;
                            };
                            url_offset_content_bytes = url_offset_content_bytes
                                .saturating_add(url_offset_list_pages_content_bytes(
                                    offset_origin,
                                    uses_content,
                                    &replacement,
                                ));
                            expanded.push_str(&replacement);
                            if let Some(legacy_tail) = legacy_tail {
                                expanded.push_str(&legacy_tail);
                            }
                            included_pages.extend(replacement_included_pages);
                        }
                        ListPagesBlockRenderResult::PreserveOriginal(reason) => {
                            debug!(
                                "ListPages preserved original for {:?}: {reason}",
                                page_info.title,
                            );
                            expanded.push_str(&compat_text.push_escaped_html_text(
                                &wikitext[block.start..block.end],
                            ));
                        }
                    }
                }
            }
            cursor = block.end + f9_skip_tail;
        }

        push_source_without_css_yield_openers(
            &mut expanded,
            &wikitext,
            cursor..wikitext.len(),
            &css_yield_openers,
            &mut css_yield_opener_index,
        );
        let expanded = if page_info.page.as_ref() == "_ajax-module-connector" {
            protect_ajax_module_literal_markers(expanded, compat_text)
        } else {
            expanded
        };
        let mut expansion = ListPagesExpansion {
            wikitext: expanded,
            included_pages,
            expanded_include_count: initial_remaining_include_expansions
                .saturating_sub(include_budget.remaining),
            url_offset_content_bytes,
            runtime_css_insertions,
        };
        expand_list_pages_generated_includes(ListPagesGeneratedIncludesArgs {
            ctx,
            expansion: &mut expansion,
            page_info,
            settings,
            current_site_id,
            page_preview,
            include_source_cache,
            compat_text,
            include_budget: &mut include_budget,
            render_cost_budget: &render_cost_budget,
            initial_remaining_include_expansions,
        })
        .await?;
        let nested_source = restore_pending_nested_list_pages(
            &expansion.wikitext,
            &pending_delayed_outputs,
        );
        if depth < MAX_NESTED_LISTPAGES_DEPTH
            && has_list_pages_module_opening_candidate(&nested_source)
        {
            let nested = Box::pin(Self::expand_list_pages_nested(
                ListPagesNestedExpansionArgs {
                    call: ListPagesExpansionArgs {
                        ctx,
                        wikitext: nested_source,
                        page_info,
                        settings,
                        compat_html,
                        include_source_cache,
                        compat_text,
                        options: ListPagesExpansionOptions {
                            current_site_id: Some(current_site_id),
                            current_page_id: requested_current_page_id,
                            current_page_data_form_values: current_page_data_form_values
                                .clone(),
                            page_preview,
                            viewer_user_id,
                            include_budget,
                            render_cost_budget: render_cost_budget.clone(),
                            url,
                            pager_route,
                        },
                    },
                    expansion_budget,
                    seen,
                    depth: depth + 1,
                },
            ))
            .await?;
            expansion.wikitext = nested.wikitext;
            expansion.included_pages.extend(nested.included_pages);
            expansion.expanded_include_count = expansion
                .expanded_include_count
                .saturating_add(nested.expanded_include_count);
            expansion.url_offset_content_bytes = expansion
                .url_offset_content_bytes
                .saturating_add(nested.url_offset_content_bytes);
            expansion
                .runtime_css_insertions
                .extend(nested.runtime_css_insertions);
        } else if depth >= MAX_NESTED_LISTPAGES_DEPTH
            && has_list_pages_module_opening_candidate(&nested_source)
        {
            expansion.wikitext = nested_source;
        }
        let delayed_link_source = pending_delayed_outputs
            .iter()
            .flat_map(|pending| pending.wikitext_sources())
            .collect::<Vec<_>>()
            .join("\n");
        let delayed_page_existence = if delayed_link_source.contains("[[[") {
            Some(
                RenderService::resolve_list_pages_page_existence(
                    ctx,
                    current_site_id,
                    page_info.site.as_ref(),
                    &delayed_link_source,
                    viewer_user_id,
                )
                .await?,
            )
        } else {
            None
        };
        seal_pending_list_pages_delayed_outputs(
            SealPendingListPagesDelayedOutputsParams {
                wikitext: &mut expansion.wikitext,
                pending_outputs: pending_delayed_outputs,
                page_info,
                settings,
                compat_html,
                compat_text,
                runtime_css_insertions: &mut expansion.runtime_css_insertions,
                page_existence: delayed_page_existence.as_ref(),
            },
        )?;
        Ok(expansion)
    }

    #[allow(clippy::too_many_arguments)]
    async fn prefetch_shared_score_votes_groups(
        ctx: &ServiceContext<'_>,
        current_site_id: i64,
        requested_current_page_id: Option<i64>,
        viewer_user_id: Option<i64>,
        page_info: &ftml::data::PageInfo<'_>,
        url: super::super::super::UrlArguments<'_>,
        blocks: &[ListPagesBlock],
        remaining_content_rows: usize,
        listing_cache: &mut ListPagesListingCache,
        permission_cache: &mut BTreeMap<(i64, Option<i64>), bool>,
        score_filter_cache: &mut PageQueryScoreFilterCache,
        author_resolution_cache: &mut BTreeMap<
            super::super::ListPagesAuthorCacheKey,
            super::super::ResolvedListPagesAuthors,
        >,
    ) -> Result<BTreeMap<usize, FoundPages>> {
        let mut prefetched = BTreeMap::new();
        let current_page_id = requested_current_page_id.unwrap_or(0);

        struct GroupCandidate<'a> {
            block_idx: usize,
            plan: &'a ListPagesRenderPlan,
            any_tags: Vec<Cow<'static, str>>,
            categories: Vec<Cow<'static, str>>,
            included_categories_all: bool,
            page_parent: PageParentSelector<'a>,
            resolved_authors: super::super::ResolvedListPagesAuthors,
            scan_target: u64,
            fields: FoundPageFields,
        }

        let mut groups: BTreeMap<String, Vec<GroupCandidate<'_>>> = BTreeMap::new();
        for (block_idx, block) in blocks.iter().enumerate() {
            let ListPagesBlockPlan::Render(plan) = &block.plan else {
                continue;
            };
            let args = &plan.arguments;
            if plan.batch_key.is_some()
                || args.rss_only
                || args.limit == Some(0)
                || args.count_pages_per_page == Some(0)
                || args.current_page_only
                || args.creation_date_current_page
                || args.update_date_current_page
                || args.score_equals_current_page
                || args.votes_equals_current_page
                || !args.link_to.is_empty()
                || args.same_visible_tags
                || args.exact_visible_tags
                || args.relative_range.is_some()
                || !args.data_form_fields.is_empty()
                || matches!(
                    args.order.as_ref().map(|o| &o.property),
                    Some(OrderProperty::Random)
                )
            {
                continue;
            }
            if requested_current_page_id.is_none()
                && (args.exclude_current_page_author
                    || matches!(args.page_parent, PageParentSelector::DifferentParents))
            {
                continue;
            }

            let mut any_tags = args.any_tags.clone();
            any_tags.extend(args.default_tags.iter().cloned());

            let (category_all, include_current_category) =
                if args.category_selector_present {
                    (args.category_all, args.include_current_category)
                } else {
                    (false, true)
                };
            let categories = if include_current_category && !category_all {
                Self::categories_with_current_page_category(
                    args.categories.clone(),
                    page_info,
                )
            } else {
                args.categories.clone()
            };

            let resolved_authors = Self::resolve_list_pages_authors_cached(
                ctx,
                current_site_id,
                current_page_id,
                &args.authors,
                args.author_filter_present,
                args.exclude_current_page_author,
                author_resolution_cache,
            )
            .await?;

            let per_page = args
                .count_pages_per_page
                .unwrap_or(DEFAULT_LISTPAGES_PER_PAGE)
                .clamp(1, MAX_LISTPAGES_RENDER_LIMIT);
            let url_page = url.page_for_prefix(args.url_attr_prefix.as_deref());
            let offset = if let Some(raw_offset) = args.offset_beyond_render_window {
                if url_page.unwrap_or(1) > 1 {
                    (raw_offset % per_page) as u32
                } else {
                    u32::MAX
                }
            } else {
                args.offset
            };
            let query_limit =
                list_pages_row_scan_target(args.limit, offset, args.exclude_current_page);
            let query_target = if plan.template.uses_content()
                && !render_page_query_uses_single_scan(args.order.clone())
            {
                list_pages_content_query_target(
                    query_limit,
                    per_page,
                    remaining_content_rows,
                    offset,
                    args.exclude_current_page,
                    true,
                )
            } else {
                query_limit
            };
            let scan_target = list_pages_scan_target(query_target);

            let mut fields = plan.template.fields();
            fields.tags = true;
            fields.page_category_id = true;
            fields.slug |= list_pages_body_uses_first_image(plan.template.body());
            fields.revision_count |= matches!(
                args.order.as_ref().map(|o| &o.property),
                Some(OrderProperty::Revisions)
            );

            let static_parent_refs = args
                .static_parent_fullname
                .as_ref()
                .map(|p| vec![Reference::Slug(Cow::Borrowed(p.as_ref()))]);
            let page_parent = match static_parent_refs {
                Some(refs) => PageParentSelector::HasParents(refs),
                None => args.page_parent.clone(),
            };

            let key_query = PageQuery {
                current_page_id,
                current_site_id,
                queried_site_id: None,
                page_type: args.page_type,
                categories: CategoriesSelector {
                    included_categories: if category_all {
                        IncludedCategories::All
                    } else {
                        IncludedCategories::List(&categories)
                    },
                    excluded_categories: &args.excluded_categories,
                },
                tags: TagCondition {
                    any_present: &any_tags,
                    all_present: &args.all_tags,
                    none_present: &args.no_tags,
                    untagged: args.untagged,
                },
                page_parent: page_parent.clone(),
                contains_outgoing_links: &[],
                creation_date: args.creation_date,
                update_date: args.update_date,
                author: resolved_authors.as_selector(),
                score: &[],
                votes: &[],
                offset: 0,
                name: args.name_pattern.clone(),
                slug: args.slug.clone(),
                slugs: &[],
                data_form_fields: &[],
                order: args.order.clone(),
                candidate_limit: if !matches!(
                    args.order.as_ref().map(|o| &o.property),
                    Some(OrderProperty::Score | OrderProperty::DataFormFieldName { .. })
                ) {
                    None
                } else {
                    Some(u64::from(MAX_LISTPAGES_RENDER_SCAN_ROWS))
                },
                pagination: PaginationSelector::default(),
                fields: FoundPageFields::default(),
            };
            let group_key = format!(
                "{}|exc={}",
                list_pages_canonical_query_debug(&key_query),
                args.exclude_current_page
            );
            groups.entry(group_key).or_default().push(GroupCandidate {
                block_idx,
                plan,
                any_tags,
                categories,
                included_categories_all: category_all,
                page_parent,
                resolved_authors,
                scan_target,
                fields,
            });
        }

        for (_, candidates) in groups {
            if candidates.len() < 2 {
                continue;
            }
            let distinct_score_votes: BTreeSet<String> = candidates
                .iter()
                .map(|c| {
                    format!("{:?}|{:?}", c.plan.arguments.score, c.plan.arguments.votes)
                })
                .collect();
            if distinct_score_votes.len() < 2 {
                continue;
            }

            let score_slices: Vec<&[_]> = candidates
                .iter()
                .map(|c| c.plan.arguments.score.as_slice())
                .collect();
            let votes_slices: Vec<&[_]> = candidates
                .iter()
                .map(|c| c.plan.arguments.votes.as_slice())
                .collect();
            let superset_score = superset_score_selectors(&score_slices);
            let superset_votes = superset_score_selectors(&votes_slices);

            let score_varies = candidates
                .iter()
                .map(|c| format!("{:?}", c.plan.arguments.score))
                .collect::<BTreeSet<_>>()
                .len()
                > 1;
            let votes_varies = candidates
                .iter()
                .map(|c| format!("{:?}", c.plan.arguments.votes))
                .collect::<BTreeSet<_>>()
                .len()
                > 1;

            let max_scan_target = candidates
                .iter()
                .map(|c| c.scan_target)
                .max()
                .unwrap_or(MAX_LISTPAGES_RENDER_LIMIT);
            let mut union_fields = FoundPageFields::default();
            for c in &candidates {
                union_found_page_fields(&mut union_fields, &c.fields);
            }

            let first = &candidates[0];
            let first_args = &first.plan.arguments;
            let superset_query = PageQuery {
                current_page_id,
                current_site_id,
                queried_site_id: None,
                page_type: first_args.page_type,
                categories: CategoriesSelector {
                    included_categories: if first.included_categories_all {
                        IncludedCategories::All
                    } else {
                        IncludedCategories::List(&first.categories)
                    },
                    excluded_categories: &first_args.excluded_categories,
                },
                tags: TagCondition {
                    any_present: &first.any_tags,
                    all_present: &first_args.all_tags,
                    none_present: &first_args.no_tags,
                    untagged: first_args.untagged,
                },
                page_parent: first.page_parent.clone(),
                contains_outgoing_links: &[],
                creation_date: first_args.creation_date,
                update_date: first_args.update_date,
                author: first.resolved_authors.as_selector(),
                score: &superset_score,
                votes: &superset_votes,
                offset: 0,
                name: first_args.name_pattern.clone(),
                slug: first_args.slug.clone(),
                slugs: &[],
                data_form_fields: &[],
                order: first_args.order.clone(),
                candidate_limit: if !matches!(
                    first_args.order.as_ref().map(|o| &o.property),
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
                fields: union_fields,
            };

            let target_usize = max_scan_target.min(usize::MAX as u64) as usize;
            let found = RenderRuntime::for_viewer(ctx, viewer_user_id)
                .find_viewable_list_pages_rows(
                    superset_query.clone(),
                    target_usize,
                    permission_cache,
                    Some(score_filter_cache),
                )
                .await?;
            if page_query_cap_requires_original_module(&found.metadata) {
                continue;
            }

            let superset_scan_exhausted =
                found.scan_complete && found.pages.pages.len() < target_usize;
            let total_key_for = |c: &GroupCandidate<'_>| {
                let c_args = &c.plan.arguments;
                let mut c_query = superset_query.clone();
                c_query.score = &c_args.score;
                c_query.votes = &c_args.votes;
                list_pages_total_match_key(
                    viewer_user_id,
                    &c_query,
                    false,
                    &BTreeSet::new(),
                    None,
                    current_page_id,
                    c_args.exclude_current_page,
                )
            };
            let superset_ids: Vec<i64> =
                found.pages.pages.iter().map(|r| r.page_id).collect();
            let exact_scores = if score_varies {
                fetch_exact_scores_bulk(ctx, &superset_ids).await?
            } else {
                BTreeMap::new()
            };
            let exact_votes = if votes_varies {
                PageQueryService::effective_vote_counts(ctx, &superset_ids).await?
            } else {
                BTreeMap::new()
            };

            for c in &candidates {
                let c_args = &c.plan.arguments;
                let mut matched_rows: Vec<_> = found
                    .pages
                    .pages
                    .iter()
                    .filter(|r| {
                        let score_ok = !score_varies
                            || exact_scores
                                .get(&r.page_id)
                                .is_some_and(|s| s.matches_all(&c_args.score));
                        let votes_ok = !votes_varies
                            || exact_votes.get(&r.page_id).is_some_and(|v| {
                                exact_votes_matches_all(*v, &c_args.votes)
                            });
                        score_ok && votes_ok
                    })
                    .cloned()
                    .collect();

                let c_target = c.scan_target.min(usize::MAX as u64) as usize;
                if superset_scan_exhausted || matched_rows.len() >= c_target {
                    if !superset_scan_exhausted {
                        matched_rows.truncate(c_target);
                    }
                    if superset_scan_exhausted && c.plan.template.uses_total() {
                        let total_count = matched_rows
                            .iter()
                            .filter(|r| {
                                !c_args.exclude_current_page
                                    || r.page_id != current_page_id
                            })
                            .count();
                        listing_cache.cache_exact_total(total_key_for(c), total_count);
                    }
                    prefetched.insert(
                        c.block_idx,
                        FoundPages {
                            pages: matched_rows,
                        },
                    );
                }
            }

            if !superset_scan_exhausted
                && candidates.iter().any(|c| c.plan.template.uses_total())
            {
                let mut total_superset_query = superset_query.clone();
                total_superset_query.pagination.limit =
                    Some(u64::from(MAX_LISTPAGES_RENDER_SCAN_ROWS));
                total_superset_query.fields = FoundPageFields {
                    page_category_id: true,
                    ..FoundPageFields::default()
                };
                let total_found = RenderRuntime::for_viewer(ctx, viewer_user_id)
                    .find_viewable_count_pages_rows_unordered(
                        total_superset_query,
                        MAX_LISTPAGES_RENDER_SCAN_ROWS as usize,
                        permission_cache,
                    )
                    .await?;
                if !page_query_cap_requires_original_module(&total_found.metadata)
                    && total_found.sample.is_complete()
                {
                    let total_pages = total_found.sample.into_pages().pages;
                    let total_ids: Vec<i64> =
                        total_pages.iter().map(|r| r.page_id).collect();
                    let total_scores = if score_varies {
                        fetch_exact_scores_bulk(ctx, &total_ids).await?
                    } else {
                        BTreeMap::new()
                    };
                    let total_votes = if votes_varies {
                        PageQueryService::effective_vote_counts(ctx, &total_ids).await?
                    } else {
                        BTreeMap::new()
                    };
                    for c in &candidates {
                        if !c.plan.template.uses_total() {
                            continue;
                        }
                        let c_args = &c.plan.arguments;
                        let count = total_pages
                            .iter()
                            .filter(|r| {
                                (!c_args.exclude_current_page
                                    || r.page_id != current_page_id)
                                    && (!score_varies
                                        || total_scores.get(&r.page_id).is_some_and(
                                            |s| s.matches_all(&c_args.score),
                                        ))
                                    && (!votes_varies
                                        || total_votes.get(&r.page_id).is_some_and(|v| {
                                            exact_votes_matches_all(*v, &c_args.votes)
                                        }))
                            })
                            .count();
                        listing_cache.cache_exact_total(total_key_for(c), count);
                    }
                }
            }

            for c in &candidates {
                if c.plan.template.uses_total()
                    && prefetched.contains_key(&c.block_idx)
                    && listing_cache.exact_total(&total_key_for(c)).is_none()
                {
                    prefetched.remove(&c.block_idx);
                }
            }
        }

        Ok(prefetched)
    }
}

#[cfg(test)]
mod tests {
use super::super::super::{ListPagesExpansionBudget, ListPagesPagerRoute};
use super::*;
use crate::models::{page, page_category, page_revision};
use crate::services::context::test_database::{TestDatabase, TestRuntime, row};
use crate::services::context::test_state::{
    sample_category, sample_page, sample_revision, sample_site,
};
use crate::services::render::compat::text_fragments::CompatTextFragments;
use crate::services::render::render_budget::RenderCostBudget;
use crate::services::render::runtime::IncludeSourceCache;
use crate::services::render::service::IncludeExpansionBudget;
use crate::services::render::url_arguments::UrlArguments;
use crate::types::{Action, Resource};
use ftml::data::{PageInfo, ScoreValue};
use ftml::layout::Layout;
use ftml::settings::{WikitextMode, WikitextSettings};

const UNSET_PAGE: PageInfo<'static> = PageInfo {
    page: Cow::Borrowed("current"),
    category: None,
    site: Cow::Borrowed("test-site"),
    title: Cow::Borrowed("Current"),
    alt_title: None,
    score: ScoreValue::Integer(0),
    tags: Vec::new(),
    language: Cow::Borrowed("en"),
};

struct Render<'a> {
    page_info: PageInfo<'a>,
    settings: WikitextSettings,
    site_id: Option<i64>,
    page_id: Option<i64>,
    viewer: Option<i64>,
    url: UrlArguments<'a>,
    depth: usize,
    budget: ListPagesExpansionBudget,
}

impl Default for Render<'_> {
    fn default() -> Self {
        Render {
            page_info: UNSET_PAGE,
            settings: WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot),
            site_id: Some(1),
            page_id: None,
            viewer: None,
            url: UrlArguments::default(),
            depth: 0,
            budget: ListPagesExpansionBudget::new(),
        }
    }
}

impl Render<'_> {
    async fn expansion(
        &mut self,
        ctx: &ServiceContext<'_>,
        source: &str,
    ) -> Result<ListPagesExpansion> {
        let mut html = CompatHtmlFragments::new(source);
        let mut text = CompatTextFragments::new(source);
        let mut expansion =
            RenderService::expand_list_pages_nested(ListPagesNestedExpansionArgs {
                call: ListPagesExpansionArgs {
                    ctx,
                    wikitext: source.to_owned(),
                    page_info: &self.page_info,
                    settings: &self.settings,
                    compat_html: &mut html,
                    include_source_cache: &mut IncludeSourceCache::default(),
                    compat_text: &mut text,
                    options: ListPagesExpansionOptions {
                        current_site_id: self.site_id,
                        current_page_id: self.page_id,
                        current_page_data_form_values: None,
                        page_preview: false,
                        viewer_user_id: self.viewer,
                        include_budget: IncludeExpansionBudget::new(10, false),
                        render_cost_budget: RenderCostBudget::new_default(),
                        url: self.url,
                        pager_route: ListPagesPagerRoute::SavedPage,
                    },
                },
                expansion_budget: &mut self.budget,
                seen: &mut BTreeSet::new(),
                depth: self.depth,
            })
            .await?;
        expansion.wikitext =
            text.restore(&html.restore(&text.restore(&expansion.wikitext)));
        Ok(expansion)
    }

    async fn html(mut self, runtime: &TestRuntime, source: &str) -> String {
        self.expansion(&runtime.ctx(), source)
            .await
            .unwrap()
            .wikitext
    }
}

fn page(page_id: i64, slug: &str) -> page::Model {
    page::Model {
        page_id,
        slug: slug.to_owned(),
        latest_revision_id: Some(page_id + 100),
        ..sample_page()
    }
}

fn revision(page_id: i64, title: &str) -> page_revision::Model {
    page_revision::Model {
        page_id,
        revision_id: page_id + 100,
        title: title.to_owned(),
        ..sample_revision()
    }
}

fn site(pages: impl IntoIterator<Item = page::Model>) -> TestDatabase {
    TestDatabase::new()
        .grants([(Resource::Page, Action::View)])
        .rows("SELECT \"page\".\"page_id\"", pages)
        .rows("FROM \"site\"", [sample_site()])
        .rows("FROM \"page_category\"", [sample_category("_default")])
}

fn two_pages() -> TestDatabase {
    site([page(10, "first"), page(11, "second")]).rows(
        "FROM \"page_revision\"",
        [revision(10, "First"), revision(11, "Second")],
    )
}

async fn probe_one(db: TestDatabase, mut render: Render<'_>, source: &str) {
    let runtime = db.start().await;
    let out = render.expansion(&runtime.ctx(), source).await;
    eprintln!("PROBE {:.250}", source.replace('\n', "~"));
    match out {
        Ok(e) => eprintln!(
            "PROBE   => {:?} inc {} {} url {} css {}",
            e.wikitext.chars().take(900).collect::<String>(),
            e.included_pages.len(),
            e.expanded_include_count,
            e.url_offset_content_bytes,
            e.runtime_css_insertions.len()
        ),
        Err(e) => eprintln!("PROBE   ERR {}", format!("{e:?}").replace('\n', "~")),
    }
    for sql in runtime.statements() {
        let t = sql.replace('\n', " ");
        let from = t.find("FROM ").unwrap_or(0);
        eprintln!(
            "PROBE     sql {:.25} .. {:.260}",
            t,
            &t[from..].chars().take(260).collect::<String>()
        );
    }
}

#[tokio::test]
async fn probe() {
    for source in [
        "[[module ListPages category=\"_default\"]]\n%%name%%\n[[/module]]\nb",
        "[[module ListPages order=\"bogus\"]]\nx\n[[/module]] tail",
        "[[module ListPages tags=\"==x\"]]\nx\n[[/module]] tail",
        "[[module ListPages parent=\"@URL|@URL|x\"]]\nx\n[[/module]] tail",
        "[[module ListPages _a=\"@URL|@URL|x\"]]\nx\n[[/module]] tail",
        "[[module ListPages]]\n  [[module CountPages]]%%total%%[[/module]]\nend\n[[/module]] tail",
        "[[module ListPages]]\n[[module CountPages]]\n%%total%%\n[[/module]]\n[[/module]] tail",
        "[[module ListPages]]\n%%bogus%%\n[[/module]] tail",
        "[[module ListPages wrapper=\"no\"]]\n%%total%%\n[[/module]] tail",
        "[[module ListPages]]\n%%total%%\n[[/module]] tail",
        "[[module ListPages category=\"ghost\" separate=\"no\" prependLine=\"top\"]]\n%%name%%\n[[/module]]\nb",
        "[[module ListPages tags=\"{$x}\" separate=\"no\" prependLine=\"top\"]]\n%%name%%\n[[/module]] tail",
        "[[module ListPages tags=\"{$x}\" separate=\"no\" prependLine=\"top\"]]\n[[image a.png?%%bogus%%]]\n[[/module]] tail",
        "[[module ListPages range=\".\" separate=\"no\" prependLine=\"top\"]]\n%%name%%\n[[/module]] tail",
        "[[module ListPages name=\"first\"]]\n%%name%%/%%title%%\n[[/module]] mid [[module ListPages name=\"second\"]]\n%%name%%\n[[/module]] tail",
        "[[module ListPages name=\"first\"]]\n%%created_by_unix%%\n[[/module]] mid [[module ListPages name=\"second\"]]\n%%name%%\n[[/module]] tail",
        "[[module ListPages range=\".\" wrapper=\"no\" separate=\"no\"]]@@[[footnote]]x[[/footnote]]\n rest",
        "[[module ListPages]]\n[[code]]\nx\n[[/code]]\n[[/module]] tail",
        "[[module ListPages tags=&quot;a&quot;]]\n</p>x\n[[/module]] tail",
        "[[module ListPages wrapper=\"no\" separate=\"no\"]]\n* %%name%% [[[first]]]\n[[/module]] tail",
        "[[module ListPages wrapper=\"no\" separate=\"no\"]]\n%%name%% [[include box|a=[[[first]]]]] [[[third]]]\n[[/module]] tail",
        "[[module ListPages limit=\"1\" offset=\"@URL|0\"]]\n%%content%%\n[[/module]] tail",
    ] {
        let render = Render {
            url: UrlArguments {
                offset: Some(1),
                ..Default::default()
            },
            ..Default::default()
        };
        probe_one(two_pages(), render, source).await;
    }
    let content = || {
        two_pages().rows(
            "FROM \"text\"",
            [crate::services::context::test_state::sample_text(
                "[[module ListPages limit=\"1\"]]\n%%name%%\n[[/module]] [[[first]]] [[include box]]",
            )],
        )
    };
    for ajax in [false, true] {
        for source in [
            "[[module ListPages limit=\"1\"]]\n%%content%%\n[[/module]] tail",
            "[[module ListPages limit=\"1\"]]\n%%title%% %%content%%\n[[/module]] tail",
            "[[module ListPages limit=\"1\"]]\n[[module ListPages name=\"second\"]]\n%%name%% [[[first]]]\n[[/module]]\n[[/module]] tail",
        ] {
            let mut render = Render::default();
            if ajax {
                render.page_info.page = Cow::Borrowed("_ajax-module-connector");
            }
            probe_one(content(), render, source).await;
        }
    }
    for source in [
        "[[module ListPages rating=\">=5\"]]\n%%name%% %%total%%\n[[/module]]|[[module ListPages rating=\">=1\"]]\n%%name%%\n[[/module]]",
        "[[module ListPages votes=\">=5\"]]\n%%name%% %%total%%\n[[/module]]|[[module ListPages votes=\">=1\"]]\n%%name%%\n[[/module]]",
        "[[module ListPages order=\"rating\" rating=\">=5\"]]\n%%name%% %%total%%\n[[/module]]|[[module ListPages order=\"rating\" rating=\">=1\"]]\n%%name%%\n[[/module]]",
    ] {
        let score = |id: i64, sum: i64| {
            row([
                ("page_id", id.into()),
                ("is_stars", false.into()),
                ("score_sum", sum.into()),
                ("score_count", 1_i64.into()),
            ])
        };
        let votes = |id: i64, n: i64| {
            row([("page_id", id.into()), ("effective_votes", n.into())])
        };
        let db = TestDatabase::new()
            .rows("AS score_sum", [score(10, 7), score(11, 2)])
            .rows("AS effective_votes", [votes(10, 7), votes(11, 2)])
            .grants([(Resource::Page, Action::View)])
            .rows(
                "SELECT \"page\".\"page_id\"",
                [page(10, "first"), page(11, "second")],
            )
            .rows("FROM \"site\"", [sample_site()])
            .rows("FROM \"page_category\"", [sample_category("_default")]);
        probe_one(db, Render::default(), source).await;
    }
    panic!("probe");
}
}
