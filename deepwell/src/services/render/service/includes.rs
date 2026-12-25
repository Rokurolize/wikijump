/*
 * services/render/service/includes.rs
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

use super::super::include_resolution::resolve_cross_site_fullnames;
use super::super::runtime::{IncludeFetchOutcome, IncludeLookup};
use super::{
    AttachmentOwner, AttachmentVariableOwners, AuthorizedIncludeSource,
    CachedIncludeExpansion, CompatTextFragments, Config, Cow, Error, ErrorType, ExnError,
    FetchedPage, Future, IncludeArguments, IncludeMode, IncludeRef, IncludeSourceCache,
    Includer, MAX_INCLUDE_EXPANSION_DEPTH, PageInfo, PageRef, Pin, PreparedIncluder,
    RenderRuntime, RenderService, Result, ServiceContext, TextHash, VariableMap,
    WIKIDOT_INCLUDE_OPEN_REGEX, WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL, WikitextSettings,
    align_include_directive_ranges, collect_include_display_pages,
    collect_missing_include_replacements, enclosed_iftags_ranges,
    expand_malformed_include_targets, extract_include_targets, ftml, k12_hash,
    prepare_include_source_variables_and_comment_branches,
    protect_forwarded_attachment_variables, protect_include_variables,
    protect_messy_includes, qualify_included_relative_image_attachments,
    qualify_relative_image_variable_attachments, remove_enclosed_iftags_markers,
    remove_nested_include_boundaries, resolve_gate_bearing_div_heads,
    restore_messy_includes, select_included_metacomponent_documentation,
    unprotect_include_variables, wikidot_no_such_include_replacement,
};

pub(in crate::services::render) fn public_include_expansion_limit(
    config: &Config,
) -> usize {
    config.public_max_include_expansions
}

pub(in crate::services::render) fn corpus_include_expansion_limit(
    config: &Config,
) -> usize {
    config.corpus_max_include_expansions
}

impl RenderService {
    pub(in crate::services::render) async fn expand_includes(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        page_info: &PageInfo<'_>,
        current_site_slug: &str,
        settings: &WikitextSettings,
        options: IncludeExpansionOptions<'_>,
    ) -> Result<IncludeExpansion> {
        let IncludeExpansionOptions {
            current_site_id,
            source_attachment_owner,
            source_cache,
            compat_text,
            enable_legacy_includes,
            expand_wikidot_image_blocks,
            omit_iftags_branches,
            budget,
            render_cost_budget,
            include_mode,
        } = options;
        let Some(current_site_id) = current_site_id else {
            return Ok(IncludeExpansion {
                wikitext,
                included_pages: Vec::new(),
                expanded_include_count: 0,
            });
        };

        if !settings.enable_page_syntax
            || !enable_legacy_includes
            || !include_mode.allows_any()
        {
            return Ok(IncludeExpansion {
                wikitext,
                included_pages: Vec::new(),
                expanded_include_count: 0,
            });
        }

        let mut wikitext = wikitext;
        let protected_messy = if !include_mode.allows_messy() {
            protect_messy_includes(&mut wikitext)
        } else {
            false
        };
        if let Some(owner) = source_attachment_owner.as_ref() {
            qualify_included_relative_image_attachments(
                &mut wikitext,
                &owner.site_slug,
                &owner.page_slug,
            );
        }

        let mut expansion = Self::expand_includes_for_site(
            ctx,
            wikitext,
            IncludeExpansionContext {
                current_site_id,
                current_site_slug: current_site_slug.to_owned(),
                imported_source_site: None,
                attachment_owner: source_attachment_owner,
                page_info,
                settings,
                omit_iftags_branches,
                expand_wikidot_image_blocks,
                max_total_includes: budget.maximum,
                render_cost_budget,
                raw_zone: false,
            },
            source_cache,
            compat_text,
            0,
            budget.remaining,
        )
        .await?;
        remove_enclosed_iftags_markers(&mut expansion.wikitext);
        source_cache
            .attachment_provenance
            .restore_unresolved(&mut expansion.wikitext);
        unprotect_include_variables(&mut expansion.wikitext);
        if protected_messy {
            restore_messy_includes(&mut expansion.wikitext);
        }

        Ok(expansion)
    }

    pub(in crate::services::render) fn expand_includes_for_site<
        'a,
        'ctx: 'a,
        Context: Sync,
    >(
        ctx: &'ctx Context,
        wikitext: String,
        expansion_context: IncludeExpansionContext<'a>,
        include_source_cache: &'a mut IncludeSourceCache,
        compat_text: &'a mut CompatTextFragments,
        depth: usize,
        mut remaining_includes: usize,
    ) -> Pin<Box<dyn Future<Output = Result<IncludeExpansion>> + Send + 'a>>
    where
        for<'runtime> &'runtime RenderRuntime<'ctx, Context>: IncludeLookup,
    {
        Box::pin(async move {
            let runtime = RenderRuntime::new(ctx);
            let mut wikitext = wikitext;
            Self::normalize_wikidot_multiline_includes(&mut wikitext);
            if expansion_context.settings.layout.legacy() {
                expand_malformed_include_targets(
                    &mut wikitext,
                    expansion_context.page_info.language.as_ref(),
                );
            }
            if expansion_context.omit_iftags_branches {
                Self::prepare_wikidot_conditionals_before_include_expansion_for_page_preview(
                    &mut wikitext,
                    compat_text,
                    depth,
                );
            } else {
                Self::prepare_wikidot_conditionals_before_include_expansion_with_mode(
                    &mut wikitext,
                    expansion_context.page_info,
                    compat_text,
                    depth,
                    expansion_context.raw_zone,
                );
            }
            Self::mask_wikidot_literal_include_markers(&mut wikitext);
            let image_block_included_pages = if expansion_context
                .expand_wikidot_image_blocks
                && expansion_context.current_site_slug
                    == expansion_context.page_info.site.as_ref()
            {
                Self::expand_wikidot_image_block_includes_with_provenance(
                    &mut wikitext,
                    expansion_context.page_info,
                    expansion_context.attachment_owner.as_ref().map(|owner| {
                        (owner.site_slug.as_str(), owner.page_slug.as_str())
                    }),
                    Some(&include_source_cache.attachment_provenance),
                )
            } else {
                Vec::new()
            };

            if !has_include_opening_candidate(&wikitext) {
                Self::unmask_wikidot_literal_include_markers(&mut wikitext);
                charge_include_expansion_residue(
                    &expansion_context.render_cost_budget,
                    compat_text,
                    &wikitext,
                    0,
                    depth,
                )?;
                protect_include_variables(&mut wikitext);
                return Ok(IncludeExpansion {
                    wikitext,
                    included_pages: image_block_included_pages,
                    expanded_include_count: 0,
                });
            }

            let settings = expansion_context.settings;
            let language = expansion_context.page_info.language.as_ref();
            let collect = |text: &str| -> Result<_> {
                let mut includes = Vec::new();
                ftml::include(
                    text,
                    settings,
                    CollectingIncluder {
                        includes: &mut includes,
                        language,
                    },
                    include_error,
                )?;
                Ok(includes)
            };
            let mut targets = Vec::new();
            let mut includes = if let Some((rewritten, selectors)) =
                extract_include_targets(&wikitext, settings)
            {
                let parsed = collect(&rewritten)?;
                if selectors.iter().any(|target| target.revision.is_some())
                    && !selectors
                        .iter()
                        .map(|target| &target.page)
                        .eq(parsed.iter().map(IncludeRef::page_ref))
                {
                    collect(&wikitext)?
                } else {
                    wikitext = rewritten;
                    targets = selectors;
                    parsed
                }
            } else {
                collect(&wikitext)?
            };
            let mut include_display_pages = collect_include_display_pages(&wikitext);

            if includes.is_empty() {
                let mut wikitext = wikitext;
                Self::unmask_wikidot_literal_include_markers(&mut wikitext);
                charge_include_expansion_residue(
                    &expansion_context.render_cost_budget,
                    compat_text,
                    &wikitext,
                    0,
                    depth,
                )?;
                protect_include_variables(&mut wikitext);
                return Ok(IncludeExpansion {
                    wikitext,
                    included_pages: image_block_included_pages,
                    expanded_include_count: 0,
                });
            }

            let includes_enclosed = include_enclosure_flags(
                &wikitext,
                &includes,
                depth,
                expansion_context.raw_zone,
            );

            if depth >= MAX_INCLUDE_EXPANSION_DEPTH {
                Self::unmask_wikidot_literal_include_markers(&mut wikitext);
                protect_unexpanded_include_openings(&mut wikitext);
                charge_include_expansion_residue(
                    &expansion_context.render_cost_budget,
                    compat_text,
                    &wikitext,
                    0,
                    depth,
                )?;
                protect_include_variables(&mut wikitext);
                return Ok(IncludeExpansion {
                    wikitext,
                    included_pages: image_block_included_pages,
                    expanded_include_count: 0,
                });
            }

            if settings.layout.legacy() {
                resolve_cross_site_fullnames(&mut includes, &mut include_display_pages);
            }

            runtime
                .prefetch_include_sources(
                    expansion_context.current_site_id,
                    &includes,
                    &targets,
                    expansion_context.imported_source_site.as_deref(),
                    include_source_cache,
                )
                .await?;

            let scope_key = if includes.is_empty() {
                String::new()
            } else {
                expansion_context.scope_key()
            };
            let mut fetched_pages = Vec::with_capacity(includes.len());
            let mut missing_sites = Vec::with_capacity(includes.len());
            let mut nested_included_pages = Vec::with_capacity(includes.len());
            let mut nested_include_counts = Vec::with_capacity(includes.len());
            let mut accounted_child_bytes = 0usize;

            for (index, include) in includes.iter().enumerate() {
                if let Err(error) = expansion_context
                    .render_cost_budget
                    .charge(1, "include expansion")
                {
                    return Err(Error::new(error.to_string(), ErrorType::Render).into());
                }
                if remaining_includes == 0 {
                    return Err(Error::new(
                        format!(
                            "include expansion exceeded maximum total includes {}",
                            expansion_context.max_total_includes,
                        ),
                        ErrorType::Render,
                    )
                    .into());
                }
                remaining_includes -= 1;

                let callsite_owner = Self::include_attachment_owner(&expansion_context);
                let mut attachment_variable_owners = AttachmentVariableOwners::new();
                let variables = include
                    .variables()
                    .iter()
                    .map(|(name, value)| {
                        if let Some((decoded, owner)) =
                            include_source_cache.attachment_provenance.decode(value)
                        {
                            attachment_variable_owners
                                .insert(name.to_string(), owner.clone());
                            (Cow::Owned(name.to_string()), Cow::Owned(decoded.clone()))
                        } else {
                            attachment_variable_owners
                                .insert(name.to_string(), callsite_owner.clone());
                            (Cow::Owned(name.to_string()), Cow::Owned(value.to_string()))
                        }
                    })
                    .collect::<VariableMap<'static>>();
                let arguments = include
                    .arguments()
                    .iter()
                    .map(|(name, value)| {
                        let decoded = include_source_cache
                            .attachment_provenance
                            .decode(value)
                            .map(|(decoded, _)| decoded.as_str())
                            .unwrap_or(value.as_ref());
                        (Cow::Owned(name.to_string()), Cow::Owned(decoded.to_owned()))
                    })
                    .collect::<IncludeArguments<'static>>();
                let include = IncludeRef::with_arguments(
                    include.page_ref().clone(),
                    variables,
                    arguments,
                );

                let target = targets.get(index);
                let revision = target.and_then(|target| target.revision);
                let (source, site_missing) = match runtime
                    .fetch_include_source(
                        expansion_context.current_site_id,
                        &expansion_context.current_site_slug,
                        include.page_ref(),
                        revision,
                        expansion_context.imported_source_site.as_deref(),
                        include_source_cache,
                    )
                    .await?
                {
                    IncludeFetchOutcome::Found(source) => (Some(source), false),
                    IncludeFetchOutcome::PageMissing => (None, false),
                    IncludeFetchOutcome::SiteMissing => (None, true),
                };

                let Some(mut source) = source else {
                    missing_sites.push(site_missing);
                    fetched_pages.push(revision.map(|number| {
                        let message = if crate::utils::locale_is_japanese(language) {
                            format!(
                                "インクルード先のリビジョン {number} は利用できません。"
                            )
                        } else {
                            format!("Included revision {number} is unavailable.")
                        };
                        format!("[[div class=\"error-block\"]]\n{message}\n[[/div]]")
                    }));
                    nested_included_pages.push(Vec::new());
                    nested_include_counts.push(0);
                    continue;
                };
                if let Some(selector) = target.and_then(|target| target.section.as_ref())
                {
                    source.wikitext = super::super::list_pages::content_sections::wikidot_content_section_by_selector(
                        &source.wikitext,
                        Some(selector),
                    );
                }

                let expansion_key = Self::include_expansion_key(
                    &include,
                    &attachment_variable_owners,
                    &source,
                    &scope_key,
                    includes_enclosed.get(index).copied().unwrap_or(true),
                    depth,
                );
                if let Some(cached) =
                    include_source_cache.expanded_include(&expansion_key)
                    && cached.expanded_include_count <= remaining_includes
                {
                    let cached_logical_len = compat_text
                        .logical_len(&cached.wikitext)
                        .unwrap_or(usize::MAX);
                    if let Err(error) =
                        expansion_context.render_cost_budget.charge_expanded_bytes(
                            cached_logical_len,
                            "cached include expansion",
                        )
                    {
                        return Err(
                            Error::new(error.to_string(), ErrorType::Render).into()
                        );
                    }
                    remaining_includes -= cached.expanded_include_count;
                    accounted_child_bytes =
                        accounted_child_bytes.saturating_add(cached_logical_len);
                    missing_sites.push(false);
                    fetched_pages.push(Some(cached.wikitext.clone()));
                    nested_included_pages.push(cached.included_pages.clone());
                    nested_include_counts.push(cached.expanded_include_count);
                    continue;
                }
                let fragments_before = compat_text.fragment_count();
                let provenance_before =
                    include_source_cache.attachment_provenance.entry_count();

                qualify_relative_image_variable_attachments(
                    &mut source.wikitext,
                    include.variables(),
                    &attachment_variable_owners,
                );
                protect_forwarded_attachment_variables(
                    &mut source.wikitext,
                    include.variables(),
                    &attachment_variable_owners,
                    &mut include_source_cache.attachment_provenance,
                );
                prepare_include_source_variables_and_comment_branches(
                    &mut source.wikitext,
                    &include,
                    expansion_context.page_info,
                    compat_text,
                )?;
                qualify_included_relative_image_attachments(
                    &mut source.wikitext,
                    &source.site_slug,
                    &source.page_slug,
                );
                select_included_metacomponent_documentation(&mut source.wikitext);

                let nested_raw_zone =
                    includes_enclosed.get(index).copied().unwrap_or(true);
                let nested_context =
                    expansion_context.for_nested_source(&source, nested_raw_zone);
                let expansion = Self::expand_includes_for_site(
                    ctx,
                    source.wikitext,
                    nested_context,
                    include_source_cache,
                    compat_text,
                    depth + 1,
                    remaining_includes,
                )
                .await?;
                if expansion.expanded_include_count > remaining_includes {
                    return Err(Error::new(
                        format!(
                            "include expansion exceeded maximum total includes {}",
                            expansion_context.max_total_includes,
                        ),
                        ErrorType::Render,
                    )
                    .into());
                }
                remaining_includes -= expansion.expanded_include_count;
                nested_include_counts.push(expansion.expanded_include_count);

                let mut nested_wikitext = expansion.wikitext;
                if nested_raw_zone {
                    Self::prepare_wikidot_conditionals_for_include_expansion_with_mode(
                        &mut nested_wikitext,
                        expansion_context.page_info,
                        compat_text,
                        true,
                    );
                } else {
                    Self::prepare_wikidot_conditionals_for_include_expansion(
                        &mut nested_wikitext,
                        expansion_context.page_info,
                        compat_text,
                    );
                }
                // Included pages can carry gate-bearing div heads too
                // (component:toggle-sidebar-bhl L81). Resolve those before
                // the include is spliced, so ftml does not parse them as
                // junk links.
                resolve_gate_bearing_div_heads(
                    &mut nested_wikitext,
                    compat_text,
                    &expansion_context.page_info.tags,
                );
                remove_nested_include_boundaries(&mut nested_wikitext);
                if compat_text.fragment_count() == fragments_before
                    && include_source_cache.attachment_provenance.entry_count()
                        == provenance_before
                {
                    include_source_cache.cache_expanded_include(
                        expansion_key,
                        CachedIncludeExpansion {
                            wikitext: nested_wikitext.clone(),
                            included_pages: expansion.included_pages.clone(),
                            expanded_include_count: expansion.expanded_include_count,
                        },
                    );
                }
                accounted_child_bytes = accounted_child_bytes.saturating_add(
                    compat_text
                        .logical_len(&nested_wikitext)
                        .unwrap_or(usize::MAX),
                );
                missing_sites.push(false);
                fetched_pages.push(Some(nested_wikitext));
                nested_included_pages.push(expansion.included_pages);
            }

            let missing_replacements = collect_missing_include_replacements(
                &includes,
                &fetched_pages,
                &missing_sites,
                &mut include_display_pages,
                compat_text,
                expansion_context.page_info.language.as_ref(),
            );
            let (mut expanded, _) = ftml::include(
                &wikitext,
                expansion_context.settings,
                PreparedIncluder {
                    pages: fetched_pages,
                    missing_replacements,
                    language: expansion_context.page_info.language.to_string(),
                },
                include_error,
            )?;

            Self::unmask_wikidot_literal_include_markers(&mut expanded);
            charge_include_expansion_residue(
                &expansion_context.render_cost_budget,
                compat_text,
                &expanded,
                accounted_child_bytes,
                depth,
            )?;
            protect_include_variables(&mut expanded);

            let mut included_pages = image_block_included_pages;
            let expanded_include_count =
                includes.len() + nested_include_counts.into_iter().sum::<usize>();
            for (include, nested_pages) in includes.into_iter().zip(nested_included_pages)
            {
                let (page_ref, _): (PageRef, VariableMap<'_>) = include.into();
                included_pages.push(page_ref);
                included_pages.extend(nested_pages);
            }

            Ok(IncludeExpansion {
                wikitext: expanded,
                included_pages,
                expanded_include_count,
            })
        })
    }

    pub(in crate::services::render) fn include_attachment_owner(
        context: &IncludeExpansionContext<'_>,
    ) -> AttachmentOwner {
        context.attachment_owner.clone().unwrap_or_else(|| {
            let page_slug = match context.page_info.category.as_deref() {
                Some(category) => format!("{category}:{}", context.page_info.page),
                None => context.page_info.page.to_string(),
            };
            AttachmentOwner {
                site_slug: context.current_site_slug.clone(),
                page_slug,
            }
        })
    }
}

#[derive(Debug)]
pub(in crate::services::render) struct IncludeExpansion {
    pub(in crate::services::render) wikitext: String,
    pub(in crate::services::render) included_pages: Vec<PageRef>,
    pub(in crate::services::render) expanded_include_count: usize,
}

#[derive(Debug)]
pub(in crate::services::render) struct IncludeExpansionOptions<'a> {
    pub(in crate::services::render) current_site_id: Option<i64>,
    pub(in crate::services::render) source_attachment_owner: Option<AttachmentOwner>,
    pub(in crate::services::render) source_cache: &'a mut IncludeSourceCache,
    pub(in crate::services::render) compat_text: &'a mut CompatTextFragments,
    pub(in crate::services::render) enable_legacy_includes: bool,
    pub(in crate::services::render) expand_wikidot_image_blocks: bool,
    pub(in crate::services::render) omit_iftags_branches: bool,
    pub(in crate::services::render) budget: IncludeExpansionBudget,
    pub(in crate::services::render) render_cost_budget:
        super::super::render_budget::SharedRenderCostBudget,
    pub(in crate::services::render) include_mode: IncludeMode,
}

#[derive(Clone, Copy, Debug)]
pub(in crate::services::render) struct IncludeExpansionBudget {
    pub(in crate::services::render) maximum: usize,
    pub(in crate::services::render) remaining: usize,
    pub(in crate::services::render) trusted_corpus_render: bool,
}

impl IncludeExpansionBudget {
    pub(in crate::services::render) fn new(
        maximum: usize,
        trusted_corpus_render: bool,
    ) -> Self {
        Self {
            maximum,
            remaining: maximum,
            trusted_corpus_render,
        }
    }

    pub(in crate::services::render) fn consume(&mut self, count: usize) {
        self.remaining = self.remaining.saturating_sub(count);
    }
}

#[derive(Debug)]
pub(in crate::services::render) struct IncludeExpansionContext<'a> {
    pub(super) current_site_id: i64,
    pub(super) current_site_slug: String,
    pub(super) imported_source_site: Option<String>,
    pub(super) attachment_owner: Option<AttachmentOwner>,
    pub(super) page_info: &'a PageInfo<'a>,
    pub(super) settings: &'a WikitextSettings,
    pub(super) omit_iftags_branches: bool,
    pub(super) expand_wikidot_image_blocks: bool,
    pub(super) max_total_includes: usize,
    pub(super) render_cost_budget: super::super::render_budget::SharedRenderCostBudget,
    pub(super) raw_zone: bool,
}

impl<'a> IncludeExpansionContext<'a> {
    pub(super) fn scope_key(&self) -> String {
        format!(
            "{}|{}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{}|{}|{}|{}",
            self.current_site_id,
            self.current_site_slug,
            self.imported_source_site,
            self.attachment_owner,
            self.page_info.page,
            self.page_info.category,
            self.page_info.site,
            self.page_info.tags,
            self.page_info.language,
            self.settings,
            self.omit_iftags_branches,
            self.expand_wikidot_image_blocks,
            self.max_total_includes,
            self.raw_zone,
        )
    }

    pub(super) fn for_nested_source(
        &self,
        source: &AuthorizedIncludeSource,
        raw_zone: bool,
    ) -> Self {
        Self {
            current_site_id: self.current_site_id,
            current_site_slug: self.current_site_slug.clone(),
            imported_source_site: source.source_site.clone(),
            attachment_owner: Some(AttachmentOwner {
                site_slug: source.site_slug.clone(),
                page_slug: source.page_slug.clone(),
            }),
            page_info: self.page_info,
            settings: self.settings,
            omit_iftags_branches: self.omit_iftags_branches,
            expand_wikidot_image_blocks: self.expand_wikidot_image_blocks,
            max_total_includes: self.max_total_includes,
            render_cost_budget: self.render_cost_budget.clone(),
            raw_zone: raw_zone || self.raw_zone,
        }
    }
}

pub(in crate::services::render) fn protect_unexpanded_include_openings(
    wikitext: &mut String,
) {
    if !has_include_opening_candidate(wikitext) {
        return;
    }
    let source = wikitext.clone();
    let insertions = WIKIDOT_INCLUDE_OPEN_REGEX
        .captures_iter(&source)
        .map(|captures| {
            captures
                .name("keyword")
                .expect("include keyword capture exists")
                .start()
        })
        .collect::<Vec<_>>();
    for start in insertions.into_iter().rev() {
        wikitext.insert_str(start, WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL);
    }
}

pub(in crate::services::render) fn restore_unexpanded_include_openings(
    wikitext: &mut String,
) {
    if wikitext.contains(WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL) {
        *wikitext = wikitext.replace(WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL, "");
    }
}

pub(in crate::services::render) fn charge_include_expansion_residue(
    render_cost_budget: &super::super::render_budget::SharedRenderCostBudget,
    compat_text: &CompatTextFragments,
    wikitext: &str,
    accounted_child_bytes: usize,
    depth: usize,
) -> Result<()> {
    if depth == 0 {
        return Ok(());
    }
    let logical_len = compat_text.logical_len(wikitext).unwrap_or(usize::MAX);
    let residue = logical_len.saturating_sub(accounted_child_bytes);
    render_cost_budget
        .charge_expanded_bytes(residue, "include variable expansion")
        .map_err(|error| Error::new(error.to_string(), ErrorType::Render).into())
}

impl RenderService {
    pub(in crate::services::render) fn include_expansion_key(
        include: &IncludeRef<'_>,
        owners: &AttachmentVariableOwners,
        source: &AuthorizedIncludeSource,
        scope_key: &str,
        raw_zone: bool,
        depth: usize,
    ) -> TextHash {
        let mut variable_parts = include
            .variables()
            .iter()
            .map(|(name, value)| format!("{name}\u{1f}{value}"))
            .collect::<Vec<_>>();
        variable_parts.sort_unstable();
        let argument_parts = include
            .arguments()
            .iter()
            .map(|(name, value)| format!("{name}\u{1f}{value}"))
            .collect::<Vec<_>>();
        let mut owner_parts = owners
            .iter()
            .map(|(name, owner)| format!("{name}\u{1f}{owner:?}"))
            .collect::<Vec<_>>();
        owner_parts.sort_unstable();
        k12_hash(
            format!(
                "{:?}|{}|{}|{}|{:?}|{}|{}|{:?}|{}|{}|{}",
                include.page_ref(),
                variable_parts.join("\u{1e}"),
                argument_parts.join("\u{1e}"),
                owner_parts.join("\u{1e}"),
                k12_hash(source.wikitext.as_bytes()),
                source.site_slug,
                source.page_slug,
                source.source_site,
                scope_key,
                raw_zone,
                depth,
            )
            .as_bytes(),
        )
    }
}

pub(in crate::services::render) fn include_enclosure_flags(
    wikitext: &str,
    includes: &[IncludeRef<'_>],
    _depth: usize,
    raw_zone: bool,
) -> Vec<bool> {
    if raw_zone {
        return vec![true; includes.len()];
    }
    let enclosed_bodies = enclosed_iftags_ranges(wikitext);
    let Some(directive_ranges) = align_include_directive_ranges(wikitext, includes)
    else {
        return vec![false; includes.len()];
    };
    directive_ranges
        .iter()
        .map(|range| {
            enclosed_bodies
                .iter()
                .any(|body| range.start >= body.start && range.end <= body.end)
        })
        .collect()
}

#[derive(Debug)]
pub(in crate::services::render) struct CollectingIncluder<'a> {
    pub(in crate::services::render) includes: &'a mut Vec<IncludeRef<'static>>,
    pub(in crate::services::render) language: &'a str,
}

impl<'a, 't> Includer<'t> for CollectingIncluder<'a> {
    type Error = ExnError;

    fn include_pages(
        &mut self,
        includes: &[IncludeRef<'t>],
    ) -> Result<Vec<FetchedPage<'t>>> {
        self.includes.extend(includes.iter().map(own_include_ref));

        Ok(includes
            .iter()
            .map(|include| FetchedPage {
                page_ref: include.page_ref().clone(),
                content: Some(Cow::Borrowed("")),
            })
            .collect())
    }

    fn no_such_include(&mut self, page_ref: &PageRef) -> Result<Cow<'t, str>> {
        Ok(wikidot_no_such_include_replacement(page_ref, self.language))
    }
}

pub(in crate::services::render) fn include_error() -> ExnError {
    Error::new(
        "include expansion returned mismatched page references",
        ErrorType::Render,
    )
    .into()
}

pub(in crate::services::render) fn own_include_ref(
    include: &IncludeRef<'_>,
) -> IncludeRef<'static> {
    let variables = include
        .variables()
        .iter()
        .map(|(key, value)| (Cow::Owned(key.to_string()), Cow::Owned(value.to_string())))
        .collect::<VariableMap<'static>>();
    let arguments = include
        .arguments()
        .iter()
        .map(|(key, value)| (Cow::Owned(key.to_string()), Cow::Owned(value.to_string())))
        .collect::<IncludeArguments<'static>>();

    IncludeRef::with_arguments(include.page_ref().clone(), variables, arguments)
        .with_spaced_empty_separator(include.has_spaced_empty_separator())
}

pub(in crate::services::render) fn has_include_opening_candidate(content: &str) -> bool {
    let bytes = content.as_bytes();
    let mut search = 0;
    while search + 1 < bytes.len() {
        let Some(offset) = content[search..].find("[[") else {
            return false;
        };
        let mut cursor = search + offset + 2;
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        if bytes
            .get(cursor..cursor.saturating_add(b"include".len()))
            .is_some_and(|name| name.eq_ignore_ascii_case(b"include"))
        {
            return true;
        }
        search = cursor.max(search + offset + 2);
    }
    false
}
