use super::compat::text_fragments::CompatTextFragments;
use super::literal_regions::LiteralRegionIndex;
use regex::Regex;
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

static IFTAGS_TOKEN_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?P<open>\[\[iftags(?P<spec>[^\S\r\n][^\]\r\n]*)?\]\])|(?P<close>\[\[/iftags\]\])"#,
    )
    .unwrap()
});

#[derive(Debug)]
struct OpenGate {
    start: usize,
    end: usize,
    spec: String,
    nested_tokens: Vec<Range<usize>>,
    last_nested_closer: Option<Range<usize>>,
}

#[derive(Debug)]
struct Replacement {
    range: Range<usize>,
    text: String,
    gate_resolution: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum UnmatchedBoundaryMode {
    Defer,
    Preserve,
}

pub(super) const ENCLOSED_IFTAGS_OPEN: &str = "[!-- wikijump-enclosed-iftags --]";
pub(super) const ENCLOSED_IFTAGS_END: &str = "[!-- wikijump-enclosed-iftags-end --]";

pub(super) fn resolve_outermost_wikidot_iftags(
    wikitext: &mut String,
    tags: &[Cow<'_, str>],
    preserved: &mut CompatTextFragments,
) {
    resolve_outermost_wikidot_iftags_with_mode(
        wikitext,
        tags,
        preserved,
        UnmatchedBoundaryMode::Preserve,
        false,
        false,
    );
    strip_wikidot_generated_spec_markers(wikitext);
}

pub(super) fn resolve_outermost_wikidot_iftags_before_include_expansion(
    wikitext: &mut String,
    tags: &[Cow<'_, str>],
    preserved: &mut CompatTextFragments,
    mark_enclosed_bodies: bool,
) {
    resolve_outermost_wikidot_iftags_with_mode(
        wikitext,
        tags,
        preserved,
        UnmatchedBoundaryMode::Defer,
        false,
        mark_enclosed_bodies,
    );
}

// Context-less previews (a new, unsaved page) have no page conditional
// context: live PagePreviewModule omits both positive and negative iftags
// branches there. Previews of existing pages resolve gates against the
// page's saved tags through the normal resolver instead, so this mode is
// selected only when the preview has no context page. Keep it limited to
// the include prepass; ListPages row templates resolve their own
// conditions later against the selected row.
pub(super) fn resolve_outermost_wikidot_iftags_before_include_expansion_for_page_preview(
    wikitext: &mut String,
    preserved: &mut CompatTextFragments,
) {
    resolve_outermost_wikidot_iftags_with_mode(
        wikitext,
        &[],
        preserved,
        UnmatchedBoundaryMode::Defer,
        true,
        false,
    );
}

// Live's parser blanks whitespace-only lines in its Prefilter rule,
// which runs before the iftags rule, so a line that becomes
// whitespace-only only when a gate is removed still counts as a content
// line for the later Newline and Paragraph rules: it joins its
// neighbours with line breaks while rendering nothing itself. FTML
// treats the resolved whitespace-only line as blank and drops those
// breaks. Substituting an empty bold pair for the gate-derived
// whitespace keeps the line a content line in FTML while rendering as
// nothing, matching live's output. The holder must not be an empty
// span or size pair: an explicit span/size pair on the boundary line
// resets FTML's continuation grouping for spans and sizes, so an
// enclosing span stops reopening after the boundary and loses its
// styling for the rest of the page (the regression the closing E2E
// recheck found on the pages including component:image-features). An
// empty bold pair has no such grouping to reset, and bold opened in
// one paragraph never continues across a block boundary in FTML, so
// the pair cannot split an enclosing bold there either.
const GATE_BOUNDARY_LINE_HOLDER: &str = "****";

// Replaces the whitespace at the tail of the line `output` currently
// ends on with the line holder, for a gate boundary line whose
// whitespace sits before the gate rather than in its replacement.
fn hold_output_line_tail(output: &mut String) {
    let line_start = output.rfind('\n').map_or(0, |index| index + 1);
    output.truncate(line_start);
    output.push_str(GATE_BOUNDARY_LINE_HOLDER);
}

fn line_whitespace_only(text: &str) -> bool {
    text.bytes().all(|byte| byte == b' ' || byte == b'\t')
}

// Whether a kept gate body ends with an explicit list close on its own
// line, ignoring trailing blank and comment-only lines. Live's gate
// closer line is a content line, so text after the gate starts a new
// paragraph even when the list close is the body's last block; without
// a held line, FTML leaves that text bare after a stray break (the
// en/scp-9770 breadcrumb shape). Other block endings already start a
// paragraph without the gate, and a holder there would add a break
// live does not print, so only the explicit list close is held.
fn body_ends_with_explicit_list_close(body: &str) -> bool {
    for line in body.lines().rev() {
        let line = line.trim();
        if line.is_empty() || (line.starts_with("[!--") && line.ends_with("--]")) {
            continue;
        }
        return line.eq_ignore_ascii_case("[[/ul]]")
            || line.eq_ignore_ascii_case("[[/ol]]");
    }
    false
}

// Applies the boundary-line rule to one resolved gate. `output` holds
// the resolved text before the gate, `text` is the gate's replacement
// (the kept body, or empty when the gate drops), and `source_after` is
// the unresolved source following the gate's closer. Returns the
// replacement text to emit and, when the whitespace run after the
// closer must be replaced by the line holder, that run's byte length.
fn hold_gate_boundary_lines(
    output: &mut String,
    text: String,
    source_after: &str,
) -> (String, Option<usize>) {
    // Enclosed bodies wrap the kept body in marker comments. The body's
    // first line starts after the opening marker's newline and the
    // closing marker is removed before rendering, so the boundary
    // checks run on the inner body with an empty line prefix.
    let enclosed = text.starts_with(ENCLOSED_IFTAGS_OPEN)
        && text.ends_with(ENCLOSED_IFTAGS_END)
        && text.as_bytes().get(ENCLOSED_IFTAGS_OPEN.len()) == Some(&b'\n')
        && text.len() > ENCLOSED_IFTAGS_OPEN.len() + 1 + ENCLOSED_IFTAGS_END.len();
    let (mut body, pre) = if enclosed {
        let inner =
            &text[ENCLOSED_IFTAGS_OPEN.len() + 1..text.len() - ENCLOSED_IFTAGS_END.len()];
        (inner.to_owned(), String::new())
    } else {
        let line_start = output.rfind('\n').map_or(0, |index| index + 1);
        (text, output[line_start..].to_owned())
    };

    // Opener side: the first line of the kept body became
    // whitespace-only through the gate's removal when the text before
    // the gate on its line is whitespace-only too and at least one of
    // the two contributed whitespace to the resolved line.
    if let Some(newline) = body.find('\n') {
        let first_line = &body[..newline];
        if line_whitespace_only(&pre)
            && line_whitespace_only(first_line)
            && (!pre.is_empty() || !first_line.is_empty())
        {
            if first_line.is_empty() {
                hold_output_line_tail(output);
            } else {
                body.replace_range(..first_line.len(), GATE_BOUNDARY_LINE_HOLDER);
            }
        }
    }

    // Closer side: the same rule for the line the closer ends, judged
    // on the resolved line prefix (the kept body's last line, or the
    // text before the gate plus the body when it has no newline) and
    // the whitespace run between the closer and the end of its line.
    let remainder_len = source_after
        .bytes()
        .take_while(|byte| *byte == b' ' || *byte == b'\t')
        .count();
    let remainder_ends_line = source_after[remainder_len..].is_empty()
        || source_after[remainder_len..].starts_with('\n');
    let mut remainder = None;
    let mut closer_line_held = false;
    if remainder_ends_line {
        let (prefix_whitespace_only, prefix_nonempty) = match body.rfind('\n') {
            Some(index) => {
                let last_line = &body[index + 1..];
                (line_whitespace_only(last_line), !last_line.is_empty())
            }
            None => (
                line_whitespace_only(&pre) && line_whitespace_only(&body),
                !pre.is_empty() || !body.is_empty(),
            ),
        };
        if prefix_whitespace_only && (prefix_nonempty || remainder_len > 0) {
            closer_line_held = true;
            if remainder_len > 0 {
                remainder = Some(remainder_len);
            } else if let Some(index) = body.rfind('\n') {
                body.replace_range(index + 1.., GATE_BOUNDARY_LINE_HOLDER);
            } else if !body.is_empty() {
                body = GATE_BOUNDARY_LINE_HOLDER.to_owned();
            } else {
                // The whitespace sits before the gate in the output.
                // Enclosed bodies cannot reach this arm: their line
                // prefix is empty, so the enclosing condition already
                // required a remainder or a non-empty body line, both
                // handled by the arms above.
                hold_output_line_tail(output);
            }
        }
    }

    // A kept body ending in an explicit list close whose closer starts
    // its own line (the body ends with a newline) keeps the closer's
    // line as a held content line. A closer sharing the list close's
    // line prints bare text after it on live, so it is not held.
    if remainder_ends_line
        && !closer_line_held
        && body.ends_with('\n')
        && body_ends_with_explicit_list_close(&body)
    {
        body.push_str(GATE_BOUNDARY_LINE_HOLDER);
    }

    let text = if enclosed {
        format!("{}\n{}{}", ENCLOSED_IFTAGS_OPEN, body, ENCLOSED_IFTAGS_END)
    } else {
        body
    };
    (text, remainder)
}

fn resolve_outermost_wikidot_iftags_with_mode(
    wikitext: &mut String,
    tags: &[Cow<'_, str>],
    preserved: &mut CompatTextFragments,
    unmatched_mode: UnmatchedBoundaryMode,
    force_inactive: bool,
    mark_enclosed_bodies: bool,
) {
    if !IFTAGS_TOKEN_REGEX.is_match(wikitext) {
        return;
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_iftags_syntax(wikitext);
    let mut stack = Vec::<OpenGate>::new();
    let mut replacements = Vec::<Replacement>::new();
    let mut inactive_literal_scopes =
        HashMap::<(usize, usize), InactiveLiteralScope>::new();
    let mut seen_skipped_opener = false;

    for captures in IFTAGS_TOKEN_REGEX.captures_iter(wikitext) {
        crate::scan_work::record_scan_work();
        let token = captures.get(0).expect("iftags token");
        let literal = literal_regions.containing_range(token.start());
        let closes_inactive_root = captures.name("close").is_some()
            && stack.first().is_some_and(|outer| {
                force_inactive || !wikidot_tag_conditions_match(&outer.spec, tags)
            })
            && literal.is_some_and(|range| {
                let key = (range.start, range.end);
                let scope = *inactive_literal_scopes
                    .entry(key)
                    .or_insert_with(|| classify_inactive_literal_scope(wikitext, range));
                inactive_gate_closes_inside_literal(scope, token.end())
            });
        if literal.is_some() && !closes_inactive_root {
            if captures.name("open").is_some() {
                seen_skipped_opener = true;
            }
            continue;
        }

        if captures.name("open").is_some() {
            if let Some(outer) = stack.first_mut() {
                outer.nested_tokens.push(token.start()..token.end());
            }
            stack.push(OpenGate {
                start: token.start(),
                end: token.end(),
                spec: captures
                    .name("spec")
                    .map_or("", |value| value.as_str())
                    .to_owned(),
                nested_tokens: Vec::new(),
                last_nested_closer: None,
            });
            continue;
        }

        if stack.len() > 1 {
            let range = token.start()..token.end();
            let outer = stack.first_mut().expect("nested iftags has outer gate");
            outer.nested_tokens.push(range.clone());
            outer.last_nested_closer = Some(range);
            stack.pop();
            continue;
        }

        let Some(outer) = stack.pop() else {
            if unmatched_mode == UnmatchedBoundaryMode::Preserve && !seen_skipped_opener {
                replacements.push(Replacement {
                    gate_resolution: false,
                    range: token.start()..token.end(),
                    text: preserved.push_gate_token_escaped_html_text(token.as_str()),
                });
            }
            continue;
        };
        let text = if !force_inactive && wikidot_tag_conditions_match(&outer.spec, tags) {
            let body = preserve_nested_tokens(
                wikitext,
                outer.end..token.start(),
                &outer.nested_tokens,
                preserved,
            );
            if mark_enclosed_bodies && body_contains_include(&body) {
                format!("{ENCLOSED_IFTAGS_OPEN}\n{body}{ENCLOSED_IFTAGS_END}")
            } else {
                body
            }
        } else {
            String::new()
        };
        replacements.push(Replacement {
            range: outer.start..token.end(),
            text,
            gate_resolution: true,
        });
    }

    if !stack.is_empty() && unmatched_mode == UnmatchedBoundaryMode::Preserve {
        let root = stack.remove(0);
        if let Some(recovery_closer) = root.last_nested_closer {
            let nested_tokens = root
                .nested_tokens
                .iter()
                .filter(|token| token.start < recovery_closer.start)
                .cloned()
                .collect::<Vec<_>>();
            let text =
                if !force_inactive && wikidot_tag_conditions_match(&root.spec, tags) {
                    preserve_nested_tokens(
                        wikitext,
                        root.end..recovery_closer.start,
                        &nested_tokens,
                        preserved,
                    )
                } else {
                    String::new()
                };
            replacements.push(Replacement {
                range: root.start..recovery_closer.end,
                text,
                gate_resolution: true,
            });
            stack.retain(|unclosed| unclosed.start >= recovery_closer.end);
        } else {
            stack.insert(0, root);
        }

        for unclosed in stack {
            crate::scan_work::record_scan_work();
            replacements.push(Replacement {
                range: unclosed.start..unclosed.end,
                gate_resolution: false,
                text: preserved.push_gate_token_escaped_html_text(
                    &strip_generated_spec_marker_suffix(
                        &wikitext[unclosed.start..unclosed.end],
                    ),
                ),
            });
        }
    }

    if replacements.is_empty() {
        return;
    }
    replacements.sort_unstable_by_key(|replacement| replacement.range.start);
    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0;
    for replacement in replacements {
        crate::scan_work::record_scan_work();
        debug_assert!(cursor <= replacement.range.start);
        output.push_str(&wikitext[cursor..replacement.range.start]);
        cursor = replacement.range.end;
        if replacement.gate_resolution {
            let (text, remainder) = hold_gate_boundary_lines(
                &mut output,
                replacement.text,
                &wikitext[cursor..],
            );
            output.push_str(&text);
            if let Some(run) = remainder {
                output.push_str(GATE_BOUNDARY_LINE_HOLDER);
                cursor += run;
            }
        } else {
            output.push_str(&replacement.text);
        }
    }
    output.push_str(&wikitext[cursor..]);
    *wikitext = output;
}

#[derive(Clone, Copy)]
enum InactiveLiteralScope {
    Never,
    Always,
    AfterClose { close_end: usize },
}

fn classify_inactive_literal_scope(
    source: &str,
    literal: &Range<usize>,
) -> InactiveLiteralScope {
    let literal_source = source[literal.clone()].trim_start_matches([' ', '\t']);
    if starts_with_ascii_case_insensitive(literal_source, "[[raw")
        || starts_with_ascii_case_insensitive(literal_source, "[!--")
    {
        return InactiveLiteralScope::Always;
    }

    for (open, close) in [
        ("[[code", "[[/code]]"),
        ("[[html", "[[/html]]"),
        ("[[module", "[[/module]]"),
    ] {
        if starts_with_ascii_case_insensitive(literal_source, open) {
            let close_end =
                find_last_ascii_case_insensitive(&source[literal.clone()], close)
                    .map(|offset| literal.start + offset + close.len());
            return close_end.map_or(InactiveLiteralScope::Always, |close_end| {
                InactiveLiteralScope::AfterClose { close_end }
            });
        }
    }
    InactiveLiteralScope::Never
}

fn inactive_gate_closes_inside_literal(
    scope: InactiveLiteralScope,
    closer_end: usize,
) -> bool {
    match scope {
        InactiveLiteralScope::Never => false,
        InactiveLiteralScope::Always => true,
        InactiveLiteralScope::AfterClose { close_end } => closer_end > close_end,
    }
}

fn starts_with_ascii_case_insensitive(source: &str, prefix: &str) -> bool {
    source
        .get(..prefix.len())
        .is_some_and(|head| head.as_bytes().eq_ignore_ascii_case(prefix.as_bytes()))
}

fn find_last_ascii_case_insensitive(source: &str, needle: &str) -> Option<usize> {
    source
        .as_bytes()
        .windows(needle.len())
        .rposition(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

fn preserve_nested_tokens(
    source: &str,
    body: Range<usize>,
    tokens: &[Range<usize>],
    preserved: &mut CompatTextFragments,
) -> String {
    let mut output = String::with_capacity(body.len());
    let mut cursor = body.start;
    for token in tokens {
        crate::scan_work::record_scan_work();
        debug_assert!(body.start <= token.start && token.end <= body.end);
        output.push_str(&source[cursor..token.start]);
        output.push_str(&preserved.push_gate_token_escaped_html_text(
            &strip_generated_spec_marker_suffix(&source[token.clone()]),
        ));
        cursor = token.end;
    }
    output.push_str(&source[cursor..body.end]);
    output
}

fn body_contains_include(body: &str) -> bool {
    body.to_ascii_lowercase().contains("[[include")
}

pub(super) fn preserve_all_ordinary_wikidot_iftags(
    wikitext: &mut String,
    preserved: &mut CompatTextFragments,
) {
    if !IFTAGS_TOKEN_REGEX.is_match(wikitext) {
        return;
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_iftags_syntax(wikitext);
    let mut replacements = Vec::<Replacement>::new();
    for captures in IFTAGS_TOKEN_REGEX.captures_iter(wikitext) {
        let token = captures.get(0).expect("iftags token");
        if literal_regions.containing_range(token.start()).is_some() {
            continue;
        }
        replacements.push(Replacement {
            range: token.start()..token.end(),
            gate_resolution: false,
            text: preserved.push_gate_token_escaped_html_text(
                &strip_generated_spec_marker_suffix(token.as_str()),
            ),
        });
    }
    if replacements.is_empty() {
        return;
    }
    replacements.sort_unstable_by_key(|replacement| replacement.range.start);
    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0;
    for replacement in replacements {
        if replacement.range.start < cursor {
            continue;
        }
        output.push_str(&wikitext[cursor..replacement.range.start]);
        output.push_str(&replacement.text);
        cursor = replacement.range.end;
    }
    output.push_str(&wikitext[cursor..]);
    *wikitext = output;
}

// Live's attribute-head scan ends a head at the FIRST `]]` in the head
// text, quoted values do not protect it, and an exhibited [[iftags]]
// token inside an attribute value carries that `]]` (G2-ENCLOSED,
// probes muse-probe-g2enc-*). In the prepared wikitext the gate token
// is an opaque registry marker with no `]]` in it, so the head would
// parse whole and the restored gate text would land inside the
// attribute value. This pass restores the live geometry textually
// before parsing: a head whose first gate-token marker precedes any
// literal `]]` is cut at the marker, the marker is consumed (live's
// spill starts after the gate opener), and the rest of the head, up to
// and including its own closing `]]`, stays in place as body text.
// Div heads never truncate on live and are not rewritten here.
pub(super) fn truncate_wikidot_heads_at_exhibited_gates(
    wikitext: &mut String,
    preserved: &mut CompatTextFragments,
) {
    if !preserved.has_gate_tokens() {
        return;
    }

    const HEAD_OPENERS: [&str; 3] = ["[[image", "[[a", "[[span"];
    let mut output: Option<String> = None;
    let mut copied = 0usize;
    let mut search = 0usize;
    while let Some(offset) = wikitext[search..].find("[[") {
        crate::scan_work::record_scan_work();
        let head = search + offset;
        let rest = &wikitext[head..];
        let is_head = HEAD_OPENERS.iter().any(|opener| {
            starts_with_ascii_case_insensitive(rest, opener)
                && rest
                    .as_bytes()
                    .get(opener.len())
                    .is_some_and(u8::is_ascii_whitespace)
        });
        if !is_head {
            search = head + 1;
            continue;
        }
        let Some(close_offset) = rest.find("]]") else {
            break;
        };
        let close = head + close_offset;
        search = close + 2;
        if let Some((marker_start, marker_len)) =
            preserved.first_gate_token_marker(&wikitext[..close], head)
        {
            let marker_end = marker_start + marker_len;
            let output =
                output.get_or_insert_with(|| String::with_capacity(wikitext.len()));
            output.push_str(&wikitext[copied..marker_start]);
            output.push_str("]]");
            // Live wikitext-parses the spill's adjacent
            // `[[/iftags]][[iftags ...]]` bracket runs into junk
            // single-links. Exposing the brackets to ftml would give its
            // native evaluated iftags semantics, so the anchor is emitted
            // as a raw-HTML fragment.
            output.push_str(&rewrite_spill_junk_links(
                preserved,
                &wikitext[marker_end..search],
            ));
            copied = search;
        }
    }
    if let Some(mut output) = output {
        output.push_str(&wikitext[copied..]);
        *wikitext = output;
    }
}

// Live evaluates an [[iftags]] gate that opens a [[div ...]] head (the gate
// wraps the leading attribute region), even when the div sits inside a kept
// gate body where deepwell otherwise preserves gates as opaque exhibits
// (theme:highlighter-bhl-jp L274, component:toggle-sidebar-bhl L81). Resolve
// such head-leading marker pairs against the page tags here so ftml sees a
// clean div head instead of gate brackets it parses as a junk link. Gates
// inside an attribute value (e.g. `class="modalbox [[iftags …]]…"`) are left
// alone -- those are exhibits on live too.
pub(super) fn resolve_gate_bearing_div_heads(
    wikitext: &mut String,
    preserved: &CompatTextFragments,
    tags: &[Cow<'_, str>],
) {
    if !preserved.has_gate_tokens() {
        return;
    }

    const CLOSER: &str = "[[/iftags]]";
    const OPENER_PREFIX: &str = "[[iftags ";

    let mut replacements = Vec::<Replacement>::new();
    let mut line_start = 0usize;
    while line_start < wikitext.len() {
        let line_end = wikitext[line_start..]
            .find('\n')
            .map_or(wikitext.len(), |offset| line_start + offset);
        let line = &wikitext[line_start..line_end];
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        let rest = &line[indent..];
        let opener_len = if starts_with_ascii_case_insensitive(rest, "[[div ") {
            "[[div ".len()
        } else if starts_with_ascii_case_insensitive(rest, "[[div_ ") {
            "[[div_ ".len()
        } else {
            line_start = line_end + 1;
            continue;
        };

        let head_start = line_start + indent + opener_len;
        let Some(rel_end) = wikitext[head_start..line_end].find("]]") else {
            line_start = line_end + 1;
            continue;
        };
        let head = &wikitext[head_start..head_start + rel_end];
        let head_ws = head.len() - head.trim_start_matches([' ', '\t']).len();
        let Some((open_start, open_len)) =
            preserved.first_gate_token_marker(head, head_ws)
        else {
            line_start = line_end + 1;
            continue;
        };
        // The gate must open the head's attribute region; a gate inside a
        // quoted attribute value is left as an exhibit.
        if open_start != head_ws {
            line_start = line_end + 1;
            continue;
        }
        let Some((_, opener_text)) =
            preserved.gate_token_marker_info_at(&head[open_start..])
        else {
            line_start = line_end + 1;
            continue;
        };
        let stripped = strip_generated_spec_marker_suffix(opener_text);
        let spec = stripped
            .strip_prefix(OPENER_PREFIX)
            .and_then(|value| value.strip_suffix("]]"));
        let Some(spec) = spec else {
            line_start = line_end + 1;
            continue;
        };

        let after_open = open_start + open_len;
        let Some((close_start, close_len)) =
            preserved.first_gate_token_marker(head, after_open)
        else {
            line_start = line_end + 1;
            continue;
        };
        if !preserved
            .gate_token_marker_info_at(&head[close_start..])
            .is_some_and(|(_, text)| text == CLOSER)
        {
            line_start = line_end + 1;
            continue;
        }

        let body = &head[after_open..close_start];
        let active = wikidot_tag_conditions_match(spec, tags);
        let text = if active {
            body.to_owned()
        } else {
            String::new()
        };
        // When the gate body drops, also consume the whitespace that separates
        // `[[div` from the gate so the result is a bare `[[div]]` head, not
        // `[[div ]]` -- ftml parses the latter differently on the full page.
        let start = if !active && open_start == 0 {
            head_start - 1
        } else {
            head_start + open_start
        };
        replacements.push(Replacement {
            range: start..(head_start + close_start + close_len),
            text,
            gate_resolution: false,
        });
        line_start = line_end + 1;
    }

    apply_replacements_in_place(wikitext, replacements);
}

fn apply_replacements_in_place(
    wikitext: &mut String,
    mut replacements: Vec<Replacement>,
) {
    replacements.sort_unstable_by_key(|replacement| replacement.range.start);
    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0usize;
    for replacement in replacements {
        if replacement.range.start < cursor {
            continue;
        }
        output.push_str(&wikitext[cursor..replacement.range.start]);
        output.push_str(&replacement.text);
        cursor = replacement.range.end;
    }
    output.push_str(&wikitext[cursor..]);
    *wikitext = output;
}

// Rewrite the adjacent `[[/iftags]]` + `[[iftags <spec>]]` gate-token
// marker pairs inside a truncating head's spill into raw-HTML fragments
// that restore to live's junk single-links:
//   [[/iftags]][[iftags +殿堂入り +jp]]
//     -> [<a href="/iftags]][[iftags">+殿堂入り +jp</a>]
// The pair is recognised by registry metadata (gate-token fragments),
// not by content matching against the surrounding wikitext, and only
// when the two markers are byte-adjacent. Everything else in the spill
// (gate bodies, head tail) is copied through untouched.
fn rewrite_spill_junk_links(preserved: &mut CompatTextFragments, spill: &str) -> String {
    const CLOSER: &str = "[[/iftags]]";
    const OPENER_PREFIX: &str = "[[iftags ";
    const OPENER_SUFFIX: &str = "]]";

    let mut output = String::with_capacity(spill.len());
    let mut cursor = 0usize;
    while let Some((start, len)) = preserved.first_gate_token_marker(spill, cursor) {
        let after = start + len;
        let (_, first_text) = preserved
            .gate_token_marker_info_at(&spill[start..])
            .expect("first_gate_token_marker returned a registered gate token");
        let paired = if first_text == CLOSER {
            preserved
                .gate_token_marker_info_at(&spill[after..])
                .and_then(|(len2, second_text)| {
                    let spec = second_text
                        .strip_prefix(OPENER_PREFIX)?
                        .strip_suffix(OPENER_SUFFIX)?;
                    Some((len2, spec))
                })
        } else {
            None
        };
        if let Some((len2, spec)) = paired {
            let junk_link = format!("[<a href=\"/iftags]][[iftags\">{spec}</a>]");
            let marker = preserved.push_raw_html_fragment(&junk_link);
            output.push_str(&spill[cursor..start]);
            output.push_str(&marker);
            cursor = after + len2;
        } else {
            output.push_str(&spill[cursor..after]);
            cursor = after;
        }
    }
    output.push_str(&spill[cursor..]);
    output
}

/// Emulate live Wikidot's DUPCOLL-MOX cross-closed div desync (OC-WAVE1-FIX-5).
///
/// In-situ bisection on stafflab (scratch:w5-*) and the byte-identical sandbox
/// oracle established the victim-selection rule: when an earlier include
/// (`theme:mox-jp`) supplies a `[[div class="mox-3line"]]` block whose body is a
/// wikitable plus a `{{[[div class="mox-3line"]]}}` inline-code exhibit, and a
/// later include (`credit:start`) supplies a crossing `[[/div]]`-class scope,
/// live Wikidot consumes the first `[[collapsible]]` opener at/after that
/// block's `[[/div]]` closer (mox's `謝辞` collapsible), leaving its body as a
/// bare list. Wikijump's ftml resolves the scopes as balanced and keeps the
/// collapsible. This pass removes that collapsible's opener and closer so the
/// served page matches live's count and structure.
///
/// The gate is intentionally narrow (the exact exhibiting block + the
/// `credit:start` trailing `[[div class="credit first"]]` after it) so the
/// standalone mox page, the swapped-order case, the bare-`[[/div]]` g1 shape
/// (which the cross-close normalization already handles), and every unrelated
/// theme are untouched. Body kind, label and ordinal are irrelevant, matching
/// the pinned rule.
pub(super) fn drop_cross_closed_mox_collapsible(wikitext: &mut String) {
    const M3_OPEN: &str = "[[div class=\"mox-3line\"]]";
    const M3_EXHIBIT: &str = "{{[[div class=\"mox-3line\"]]}}";
    const DIV_CLOSE: &str = "[[/div]]";
    const CREDIT_FIRST: &str = "[[div class=\"credit first\"]]";
    const COLL_OPEN: &str = "[[collapsible";
    const COLL_CLOSE: &str = "[[/collapsible]]";

    // Locate the exhibiting mox-3line block: its body must carry both the
    // inline-code div exhibit and a Wikidot table row (`||`).
    let mut search = 0usize;
    let block_close = loop {
        let Some(relative) = wikitext[search..].find(M3_OPEN) else {
            return;
        };
        let open = search + relative;
        let after_open = open + M3_OPEN.len();
        let Some(close_relative) = wikitext[after_open..].find(DIV_CLOSE) else {
            return;
        };
        let close = after_open + close_relative;
        let body = &wikitext[after_open..close];
        if body.contains(M3_EXHIBIT) && body.contains("||") {
            break close;
        }
        search = after_open;
    };

    // The later include must supply credit:start's trailing unclosed div AFTER
    // the exhibiting block. This excludes swapped order and the bare-`[[/div]]`
    // g1 shape, and makes standalone mox a no-op.
    let Some(credit_relative) = wikitext[block_close..].find(CREDIT_FIRST) else {
        return;
    };
    let credit_first = block_close + credit_relative;

    // The victim is the first collapsible opener at/after the block's closer,
    // provided it belongs to the earlier include (before credit:start).
    let Some(opener_relative) = wikitext[block_close..].find(COLL_OPEN) else {
        return;
    };
    let opener_start = block_close + opener_relative;
    if opener_start > credit_first {
        return;
    }
    let Some(opener_end_relative) = wikitext[opener_start..].find("]]") else {
        return;
    };
    let opener_end = opener_start + opener_end_relative + 2;
    let Some(closer_relative) = wikitext[opener_end..].find(COLL_CLOSE) else {
        return;
    };
    let closer_start = opener_end + closer_relative;
    let closer_end = closer_start + COLL_CLOSE.len();

    // Remove the closer first so the earlier opener's offsets stay valid, then
    // the opener. The body remains and renders as live's bare list.
    wikitext.replace_range(closer_start..closer_end, "");
    wikitext.replace_range(opener_start..opener_end, "");
}

pub(super) fn remove_enclosed_iftags_markers(wikitext: &mut String) {
    if !wikitext.contains(ENCLOSED_IFTAGS_OPEN) {
        return;
    }
    // The opening marker is followed by a newline that Deepwell
    // inserted when it enclosed the kept gate body; it is not part of
    // that body. Removing only the marker would leave the newline
    // behind, turning a body that starts on the line after its gate
    // into a blank line and dropping the break before a following
    // block (ko/theme:sunside). Remove the inserted newline with the
    // marker so the enclosed body rejoins its surroundings exactly as
    // the unenclosed gate resolution left them.
    *wikitext = wikitext
        .replace(&format!("{ENCLOSED_IFTAGS_OPEN}\n"), "")
        .replace(ENCLOSED_IFTAGS_OPEN, "")
        .replace(ENCLOSED_IFTAGS_END, "");
}

pub(super) fn enclosed_iftags_ranges(source: &str) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut search = 0usize;
    while let Some(start) = source[search..].find(ENCLOSED_IFTAGS_OPEN) {
        let open_end = search + start + ENCLOSED_IFTAGS_OPEN.len();
        let Some(close) = source[open_end..].find(ENCLOSED_IFTAGS_END) else {
            break;
        };
        let body_end = open_end + close;
        ranges.push(open_end..body_end);
        search = body_end + ENCLOSED_IFTAGS_END.len();
    }
    ranges
}

pub(super) const WIKIDOT_GENERATED_SPEC_MARKER: &str = "+wikijump:generated-spec";

pub(super) fn mark_wikidot_generated_iftags_specs(wikitext: &mut String) {
    if !wikitext.contains("[[#")
        || !wikitext
            .as_bytes()
            .windows("[[iftags".len())
            .any(|window| window.eq_ignore_ascii_case(b"[[iftags"))
    {
        return;
    }

    let literal_regions = LiteralRegionIndex::new_wikidot_iftags_syntax(wikitext);
    let mut insertions = Vec::new();
    let mut search = 0usize;
    while search < wikitext.len() {
        let Some(open) = wikitext.as_bytes()[search..]
            .windows("[[iftags".len())
            .position(|window| window.eq_ignore_ascii_case(b"[[iftags"))
        else {
            break;
        };
        let start = search + open;
        search = start + "[[iftags".len();
        if literal_regions.contains(start) {
            continue;
        }
        let rest = &wikitext[start + "[[iftags".len()..];
        if !(rest.starts_with("]]")
            || rest
                .chars()
                .next()
                .is_some_and(|c| c.is_whitespace() && !matches!(c, '\r' | '\n')))
        {
            continue;
        }
        let Some(head_len) = wikidot_iftags_head_len(&wikitext[start..]) else {
            continue;
        };
        let head_end = start + head_len;
        if wikitext[start..head_end].contains("[[#")
            && !wikitext[start..head_end].contains(WIKIDOT_GENERATED_SPEC_MARKER)
        {
            insertions.push(head_end - "]]".len());
        }
        search = search.max(head_end);
    }

    for position in insertions.into_iter().rev() {
        wikitext.insert_str(position, WIKIDOT_GENERATED_SPEC_MARKER);
        wikitext.insert(position, ' ');
    }
}

fn wikidot_iftags_head_len(source: &str) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut depth = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        if depth <= 1 && matches!(bytes[index], b'\n' | b'\r') {
            return None;
        }
        if bytes[index..].starts_with(b"[[") {
            depth += 1;
            index += 2;
            continue;
        }
        if bytes[index..].starts_with(b"]]") {
            depth = depth.checked_sub(1)?;
            index += 2;
            if depth == 0 {
                return Some(index);
            }
            continue;
        }
        index += 1;
        if index > 16_384 {
            return None;
        }
    }
    None
}

// The generated-spec marker is an evaluation aid: it may only appear
// on a head that can still be evaluated. Once a head is preserved as
// literal text (an exhibit inside a kept gate body, raw-zone include
// content, or an unclosed head), evaluation of that head is finished
// and the exhibited text must be the author's own head, as on live
// Wikidot, so the marker comes off at the preservation point.
fn strip_generated_spec_marker_suffix(text: &str) -> Cow<'_, str> {
    let suffix = format!(" {WIKIDOT_GENERATED_SPEC_MARKER}]]");
    match text.strip_suffix(&suffix) {
        Some(head) => Cow::Owned(format!("{head}]]")),
        None => Cow::Borrowed(text),
    }
}

fn strip_wikidot_generated_spec_markers(wikitext: &mut String) {
    if !wikitext.contains(WIKIDOT_GENERATED_SPEC_MARKER) {
        return;
    }
    let stripped =
        IFTAGS_TOKEN_REGEX.replace_all(wikitext, |captures: &regex::Captures<'_>| {
            let Some(open) = captures.name("open") else {
                return captures[0].to_owned();
            };
            strip_generated_spec_marker_suffix(open.as_str()).into_owned()
        });
    if let std::borrow::Cow::Owned(stripped) = stripped {
        *wikitext = stripped;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PositiveConditionMode {
    Required,
    Present,
}

pub(super) fn wikidot_tag_conditions_match(spec: &str, tags: &[Cow<'_, str>]) -> bool {
    wikidot_conditions_match(spec, tags, PositiveConditionMode::Required, true, true)
}

pub(super) fn wikidot_category_conditions_match(spec: &str, category: &str) -> bool {
    wikidot_conditions_match(
        spec,
        &[Cow::Borrowed(category)],
        PositiveConditionMode::Present,
        false,
        false,
    )
}

pub(super) fn wikidot_condition_tokens(spec: &str) -> impl Iterator<Item = &str> + '_ {
    spec.split(|character: char| character == ',' || character.is_whitespace())
        .filter(|token| !token.is_empty())
}

fn wikidot_conditions_match(
    spec: &str,
    values: &[Cow<'_, str>],
    positive_mode: PositiveConditionMode,
    skip_generated_marker: bool,
    skip_empty_conditions: bool,
) -> bool {
    if spec.trim().is_empty() {
        return false;
    }

    let mut required = true;
    let mut prohibited = true;
    let mut present = false;
    let mut had_present = false;
    let mut had_condition = false;

    for raw_condition in wikidot_condition_tokens(spec) {
        if skip_generated_marker && raw_condition == WIKIDOT_GENERATED_SPEC_MARKER {
            continue;
        }
        had_condition = true;
        let (operator, value) = raw_condition.split_at(usize::from(
            raw_condition.starts_with('+') || raw_condition.starts_with('-'),
        ));
        if value.is_empty() {
            if !skip_empty_conditions {
                return false;
            }
            continue;
        }

        let has_value = values
            .iter()
            .any(|candidate| candidate.as_ref().eq_ignore_ascii_case(value));
        match (operator, positive_mode) {
            ("+", PositiveConditionMode::Required) => required &= has_value,
            ("+", PositiveConditionMode::Present) => {
                had_present = true;
                present |= has_value;
            }
            ("-", _) => prohibited &= !has_value,
            _ => {
                had_present = true;
                present |= has_value;
            }
        }
    }

    if !had_condition {
        return false;
    }

    if !had_present {
        present = true;
    }

    required && prohibited && present
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::render::compat::text_fragments;

    fn resolve(source: &str, tags: &[&str], passes: usize) -> String {
        let mut source = source.to_owned();
        let tags = tags
            .iter()
            .map(|tag| Cow::Borrowed(*tag))
            .collect::<Vec<_>>();
        let mut preserved = CompatTextFragments::new(&source);
        for _ in 0..passes {
            resolve_outermost_wikidot_iftags(&mut source, &tags, &mut preserved);
        }
        preserved.restore(&source)
    }

    // Live blanks whitespace-only lines before it resolves iftags, so
    // a line that becomes whitespace-only only through a gate's removal
    // still counts as a content line. The resolver substitutes an empty
    // bold pair for the gate-derived whitespace on such lines.
    #[test]
    fn gate_boundary_whitespace_lines_are_held() {
        let holder = GATE_BOUNDARY_LINE_HOLDER;
        // Trailing space after the closer, before a module: the D2
        // shape recorded on cn/component:html5player.
        assert_eq!(
            resolve(
                "[[iftags +scp]]\n[[div]]\na\n[[/div]]\n[[/iftags]] \n[[module css]]\na{}\n[[/module]]\n",
                &["scp"],
                1,
            ),
            format!(
                "\n[[div]]\na\n[[/div]]\n{holder}\n[[module css]]\na{{}}\n[[/module]]\n"
            ),
        );
        // Closer remainder between text lines and at end of text.
        assert_eq!(
            resolve("[[iftags +scp]]\nx\n[[/iftags]] \ny\n", &["scp"], 1),
            format!("\nx\n{holder}\ny\n"),
        );
        assert_eq!(
            resolve("[[iftags +scp]]\nx\n[[/iftags]] \n", &["scp"], 1),
            format!("\nx\n{holder}\n"),
        );
        // The gate drops for an untagged page; the closer's line is
        // still held.
        assert_eq!(
            resolve("[[iftags +scp]]\nx\n[[/iftags]] \ny\n", &["other"], 1),
            format!("{holder}\ny\n"),
        );
        // Opener remainder: the kept body's first line is held, and
        // whitespace before the opener on its line is held as well.
        assert_eq!(
            resolve("[[iftags +scp]] \nx\n[[/iftags]]\ny\n", &["scp"], 1),
            format!("{holder}\nx\n\ny\n"),
        );
        assert_eq!(
            resolve("  [[iftags +scp]]\nx\n[[/iftags]]\ny\n", &["scp"], 1),
            format!("{holder}\nx\n\ny\n"),
        );
        // A kept body that is only the opener remainder is itself the
        // held line when the closer ends the line.
        assert_eq!(
            resolve("[[iftags +scp]] [[/iftags]]\nx\n", &["scp"], 1),
            format!("{holder}\nx\n"),
        );
        // A dropped gate preceded by spaces on its opener line leaves
        // those spaces as the held line.
        assert_eq!(
            resolve("  [[iftags +scp]]\nbody\n[[/iftags]]\ny\n", &["other"], 1),
            format!("{holder}\ny\n"),
        );
        // Leading spaces before the closer leave a held line even
        // without a remainder after the closer.
        assert_eq!(
            resolve("[[iftags +scp]]\nx\n  [[/iftags]]\ny\n", &["scp"], 1),
            format!("\nx\n{holder}\ny\n"),
        );
        // Controls: no gate-derived whitespace line, no substitution.
        assert_eq!(
            resolve("[[iftags +scp]]\nx\n[[/iftags]]\ny\n", &["scp"], 1),
            "\nx\n\ny\n",
        );
        assert_eq!(
            resolve("a [[iftags +scp]] \nx\n[[/iftags]]\ny\n", &["scp"], 1),
            "a  \nx\n\ny\n",
        );
        assert_eq!(
            resolve("[[iftags +scp]]\nx\n[[/iftags]] y\n", &["scp"], 1),
            "\nx\n y\n",
        );
    }

    #[test]
    fn enclosed_gate_boundary_lines_are_held() {
        let tags = [Cow::Borrowed("scp")];
        let mut preserved = CompatTextFragments::new("");
        let mut source = "[[iftags +scp]]\n[[include x]]\n[[/iftags]] \ny\n".to_owned();
        resolve_outermost_wikidot_iftags_before_include_expansion(
            &mut source,
            &tags,
            &mut preserved,
            true,
        );
        assert_eq!(
            source,
            format!(
                "{}\n\n[[include x]]\n{}{}\ny\n",
                ENCLOSED_IFTAGS_OPEN, ENCLOSED_IFTAGS_END, GATE_BOUNDARY_LINE_HOLDER,
            ),
        );
    }

    // A kept gate whose body ends with an explicit list close holds
    // the closer's line, so following text starts a paragraph as it
    // does behind the gate on live (en/scp-9770). A closer sharing
    // the list close's line, a dropped gate, and other block endings
    // are not held.
    #[test]
    fn gate_after_explicit_list_close_holds_closer_line() {
        let holder = GATE_BOUNDARY_LINE_HOLDER;
        assert_eq!(
            resolve(
                "[[iftags +scp]]\n[[ul]]\n[[li]]\nx\n[[/li]]\n[[/ul]]\n[[/iftags]]\n\nBreadcrumb.\n",
                &["scp"],
                1,
            ),
            format!("\n[[ul]]\n[[li]]\nx\n[[/li]]\n[[/ul]]\n{holder}\n\nBreadcrumb.\n"),
        );
        assert_eq!(
            resolve(
                "[[iftags +scp]]\n[[ul]]\n[[li]]\nx\n[[/li]]\n[[/ul]][[/iftags]]\n\nBreadcrumb.\n",
                &["scp"],
                1,
            ),
            "\n[[ul]]\n[[li]]\nx\n[[/li]]\n[[/ul]]\n\nBreadcrumb.\n",
        );
        assert_eq!(
            resolve(
                "[[iftags +scp]]\n[[ul]]\n[[li]]\nx\n[[/li]]\n[[/ul]]\n[[/iftags]]\n\nBreadcrumb.\n",
                &["other"],
                1,
            ),
            "\n\nBreadcrumb.\n",
        );
        assert_eq!(
            resolve(
                "[[iftags +scp]]\n[[div]]\nx\n[[/div]]\n[[/iftags]]\n\nBreadcrumb.\n",
                &["scp"],
                1,
            ),
            "\n[[div]]\nx\n[[/div]]\n\n\nBreadcrumb.\n",
        );
    }

    #[test]
    fn bare_gate_never_matches() {
        let source = "before\n[[iftags]]shown[[/iftags]]\nafter\n";
        assert_eq!(resolve(source, &["alpha"], 1), "before\n\nafter\n");
        assert_eq!(resolve(source, &[], 1), "before\n\nafter\n");
    }

    #[test]
    fn empty_spec_never_matches() {
        let tags = [Cow::Borrowed("alpha")];
        assert!(!wikidot_tag_conditions_match("", &tags));
        assert!(!wikidot_tag_conditions_match("  ", &tags));
        assert!(!wikidot_tag_conditions_match("", &[]));
        assert!(!wikidot_tag_conditions_match("  ", &[]));
    }

    #[test]
    fn comma_separated_and_case_insensitive_conditions_match() {
        let tags = [Cow::Borrowed("scp"), Cow::Borrowed("safe")];
        assert!(wikidot_tag_conditions_match("+scp, +safe", &tags));
        assert!(wikidot_tag_conditions_match("safe,euclid", &tags));
        assert!(wikidot_tag_conditions_match("+scp,", &tags));
        assert!(wikidot_tag_conditions_match("+SCP", &tags));
        assert!(wikidot_tag_conditions_match("-EUCLID", &tags));
        assert!(!wikidot_tag_conditions_match(",", &tags));
        assert!(!wikidot_tag_conditions_match(" , ", &tags));
        assert!(!wikidot_tag_conditions_match("+scp,,+euclid", &tags));
    }

    #[test]
    fn opener_without_whitespace_boundary_stays_literal() {
        let source = "[[iftagsfoo]]VISIBLE[[/iftags]]";
        assert_eq!(resolve(source, &["foo"], 1), source);
    }

    #[test]
    fn opener_with_line_break_boundary_stays_literal() {
        for source in [
            "[[iftags\n+a]]VISIBLE[[/iftags]]",
            "[[iftags\r+a]]VISIBLE[[/iftags]]",
            "[[iftags\r\n+a]]VISIBLE[[/iftags]]",
        ] {
            assert_eq!(resolve(source, &["a"], 1), source, "source: {source:?}");
        }
    }

    #[test]
    fn category_conditions_use_ifcategory_presence_semantics() {
        assert!(wikidot_category_conditions_match("fragment", "fragment"));
        assert!(wikidot_category_conditions_match("+fragment", "fragment"));
        assert!(wikidot_category_conditions_match(
            "+fragment other",
            "fragment"
        ));
        assert!(!wikidot_category_conditions_match(
            "fragment -fragment",
            "fragment"
        ));
        assert!(wikidot_category_conditions_match(
            "fragment other",
            "fragment"
        ));
        assert!(!wikidot_category_conditions_match("fragment", "other"));
        assert!(wikidot_category_conditions_match("-fragment", "other"));
        assert!(!wikidot_category_conditions_match("", "fragment"));
        assert!(!wikidot_category_conditions_match("+", "fragment"));
        assert!(!wikidot_category_conditions_match("-", "fragment"));
        assert!(!wikidot_category_conditions_match("fragment -", "fragment"));
    }

    #[test]
    fn generated_spec_marker_only_matches_when_real_conditions_pass() {
        let tags = [Cow::Borrowed("alpha")];
        assert!(!wikidot_tag_conditions_match(
            WIKIDOT_GENERATED_SPEC_MARKER,
            &tags
        ));
        assert!(wikidot_tag_conditions_match(
            &format!("- {WIKIDOT_GENERATED_SPEC_MARKER}"),
            &tags
        ));
        assert!(wikidot_tag_conditions_match(
            &format!("+alpha {WIKIDOT_GENERATED_SPEC_MARKER}"),
            &tags
        ));
        assert!(!wikidot_tag_conditions_match(
            &format!("+beta {WIKIDOT_GENERATED_SPEC_MARKER}"),
            &tags
        ));
    }

    #[test]
    fn marking_generated_heads_leaves_authored_heads_untouched() {
        let mut source = concat!(
            "[[iftags]]bare[[/iftags]]\n",
            "[[iftags +alpha]]plain[[/iftags]]\n",
            "[[iftags [[#ifexpr 1 == 0 | - ]]]]generated[[/iftags]]\n",
        )
        .to_owned();
        mark_wikidot_generated_iftags_specs(&mut source);
        assert!(source.contains("[[iftags]]bare"), "{source}");
        assert!(source.contains("[[iftags +alpha]]plain"), "{source}");
        assert_eq!(
            source.matches(WIKIDOT_GENERATED_SPEC_MARKER).count(),
            1,
            "{source}"
        );
        assert!(
            source.contains(&format!("- ]] {WIKIDOT_GENERATED_SPEC_MARKER}]]")),
            "{source}"
        );
    }

    #[test]
    fn marking_generated_heads_is_idempotent() {
        let mut source =
            "[[iftags [[#ifexpr 1 == 0 | - ]]]]generated[[/iftags]]\n".to_owned();
        mark_wikidot_generated_iftags_specs(&mut source);
        let once = source.clone();
        mark_wikidot_generated_iftags_specs(&mut source);
        assert_eq!(source, once);
        assert_eq!(
            source.matches(WIKIDOT_GENERATED_SPEC_MARKER).count(),
            1,
            "{source}"
        );
    }

    #[test]
    fn marking_heads_with_multibyte_first_tag_does_not_panic() {
        for spec in [
            "+\u{d15c}\u{d50c}\u{b9bf}",
            "+\u{ad6c}\u{c131}\u{c694}\u{c18c}",
            "+_\u{6e90}\u{4ee3}\u{7801}",
            "+\u{7248}\u{5f0f}",
        ] {
            let mut source = format!(
                "[[iftags {spec}]]authored[[/iftags]]\n[[iftags [[#ifexpr 1 == 0 | - ]]]]generated[[/iftags]]\n"
            );
            mark_wikidot_generated_iftags_specs(&mut source);
            assert!(
                source.contains(&format!("[[iftags {spec}]]authored")),
                "{source}"
            );
            assert_eq!(
                source.matches(WIKIDOT_GENERATED_SPEC_MARKER).count(),
                1,
                "{source}"
            );
        }
    }

    #[test]
    fn marking_heads_with_mixed_and_later_multibyte_tags_does_not_panic() {
        let mut source = concat!(
            "[[iftags +alpha +\u{d15c}\u{d50c}\u{b9bf} -\u{7248}\u{5f0f}]]mixed[[/iftags]]\n",
            "[[iftags +alpha \u{ad6c}\u{c131}\u{c694}\u{c18c}]]later[[/iftags]]\n",
            "[[iftags [[#ifexpr 1 == 0 | - ]]]]generated[[/iftags]]\n",
        )
        .to_owned();
        mark_wikidot_generated_iftags_specs(&mut source);
        assert!(
            source.contains(
                "[[iftags +alpha +\u{d15c}\u{d50c}\u{b9bf} -\u{7248}\u{5f0f}]]mixed"
            ),
            "{source}"
        );
        assert!(
            source.contains("[[iftags +alpha \u{ad6c}\u{c131}\u{c694}\u{c18c}]]later"),
            "{source}"
        );
        assert_eq!(
            source.matches(WIKIDOT_GENERATED_SPEC_MARKER).count(),
            1,
            "{source}"
        );
    }

    #[test]
    fn multibyte_tag_conditions_keep_ascii_semantics() {
        let tags = [
            Cow::Borrowed("\u{ad6c}\u{c131}\u{c694}\u{c18c}"),
            Cow::Borrowed("alpha"),
        ];
        assert!(wikidot_tag_conditions_match(
            "+\u{ad6c}\u{c131}\u{c694}\u{c18c}",
            &tags
        ));
        assert!(!wikidot_tag_conditions_match(
            "+\u{d15c}\u{d50c}\u{b9bf}",
            &tags
        ));
        assert!(wikidot_tag_conditions_match("-\u{7248}\u{5f0f}", &tags));
        assert!(!wikidot_tag_conditions_match(
            "-\u{ad6c}\u{c131}\u{c694}\u{c18c}",
            &tags
        ));
        assert!(wikidot_tag_conditions_match(
            "\u{ad6c}\u{c131}\u{c694}\u{c18c}",
            &tags
        ));
        assert!(!wikidot_tag_conditions_match(
            "\u{6e90}\u{4ee3}\u{7801}",
            &tags
        ));
        assert!(wikidot_tag_conditions_match(
            "+alpha +\u{ad6c}\u{c131}\u{c694}\u{c18c} -\u{7248}\u{5f0f}",
            &tags
        ));
    }

    #[test]
    fn resolves_gates_with_multibyte_tags() {
        let source = concat!(
            "[[iftags +\u{ad6c}\u{c131}\u{c694}\u{c18c}]]yes[[/iftags]]\n",
            "[[iftags +\u{d15c}\u{d50c}\u{b9bf}]]no[[/iftags]]\n",
            "[[iftags -\u{7248}\u{5f0f}]]kept[[/iftags]]\n",
        );
        assert_eq!(
            resolve(source, &["\u{ad6c}\u{c131}\u{c694}\u{c18c}"], 1),
            "yes\n\nkept\n"
        );
    }

    #[test]
    fn resolves_root_siblings_and_preserves_following_text() {
        let source = concat!(
            "before\n",
            "[[iftags +alpha]]yes[[/iftags]]\n",
            "[[iftags -alpha]]no[[/iftags]]\n",
            "after\n",
        );
        assert_eq!(resolve(source, &["alpha"], 1), "before\nyes\n\nafter\n");
    }

    #[test]
    fn active_outer_preserves_nested_tokens_across_repeated_passes() {
        let source = concat!(
            "[[iftags +alpha]]\n",
            "outer-before\n",
            "[[iftags +beta]]\n",
            "inner\n",
            "[[/iftags]]\n",
            "outer-after\n",
            "[[/iftags]]\n",
            "root-after\n",
        );
        assert_eq!(
            resolve(source, &["alpha"], 3),
            concat!(
                "\nouter-before\n",
                "[[iftags +beta]]\n",
                "inner\n",
                "[[/iftags]]\n",
                "outer-after\n\n",
                "root-after\n",
            ),
        );
    }

    #[test]
    fn inactive_outer_removes_nested_body_without_consuming_root_text() {
        let source = concat!(
            "[[iftags +alpha]]\n",
            "outer\n",
            "[[iftags +beta]]inner[[/iftags]]\n",
            "[[/iftags]]\n",
            "root-after\n",
        );
        assert_eq!(resolve(source, &["beta"], 3), "\nroot-after\n");
    }

    #[test]
    fn partially_balanced_outer_recovers_the_final_closer() {
        let source = "[[iftags +alpha]]outer [[iftags +beta]]inner[[/iftags]]";
        assert_eq!(
            resolve(source, &["alpha", "beta"], 3),
            "outer [[iftags +beta]]inner",
        );
        assert_eq!(resolve(source, &["beta"], 3), "");
    }

    #[test]
    fn partially_balanced_outer_consumes_only_the_final_available_closer() {
        let source = concat!(
            "[[iftags +alpha]]outer\n",
            "[[iftags +beta]]inner[[/iftags]]\n",
            "between\n",
            "[[iftags -beta]]following[[/iftags]]\n",
            "root-after\n",
        );
        assert_eq!(
            resolve(source, &["alpha", "beta"], 3),
            concat!(
                "outer\n",
                "[[iftags +beta]]inner[[/iftags]]\n",
                "between\n",
                "[[iftags -beta]]following\n",
                "root-after\n",
            ),
        );
        assert_eq!(resolve(source, &["beta"], 3), "\nroot-after\n");
    }

    #[test]
    fn include_prepass_defers_openers_and_closer_until_the_sources_are_joined() {
        let tags = [Cow::Borrowed("alpha")];
        let mut preserved = CompatTextFragments::new("");
        let mut target = concat!(
            "target-before\n",
            "[[iftags +alpha]]outer\n",
            "[[iftags +beta]]inner\n",
            "target-end\n",
        )
        .to_owned();
        let mut caller_suffix = "caller-between\n[[/iftags]]\ncaller-after\n".to_owned();

        resolve_outermost_wikidot_iftags_before_include_expansion(
            &mut target,
            &tags,
            &mut preserved,
            false,
        );
        resolve_outermost_wikidot_iftags_before_include_expansion(
            &mut caller_suffix,
            &tags,
            &mut preserved,
            false,
        );
        assert!(target.contains("[[iftags +alpha]]"));
        assert!(caller_suffix.contains("[[/iftags]]"));

        let mut expanded = format!("{target}{caller_suffix}");
        resolve_outermost_wikidot_iftags(&mut expanded, &tags, &mut preserved);
        let expanded = preserved.restore(&expanded);
        assert_eq!(
            expanded,
            concat!(
                "target-before\n",
                "outer\n",
                "[[iftags +beta]]inner\n",
                "target-end\n",
                "caller-between\n\n",
                "caller-after\n",
            ),
        );
    }

    #[test]
    fn include_prepass_defers_eof_recovery_when_a_caller_closer_can_balance_the_root() {
        let tags = [Cow::Borrowed("alpha")];
        let mut preserved = CompatTextFragments::new("");
        let mut target =
            "[[iftags +alpha]]outer [[iftags +beta]]inner[[/iftags]]".to_owned();

        resolve_outermost_wikidot_iftags_before_include_expansion(
            &mut target,
            &tags,
            &mut preserved,
            false,
        );
        assert_eq!(
            target,
            "[[iftags +alpha]]outer [[iftags +beta]]inner[[/iftags]]",
        );

        target.push_str(" caller[[/iftags]] after");
        resolve_outermost_wikidot_iftags(&mut target, &tags, &mut preserved);
        let target = preserved.restore(&target);
        assert_eq!(
            target,
            "outer [[iftags +beta]]inner[[/iftags]] caller after",
        );
    }

    #[test]
    fn include_prepass_still_resolves_self_contained_balanced_gates() {
        let tags = [Cow::Borrowed("alpha")];
        let mut preserved = CompatTextFragments::new("");
        let mut source = concat!(
            "[[iftags -alpha]][[include hidden]][[/iftags]]\n",
            "[[include visible]]\n",
        )
        .to_owned();

        resolve_outermost_wikidot_iftags_before_include_expansion(
            &mut source,
            &tags,
            &mut preserved,
            false,
        );
        assert_eq!(source, "\n[[include visible]]\n");
    }

    #[test]
    fn unclosed_openers_and_extra_closers_remain_literal_across_passes() {
        let source = concat!(
            "[[/iftags]]\n",
            "[[iftags +alpha]]selected[[/iftags]]\n",
            "[[/iftags]]\n",
            "[[iftags -alpha]]unclosed\n",
            "[[iftags +beta]]repeated\n",
        );
        assert_eq!(
            resolve(source, &["alpha"], 3),
            concat!(
                "[[/iftags]]\n",
                "selected\n",
                "[[/iftags]]\n",
                "[[iftags -alpha]]unclosed\n",
                "[[iftags +beta]]repeated\n",
            ),
        );
    }

    #[test]
    fn skipped_opener_leaves_its_closer_raw_for_ftml_recovery() {
        let mut source = concat!(
            "[!-- documentation opens\n",
            "[[iftags +component-backend]]\n",
            "--]\n",
            "backend content\n",
            "[!-- documentation reopens\n",
            "[[/iftags]]\n",
            "\n",
            "article witness here\n",
        )
        .to_owned();
        let mut preserved = CompatTextFragments::new(&source);

        resolve_outermost_wikidot_iftags(&mut source, &[], &mut preserved);

        assert!(
            source.contains("[[/iftags]]"),
            "the unmatched closer must stay raw: {source:?}",
        );
        assert!(
            !source.contains(text_fragments::COMPAT_TEXT_MARKER_PREFIX),
            "no token may be escaped: {source:?}",
        );
        let restored = preserved.restore(&source);
        for witness in [
            "[[iftags +component-backend]]",
            "backend content",
            "[[/iftags]]",
            "article witness here",
        ] {
            assert!(
                restored.contains(witness),
                "shaped content must survive: {restored:?}",
            );
        }
    }

    #[test]
    fn final_pass_protects_unclosed_openers_before_ftml_recovery() {
        let mut source = concat!(
            "[[iftags +test]]\n",
            "[[div_ class=\"authorlink-wrapper\"]]\n",
            "Calibold",
        )
        .to_owned();
        let original = source.clone();
        let tags = [Cow::Borrowed("test")];
        let mut preserved = CompatTextFragments::new(&source);

        resolve_outermost_wikidot_iftags(&mut source, &tags, &mut preserved);

        assert_ne!(source, original);
        assert_eq!(preserved.restore(&source), original);
    }

    #[test]
    fn literal_region_tokens_do_not_change_pairing() {
        let source = concat!(
            "[[code]]\n[[iftags +alpha]]literal[[/iftags]]\n[[/code]]\n",
            "[[iftags +alpha]]active[[/iftags]]\n",
        );
        assert_eq!(
            resolve(source, &["alpha"], 1),
            concat!(
                "[[code]]\n[[iftags +alpha]]literal[[/iftags]]\n[[/code]]\n",
                "active\n",
            ),
        );
    }

    #[test]
    fn unmatched_inline_raw_does_not_hide_later_inactive_closer() {
        let source = concat!(
            "before\n",
            "[[iftags +component]]\n",
            "documentation\n",
            "* Escaping with @@\n",
            "[[/iftags]]\n",
            "after\n",
        );
        assert_eq!(resolve(source, &[], 1), "before\n\nafter\n");
    }

    #[test]
    fn unmatched_inline_raw_does_not_hide_later_active_closer() {
        let source = concat!(
            "[[iftags +component]]\n",
            "documentation\n",
            "* Escaping with @@\n",
            "[[/iftags]]\n",
        );
        assert_eq!(
            resolve(source, &["component"], 1),
            "\ndocumentation\n* Escaping with @@\n\n",
        );
    }

    #[test]
    fn unmatched_inline_raw_does_not_hide_same_line_inactive_closer() {
        let source =
            "before [[iftags +component]]documentation @@ prose [[/iftags]] after";
        assert_eq!(resolve(source, &[], 1), "before  after");
    }

    #[test]
    fn unmatched_inline_raw_does_not_hide_same_line_active_closer() {
        let source = "[[iftags +component]]documentation @@ prose [[/iftags]]";
        assert_eq!(
            resolve(source, &["component"], 1),
            "documentation @@ prose ",
        );
    }

    #[test]
    fn balanced_inline_raw_closer_does_not_close_active_gate() {
        let source = concat!(
            "[[iftags +component]]\n",
            "@@[[/iftags]]@@\n",
            "selected\n",
            "[[/iftags]]\n",
        );
        assert_eq!(
            resolve(source, &["component"], 1),
            "\n@@[[/iftags]]@@\nselected\n\n",
        );
    }

    #[test]
    fn block_literal_closer_does_not_close_active_gate() {
        let source = concat!(
            "[[iftags +component]]\n",
            "[[code]]\n[[/iftags]]\n[[/code]]\n",
            "selected\n",
            "[[/iftags]]\n",
        );
        assert_eq!(
            resolve(source, &["component"], 1),
            "\n[[code]]\n[[/iftags]]\n[[/code]]\nselected\n\n",
        );
    }

    #[test]
    fn inactive_gate_closes_before_unclosed_literal_blocks() {
        for (source, expected) in [
            (
                concat!(
                    "[[iftags +missing]]\n",
                    "[[code @=\"bad\"]]\n",
                    "[[/iftags]]\n",
                    "[[html]]\n",
                    "<b>malformed head</b>\n",
                    "[[/html]]",
                ),
                "\n[[html]]\n<b>malformed head</b>\n[[/html]]",
            ),
            (
                "[[iftags +missing]]\n[[raw]]\n[[/iftags]]\nunclosed raw",
                "\nunclosed raw",
            ),
            (
                concat!(
                    "[[iftags +missing]]\n",
                    "[[module Rate]]\n",
                    "[[html]]\n",
                    "<b>guarded</b>\n",
                    "[[/html]]\n",
                    "[[/iftags]]\n",
                    "visible",
                ),
                "\nvisible",
            ),
            (
                concat!(
                    "[[iftags +missing]]\n",
                    "[[module CSS]]\n",
                    "[[/iftags]]\n",
                    ".unclosed { color: red; }",
                ),
                "\n.unclosed { color: red; }",
            ),
            (
                concat!(
                    "[[iftags +missing]]\n",
                    "[[module ListPages]]\n",
                    "[[/iftags]]\n",
                    "unclosed module",
                ),
                "\nunclosed module",
            ),
        ] {
            assert_eq!(resolve(source, &[], 1), expected);
        }
    }

    #[test]
    fn inactive_gate_keeps_balanced_module_bodies_opaque() {
        for module in ["ListPages", "CSS"] {
            let source = format!(
                "[[iftags +missing]]\n[[module {module}]]\n[[/iftags]] raw-module\n[[/module]]\n[[html]]\n<b>guarded</b>\n[[/html]]\n[[/iftags]]\nvisible",
            );
            assert_eq!(resolve(&source, &[], 1), "\nvisible", "{module}");
        }
    }

    #[test]
    fn inactive_gate_closes_at_comment_and_raw_cross_boundaries() {
        let comment = concat!(
            "[[iftags +missing]]\n",
            "[!-- [[/iftags]] raw-comment --]\n",
            "[[html]]\n",
            "<b>guarded</b>\n",
            "[[/html]]\n",
            "[[/iftags]]\n",
            "visible",
        );
        assert_eq!(
            resolve(comment, &[], 1),
            concat!(
                " raw-comment --]\n",
                "[[html]]\n",
                "<b>guarded</b>\n",
                "[[/html]]\n",
                "[[/iftags]]\n",
                "visible",
            ),
        );

        let raw = concat!(
            "[[iftags +missing]]\n",
            "[[raw]]\n",
            "[[/iftags]]\n",
            "[[html]]raw-raw[[/html]]\n",
            "[[/raw]]\n",
            "[[html]]\n",
            "<b>guarded</b>\n",
            "[[/html]]\n",
            "[[/iftags]]\n",
            "visible",
        );
        assert_eq!(
            resolve(raw, &[], 1),
            concat!(
                "\n[[html]]raw-raw[[/html]]\n",
                "[[/raw]]\n",
                "[[html]]\n",
                "<b>guarded</b>\n",
                "[[/html]]\n",
                "[[/iftags]]\n",
                "visible",
            ),
        );
    }

    #[test]
    fn inactive_partially_nested_gate_leaves_following_html() {
        let source = concat!(
            "[[iftags +missing]]\n",
            "[[iftags +missing]]\n",
            "inner unclosed\n",
            "[[/iftags]]\n",
            "[[html]]\n",
            "<b>unclosed nested</b>\n",
            "[[/html]]",
        );
        assert_eq!(
            resolve(source, &[], 1),
            "\n[[html]]\n<b>unclosed nested</b>\n[[/html]]",
        );
    }

    #[test]
    fn special_inline_raw_run_does_not_hide_real_closer() {
        let source = "[[iftags +component]]@@@@@@[[/iftags]]@@";
        assert_eq!(resolve(source, &[], 1), "@@");
        assert_eq!(resolve(source, &["component"], 1), "@@@@@@@@");
    }

    #[test]
    fn pinned_url_adjacent_raw_delimiter_keeps_iftags_literal() {
        let source = "[[iftags +component]]https://e.test/a@@b[[/iftags]]@@tail";
        assert_eq!(resolve(source, &[], 1), source);
        assert_eq!(resolve(source, &["component"], 1), source);
    }

    #[test]
    fn raw_delimiter_in_tag_head_does_not_hide_real_closer() {
        let source = "[[iftags +x]][[div data=\"@@\"]]body[[/iftags]]@@tail";
        assert_eq!(resolve(source, &[], 1), "@@tail");
        assert_eq!(resolve(source, &["x"], 1), "[[div data=\"@@\"]]body@@tail",);
    }

    #[test]
    fn inactive_gate_closes_inside_comment_while_active_gate_preserves_it() {
        let source = "[[iftags +x]][!-- https://e.test/a--] [[/iftags]] --]";
        assert_eq!(resolve(source, &[], 1), " --]");
        assert_eq!(resolve(source, &["x"], 1), source);
    }

    #[test]
    fn malformed_block_closer_does_not_expose_conditional_closer() {
        let source = concat!(
            "[[iftags +x]]\n[[code]]\n",
            "[[/code]]]\n[[/iftags]]\n",
            "[[/code]]\n[[/iftags]]",
        );
        assert_eq!(resolve(source, &[], 1), "");
        assert_eq!(
            resolve(source, &["x"], 1),
            "\n[[code]]\n[[/code]]]\n[[/iftags]]\n[[/code]]\n",
        );

        let inline_opener = concat!(
            "[[iftags +x]][[code]]\n",
            "[[/code]]]\n[[/iftags]]\n",
            "[[/code]]\n[[/iftags]]",
        );
        assert_eq!(resolve(inline_opener, &[], 1), "\n[[/code]]\n[[/iftags]]");
        assert_eq!(
            resolve(inline_opener, &["x"], 1),
            "[[code]]\n[[/code]]]\n\n[[/code]]\n[[/iftags]]",
        );
    }

    #[test]
    fn inline_and_indented_block_tag_mentions_do_not_hide_iftags_closer() {
        for (open, close) in [
            ("[[html]]", "[[/html]]"),
            ("[[code]]", "[[/code]]"),
            ("[[module CSS]]", "[[/module]]"),
        ] {
            for prefix in ["{{", "  ", "> "] {
                let source = format!(
                    "[[iftags +component]]\n{prefix}{open} x\n[[/iftags]]\n\n{open}\ny\n{close}",
                );
                assert_eq!(
                    resolve(&source, &[], 1),
                    format!("\n\n{open}\ny\n{close}"),
                    "{open} with prefix {prefix:?}",
                );
                assert_eq!(
                    resolve(&source, &["component"], 1),
                    format!("\n{prefix}{open} x\n\n\n{open}\ny\n{close}"),
                    "{open} active with prefix {prefix:?}",
                );
            }
        }
    }

    #[test]
    fn preserved_nested_spec_is_html_escaped_for_late_restoration() {
        let source = "[[iftags +alpha]][[iftags \"<unsafe>&]]body[[/iftags]][[/iftags]]";
        assert_eq!(
            resolve(source, &["alpha"], 1),
            "[[iftags &quot;&lt;unsafe&gt;&amp;]]body[[/iftags]]",
        );
    }

    #[test]
    fn repeated_siblings_and_unclosed_openers_stay_within_linear_budget() {
        let mut source = String::new();
        for index in 0..10_000 {
            source.push_str(&format!("[[iftags +alpha]]selected-{index}[[/iftags]]\n"));
        }
        for _ in 0..10_000 {
            source.push_str("[[iftags +alpha]]");
        }
        let tags = [Cow::Borrowed("alpha")];
        let mut preserved = CompatTextFragments::new(&source);
        ftml::reset_work();
        ftml::work::observe_input(source.len());
        resolve_outermost_wikidot_iftags(&mut source, &tags, &mut preserved);
        assert!(ftml::work_within_linear_bound(256, 4096));
        source = preserved.restore(&source);
        assert_eq!(source.matches("selected-").count(), 10_000);
        assert_eq!(source.matches("[[iftags +alpha]]").count(), 10_000);

        let mut source = String::from("[[iftags +alpha]]");
        for _ in 0..10_000 {
            source.push_str("[[iftags +beta]]");
        }
        for _ in 0..9_999 {
            source.push_str("[[/iftags]]");
        }
        let mut preserved = CompatTextFragments::new(&source);
        ftml::reset_work();
        ftml::work::observe_input(source.len());
        resolve_outermost_wikidot_iftags(&mut source, &tags, &mut preserved);
        assert!(ftml::work_within_linear_bound(256, 4096));
        source = preserved.restore(&source);
        assert_eq!(source.matches("[[iftags +beta]]").count(), 10_000);
        assert_eq!(source.matches("[[/iftags]]").count(), 9_998);
    }

    #[test]
    fn inactive_literal_recovery_stays_within_linear_budget() {
        let mut source = String::from("[[iftags +missing]]");
        for _ in 0..20_000 {
            source.push_str("[[iftags +missing]]");
        }
        source.push_str("\n[!--");
        for _ in 0..20_000 {
            source.push_str("[[/iftags]]");
        }
        source.push_str("--]");

        ftml::reset_work();
        ftml::work::observe_input(source.len());
        let resolved = resolve(&source, &[], 1);
        assert!(ftml::work_within_linear_bound(256, 4096));
        assert_eq!(resolved, "--]");
    }

    #[test]
    fn exhibited_gate_truncates_attribute_heads_but_not_div() {
        let mut preserved = CompatTextFragments::new("");
        let opener = preserved.push_gate_token_escaped_html_text("[[iftags +en]]");
        let closer = preserved.push_gate_token_escaped_html_text("[[/iftags]]");
        let other = preserved.push_escaped_html_text("plain fragment");
        let mut source = format!(
            "[[image pic.png link=\"{opener}archived:heritage{closer}\" style=\"max-width: none;\"]]\n\
             [[a href=\"{opener}archived:heritage{closer}\" class=\"lnk\"]]BODY[[/a]]\n\
             [[span style=\"{opener}color: red;{closer}\" class=\"spn\"]]BODY[[/span]]\n\
             [[div_ class=\"box {opener}heritage{closer}\"]]BODY[[/div]]\n\
             [[image pic.png link=\"{other}whole\"]]\n"
        );
        truncate_wikidot_heads_at_exhibited_gates(&mut source, &mut preserved);
        assert!(
            source.contains(&format!(
                "[[image pic.png link=\"]]archived:heritage{closer}\" style=\"max-width: none;\"]]"
            )),
            "{source}"
        );
        assert!(
            source.contains(&format!(
                "[[a href=\"]]archived:heritage{closer}\" class=\"lnk\"]]BODY[[/a]]"
            )),
            "{source}"
        );
        assert!(
            source.contains(&format!(
                "[[span style=\"]]color: red;{closer}\" class=\"spn\"]]BODY[[/span]]"
            )),
            "{source}"
        );
        // Div heads never truncate on live, and a non-gate fragment
        // does not trigger the cut.
        assert!(
            source.contains(&format!(
                "[[div_ class=\"box {opener}heritage{closer}\"]]BODY[[/div]]"
            )),
            "{source}"
        );
        assert!(
            source.contains(&format!("[[image pic.png link=\"{other}whole\"]]")),
            "{source}"
        );
        // The three truncating openers were consumed; only the div
        // head still carries one.
        assert_eq!(source.matches(&opener).count(), 1, "{source}");
    }

    #[test]
    fn spill_rewrite_emits_live_junk_links_for_adjacent_gate_pairs() {
        let mut preserved = CompatTextFragments::new("");
        let closer = preserved.push_gate_token_escaped_html_text("[[/iftags]]");
        let jp = preserved.push_gate_token_escaped_html_text("[[iftags +殿堂入り +jp]]");
        let fr = preserved.push_gate_token_escaped_html_text("[[iftags +殿堂入り +fr]]");
        let spill = format!(
            "archived:heritage-collection{closer}{jp}heritage-collection-jp{closer}{fr}patrimoine-francais-de-la-fondation-scp{closer}"
        );
        let rewritten = super::rewrite_spill_junk_links(&mut preserved, &spill);
        let restored = preserved.restore(&rewritten);
        assert_eq!(
            restored,
            "archived:heritage-collection[<a href=\"/iftags]][[iftags\">+殿堂入り +jp</a>]heritage-collection-jp[<a href=\"/iftags]][[iftags\">+殿堂入り +fr</a>]patrimoine-francais-de-la-fondation-scp[[/iftags]]"
        );
    }

    #[test]
    fn spill_rewrite_leaves_non_adjacent_gate_tokens_literal() {
        let mut preserved = CompatTextFragments::new("");
        let closer = preserved.push_gate_token_escaped_html_text("[[/iftags]]");
        let jp = preserved.push_gate_token_escaped_html_text("[[iftags +殿堂入り +jp]]");
        // A body between the closer and opener is not live's junk-link
        // geometry; it must stay literal rather than be rewritten.
        let spill = format!("{closer}some body{jp}");
        let rewritten = super::rewrite_spill_junk_links(&mut preserved, &spill);
        let restored = preserved.restore(&rewritten);
        assert_eq!(restored, "[[/iftags]]some body[[iftags +殿堂入り +jp]]");
    }

    #[test]
    fn gate_bearing_div_head_resolves_against_tags() {
        // Real producing shapes: theme:highlighter-bhl-jp L274 (-テーマ on a
        // テーマ-tagged page) and component:toggle-sidebar-bhl L81
        // (-コンポーネント on a コンポーネント-tagged page). Live evaluates
        // the gate that opens the div head and drops the body, emitting a
        // clean div instead of gate brackets ftml parses as a junk link.
        let mut preserved = CompatTextFragments::new("");
        let open_theme =
            preserved.push_gate_token_escaped_html_text("[[iftags -テーマ]]");
        let close = preserved.push_gate_token_escaped_html_text("[[/iftags]]");
        let open_comp =
            preserved.push_gate_token_escaped_html_text("[[iftags -コンポーネント]]");
        let mut source = format!(
            "[[div {open_theme}style=\"display: none\"{close}]]\n\
             [[div_ {open_comp}style=\"display: none\"{close} class=\"x\"]]\n"
        );
        let tags = vec![Cow::Borrowed("テーマ"), Cow::Borrowed("コンポーネント")];
        super::resolve_gate_bearing_div_heads(&mut source, &preserved, &tags);
        assert_eq!(
            source, "[[div]]\n[[div_ class=\"x\"]]\n",
            "div-head gate should evaluate to a clean head: {source}"
        );
        assert!(!source.contains(&open_theme), "{source}");
        assert!(!source.contains(&open_comp), "{source}");
    }

    #[test]
    fn gate_bearing_div_head_keeps_exhibited_attribute_gates() {
        // A gate inside a quoted attribute value is an exhibit on live
        // (credit:start G3 modalbox class) and must stay opaque.
        let mut preserved = CompatTextFragments::new("");
        let open = preserved.push_gate_token_escaped_html_text("[[iftags 殿堂入り]]");
        let close = preserved.push_gate_token_escaped_html_text("[[/iftags]]");
        let mut source = format!("[[div_ class=\"modalbox {open}heritage{close}\"]]\n");
        let tags = vec![Cow::Borrowed("テーマ")];
        super::resolve_gate_bearing_div_heads(&mut source, &preserved, &tags);
        assert_eq!(
            source,
            format!("[[div_ class=\"modalbox {open}heritage{close}\"]]\n"),
            "attribute-value gate must be left as an exhibit: {source}"
        );
    }

    fn mox_shape() -> String {
        concat!(
            "[[collapsible show=\"見出し\" hide=\"見出し\"]]\nhead\n[[/collapsible]]\n",
            "[[div class=\"mox-3line\"]]\n",
            "||~ a ||~ b ||\n",
            "{{[[div class=\"mox-3line\"]]}}exhibit||||\n",
            "[[/div]]\n",
            "[[collapsible show=\"謝辞\" hide=\"順不同\"]]\n",
            "* [[*User Somebody]]\n",
            "[[/collapsible]]\n",
            "[[collapsible show=\"展開\" hide=\"閉じる\"]]\n",
            "[[code type=\"CSS\"]]\n.x{}\n[[/code]]\n",
            "[[/collapsible]]\n",
        )
        .to_owned()
    }

    #[test]
    fn dupcoll_mox_emulation_drops_first_collapsible_after_exhibiting_block() {
        let mut source = mox_shape();
        source.push_str(
            "[[include :scp-jp:credit:start]]\n[[div class=\"credit first\"]]\n",
        );
        super::drop_cross_closed_mox_collapsible(&mut source);
        assert!(
            !source.contains("謝辞"),
            "victim opener must be removed: {source}"
        );
        assert_eq!(source.matches("[[collapsible").count(), 2, "{source}");
        assert_eq!(source.matches("[[/collapsible]]").count(), 2, "{source}");
        // body survives as a bare list
        assert!(source.contains("* [[*User Somebody]]"), "{source}");
    }

    #[test]
    fn dupcoll_mox_emulation_leaves_standalone_mox_untouched() {
        let mut source = mox_shape(); // no credit:start crossing scope
        let before = source.clone();
        super::drop_cross_closed_mox_collapsible(&mut source);
        assert_eq!(source, before);
    }

    #[test]
    fn dupcoll_mox_emulation_leaves_swapped_order_untouched() {
        let mut source = String::from("[[div class=\"credit first\"]]\n");
        source.push_str(&mox_shape());
        let before = source.clone();
        super::drop_cross_closed_mox_collapsible(&mut source);
        assert_eq!(
            source, before,
            "credit scope before the block must not fire"
        );
    }

    #[test]
    fn dupcoll_mox_emulation_leaves_g1_bare_divclose_untouched() {
        let mut source = mox_shape();
        source.push_str("[[/div]]\n"); // bare g1 closer, no credit:start
        let before = source.clone();
        super::drop_cross_closed_mox_collapsible(&mut source);
        assert_eq!(
            source, before,
            "g1 shape must stay under the existing normalization"
        );
    }

    #[test]
    fn dupcoll_mox_emulation_ignores_non_exhibiting_divs() {
        // Same block but no inline-code div exhibit / no table -> not the mox shape.
        let mut source = String::from(
            "[[div class=\"mox-3line\"]]\nplain body\n[[/div]]\n\
             [[collapsible show=\"A\" hide=\"B\"]]\nx\n[[/collapsible]]\n\
             [[div class=\"credit first\"]]\n",
        );
        let before = source.clone();
        super::drop_cross_closed_mox_collapsible(&mut source);
        assert_eq!(source, before);
    }

    fn render_html(source: &str) -> String {
        use ftml::data::{PageInfo, ScoreValue};
        use ftml::layout::Layout;
        use ftml::render::Render;
        use ftml::render::html::HtmlRender;
        use ftml::settings::{WikitextMode, WikitextSettings};

        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let page_info = PageInfo {
            page: Cow::Borrowed("lv07"),
            category: None,
            site: Cow::Borrowed("lv07"),
            title: Cow::Borrowed("lv07"),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        };
        let mut source = source.to_owned();
        ftml::preprocess_for_layout(&mut source, settings.layout);
        let tokens = ftml::tokenize(&source);
        let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
        HtmlRender.render(&tree, &page_info, &settings).body
    }

    #[test]
    fn lv07_saved_page_tag_hit_and_miss_split_conditional_text() {
        let source = concat!(
            "[!-- LV-07-B --]\n",
            "[[iftags +component]]\n",
            "conditional text\n",
            "[[/iftags]]\n",
            "after\n",
        );
        let hit = render_html(&resolve(source, &["component"], 1));
        let miss = render_html(&resolve(source, &[], 1));
        assert!(hit.contains("conditional text"), "{hit}");
        assert!(!miss.contains("conditional text"), "{miss}");
        assert!(hit.contains("after"), "{hit}");
        assert!(miss.contains("after"), "{miss}");
    }

    #[test]
    fn lv07_cross_closed_div_and_iftags_keeps_div_and_following_text() {
        let source = concat!(
            "[!-- LV-07-A --]\n",
            "[[div]]\n",
            "[[iftags +component]]\n",
            "conditional text\n",
            "[[/div]]\n",
            "[[/iftags]]\n",
            "after\n",
        );
        let resolved = resolve(source, &["component"], 1);
        let div = resolved.find("[[div]]").expect("div opener");
        let text = resolved.find("conditional text").expect("conditional text");
        let closer = resolved.find("[[/div]]").expect("div closer");
        let after = resolved.find("after").expect("following text");
        assert!(div < text && text < closer && closer < after, "{resolved}");
        let html = render_html(&resolved);
        let div = html.find("<div>").expect("cross-close should emit a div");
        let text = html
            .find("<p>conditional text</p>")
            .expect("div should contain the conditional text");
        let after = html
            .find("<p>after</p>")
            .expect("following text should survive");
        assert!(div < text && text < after, "{html}");
        assert_eq!(html.matches("<div>").count(), 1, "{html}");
    }

    #[test]
    fn lv07_repeated_hidden_gates_keep_only_ordered_sentinels() {
        let source = concat!(
            "[!-- LV-07-D --]\n",
            "LV07D_BEFORE\n",
            "[[iftags -zzz]]\n",
            "[!-- hidden comment one --]\n",
            "[[/iftags]]\n",
            "LV07D_MIDDLE\n",
            "[[iftags -zzz]]\n",
            "[!-- hidden comment two --]\n",
            "[[/iftags]]\n",
            "LV07D_AFTER\n",
        );
        let html = render_html(&resolve(source, &["component"], 1));
        assert!(!html.contains("hidden comment"), "{html}");
        let before = html.find("LV07D_BEFORE").expect("before sentinel");
        let middle = html.find("LV07D_MIDDLE").expect("middle sentinel");
        let after = html.find("LV07D_AFTER").expect("after sentinel");
        assert!(before < middle && middle < after, "{html}");
        assert_eq!(html.matches("LV07D_").count(), 3, "{html}");
    }

    fn reference_head_truncation(
        wikitext: &mut String,
        preserved: &mut CompatTextFragments,
    ) {
        const HEAD_OPENERS: [&str; 3] = ["[[image", "[[a", "[[span"];
        let mut output: Option<String> = None;
        let mut copied = 0usize;
        let mut search = 0usize;
        while search < wikitext.len() {
            let mut candidate: Option<(usize, usize)> = None;
            for opener in HEAD_OPENERS {
                if let Some(offset) =
                    find_ascii_case_insensitive(&wikitext[search..], opener)
                {
                    let start = search + offset;
                    if candidate.is_none_or(|(best, _)| start < best) {
                        candidate = Some((start, opener.len()));
                    }
                }
            }
            let Some((head, opener_len)) = candidate else {
                break;
            };
            let is_head = wikitext
                .as_bytes()
                .get(head + opener_len)
                .is_some_and(|byte| byte.is_ascii_whitespace());
            let cut = if is_head {
                exhibited_gate_head_cut(wikitext, preserved, head)
            } else {
                None
            };
            match cut {
                Some((marker_start, marker_end, extent_end)) => {
                    let output = output
                        .get_or_insert_with(|| String::with_capacity(wikitext.len()));
                    output.push_str(&wikitext[copied..marker_start]);
                    output.push_str("]]");
                    output.push_str(&rewrite_spill_junk_links(
                        preserved,
                        &wikitext[marker_end..extent_end + 2],
                    ));
                    copied = extent_end + 2;
                    search = copied;
                }
                None => search = head + 2,
            }
        }
        if let Some(mut output) = output {
            output.push_str(&wikitext[copied..]);
            *wikitext = output;
        }
    }

    fn exhibited_gate_head_cut(
        wikitext: &str,
        preserved: &CompatTextFragments,
        head: usize,
    ) -> Option<(usize, usize, usize)> {
        let (marker_start, marker_len) =
            preserved.first_gate_token_marker(wikitext, head)?;
        if wikitext[head..marker_start].contains("]]") {
            return None;
        }
        let marker_end = marker_start + marker_len;
        let extent_offset = wikitext[marker_end..].find("]]")?;
        Some((marker_start, marker_end, marker_end + extent_offset))
    }

    fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
        let haystack = haystack.as_bytes();
        let needle = needle.as_bytes();
        if needle.len() > haystack.len() {
            return None;
        }
        haystack
            .windows(needle.len())
            .position(|window| window.eq_ignore_ascii_case(needle))
    }

    fn assert_truncation_matches_reference(
        source: &str,
        preserved: &CompatTextFragments,
    ) {
        let (mut actual, mut actual_fragments) = (source.to_owned(), preserved.clone());
        truncate_wikidot_heads_at_exhibited_gates(&mut actual, &mut actual_fragments);
        let (mut expected, mut expected_fragments) =
            (source.to_owned(), preserved.clone());
        reference_head_truncation(&mut expected, &mut expected_fragments);
        assert_eq!(actual, expected, "{source:?}");
        assert_eq!(
            actual_fragments.restore(&actual),
            expected_fragments.restore(&expected),
        );
    }

    #[test]
    fn head_truncation_matches_the_reference_scan() {
        let mut preserved = CompatTextFragments::new("");
        let opener = preserved.push_gate_token_escaped_html_text("[[iftags +x]]");
        let closer = preserved.push_gate_token_escaped_html_text("[[/iftags]]");
        let ordinary = preserved.push("text");
        let tokens = [
            "[[a ",
            "[[IMAGE\n",
            "[[span ",
            "[[a",
            "[",
            "]",
            "]]",
            "é",
            &opener,
            &closer,
            &ordinary,
        ];
        for mut index in 0..tokens.len().pow(4) {
            let mut source = String::new();
            for _ in 0..4 {
                source.push_str(tokens[index % tokens.len()]);
                index /= tokens.len();
            }
            assert_truncation_matches_reference(&source, &preserved);
        }

        let mut state = 1u32;
        for _ in 0..2_000 {
            let mut source = String::new();
            for _ in 0..24 {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                source.push_str(tokens[(state >> 16) as usize % tokens.len()]);
            }
            assert_truncation_matches_reference(&source, &preserved);
        }
    }

    #[test]
    fn head_truncation_visits_each_bracket_or_closed_head_once() {
        const COUNT: usize = 20_000;
        let mut preserved = CompatTextFragments::new("");
        let gate = preserved.push_gate_token_escaped_html_text("[[iftags +x]]");
        for (source, visits) in [
            ("[[a ".repeat(COUNT), 1),
            (format!("{}]]{gate}", "[[a ".repeat(COUNT)), 1),
            (format!("{}{gate}", "[[a x]]".repeat(COUNT)), COUNT),
            (format!("[[a {gate}]]").repeat(COUNT), COUNT),
            (format!("{}{gate}", "[[div]]".repeat(COUNT)), COUNT),
        ] {
            let mut truncated = source.clone();
            ftml::reset_work();
            truncate_wikidot_heads_at_exhibited_gates(
                &mut truncated,
                &mut preserved.clone(),
            );
            assert_eq!(ftml::work_units(), visits);
        }
    }
}
