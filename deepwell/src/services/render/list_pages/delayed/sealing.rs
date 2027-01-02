#[cfg(test)]
use super::Range;
use super::{
    CompatHtmlFragments, DelayedInput, Error, ErrorType, GeneratedInput, GeneratedKind,
    GeneratedValue, InputSegment, ListPagesRuntimeTextRange, PageInfo,
    PendingDelayedListPagesOutput, PendingDelayedListPagesSlotValue, RenderService,
    Result, SealListPagesDelayedOutputParams, SealPendingListPagesDelayedOutputsParams,
    SlotBindings, SlotId, TextOrigin, WikitextMode, WikitextSettings, parse_delayed_list,
    register_generated_list_pages_html, strip_generated_list_pages_html_markers,
};
use crate::services::render::compat::preparation::{
    CssModuleEdit, RuntimeCssInsertion, extract_css_modules,
};
use crate::services::render::compat::wikidot_embed_video::normalize_wikidot_embed_no_match_html;
use crate::services::render::resource_handle::DeepwellRenderHandle;
use ftml::delayed::DelayedError;

#[cfg(test)]
pub(in crate::services::render) fn seal_list_pages_delayed_output(
    output: String,
    delayed_occurrences: Vec<(Range<usize>, GeneratedValue<'static>)>,
    runtime_text_ranges: Vec<ListPagesRuntimeTextRange>,
    delayed_html_fragments: Vec<CompatHtmlFragments>,
    page_info: &PageInfo<'_>,
    settings: &WikitextSettings,
    compat_html: &mut CompatHtmlFragments,
) -> Result<String> {
    seal_list_pages_delayed_output_with_mode(SealListPagesDelayedOutputParams {
        output,
        delayed_occurrences,
        runtime_text_ranges,
        delayed_html_fragments,
        page_info,
        settings,
        compat_html,
        block_output: true,
        list_pages_inline: false,
        page_existence: None,
    })
}

#[cfg(test)]
pub(in crate::services::render) fn seal_list_pages_delayed_output_with_mode(
    mut params: SealListPagesDelayedOutputParams<'_>,
) -> Result<String> {
    params.list_pages_inline = false;
    params.page_existence = None;
    seal_list_pages_delayed_output_with_modes(params).map(|(html, _styles)| html)
}

use ftml::render::html::HtmlRender;

fn seal_non_delayed_list_output(
    output: &str,
    page_info: &PageInfo<'_>,
    list_settings: &WikitextSettings,
    handle: &DeepwellRenderHandle<'_>,
) -> String {
    let tokens = ftml::tokenize(output);
    let (mut tree, _) = ftml::parse_owned(tokens, page_info, list_settings).into();
    if list_settings.list_pages_inline {
        let elements = std::mem::take(&mut tree.elements);
        tree.elements = elements
            .into_iter()
            .flat_map(|element| match element {
                ftml::tree::Element::Container(container)
                    if container.ctype() == ftml::tree::ContainerType::Paragraph =>
                {
                    (*container).into()
                }
                element => vec![element],
            })
            .collect();
    }
    let mut body = HtmlRender
        .render_with_handle(&tree, page_info, list_settings, handle)
        .body;
    if list_settings.layout == ftml::layout::Layout::Wikidot {
        crate::services::render::compat::wikidot_embed_video::normalize_wikidot_embed_no_match_html(
            &mut body,
        );
    }
    body
}

fn parse_typed_list_pages_stream<'a>(
    delayed_input: &'a DelayedInput<'a>,
    page_info: &'a PageInfo<'a>,
    list_settings: &'a WikitextSettings,
) -> Result<ftml::delayed::DelayedSyntaxTree<'a>> {
    parse_delayed_list(delayed_input, page_info, list_settings).map_err(|error| {
        Error::new(
            format!("failed to parse typed ListPages stream: {error}"),
            ErrorType::Render,
        )
        .into()
    })
}

fn typed_list_pages_bindings(
    bindings: Vec<(SlotId, GeneratedValue<'static>)>,
) -> Result<SlotBindings<'static>> {
    SlotBindings::new(bindings).map_err(|error| {
        Error::new(
            format!("invalid typed ListPages bindings: {error}"),
            ErrorType::Render,
        )
        .into()
    })
}

pub(super) fn seal_list_pages_delayed_output_with_modes(
    params: SealListPagesDelayedOutputParams<'_>,
) -> Result<(String, Vec<String>)> {
    seal_list_pages_delayed_output_with_modes_inner(params, true)
}

fn seal_list_pages_delayed_output_with_modes_inner(
    params: SealListPagesDelayedOutputParams<'_>,
    allow_legacy_generated_projection: bool,
) -> Result<(String, Vec<String>)> {
    let SealListPagesDelayedOutputParams {
        mut output,
        mut delayed_occurrences,
        mut runtime_text_ranges,
        delayed_html_fragments,
        page_info,
        settings,
        compat_html,
        block_output,
        list_pages_inline,
        page_existence,
    } = params;
    if output.is_empty()
        && delayed_occurrences.is_empty()
        && runtime_text_ranges.is_empty()
        && delayed_html_fragments.is_empty()
    {
        return Ok((String::new(), Vec::new()));
    }
    if !block_output
        && delayed_occurrences.is_empty()
        && runtime_text_ranges.is_empty()
        && delayed_html_fragments.is_empty()
    {
        return Ok((output, Vec::new()));
    }
    // The delayed render below is a separate ftml parse whose styles are
    // not reachable from here (SealedFragment exposes no styles), so CSS
    // modules in the output -- authored in the ListPages template or
    // brought in by an expanded include -- would be dropped. Extract them
    // with the same pass the top-level render uses and hand the styles to
    // the caller, which re-emits them as runtime CSS insertions. Removing
    // the blocks shifts the byte ranges the delayed segments are built
    // from, so remap them through the extraction edits; if a generated
    // range intersects a removed block, keep the block (and the old
    // behavior for this output) rather than corrupt the seal.
    let mut extracted_styles = Vec::new();
    if settings.enable_page_syntax {
        let backup = (
            output.clone(),
            delayed_occurrences.clone(),
            runtime_text_ranges.clone(),
        );
        let (styles, edits) =
            extract_css_modules(&mut output, page_info, settings, compat_html);
        if !edits.is_empty() {
            if remap_delayed_ranges_after_css_extraction(
                &edits,
                &mut delayed_occurrences,
                &mut runtime_text_ranges,
            ) {
                extracted_styles = styles;
            } else {
                output = backup.0;
                delayed_occurrences = backup.1;
                runtime_text_ranges = backup.2;
            }
        }
    }
    if settings.enable_page_syntax
        && delayed_occurrences.is_empty()
        && runtime_text_ranges.is_empty()
    {
        ftml::preprocess_for_layout_with_html_blocks(
            &mut output,
            settings.layout,
            settings.enable_html_blocks,
        );
    }
    if delayed_occurrences.is_empty() && runtime_text_ranges.is_empty() {
        output = register_generated_list_pages_html(output, compat_html);
    }
    // The steps above can leave nothing to parse: a block whose rows are
    // a lone CSS module (the component:af2024theme escaped-content
    // shape) carries no delayed occurrences or runtime ranges, so the
    // CSS extraction above removes the module whole and the layout
    // preprocessing then trims the whitespace around it, leaving an
    // empty output. Return the extracted styles with an empty body,
    // exactly as the fully-empty case at the top of this function does,
    // rather than handing the delayed parser an empty segment list,
    // which it rejects and so fails the whole page render.
    if output.is_empty()
        && delayed_occurrences.is_empty()
        && runtime_text_ranges.is_empty()
        && delayed_html_fragments.is_empty()
    {
        return Ok((String::new(), extracted_styles));
    }
    let mut list_settings =
        WikitextSettings::from_mode(WikitextMode::List, settings.layout);
    list_settings.enable_html_blocks = settings.enable_html_blocks;
    list_settings.list_pages_inline = list_pages_inline;
    let mut sealed_body = {
        let allow_wikidot_styleframe = compat_html.allow_wikidot_styleframe();
        let social_ids = compat_html.social_id_allocator();
        let handle = DeepwellRenderHandle::for_list_pages_with_social_ids(
            page_existence,
            &delayed_html_fragments,
            compat_html,
            compat_html.current_site(),
            compat_html.page_preview(),
            allow_wikidot_styleframe,
            social_ids.clone(),
        );
        if delayed_occurrences.is_empty()
            && runtime_text_ranges.is_empty()
            && !(output.is_empty() && !delayed_html_fragments.is_empty())
        {
            seal_non_delayed_list_output(&output, page_info, &list_settings, &handle)
        } else {
            let generated_capacity = delayed_occurrences.len();
            let legacy_projection_source = (allow_legacy_generated_projection
                && !delayed_occurrences.is_empty())
            .then(|| (delayed_occurrences.clone(), runtime_text_ranges.clone()));
            let mut occurrences = delayed_occurrences
                .into_iter()
                .map(|(range, value)| {
                    (range, PendingDelayedListPagesSlotValue::Generated(value))
                })
                .chain(runtime_text_ranges.into_iter().map(|range| {
                    (
                        range.source_range,
                        PendingDelayedListPagesSlotValue::RuntimeText(range.origin),
                    )
                }))
                .collect::<Vec<_>>();
            occurrences.sort_by_key(|(range, _)| range.start);

            let mut segments = Vec::with_capacity(occurrences.len() * 2 + 1);
            let mut bindings = Vec::with_capacity(generated_capacity);
            let mut cursor = 0;
            let mut generated_index = 0usize;
            for (source_range, value) in occurrences {
                if source_range.start < cursor {
                    return Err(Error::new(
                        "typed ListPages source ranges crossed",
                        ErrorType::Render,
                    )
                    .into());
                }
                if cursor < source_range.start {
                    segments.push(InputSegment::text(
                        cursor..source_range.start,
                        TextOrigin::Authored,
                    ));
                }
                match value {
                    PendingDelayedListPagesSlotValue::Generated(value) => {
                        let id =
                            SlotId::new(u32::try_from(generated_index).expect(
                                "ListPages generated slot count is budget-bounded",
                            ));
                        generated_index += 1;
                        let kind = match &value {
                            GeneratedValue::PageLink { .. } => GeneratedKind::PageLink,
                            GeneratedValue::TagLinks { .. } => GeneratedKind::TagLinks,
                        };
                        segments.push(InputSegment::generated(GeneratedInput {
                            source_range: source_range.clone(),
                            id,
                            kind,
                            occurrence: 0,
                        }));
                        bindings.push((id, value));
                    }
                    PendingDelayedListPagesSlotValue::RuntimeText(origin) => {
                        segments.push(InputSegment::text(source_range.clone(), origin));
                    }
                }
                cursor = source_range.end;
            }
            if cursor < output.len() {
                segments.push(InputSegment::text(
                    cursor..output.len(),
                    TextOrigin::Authored,
                ));
            }

            let delayed_input =
                DelayedInput::new(&output, segments).map_err(|error| {
                    Error::new(
                        format!("invalid typed ListPages stream: {error}"),
                        ErrorType::Render,
                    )
                })?;
            let delayed_tree =
                parse_typed_list_pages_stream(&delayed_input, page_info, &list_settings)?;
            let bindings = typed_list_pages_bindings(bindings)?;
            let bound = match delayed_tree.bind(&bindings) {
                Ok(bound) => bound,
                Err(error) => {
                    if matches!(error, DelayedError::UnresolvedGeneratedOwner)
                        && let Some((generated, runtime_text_ranges)) =
                            legacy_projection_source
                    {
                        let Some((projected_output, projected_runtime_text_ranges)) =
                            project_generated_values_to_legacy_source(
                                &output,
                                &generated,
                                &runtime_text_ranges,
                            )
                        else {
                            return Err(Error::new(
                                "failed to project unowned ListPages values to legacy source",
                                ErrorType::Render,
                            )
                            .into());
                        };
                        warn!(
                            "ListPages output for {}/{} kept {} generated value(s) in a \
                             legacy text owner instead of a typed element owner",
                            page_info.site,
                            page_info.page,
                            generated.len(),
                        );
                        let (body, projected_styles) =
                            seal_list_pages_delayed_output_with_modes_inner(
                                SealListPagesDelayedOutputParams {
                                    output: projected_output,
                                    delayed_occurrences: Vec::new(),
                                    runtime_text_ranges: projected_runtime_text_ranges,
                                    delayed_html_fragments,
                                    page_info,
                                    settings,
                                    compat_html,
                                    block_output,
                                    list_pages_inline,
                                    page_existence,
                                },
                                false,
                            )?;
                        let mut styles = std::mem::take(&mut extracted_styles);
                        styles.extend(projected_styles);
                        return Ok((body, styles));
                    }
                    return Err(Error::new(
                        format!("failed to bind typed ListPages stream: {error}"),
                        ErrorType::Render,
                    )
                    .into());
                }
            };
            bound
                .render_html_with_handle(page_info, &list_settings, &handle)
                .body()
                .to_owned()
        }
    };
    if list_settings.layout == ftml::layout::Layout::Wikidot {
        normalize_wikidot_embed_no_match_html(&mut sealed_body);
    }
    sealed_body =
        CompatHtmlFragments::restore_in_order(&delayed_html_fragments, &sealed_body);
    sealed_body = strip_generated_list_pages_html_markers(sealed_body);
    if sealed_body.contains("[[=")
        || sealed_body.contains("[[<")
        || sealed_body.contains("[[>")
        || sealed_body.contains("[[/=")
        || sealed_body.contains("[[/<")
        || sealed_body.contains("[[/>")
    {
        sealed_body =
            RenderService::restore_residual_wikidot_alignment_markers(&sealed_body);
    }
    sealed_body = compat_html.restore(&sealed_body);
    let delayed_block_output = !block_output && sealed_body.starts_with("\n\n");
    if !block_output {
        sealed_body = strip_single_list_pages_paragraph(sealed_body);
    }
    let sealed_html = if block_output || delayed_block_output {
        compat_html.push_block_html_allowing_span_parent(sealed_body)
    } else {
        compat_html.push_html(sealed_body)
    };
    Ok((sealed_html, extracted_styles))
}

/// Projects every generated ListPages value to the legacy Wikidot source text
/// the renderer substituted before typed delayed slots existed, remapping the
/// surviving runtime-text ranges onto the projected source.
///
/// The typed delayed schema can only own a generated value inside an element
/// list, but Wikidot's extra-bracket single-link recovery rebuilds a
/// `[[[scheme:...|...]]]` triple link followed by another bracketed link into
/// one direct link whose label is raw source text, and a triple-link label
/// never owns a generated token. Sealing such an output reports
/// `UnresolvedGeneratedOwner`; rebuilding the generated ranges as their legacy
/// source text reproduces what live Wikidot renders, because live substitutes
/// the value source before parsing and so also keeps that source as label
/// text, instead of failing the whole page render.
fn project_generated_values_to_legacy_source(
    output: &str,
    generated: &[(std::ops::Range<usize>, GeneratedValue<'static>)],
    runtime_text_ranges: &[ListPagesRuntimeTextRange],
) -> Option<(String, Vec<ListPagesRuntimeTextRange>)> {
    let mut projected = String::with_capacity(output.len());
    let mut cursor = 0usize;
    let mut shifts: Vec<(usize, isize)> = Vec::with_capacity(generated.len());
    for (range, value) in generated {
        if range.start < cursor || range.end > output.len() {
            return None;
        }
        projected.push_str(&output[cursor..range.start]);
        projected.push_str(&generated_legacy_source(value));
        shifts.push((range.end, projected.len() as isize - range.end as isize));
        cursor = range.end;
    }
    projected.push_str(&output[cursor..]);

    let remap = |position: usize| -> Option<usize> {
        let mut delta = 0isize;
        for (old_end, cumulative) in &shifts {
            if *old_end > position {
                break;
            }
            delta = *cumulative;
        }
        usize::try_from(position as isize + delta).ok()
    };
    let mut remapped = Vec::with_capacity(runtime_text_ranges.len());
    for text_range in runtime_text_ranges {
        remapped.push(ListPagesRuntimeTextRange {
            source_range: remap(text_range.source_range.start)?
                ..remap(text_range.source_range.end)?,
            origin: text_range.origin,
        });
    }

    Some((projected, remapped))
}

/// The Wikidot source text a generated value substitutes to before FTML sees
/// it, matching the legacy projection FTML applies to recovered owners.
fn generated_legacy_source(value: &GeneratedValue<'_>) -> String {
    match value {
        GeneratedValue::PageLink { page, label } => {
            let mut target = String::new();
            if let Some(site) = page.site() {
                target.push(':');
                target.push_str(site);
                target.push(':');
            }
            target.push_str(page.page());
            if let Some(extra) = page.extra() {
                target.push_str(extra);
            }
            format!("[[[{target} | {}]]]", label.replace(['[', ']'], ""))
        }
        GeneratedValue::TagLinks { tags, separator } => tags
            .iter()
            .map(|tag| {
                let tag = tag.tag.replace(['[', ']'], "");
                format!("[/system:page-tags/tag/{tag} {tag}]")
            })
            .collect::<Vec<_>>()
            .join(separator.as_ref()),
    }
}

/// Remaps delayed occurrence and runtime-text ranges in place after CSS
/// module extraction removed (or replaced) blocks in the source text.
/// Returns false when any range intersects an extracted block, in which
/// case the ranges are left untouched and the extraction must be undone:
/// a generated value inside a CSS block cannot be relocated safely.
fn remap_delayed_ranges_after_css_extraction(
    edits: &[CssModuleEdit],
    delayed_occurrences: &mut Vec<(std::ops::Range<usize>, GeneratedValue<'static>)>,
    runtime_text_ranges: &mut Vec<ListPagesRuntimeTextRange>,
) -> bool {
    fn remap_range(
        edits: &[CssModuleEdit],
        range: &std::ops::Range<usize>,
    ) -> Option<std::ops::Range<usize>> {
        let mut shift: isize = 0;
        for edit in edits {
            if edit.range.end <= range.start {
                shift += edit.replacement_len as isize
                    - (edit.range.end - edit.range.start) as isize;
            } else if edit.range.start >= range.end {
                break;
            } else {
                return None;
            }
        }
        let start = usize::try_from(range.start as isize + shift).ok()?;
        let end = usize::try_from(range.end as isize + shift).ok()?;
        Some(start..end)
    }

    let mut occurrences = Vec::with_capacity(delayed_occurrences.len());
    for (range, value) in delayed_occurrences.iter() {
        let Some(remapped) = remap_range(edits, range) else {
            return false;
        };
        occurrences.push((remapped, value.clone()));
    }
    let mut text_ranges = Vec::with_capacity(runtime_text_ranges.len());
    for text_range in runtime_text_ranges.iter() {
        let Some(source_range) = remap_range(edits, &text_range.source_range) else {
            return false;
        };
        text_ranges.push(ListPagesRuntimeTextRange {
            source_range,
            origin: text_range.origin,
        });
    }
    *delayed_occurrences = occurrences;
    *runtime_text_ranges = text_ranges;
    true
}

pub(super) fn strip_single_list_pages_paragraph(html: String) -> String {
    let without_trailing_newline = html.strip_suffix('\n').unwrap_or(&html);
    let Some(inner) = without_trailing_newline
        .strip_prefix("<p>")
        .and_then(|value| value.strip_suffix("</p>"))
    else {
        return html;
    };
    if inner.contains("<p") || inner.contains("</p>") {
        return html;
    }
    inner.to_owned()
}

pub(in crate::services::render) fn seal_protected_list_pages_delayed_output(
    protected: &str,
    pending: PendingDelayedListPagesOutput,
    page_info: &PageInfo<'_>,
    settings: &WikitextSettings,
    compat_html: &mut CompatHtmlFragments,
) -> Result<(String, Vec<String>)> {
    seal_protected_list_pages_delayed_output_with_mode(
        protected,
        pending,
        page_info,
        settings,
        compat_html,
        true,
    )
}

fn seal_protected_list_pages_delayed_output_with_mode(
    protected: &str,
    pending: PendingDelayedListPagesOutput,
    page_info: &PageInfo<'_>,
    settings: &WikitextSettings,
    compat_html: &mut CompatHtmlFragments,
    block_output: bool,
) -> Result<(String, Vec<String>)> {
    seal_protected_list_pages_delayed_output_inner(
        protected,
        pending,
        page_info,
        settings,
        compat_html,
        block_output,
    )
}

fn seal_protected_list_pages_delayed_output_inner(
    protected: &str,
    pending: PendingDelayedListPagesOutput,
    page_info: &PageInfo<'_>,
    settings: &WikitextSettings,
    compat_html: &mut CompatHtmlFragments,
    block_output: bool,
) -> Result<(String, Vec<String>)> {
    let PendingDelayedListPagesOutput {
        slots,
        html_fragments,
        list_pages_inline,
        page_existence,
        ..
    } = pending;
    let mut output = String::with_capacity(protected.len());
    let mut delayed_occurrences = Vec::with_capacity(slots.len());
    let mut runtime_text_ranges = Vec::with_capacity(slots.len());
    let mut cursor = 0;
    for slot in slots {
        let Some(relative_start) = protected[cursor..].find(&slot.marker) else {
            return Err(Error::new(
                "typed ListPages slot marker was lost during runtime expansion",
                ErrorType::Render,
            )
            .into());
        };
        let marker_start = cursor + relative_start;
        output.push_str(&protected[cursor..marker_start]);
        let source_start = output.len();
        output.push_str(&slot.source);
        let source_end = output.len();
        match slot.value {
            PendingDelayedListPagesSlotValue::Generated(value) => {
                delayed_occurrences.push((source_start..source_end, value));
            }
            PendingDelayedListPagesSlotValue::RuntimeText(origin) => {
                runtime_text_ranges.push(ListPagesRuntimeTextRange {
                    source_range: source_start..source_end,
                    origin,
                });
            }
        }
        cursor = marker_start + slot.marker.len();
    }
    output.push_str(&protected[cursor..]);

    seal_list_pages_delayed_output_with_modes_inner(
        SealListPagesDelayedOutputParams {
            output,
            delayed_occurrences,
            runtime_text_ranges,
            delayed_html_fragments: html_fragments,
            page_info,
            settings,
            compat_html,
            block_output,
            list_pages_inline,
            page_existence: page_existence.as_ref(),
        },
        true,
    )
}

pub(in crate::services::render) fn seal_pending_list_pages_delayed_outputs(
    params: SealPendingListPagesDelayedOutputsParams<'_>,
) -> Result<()> {
    let SealPendingListPagesDelayedOutputsParams {
        wikitext,
        pending_outputs,
        page_info,
        settings,
        compat_html,
        compat_text,
        runtime_css_insertions,
        page_existence,
    } = params;
    for mut pending in pending_outputs {
        if let Some(page_existence) = page_existence {
            pending.page_existence = Some(page_existence.clone());
        }
        let Some((start_marker, end_marker)) = pending.boundary_markers.clone() else {
            return Err(Error::new(
                "typed ListPages output was not bounded before runtime expansion",
                ErrorType::Render,
            )
            .into());
        };
        let Some(start) = wikitext.find(&start_marker) else {
            return Err(Error::new(
                "typed ListPages opening boundary was lost during runtime expansion",
                ErrorType::Render,
            )
            .into());
        };
        let body_start = start + start_marker.len();
        let Some(relative_end) = wikitext[body_start..].find(&end_marker) else {
            return Err(Error::new(
                "typed ListPages closing boundary was lost during runtime expansion",
                ErrorType::Render,
            )
            .into());
        };
        let body_end = body_start + relative_end;
        let block_output = pending.block_output;
        let (replacement, extracted_styles) =
            seal_protected_list_pages_delayed_output_with_mode(
                &wikitext[body_start..body_end],
                pending,
                page_info,
                settings,
                compat_html,
                block_output,
            )?;
        let replacement = if extracted_styles.is_empty() {
            replacement
        } else {
            // Re-emit the styles the seal extracted from this output as a
            // runtime CSS insertion anchored just before the sealed
            // fragment, so they join the page styles at this position.
            let marker = compat_text.push("");
            runtime_css_insertions.push(RuntimeCssInsertion {
                marker: marker.clone(),
                styles: extracted_styles,
            });
            format!("{marker}{replacement}")
        };
        let replacement_end = body_end + end_marker.len();
        wikitext.replace_range(start..replacement_end, &replacement);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::render::list_pages::delayed::CompatTextFragments;
    use ftml::layout::Layout;
    use std::borrow::Cow;

    #[test]
    fn empty_output_sealing_depends_on_the_fragment_registry() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test-page"),
            category: None,
            site: Cow::Borrowed("pentest"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut compat_html = CompatHtmlFragments::new("");

        let empty_seal = seal_list_pages_delayed_output(
            String::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            &page_info,
            &settings,
            &mut compat_html,
        )
        .expect("empty output without a fragment registry should seal empty");
        assert_eq!(empty_seal, "");

        let mut pending_fragments = CompatHtmlFragments::new("");
        pending_fragments.push_html("<span>protected</span>".to_owned());
        let error = seal_list_pages_delayed_output(
            String::new(),
            Vec::new(),
            Vec::new(),
            vec![pending_fragments],
            &page_info,
            &settings,
            &mut compat_html,
        )
        .expect_err("empty output with a pending fragment registry must fail closed");
        assert_eq!(error.error_type, ErrorType::Render);
        assert!(
            error
                .message
                .contains("invalid typed ListPages stream: InvalidSegments"),
            "unexpected error: {}",
            error.message,
        );
    }

    #[test]
    fn non_delayed_fast_path_matches_delayed_path_byte_for_byte() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test-page"),
            category: None,
            site: Cow::Borrowed("pentest"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let mut list_settings =
            WikitextSettings::from_mode(WikitextMode::List, Layout::Wikidot);
        list_settings.enable_html_blocks = true;

        let sample = "[[toc]]\n+ Heading\n\nLorem ipsum **bold** and //italic//.\n\n[[div]]\n[[html]]\n<p>hi</p>\n[[/html]]\n[[/div]]\n";
        let compat_html = CompatHtmlFragments::new("");
        let handle = DeepwellRenderHandle::for_list_pages(None, &[], &compat_html, true);
        for inline in [false, true] {
            list_settings.list_pages_inline = inline;
            let fast =
                seal_non_delayed_list_output(sample, &page_info, &list_settings, &handle);

            let segments =
                vec![InputSegment::text(0..sample.len(), TextOrigin::Authored)];
            let delayed_input = DelayedInput::new(sample, segments).unwrap();
            let delayed_tree =
                parse_delayed_list(&delayed_input, &page_info, &list_settings).unwrap();
            let bound = delayed_tree
                .bind(&SlotBindings::new(Vec::new()).unwrap())
                .unwrap();
            let slow = bound
                .render_html_with_handle(&page_info, &list_settings, &handle)
                .body()
                .to_owned();
            assert_eq!(fast, slow, "mismatch for list_pages_inline={inline}");
        }

        let mut wikijump =
            WikitextSettings::from_mode(WikitextMode::List, Layout::Wikijump);
        wikijump.enable_html_blocks = true;
        let wikijump_handle =
            DeepwellRenderHandle::for_list_pages(None, &[], &compat_html, true);
        let rendered = seal_non_delayed_list_output(
            "Wikijump list row",
            &page_info,
            &wikijump,
            &wikijump_handle,
        );
        assert!(rendered.contains("Wikijump list row"), "{rendered}");
    }

    #[test]
    fn delayed_seal_handles_wikijump_layout() {
        let page_info = PageInfo {
            page: Cow::Borrowed("preview"),
            category: None,
            site: Cow::Borrowed("sandbox-for-codex"),
            title: Cow::Borrowed("Preview"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikijump);
        let output = "lead delayed".to_owned();
        let mut compat_html = CompatHtmlFragments::new(&output);
        let (sealed, _) =
            seal_list_pages_delayed_output_with_modes(SealListPagesDelayedOutputParams {
                output,
                delayed_occurrences: vec![(0..4, page_link("lead"))],
                runtime_text_ranges: Vec::new(),
                delayed_html_fragments: Vec::new(),
                page_info: &page_info,
                settings: &settings,
                compat_html: &mut compat_html,
                block_output: true,
                list_pages_inline: false,
                page_existence: None,
            })
            .expect("delayed output should seal under Wikijump layout");
        let restored = compat_html.restore(&sealed);
        assert!(restored.contains("delayed"), "{restored}");
    }

    #[test]
    fn separately_pending_social_fragments_share_page_wide_ids() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test-page"),
            category: None,
            site: Cow::Borrowed("pentest"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut compat_text = CompatTextFragments::new("");
        let mut pending_outputs = Vec::new();
        let mut wikitext = String::new();
        for _ in 0..2 {
            let (mut fragment, pending) =
                super::super::output::protect_list_pages_delayed_output(
                    "[[social reddit]]".to_owned(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    &mut compat_text,
                )
                .expect("protect pending fragment");
            let mut pending = pending.expect("pending fragment");
            super::super::output::wrap_pending_list_pages_delayed_output(
                &mut fragment,
                &mut pending,
                &mut compat_text,
            );
            wikitext.push_str(&fragment);
            pending_outputs.push(pending);
        }
        let mut compat_html = CompatHtmlFragments::new(&wikitext);
        let mut runtime_css_insertions = Vec::new();
        seal_pending_list_pages_delayed_outputs(
            SealPendingListPagesDelayedOutputsParams {
                wikitext: &mut wikitext,
                pending_outputs,
                page_info: &page_info,
                settings: &settings,
                compat_html: &mut compat_html,
                compat_text: &mut compat_text,
                runtime_css_insertions: &mut runtime_css_insertions,
                page_existence: None,
            },
        )
        .expect("seal pending fragments");

        let rendered = compat_html.restore(&compat_text.restore(&wikitext));
        let ids = rendered
            .split("id=\"")
            .skip(1)
            .filter_map(|part| part.split_once('"').map(|(id, _)| id))
            .collect::<std::collections::HashSet<_>>();
        assert!(rendered.contains("reddit"), "{rendered}");
        assert_eq!(ids.len(), 2, "{rendered}");
    }

    fn page_link(label: &str) -> GeneratedValue<'static> {
        GeneratedValue::PageLink {
            page: ftml::data::PageRef::page_only("scp-1000"),
            label: Cow::Owned(label.to_owned()),
        }
    }

    #[test]
    fn delayed_seal_rejects_crossed_generated_ranges() {
        let page_info = PageInfo {
            page: Cow::Borrowed("test-page"),
            category: None,
            site: Cow::Borrowed("pentest"),
            title: Cow::Borrowed("Test"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut compat_html = CompatHtmlFragments::new("abcdef");
        let error =
            seal_list_pages_delayed_output_with_modes(SealListPagesDelayedOutputParams {
                output: "abcdef".to_owned(),
                delayed_occurrences: vec![
                    (0..4, page_link("one")),
                    (2..5, page_link("two")),
                ],
                runtime_text_ranges: Vec::new(),
                delayed_html_fragments: Vec::new(),
                page_info: &page_info,
                settings: &settings,
                compat_html: &mut compat_html,
                block_output: true,
                list_pages_inline: false,
                page_existence: None,
            })
            .expect_err("crossed generated ranges must fail closed");
        assert!(
            error
                .message
                .contains("typed ListPages source ranges crossed"),
            "{}",
            error.message
        );
    }

    fn tag_links() -> GeneratedValue<'static> {
        GeneratedValue::TagLinks {
            tags: Cow::Owned(vec![ftml::delayed::ResolvedTagRef {
                tag: Cow::Borrowed("scp"),
            }]),
            separator: Cow::Borrowed(" "),
        }
    }

    fn seal_delayed(
        output: String,
        delayed_occurrences: Vec<(Range<usize>, GeneratedValue<'static>)>,
        runtime_text_ranges: Vec<ListPagesRuntimeTextRange>,
    ) -> Result<(String, CompatHtmlFragments)> {
        let page_info = PageInfo {
            page: Cow::Borrowed("preview"),
            category: None,
            site: Cow::Borrowed("sandbox-for-codex"),
            title: Cow::Borrowed("Preview"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut compat_html = CompatHtmlFragments::new(&output);
        let (sealed, _) = seal_list_pages_delayed_output_with_modes(
            SealListPagesDelayedOutputParams {
                output,
                delayed_occurrences,
                runtime_text_ranges,
                delayed_html_fragments: Vec::new(),
                page_info: &page_info,
                settings: &settings,
                compat_html: &mut compat_html,
                block_output: true,
                list_pages_inline: false,
                page_existence: None,
            },
        )?;
        Ok((sealed, compat_html))
    }

    #[test]
    fn delayed_seal_rejects_invalid_generated_ranges() {
        let error = seal_delayed(
            "abc".to_owned(),
            vec![(0..0, page_link("empty"))],
            Vec::new(),
        )
        .expect_err("an empty generated range must fail closed");
        assert_eq!(error.error_type, ErrorType::Render);
        assert!(
            error.message.contains("invalid typed ListPages stream"),
            "{}",
            error.message
        );

        let error = seal_delayed(
            "abc".to_owned(),
            vec![(0..8, page_link("overflow"))],
            Vec::new(),
        )
        .expect_err("a generated range past the output must fail closed");
        assert!(
            error.message.contains("invalid typed ListPages stream"),
            "{}",
            error.message
        );
    }

    #[test]
    fn delayed_seal_unwraps_rejected_embed_error_blocks_beside_generated_values() {
        let output = concat!(
            "x\n",
            "[[embed]]\n",
            "<iframe src=\"//interwiki.scpwiki.com/styleFrame.html?priority=1\"></iframe>\n",
            "[[/embed]]",
        );
        let page_info = PageInfo {
            page: Cow::Borrowed("preview"),
            category: None,
            site: Cow::Borrowed("sandbox-for-codex"),
            title: Cow::Borrowed("Preview"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let mut settings =
            WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        settings.enable_page_syntax = true;
        let mut compat_html = CompatHtmlFragments::new(output);
        compat_html.set_allow_wikidot_styleframe(false);
        let (sealed, _) =
            seal_list_pages_delayed_output_with_modes(SealListPagesDelayedOutputParams {
                output: output.to_owned(),
                delayed_occurrences: vec![(0..1, page_link("generated row value"))],
                runtime_text_ranges: Vec::new(),
                delayed_html_fragments: Vec::new(),
                page_info: &page_info,
                settings: &settings,
                compat_html: &mut compat_html,
                block_output: true,
                list_pages_inline: false,
                page_existence: None,
            })
            .expect("generated row with a rejected embed should seal");
        let restored = compat_html.restore(&sealed);

        assert!(restored.contains("generated row value"), "{restored}");
        assert!(restored.contains("class=\"error-block\""), "{restored}");
        assert!(
            !restored.contains("<p><div class=\"error-block\""),
            "{restored}"
        );
    }

    fn recovered_tag_row() -> (String, Range<usize>) {
        let output = "[[[http://example.com|%%tags_linked%%]]] [[foo]]".to_owned();
        let start = output.find("%%tags_linked%%").expect("generated tag slot");
        (output, start..start + "%%tags_linked%%".len())
    }

    #[test]
    fn delayed_seal_projects_unowned_generated_values_to_legacy_source() {
        let (output, tags_range) = recovered_tag_row();
        let (sealed, compat_html) =
            seal_delayed(output, vec![(tags_range, tag_links())], Vec::new()).expect(
                "a delimiter-recovered text label must seal through legacy values",
            );
        let restored = compat_html.restore(&sealed);
        assert!(
            restored.contains("/system:page-tags/tag/scp") || restored.contains("scp"),
            "{restored}"
        );
    }

    #[test]
    fn delayed_seal_without_legacy_projection_fails_closed_on_unowned_values() {
        let (output, tags_range) = recovered_tag_row();
        let page_info = PageInfo {
            page: Cow::Borrowed("preview"),
            category: None,
            site: Cow::Borrowed("sandbox-for-codex"),
            title: Cow::Borrowed("Preview"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let mut compat_html = CompatHtmlFragments::new(&output);
        let error = seal_list_pages_delayed_output_with_modes_inner(
            SealListPagesDelayedOutputParams {
                output,
                delayed_occurrences: vec![(tags_range, tag_links())],
                runtime_text_ranges: Vec::new(),
                delayed_html_fragments: Vec::new(),
                page_info: &page_info,
                settings: &settings,
                compat_html: &mut compat_html,
                block_output: true,
                list_pages_inline: false,
                page_existence: None,
            },
            false,
        )
        .expect_err(
            "unowned generated values must fail closed without legacy projection",
        );
        assert_eq!(error.error_type, ErrorType::Render);
        assert!(
            error
                .message
                .contains("failed to bind typed ListPages stream"),
            "{}",
            error.message
        );
    }

    #[test]
    fn generated_values_project_to_legacy_source_and_reject_crossed_ranges() {
        let page = GeneratedValue::PageLink {
            page: ftml::data::PageRef::page_only("scp-1000"),
            label: Cow::Owned("SCP-[1000]".to_owned()),
        };
        let projected = project_generated_values_to_legacy_source(
            "aaBBcc",
            &[(2..4, page)],
            &[ListPagesRuntimeTextRange {
                source_range: 4..6,
                origin: TextOrigin::RuntimeLiteral,
            }],
        )
        .expect("in-order generated values should project");
        assert!(
            projected.0.contains("[[[scp-1000 | SCP-1000]]]"),
            "{}",
            projected.0
        );
        assert_eq!(projected.1.len(), 1);

        assert!(
            project_generated_values_to_legacy_source(
                "abcdef",
                &[(4..6, tag_links()), (0..2, page_link("one"))],
                &[],
            )
            .is_none()
        );
        assert!(
            project_generated_values_to_legacy_source("abc", &[(0..8, tag_links())], &[])
                .is_none()
        );

        let site_page = GeneratedValue::PageLink {
            page: ftml::data::PageRef::parse(":other:scp-1000#section")
                .expect("site page ref"),
            label: Cow::Owned("Label".to_owned()),
        };
        let projected =
            project_generated_values_to_legacy_source("xx", &[(0..2, site_page)], &[])
                .expect("site page links should project");
        assert!(
            projected.0.contains(":other:") && projected.0.contains("#section"),
            "{}",
            projected.0
        );
        let projected =
            project_generated_values_to_legacy_source("x", &[(0..1, tag_links())], &[])
                .expect("tag links should project");
        assert!(
            projected.0.contains("/system:page-tags/tag/scp"),
            "{}",
            projected.0
        );
    }

    #[test]
    fn delayed_seal_rejects_unprojectable_unowned_generated_values() {
        let output = "[[[http://example.com|%%a%%]]] %%b%% [[foo]]".to_owned();
        let first = output.find("%%a%%").expect("first slot");
        let second = output.find("%%b%%").expect("second slot");
        let error = seal_delayed(
            output,
            vec![
                (second..second + 5, tag_links()),
                (first..first + 5, tag_links()),
            ],
            Vec::new(),
        )
        .expect_err("unowned generated values in reverse order must fail closed");
        assert_eq!(error.error_type, ErrorType::Render);
        assert!(
            error
                .message
                .contains("failed to project unowned ListPages values to legacy source"),
            "{}",
            error.message
        );
    }

    #[test]
    fn typed_list_pages_parse_and_bindings_fail_closed() {
        let output = "plain";
        let delayed_input = DelayedInput::new(
            output,
            vec![InputSegment::text(0..output.len(), TextOrigin::Authored)],
        )
        .expect("authored delayed input");
        let page_info = PageInfo {
            page: Cow::Borrowed("preview"),
            category: None,
            site: Cow::Borrowed("sandbox-for-codex"),
            title: Cow::Borrowed("Preview"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let page_settings =
            WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let error =
            parse_typed_list_pages_stream(&delayed_input, &page_info, &page_settings)
                .expect_err("typed ListPages parse requires list mode");
        assert_eq!(error.error_type, ErrorType::Render);
        assert!(
            error
                .message
                .contains("failed to parse typed ListPages stream"),
            "{}",
            error.message
        );

        let error = typed_list_pages_bindings(vec![
            (SlotId::new(0), tag_links()),
            (SlotId::new(0), tag_links()),
        ])
        .expect_err("duplicate typed ListPages bindings must fail closed");
        assert_eq!(error.error_type, ErrorType::Render);
        assert!(
            error.message.contains("invalid typed ListPages bindings"),
            "{}",
            error.message
        );
    }
}
