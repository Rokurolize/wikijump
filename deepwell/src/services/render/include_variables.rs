/*
 * services/render/include_variables.rs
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
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU Affero General Public License for more details.
 *
 * You should have received a copy of the GNU Affero General Public License
 * along with this program.  If not, see <http://www.gnu.org/licenses/>.
 */

use super::compat::text_fragments::CompatTextFragments;
use super::include_comment_branches::remove_unresolved_include_comment_branches_source_local;
use super::include_variable_iftags::resolve_include_variable_iftags;
use super::service::{
    INCLUDE_VARIABLE_CLOSE_SENTINEL, INCLUDE_VARIABLE_OPEN_SENTINEL,
    INCLUDE_VARIABLE_REGEX, WIKIDOT_INCLUDE_OPEN_REGEX,
    WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL,
};
use crate::error::prelude::{Error, ErrorType, Result};
use ftml::data::PageInfo;
use ftml::includes::IncludeRef;
use ftml::{self};
use regex::Regex;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::LazyLock;

pub(super) const MAX_INCLUDE_VARIABLE_EXPANDED_BYTES: usize = 4 * 1024 * 1024;

static INCLUDE_DEFAULT_VARIABLE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{\$(?P<name>[A-Za-z0-9_-]+)(?:\||:-)(?P<default>[^}]*)\}")
        .expect("include default variable regex is valid")
});

pub(in crate::services::render) fn apply_include_variables(
    content: &mut String,
    include: &IncludeRef<'_>,
) -> Result<()> {
    if !content.contains("{$") {
        return Ok(());
    }

    let arguments = include.arguments();
    apply_include_variable_defaults(content, arguments)?;

    let names = arguments
        .iter()
        .map(|(key, _)| key.as_ref())
        .collect::<std::collections::HashSet<_>>();

    for (name, value) in [
        ("author", "%%created_by%%".to_owned()),
        ("shadow", "no".to_owned()),
    ] {
        if !names.contains(name) {
            let placeholder = format!("{{${name}}}");
            replace_include_variable_within_budget(content, &placeholder, &value)?;
        }
    }

    for (key, value) in arguments {
        let placeholder = format!("{{${key}}}");
        replace_include_variable_within_budget(content, &placeholder, value)?;
    }

    Ok(())
}

fn apply_include_variable_defaults(
    content: &mut String,
    arguments: &[(Cow<'_, str>, Cow<'_, str>)],
) -> Result<()> {
    if !content.contains("{$") || (!content.contains('|') && !content.contains(":-")) {
        return Ok(());
    }

    let mut provided: HashMap<&str, &str> = HashMap::with_capacity(arguments.len());
    for (key, value) in arguments {
        provided.insert(key.as_ref(), value.as_ref());
    }

    let mut out = String::with_capacity(content.len());
    let mut last_end = 0;
    let mut changed = false;

    for capture in INCLUDE_DEFAULT_VARIABLE_REGEX.captures_iter(content) {
        let Some(full) = capture.get(0) else {
            continue;
        };
        changed = true;
        out.push_str(&content[last_end..full.start()]);
        let name = capture.name("name").map_or("", |m| m.as_str());
        let default_val = capture.name("default").map_or("", |m| m.as_str());
        let replacement = provided.get(name).copied().unwrap_or(default_val);
        let protected = if splice_inside_directive_attributes(content, full.start()) {
            protect_injected_include_openings_with_tail(replacement, false)
        } else {
            protect_injected_include_openings(replacement)
        };
        if out
            .len()
            .checked_add(protected.len())
            .is_none_or(|len| len > MAX_INCLUDE_VARIABLE_EXPANDED_BYTES)
        {
            return Err(include_variable_expansion_error().into());
        }
        out.push_str(protected.as_ref());
        last_end = full.end();
    }

    if changed {
        out.push_str(&content[last_end..]);
        if out.len() > MAX_INCLUDE_VARIABLE_EXPANDED_BYTES {
            return Err(include_variable_expansion_error().into());
        }
        *content = out;
    }

    Ok(())
}

fn replace_include_variable_within_budget(
    content: &mut String,
    placeholder: &str,
    value: &str,
) -> Result<()> {
    let occurrences = content.matches(placeholder).count();
    if occurrences == 0 {
        return Ok(());
    }

    let removed = occurrences
        .checked_mul(placeholder.len())
        .ok_or_else(include_variable_expansion_error)?;
    let inserted = occurrences
        .checked_mul(value.len())
        .ok_or_else(include_variable_expansion_error)?;
    let projected = content
        .len()
        .checked_sub(removed)
        .and_then(|len| len.checked_add(inserted))
        .ok_or_else(include_variable_expansion_error)?;
    if projected > MAX_INCLUDE_VARIABLE_EXPANDED_BYTES {
        return Err(include_variable_expansion_error().into());
    }

    if value_ends_inside_include_opening(value) {
        // The value ends inside an include opening, so that opening is
        // completed by whatever follows each splice point. Protect it per
        // occurrence: a splice inside another directive's attribute region
        // masks it, any other splice keeps it.
        let kept = protect_injected_include_openings(value);
        let masked = protect_injected_include_openings_with_tail(value, false);
        let mut out = String::with_capacity(content.len() + kept.len());
        let mut last_end = 0;
        for (start, _) in content.match_indices(placeholder) {
            out.push_str(&content[last_end..start]);
            if splice_inside_directive_attributes(content, start) {
                out.push_str(masked.as_ref());
            } else {
                out.push_str(kept.as_ref());
            }
            last_end = start + placeholder.len();
        }
        out.push_str(&content[last_end..]);
        *content = out;
    } else {
        let value = protect_injected_include_openings(value);
        *content = content.replace(placeholder, value.as_ref());
    }
    Ok(())
}

fn protect_injected_include_openings(value: &str) -> Cow<'_, str> {
    protect_injected_include_openings_with_tail(value, true)
}

fn protect_injected_include_openings_with_tail(
    value: &str,
    keep_tail_opening: bool,
) -> Cow<'_, str> {
    if !value.contains("[[") {
        return Cow::Borrowed(value);
    }
    // An opening that starts a line inside the value is left unmasked when
    // the reference would expand it once the value is spliced into the
    // including page: either its directive is complete inside the value
    // (its own `]]` closes a value line), or the value ends inside the
    // opening and the splice completes it -- the info-ayers shape, where a
    // comments argument ends with an unclosed opening that the including
    // template's following text closes. Whether a surviving opening
    // really lands at a line start is decided again on the merged text by
    // the include scanner and the literal-region masking, so an opening
    // that ends up mid-line or inside a literal region still stays
    // literal.
    //
    // A line-start opening whose `]]` carries trailing text on its line,
    // with more value following, is the residue of a malformed spanning
    // match (the badge shape): spliced unmasked, the expansion frames
    // collect it together with the value's tail opening, each refetch
    // carries the same blob in its arguments, and the expansion recurses
    // until the depth cap with the text doubling per level. Those openings
    // are masked, as are openings that do not start a value line at all,
    // which can never start a merged line the way the reference requires.
    // The tail opening is masked per splice instead when the placeholder
    // sits inside another directive's attribute region (see
    // `splice_inside_directive_attributes`): there the value is data for
    // that directive, never template text the reference re-scans.
    let openings = WIKIDOT_INCLUDE_OPEN_REGEX
        .captures_iter(value)
        .filter_map(|capture| {
            let full = capture.get(0)?;
            let keyword = capture.name("keyword")?;
            Some((full.start(), full.end(), keyword.start()))
        })
        .collect::<Vec<_>>();
    let mut masked: Option<String> = None;
    let mut last_end = 0;
    for (index, &(start, end, keyword_start)) in openings.iter().enumerate() {
        let line_start = start == 0 || value.as_bytes()[start - 1] == b'\n';
        if line_start {
            let bound = openings
                .get(index + 1)
                .map_or(value.len(), |&(next_start, _, _)| next_start);
            if include_directive_completes_in_value(value, end, bound) {
                continue;
            }
            let is_tail = index + 1 == openings.len() && !value[end..].contains("]]");
            if is_tail && keep_tail_opening {
                continue;
            }
        }
        let out = masked.get_or_insert_with(|| {
            String::with_capacity(value.len() + WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL.len())
        });
        out.push_str(&value[last_end..start]);
        out.push_str(&value[start..keyword_start]);
        out.push_str(WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL);
        out.push_str(&value[keyword_start..end]);
        last_end = end;
    }
    match masked {
        Some(mut masked) => {
            masked.push_str(&value[last_end..]);
            Cow::Owned(masked)
        }
        None => Cow::Borrowed(value),
    }
}

/// Whether the include directive whose opening ends at `from` reaches its
/// own line-closing `]]` before `bound`: a `]]` immediately followed by a
/// newline or by the end of the value. This is the shape the reference's
/// Include rule can match when it re-scans the merged text.
fn include_directive_completes_in_value(value: &str, from: usize, bound: usize) -> bool {
    let bytes = value.as_bytes();
    let mut cursor = from;
    while cursor + 2 <= bound {
        if &bytes[cursor..cursor + 2] == b"]]" {
            let after = cursor + 2;
            if after == value.len() || bytes[after] == b'\n' {
                return true;
            }
        }
        cursor += 1;
    }
    false
}

/// Whether `value` ends inside a line-start include opening: the last
/// opening in the value starts a value line and no `]]` follows it, so the
/// directive can only be completed by the text after a splice point.
fn value_ends_inside_include_opening(value: &str) -> bool {
    let Some(capture) = WIKIDOT_INCLUDE_OPEN_REGEX.captures_iter(value).last() else {
        return false;
    };
    let full = capture
        .get(0)
        .expect("include opening capture has a full match");
    let line_start = full.start() == 0 || value.as_bytes()[full.start() - 1] == b'\n';
    line_start && !value[full.end()..].contains("]]")
}

/// Whether the splice point at `pos` in `content` sits inside the head of
/// a directive other than `[[include]]` itself: scanning backwards from
/// the splice point, a directive opening appears before any directive
/// close. Inside such a head the substituted value is attribute data (an
/// image URL, a span class, a module argument), not template text, so an
/// include opening it carries stays literal. A splice inside an
/// `[[include]]` head is argument forwarding -- the value travels onward
/// as an argument and is judged again at its final splice -- and a splice
/// in open content is template text; both keep the value's tail opening.
fn splice_inside_directive_attributes(content: &str, pos: usize) -> bool {
    let bytes = content.as_bytes();
    let mut i = pos;
    while i >= 2 {
        match &bytes[i - 2..i] {
            b"]]" => return false,
            b"[[" => {
                let mut name_end = i;
                while name_end < bytes.len()
                    && (bytes[name_end].is_ascii_alphanumeric()
                        || bytes[name_end] == b'-'
                        || bytes[name_end] == b'_')
                {
                    name_end += 1;
                }
                return &content[i..name_end] != "include";
            }
            _ => {}
        }
        i -= 1;
    }
    false
}

fn include_variable_expansion_error() -> Error {
    Error::new(
        format!(
            "include variable expansion exceeded maximum output size of {} bytes",
            MAX_INCLUDE_VARIABLE_EXPANDED_BYTES
        ),
        ErrorType::Render,
    )
}

pub(in crate::services::render) fn apply_include_variables_before_resolving_iftags(
    content: &mut String,
    include: &IncludeRef<'_>,
    page_info: &PageInfo<'_>,
) -> Result<()> {
    apply_include_variables(content, include)?;
    resolve_include_variable_iftags(content, include.variables(), page_info);
    Ok(())
}

pub(in crate::services::render) fn prepare_include_source_variables_and_comment_branches(
    content: &mut String,
    include: &IncludeRef<'_>,
    page_info: &PageInfo<'_>,
    compat_text: &mut CompatTextFragments,
) -> Result<()> {
    apply_include_variables_before_resolving_iftags(content, include, page_info)?;
    remove_unresolved_include_comment_branches_source_local(content, compat_text);
    Ok(())
}

pub(super) fn is_include_variable_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '_' || character == '-'
        })
}

pub(super) fn protect_include_variables(content: &mut String) {
    if !content.contains("{$") {
        return;
    }
    let protected = INCLUDE_VARIABLE_REGEX
        .replace_all(content, |capture: &regex::Captures<'_>| {
            format!(
                "{}{}{}",
                INCLUDE_VARIABLE_OPEN_SENTINEL,
                &capture["name"],
                INCLUDE_VARIABLE_CLOSE_SENTINEL,
            )
        })
        .to_string();

    *content = protected;
}

pub(super) fn unprotect_include_variables(content: &mut String) {
    *content = content
        .replace(INCLUDE_VARIABLE_OPEN_SENTINEL, "{$")
        .replace(INCLUDE_VARIABLE_CLOSE_SENTINEL, "}");
}

#[cfg(test)]
mod tests {
    use super::super::iftags::resolve_outermost_wikidot_iftags_before_include_expansion;
    use super::super::render_budget::SharedRenderCostBudget;
    use super::*;
    use ftml::data::PageRef;
    use ftml::includes::IncludeArguments;
    use ftml::tree::VariableMap;
    use std::borrow::Cow;

    fn include(variables: &[(&'static str, &'static str)]) -> IncludeRef<'static> {
        IncludeRef::new(
            PageRef::page_only("component:test"),
            variables
                .iter()
                .map(|&(name, value)| (Cow::Borrowed(name), Cow::Borrowed(value)))
                .collect::<VariableMap<'static>>(),
        )
    }

    fn include_with_arguments(
        variables: &[(&'static str, &'static str)],
    ) -> IncludeRef<'static> {
        let variables = variables
            .iter()
            .map(|&(name, value)| (Cow::Borrowed(name), Cow::Borrowed(value)))
            .collect::<VariableMap<'static>>();
        let arguments = variables
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect::<IncludeArguments<'static>>();
        IncludeRef::with_arguments(
            PageRef::page_only("component:test"),
            variables,
            arguments,
        )
    }

    #[test]
    fn fold_is_sequential_and_terminates_after_each_argument() {
        let include = include(&[("x", "{$y}{$y}{$y}{$y}"), ("y", "{$x}{$x}{$x}{$x}")]);
        let mut content = "{$x}".to_owned();

        apply_include_variables(&mut content, &include)
            .expect("two-step fold must stay within budget");

        assert_eq!(content, "{$x}".repeat(16));
        assert_eq!(content.len(), 64);
    }

    #[test]
    fn rejects_fold_result_over_the_byte_ceiling() {
        let value = "a".repeat(MAX_INCLUDE_VARIABLE_EXPANDED_BYTES / 2 + 1);
        let arguments = ["x", "y"]
            .into_iter()
            .map(|key| (Cow::Borrowed(key), Cow::Owned(value.clone())))
            .collect::<IncludeArguments<'static>>();
        let variables = arguments.iter().cloned().collect::<VariableMap<'static>>();
        let include = IncludeRef::with_arguments(
            PageRef::page_only("component:test"),
            variables,
            arguments,
        );
        let mut content = "{$x}{$y}".to_owned();

        let error = apply_include_variables(&mut content, &include)
            .expect_err("the two-step fold must exceed the byte ceiling");

        assert_eq!(content.len(), MAX_INCLUDE_VARIABLE_EXPANDED_BYTES / 2 + 5);
        assert!(format!("{error:?}").contains("maximum output size of 4194304 bytes"));
    }

    #[test]
    fn include_opening_injected_by_an_argument_is_protected_in_place() {
        let include = include_with_arguments(&[(
            "x",
            "before [[include component:nested code=inner]] after",
        )]);
        let mut content = "{$x}".to_owned();

        apply_include_variables(&mut content, &include)
            .expect("injected include protection must stay within budget");

        assert_eq!(
            content,
            format!(
                "before [[{}include component:nested code=inner]] after",
                WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL,
            ),
        );
        assert!(!WIKIDOT_INCLUDE_OPEN_REGEX.is_match(&content));
        assert_eq!(
            content.replace(WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL, ""),
            "before [[include component:nested code=inner]] after",
        );
    }

    #[test]
    fn line_start_opening_with_a_complete_directive_stays_unmasked() {
        // The info-ayers shape (PR #4990): a multi-line argument value
        // carries a complete include directive on its own line; the
        // reference expands it once the value is spliced in, so the
        // opening must survive protection.
        let include =
            include_with_arguments(&[("x", "header\n[[include component:nested]]\n")]);
        let mut content = "{$x}".to_owned();

        apply_include_variables(&mut content, &include)
            .expect("injected include protection must stay within budget");

        assert_eq!(content, "header\n[[include component:nested]]\n");
        assert!(WIKIDOT_INCLUDE_OPEN_REGEX.is_match(&content));
    }

    #[test]
    fn spanning_residue_opening_is_masked_but_a_tail_opening_survives_a_bare_splice() {
        // The badge value: the argument blob of a malformed spanning
        // include match. Its first directive carries trailing text after
        // its `]]`, so it is spanning residue and is masked; its last
        // directive never closes inside the value, so at a bare splice it
        // is a tail opening and survives (the info-ayers shape decides
        // tail openings by splice context, not by the value alone).
        let value = "tsf token=0]] Test 1\n[[include component:fixture code=mww token=0]] Test 2\n[[include component:fixture code=sek token=0";
        let include = include_with_arguments(&[("x", value)]);
        let mut content = "{$x}".to_owned();

        apply_include_variables(&mut content, &include)
            .expect("injected include protection must stay within budget");

        assert_eq!(
            content.matches(WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL).count(),
            1,
            "{content}",
        );
        assert!(content.contains("code=sek token=0"));
        assert!(WIKIDOT_INCLUDE_OPEN_REGEX.is_match(&content));
    }

    #[test]
    fn tail_opening_is_masked_when_spliced_into_directive_attributes() {
        // The badge template: the value is spliced into an image URL and
        // a span class, where it is attribute data rather than template
        // text. Both openings are masked at both splices, so the merged
        // text holds no collectable include and the expansion cannot
        // recurse on the blob.
        let value = "tsf token=0]] Test 1\n[[include component:fixture code=mww token=0]] Test 2\n[[include component:fixture code=sek token=0";
        let include = include_with_arguments(&[("x", value)]);
        let mut content =
            "[[image https://example.invalid/{$x}.png]] [[span class=\"{$x}\"]]"
                .to_owned();

        apply_include_variables(&mut content, &include)
            .expect("injected include protection must stay within budget");

        assert_eq!(
            content.matches(WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL).count(),
            4,
            "{content}",
        );
        assert!(!WIKIDOT_INCLUDE_OPEN_REGEX.is_match(&content));
    }

    #[test]
    fn tail_opening_survives_include_argument_forwarding_and_block_splices() {
        // The info-ayers value: a comments argument ending inside an
        // include opening. Forwarding it through another include's
        // argument list and splicing it at a block position both keep the
        // opening, which the including template's following text closes.
        let value = "[[div class=\"blockquote\"]] \nAlpha line \n[[/div]] \n----\n[[include more-by:lt-flops";
        let include = include_with_arguments(&[("x", value)]);

        let mut forwarded = "[[include component:next |comments={$x}]]".to_owned();
        apply_include_variables(&mut forwarded, &include)
            .expect("injected include protection must stay within budget");
        assert_eq!(
            forwarded,
            format!("[[include component:next |comments={value}]]"),
        );

        let mut block = "before\n{$x}\nafter".to_owned();
        apply_include_variables(&mut block, &include)
            .expect("injected include protection must stay within budget");
        assert_eq!(block, format!("before\n{value}\nafter"));
    }

    #[test]
    fn tail_opening_is_masked_for_a_defaulted_placeholder_in_directive_attributes() {
        // The {$name|default} substitution site applies the same splice
        // rule: a value ending inside an include opening, spliced into a
        // span class through a defaulted placeholder, is masked.
        let value = "[[div]] \n----\n[[include more-by:lt-flops";
        let include = include_with_arguments(&[("x", value)]);
        let mut content = "[[span class=\"{$x|fallback}\"]]".to_owned();

        apply_include_variables(&mut content, &include)
            .expect("injected include protection must stay within budget");

        assert_eq!(
            content.matches(WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL).count(),
            1,
            "{content}",
        );
        assert!(!WIKIDOT_INCLUDE_OPEN_REGEX.is_match(&content));
    }

    #[test]
    fn spanning_opening_is_masked_but_a_following_complete_directive_is_not() {
        let include = include_with_arguments(&[(
            "x",
            "[[include component:a code=x]] tail\n[[include component:b]]\n",
        )]);
        let mut content = "{$x}".to_owned();

        apply_include_variables(&mut content, &include)
            .expect("injected include protection must stay within budget");

        assert_eq!(
            content,
            format!(
                "[[{}include component:a code=x]] tail\n[[include component:b]]\n",
                WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL,
            ),
        );
    }

    #[test]
    fn later_argument_rewrites_text_an_earlier_argument_inserted() {
        let include =
            include_with_arguments(&[("first", "{$second}"), ("second", "final")]);
        let mut content = "{$first}".to_owned();

        apply_include_variables(&mut content, &include)
            .expect("fold must stay within budget");

        assert_eq!(content, "final");
    }

    #[test]
    fn later_argument_value_naming_an_earlier_key_stays_literal() {
        let include =
            include_with_arguments(&[("first", "kept"), ("second", "{$first}")]);
        let mut content = "{$second}".to_owned();

        apply_include_variables(&mut content, &include)
            .expect("fold must stay within budget");

        assert_eq!(content, "{$first}");
    }

    #[test]
    fn self_referencing_argument_resolves_once() {
        let include = include_with_arguments(&[("x", "prefix {$x}")]);
        let mut content = "{$x}".to_owned();

        apply_include_variables(&mut content, &include)
            .expect("fold must stay within budget");

        assert_eq!(content, "prefix {$x}");
    }

    #[test]
    fn defaults_apply_only_to_absent_names_before_the_fold() {
        let include =
            include_with_arguments(&[("author", "{$shadow}"), ("shadow", "yes")]);
        let mut content = "{$author}|{$shadow}".to_owned();

        apply_include_variables(&mut content, &include)
            .expect("fold must stay within budget");

        assert_eq!(content, "yes|yes");
    }

    fn test_page_info() -> PageInfo<'static> {
        PageInfo {
            page: Cow::Borrowed("consumer"),
            category: None,
            site: Cow::Borrowed("test"),
            title: Cow::Borrowed("Consumer"),
            alt_title: None,
            score: ftml::data::ScoreValue::Integer(0),
            tags: Vec::new(),
            language: Cow::Borrowed("en"),
        }
    }

    fn prepare_with_budget(
        content: &mut String,
        include: &IncludeRef<'_>,
        budget: Option<&SharedRenderCostBudget>,
    ) -> Result<()> {
        let page_info = test_page_info();
        let mut compat_text = CompatTextFragments::new(content);
        prepare_include_source_variables_and_comment_branches(
            content,
            include,
            &page_info,
            &mut compat_text,
        )?;
        resolve_outermost_wikidot_iftags_before_include_expansion(
            content,
            &page_info.tags,
            &mut compat_text,
            true,
        );
        if let Some(budget) = budget {
            let logical_len = compat_text.logical_len(content).unwrap_or(usize::MAX);
            budget
                .charge_expanded_bytes(logical_len, "include variable expansion")
                .map_err(|error| Error::new(error.to_string(), ErrorType::Render))?;
        }
        Ok(())
    }

    #[test]
    fn unselected_comment_branch_payload_is_not_charged_to_expanded_budget() {
        use super::super::render_budget::RenderCostBudget;

        let payload = "x".repeat(4_096);
        let include = include_with_arguments(&[]);
        let mut content = format!(
            "visible-before\n[!-- {{$feature}}\n{payload}\n[!----]\nvisible-after\n"
        );
        let budget = RenderCostBudget::with_expanded_byte_budget(1_024, 128);

        prepare_with_budget(&mut content, &include, Some(&budget)).expect(
            "dead comment-branch bytes must not consume the expanded byte budget",
        );

        assert_eq!(content, "visible-before\nvisible-after\n");
    }

    #[test]
    fn inactive_iftags_payload_is_not_charged_to_expanded_budget() {
        use super::super::render_budget::RenderCostBudget;

        let payload = "x".repeat(4_096);
        let include = include_with_arguments(&[]);
        let mut content = format!(
            "visible-before\n[[iftags +component]]\n{payload}\n[[/iftags]]\nvisible-after\n"
        );
        let budget = RenderCostBudget::with_expanded_byte_budget(1_024, 128);

        prepare_with_budget(&mut content, &include, Some(&budget))
            .expect("inactive iftags bytes must not consume the expanded byte budget");

        assert_eq!(content, "visible-before\n\nvisible-after\n");
    }

    #[test]
    fn unclosed_comment_branch_logical_bytes_remain_charged_to_expanded_budget() {
        use super::super::render_budget::RenderCostBudget;

        let payload = "x".repeat(4_096);
        let include = include_with_arguments(&[]);
        let mut content = format!("visible-before\n[!-- {{$feature}}\n{payload}\n");
        let budget = RenderCostBudget::with_expanded_byte_budget(1_024, 128);

        let error = prepare_with_budget(&mut content, &include, Some(&budget))
            .expect_err("preserved unclosed branch bytes must remain charged");

        assert!(format!("{error:?}").contains("render cost budget exhausted"));
    }

    #[test]
    fn single_subcap_include_remains_unchanged_under_shared_budget() {
        use super::super::render_budget::RenderCostBudget;

        let budget = RenderCostBudget::new_default();
        let payload = "a".repeat(900_000);
        let variables = [(Cow::Borrowed("x"), Cow::Borrowed(payload.as_str()))]
            .into_iter()
            .collect::<VariableMap<'_>>();
        let arguments = variables
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<IncludeArguments<'_>>();
        let inc = IncludeRef::with_arguments(
            PageRef::page_only("component:leaf"),
            variables,
            arguments,
        );
        let mut content = "{$x}".to_owned();

        prepare_with_budget(&mut content, &inc, Some(&budget))
            .expect("single sub-cap include must succeed");

        assert_eq!(content.len(), 900_000);
    }

    #[test]
    fn sibling_fanout_matrix_rejects_over_aggregate_budget() {
        use super::super::render_budget::RenderCostBudget;

        let leaf_payload = "a".repeat(500_000);
        let variables = [(Cow::Borrowed("x"), Cow::Borrowed(leaf_payload.as_str()))]
            .into_iter()
            .collect::<VariableMap<'_>>();
        let arguments = variables
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<IncludeArguments<'_>>();
        let inc = IncludeRef::with_arguments(
            PageRef::page_only("component:leaf"),
            variables,
            arguments,
        );

        for fanout in [1usize, 2, 4, 8] {
            let budget = RenderCostBudget::new_default();
            for _ in 0..fanout {
                let mut content = "{$x}".to_owned();
                prepare_with_budget(&mut content, &inc, Some(&budget))
                    .expect("fanout <= 8x 500kB fits in 4 MiB budget");
            }
        }

        let budget = RenderCostBudget::new_default();
        let mut rejected_at = None;
        for ordinal in 1..=16 {
            let mut content = "{$x}".to_owned();
            if prepare_with_budget(&mut content, &inc, Some(&budget)).is_err() {
                rejected_at = Some(ordinal);
                break;
            }
        }
        assert_eq!(rejected_at, Some(9));
    }

    #[test]
    fn nested_fanout_tree_rejects_over_aggregate_budget() {
        use super::super::render_budget::RenderCostBudget;

        let node_payload = "b".repeat(500_000);
        let variables = [(Cow::Borrowed("x"), Cow::Borrowed(node_payload.as_str()))]
            .into_iter()
            .collect::<VariableMap<'_>>();
        let arguments = variables
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<IncludeArguments<'_>>();
        let inc = IncludeRef::with_arguments(
            PageRef::page_only("component:fanout"),
            variables,
            arguments,
        );
        let budget = RenderCostBudget::new_default();
        let mut expanded_nodes = 0usize;
        let mut rejected = false;
        'outer: for count in [1usize, 2, 4, 8, 16] {
            for _ in 0..count {
                let mut content = "{$x}".to_owned();
                if prepare_with_budget(&mut content, &inc, Some(&budget)).is_err() {
                    rejected = true;
                    break 'outer;
                }
                expanded_nodes += 1;
            }
        }
        assert!(rejected);
        assert_eq!(expanded_nodes, 8);
    }

    #[test]
    fn default_include_parameters_substitute_provided_or_fallback_values() {
        let inc = include(&[("color", "crimson"), ("empty", "")]);
        let mut content = concat!(
            "Color={$color|blue}; ",
            "Size={$size|12px}; ",
            "Alt={$alt:-fallback}; ",
            "EmptyProvided={$empty|unused}; ",
            "EmptyDefault={$missing|}; ",
            "PlainUnset={$unset}",
        )
        .to_owned();

        apply_include_variables(&mut content, &inc).expect("default expansion succeeds");

        assert_eq!(
            content,
            "Color=crimson; Size=12px; Alt=fallback; EmptyProvided=; EmptyDefault=; PlainUnset={$unset}"
        );
    }

    #[test]
    fn default_include_parameters_mask_only_openings_off_line_starts() {
        let inc = include(&[]);

        // A default that starts with an opening leaves it unmasked: the
        // value starts at a line start of its own, and the merged-text
        // scanner decides whether it really opens an include. Here it
        // lands mid-line, so it stays literal without any masking.
        let mut content = "Body: {$payload|[[include evil]]}".to_owned();
        apply_include_variables(&mut content, &inc).expect("default expansion succeeds");
        assert_eq!(content, "Body: [[include evil]]");

        let mut content = "Body: {$payload|before [[include evil]] after}".to_owned();
        apply_include_variables(&mut content, &inc).expect("default expansion succeeds");
        assert!(content.contains(WIKIDOT_UNEXPANDED_INCLUDE_SENTINEL));
    }

    #[test]
    fn include_opening_at_a_value_line_start_is_left_unmasked() {
        let include =
            include_with_arguments(&[("x", "first\n[[include component:nested]]")]);
        let mut content = "[[div]]\n{$x}\n[[/div]]".to_owned();

        apply_include_variables(&mut content, &include)
            .expect("line-start opening substitution must stay within budget");

        assert_eq!(
            content,
            "[[div]]\nfirst\n[[include component:nested]]\n[[/div]]",
        );
    }
}
