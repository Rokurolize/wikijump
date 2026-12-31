use super::super::iftags::{
    preserve_all_ordinary_wikidot_iftags, resolve_gate_bearing_div_heads,
};
use super::super::include_attachment_owners::{
    DirectiveEndScan, wikidot_include_directive_ranges,
};
use super::{
    BTreeMap, CompatTextFragments, INCLUDE_VARIABLE_REGEX, LiteralRegionIndex, PageInfo,
    PageRef, Range, RenderService, WIKIDOT_IMAGE_BLOCK_INCLUDE_START_REGEX,
    WIKIDOT_INCLUDE_OPEN_REGEX, WIKIDOT_LITERAL_INCLUDE_SENTINEL,
    find_wikidot_image_block_directive_end, ftml, has_include_opening_candidate,
    is_include_variable_name, mark_wikidot_generated_iftags_specs,
    parse_wikidot_include_argument, resolve_outermost_wikidot_iftags,
    resolve_outermost_wikidot_iftags_before_include_expansion,
    resolve_outermost_wikidot_iftags_before_include_expansion_for_page_preview,
    resolve_unbound_include_variable_iftags,
    resolve_wikidot_parser_functions_outside_list_pages, semantic_attachment_value,
    split_wikidot_image_block_argument_segments, wikidot_include_segment_is_space,
};

struct IncludeLiteralRegions {
    all: LiteralRegionIndex,
    outside_comments: LiteralRegionIndex,
}

impl IncludeLiteralRegions {
    fn new(source: &str) -> Self {
        Self {
            all: LiteralRegionIndex::new_wikidot_syntax(source),
            outside_comments: LiteralRegionIndex::new_wikidot_syntax_without_comments(
                source,
            ),
        }
    }

    fn hides_include(&self, source: &str, start: usize) -> bool {
        let starts_line = start == 0 || source.as_bytes()[start - 1] == b'\n';
        if starts_line {
            self.outside_comments.contains(start)
        } else {
            self.all.contains(start)
        }
    }
}

impl RenderService {
    pub(in crate::services::render) fn prepare_wikidot_conditionals_for_include_expansion(
        wikitext: &mut String,
        page_info: &ftml::data::PageInfo<'_>,
        preserved: &mut CompatTextFragments,
    ) {
        Self::prepare_wikidot_conditionals_for_include_expansion_with_mode(
            wikitext, page_info, preserved, false,
        );
    }

    pub(in crate::services::render) fn prepare_wikidot_conditionals_after_nested_include_expansion(
        wikitext: &mut String,
        page_info: &ftml::data::PageInfo<'_>,
        preserved: &mut CompatTextFragments,
    ) {
        resolve_unbound_include_variable_iftags(wikitext);
        if wikitext.contains("[[#") {
            mark_wikidot_generated_iftags_specs(wikitext);
            *wikitext = resolve_wikidot_parser_functions_outside_list_pages(wikitext);
        }
        resolve_outermost_wikidot_iftags_before_include_expansion(
            wikitext,
            &page_info.tags,
            preserved,
            false,
        );
    }

    pub(in crate::services::render) fn prepare_wikidot_conditionals_for_include_expansion_with_mode(
        wikitext: &mut String,
        page_info: &ftml::data::PageInfo<'_>,
        preserved: &mut CompatTextFragments,
        preserve_ordinary_iftags: bool,
    ) {
        resolve_unbound_include_variable_iftags(wikitext);
        if wikitext.contains("[[#") {
            mark_wikidot_generated_iftags_specs(wikitext);
            *wikitext = resolve_wikidot_parser_functions_outside_list_pages(wikitext);
        }
        if preserve_ordinary_iftags {
            preserve_all_ordinary_wikidot_iftags(wikitext, preserved);
        } else {
            Self::resolve_wikidot_iftags(wikitext, page_info, preserved);
        }
    }

    #[cfg(test)]
    pub(super) fn prepare_wikidot_conditionals_before_include_expansion(
        wikitext: &mut String,
        page_info: &ftml::data::PageInfo<'_>,
        preserved: &mut CompatTextFragments,
        include_depth: usize,
    ) {
        Self::prepare_wikidot_conditionals_before_include_expansion_with_mode(
            wikitext,
            page_info,
            preserved,
            include_depth,
            false,
        );
    }

    pub(in crate::services::render) fn prepare_wikidot_conditionals_before_include_expansion_with_mode(
        wikitext: &mut String,
        page_info: &ftml::data::PageInfo<'_>,
        preserved: &mut CompatTextFragments,
        include_depth: usize,
        preserve_ordinary_iftags: bool,
    ) {
        if include_depth == 0 {
            resolve_unbound_include_variable_iftags(wikitext);
        }
        if wikitext.contains("[[#") {
            mark_wikidot_generated_iftags_specs(wikitext);
            *wikitext = Self::resolve_wikidot_parser_functions_before_include_collection(
                wikitext,
            );
        }
        if preserve_ordinary_iftags {
            return;
        }
        resolve_outermost_wikidot_iftags_before_include_expansion(
            wikitext,
            &page_info.tags,
            preserved,
            true,
        );
        // A gate that opens a div head is evaluated on live even inside a
        // kept gate body. Resolve it before include expansion so ftml sees
        // a clean head and cannot swallow the preceding include's expansion
        // (theme:highlighter-bhl-jp L271-277).
        resolve_gate_bearing_div_heads(wikitext, preserved, &page_info.tags);
    }

    pub(super) fn prepare_wikidot_conditionals_before_include_expansion_for_page_preview(
        wikitext: &mut String,
        preserved: &mut CompatTextFragments,
        include_depth: usize,
    ) {
        if include_depth == 0 {
            resolve_unbound_include_variable_iftags(wikitext);
        }
        if include_depth == 0 && wikitext.contains("[[#") {
            *wikitext = Self::resolve_wikidot_parser_functions_before_include_collection(
                wikitext,
            );
        }
        resolve_outermost_wikidot_iftags_before_include_expansion_for_page_preview(
            wikitext, preserved,
        );
    }

    pub(super) fn resolve_wikidot_iftags(
        wikitext: &mut String,
        page_info: &ftml::data::PageInfo<'_>,
        preserved: &mut CompatTextFragments,
    ) {
        resolve_outermost_wikidot_iftags(wikitext, &page_info.tags, preserved);
    }

    pub(in crate::services::render) fn resolve_wikidot_parser_functions(
        value: &str,
    ) -> String {
        if !value.contains("[[#") {
            return value.to_owned();
        }
        ftml::preproc::resolve_wikidot_parser_functions(value)
    }

    pub(super) fn resolve_wikidot_parser_functions_before_include_collection(
        source: &str,
    ) -> String {
        let ranges = wikidot_include_directive_ranges(source);
        if ranges.is_empty() {
            return resolve_wikidot_parser_functions_outside_list_pages(source);
        }

        let mut fragments = CompatTextFragments::new(source);
        let mut protected = source.to_owned();
        for range in ranges.into_iter().rev() {
            let marker = fragments.push(&source[range.clone()]);
            protected.replace_range(range, &marker);
        }
        let resolved = resolve_wikidot_parser_functions_outside_list_pages(&protected);
        fragments.restore(&resolved)
    }

    pub(super) fn protect_wikidot_unbound_include_variables(
        wikitext: &mut String,
        fragments: &mut CompatTextFragments,
    ) {
        if !wikitext.contains("{$") {
            return;
        }
        let literal_regions = LiteralRegionIndex::new_wikidot_syntax(wikitext);
        let monospace_regions =
            LiteralRegionIndex::new_wikidot_monospace_syntax(wikitext);
        *wikitext = INCLUDE_VARIABLE_REGEX
            .replace_all(wikitext, |captures: &regex::Captures<'_>| {
                let matched = captures.get(0).expect("full match");
                if literal_regions.contains(matched.start())
                    || monospace_regions.contains(matched.start())
                {
                    matched.as_str().to_owned()
                } else {
                    fragments.push(matched.as_str())
                }
            })
            .into_owned();
    }

    pub(in crate::services::render) fn normalize_wikidot_multiline_includes(
        wikitext: &mut String,
    ) {
        if !wikitext.contains("[[include") {
            return;
        }

        let lines = Self::wikitext_line_ranges(wikitext);
        let mut replacements = Vec::new();
        let mut line_index = 0;

        while line_index < lines.len() {
            let (start, _, line) = lines[line_index];
            let trimmed = Self::trim_wikitext_line(line);
            if !Self::is_wikidot_multiline_include_head(trimmed) {
                line_index += 1;
                continue;
            }
            if !Self::is_wikidot_image_block_include_head(trimmed) {
                line_index += 1;
                continue;
            }

            let mut include_lines = vec![(trimmed.to_owned(), String::new())];
            let mut end_line_index = line_index;
            let mut bracket_depth = Self::wikidot_bracket_depth_delta(trimmed);
            let mut valid = true;
            while !(Self::trim_wikitext_line(lines[end_line_index].2).ends_with("]]")
                && bracket_depth == 0)
            {
                end_line_index += 1;
                if end_line_index >= lines.len() {
                    valid = false;
                    break;
                }
                let continuation = Self::trim_wikitext_line(lines[end_line_index].2);
                if !(continuation.ends_with("]]")
                    || continuation.starts_with('|')
                    || Self::is_wikidot_image_block_parameter_line(continuation))
                {
                    valid = false;
                    break;
                }
                bracket_depth += Self::wikidot_bracket_depth_delta(continuation);
                let raw_line = lines[end_line_index].2;
                let indent = &raw_line[..raw_line.len() - raw_line.trim_start().len()];
                include_lines.push((continuation.to_owned(), indent.to_owned()));
            }

            if !valid || end_line_index >= lines.len() {
                line_index += 1;
                continue;
            }

            let (_, end, _) = lines[end_line_index];
            let mut normalized = String::new();
            for (index, (line, indent)) in include_lines.iter().enumerate() {
                if index > 0 {
                    let previous = &include_lines[index - 1].0;
                    // A parameter-shaped line that does not start with
                    // `|` is still inside the previous argument value
                    // when that value has not been terminated by `|`
                    // yet: live Wikidot keeps the newline and indent
                    // in the value, and the expanded image head then
                    // derives its alt text from that shape. Joining
                    // with a space would rewrite the value.
                    let open_value_segment =
                        normalized.rsplit('|').next().unwrap_or(normalized.as_str());
                    let inside_open_value = open_value_segment.contains('=')
                        && !line.starts_with('|')
                        && line.as_str() != "]]"
                        && (Self::is_wikidot_image_block_parameter_line(line)
                            || parse_wikidot_include_argument(line).is_some());
                    if inside_open_value {
                        normalized.push('\n');
                        normalized.push_str(indent);
                    } else {
                        let at_parameter_boundary = line.starts_with('|')
                            || previous.ends_with('|')
                            || line.as_str() == "]]"
                            || Self::is_wikidot_image_block_parameter_line(line)
                            || parse_wikidot_include_argument(line).is_some();
                        normalized.push(if at_parameter_boundary { ' ' } else { '\n' });
                    }
                }
                normalized.push_str(line);
            }
            while normalized.contains("  ") {
                normalized = normalized.replace("  ", " ");
            }
            normalized = normalized.replace(" ]]", "]]");
            normalized.push('\n');
            replacements.push((start..end, normalized));
            line_index = end_line_index + 1;
        }

        for (range, replacement) in replacements.into_iter().rev() {
            wikitext.replace_range(range, &replacement);
        }
    }

    fn wikidot_bracket_depth_delta(line: &str) -> i64 {
        let opens = line.matches("[[").count() as i64;
        let closes = line.matches("]]").count() as i64;
        opens - closes
    }

    pub(super) fn is_wikidot_multiline_include_head(line: &str) -> bool {
        let Some(rest) = line.strip_prefix("[[include") else {
            return false;
        };
        if !rest
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_whitespace())
        {
            return false;
        }
        let rest = rest.trim_start();
        if rest.is_empty() || rest.contains("]]") {
            return false;
        }
        let target_end = rest
            .find(|character: char| character.is_ascii_whitespace() || character == '|')
            .unwrap_or(rest.len());
        target_end > 0
    }

    fn is_wikidot_image_block_include_head(line: &str) -> bool {
        let Some(rest) = line.strip_prefix("[[include") else {
            return false;
        };
        let rest = rest.trim_start();
        let target_end = rest
            .find(|character: char| character.is_ascii_whitespace() || character == '|')
            .unwrap_or(rest.len());
        &rest[..target_end] == "component:image-block"
    }

    fn is_wikidot_image_block_parameter_line(line: &str) -> bool {
        let Some(parameter) = line.strip_suffix('|') else {
            return false;
        };
        parse_wikidot_include_argument(parameter).is_some()
    }

    pub(super) fn expand_wikidot_image_block_includes(
        wikitext: &mut String,
        page_info: &PageInfo<'_>,
        _attachment_owner: Option<(&str, &str)>,
    ) -> Vec<PageRef> {
        if !WIKIDOT_IMAGE_BLOCK_INCLUDE_START_REGEX.is_match(wikitext) {
            return Vec::new();
        }

        let source = wikitext.clone();
        let literal_regions = IncludeLiteralRegions::new(&source);
        let mut replacements: Vec<(Range<usize>, String)> = Vec::new();
        let mut included_pages = Vec::new();
        let mut search_start = 0;

        while let Some(captures) =
            WIKIDOT_IMAGE_BLOCK_INCLUDE_START_REGEX.captures(&source[search_start..])
        {
            let include_start =
                search_start + captures.get(0).expect("whole match exists").start();
            let match_end =
                search_start + captures.get(0).expect("whole match exists").end();
            let after = captures
                .name("after")
                .expect("after delimiter exists")
                .as_str();
            let (args_start, include_end) = if after == "]]" {
                (match_end - 2, match_end)
            } else {
                let args_start = match_end - after.len();
                let DirectiveEndScan::Found(include_end) =
                    find_wikidot_image_block_directive_end(
                        &source,
                        match_end,
                        source.len(),
                    )
                else {
                    search_start = match_end;
                    continue;
                };
                (args_start, include_end)
            };

            search_start = include_end;

            if literal_regions.hides_include(&source, include_start)
                || !Self::wikidot_image_block_include_is_whole_line(
                    &source,
                    include_start,
                    include_end,
                )
                || !Self::should_expand_wikidot_image_block_include(
                    captures.name("site").map(|site| site.as_str()),
                    page_info,
                )
            {
                continue;
            }

            let Some(args) = Self::parse_wikidot_include_arguments(
                &source[args_start..include_end - 2],
            ) else {
                continue;
            };
            let Some(name) = args.get("name") else {
                continue;
            };

            let caption = args.get("caption").map_or("{$caption}", String::as_str);
            let width = args.get("width").map_or("300px", String::as_str);
            let align = args.get("align").map_or("right", String::as_str);
            let raw_link = args.get("link").map_or("#", String::as_str);
            if semantic_attachment_value(name).is_none_or(str::is_empty) {
                continue;
            }
            let image_attribute = args
                .get("alt")
                .filter(|attribute| is_include_variable_name(attribute))
                .zip(args.get("alt-text"))
                .map(|(attribute, value)| {
                    format!(r#" {attribute}="{}""#, value.replace('"', "&quot;"),)
                })
                .unwrap_or_default();
            let link_attribute = if raw_link == "#" {
                String::new()
            } else {
                format!(" link={raw_link}")
            };

            let replacement = format!(
                concat!(
                    r#"[[div class="scp-image-block block-{align}" style="width:{width}; --_image-block-width:{width};"]]"#,
                    "\n",
                    r#"[[image {image_source}{image_attribute}{link_attribute}]]"#,
                    "\n",
                    r#"[[div class="scp-image-caption"]]"#,
                    "\n",
                    "{caption}\n",
                    "[[/div]]\n",
                    "[[/div]]"
                ),
                align = align,
                width = width,
                image_source = name,
                image_attribute = image_attribute,
                link_attribute = link_attribute,
                caption = caption,
            );

            let mut replacement = replacement;
            if Self::wikidot_image_block_needs_leading_paragraph_break(
                &source[..include_start],
            ) {
                replacement.insert(0, '\n');
            }
            if Self::wikidot_image_block_needs_paragraph_break(&source[include_end..]) {
                replacement.push('\n');
            }

            Self::push_wikidot_image_block_include_refs(
                &mut included_pages,
                captures.name("site").map(|site| site.as_str()),
            );
            replacements.push((include_start..include_end, replacement));
        }

        for (range, replacement) in replacements.into_iter().rev() {
            wikitext.replace_range(range, &replacement);
        }

        included_pages
    }

    pub(super) fn push_wikidot_image_block_include_refs(
        included_pages: &mut Vec<PageRef>,
        site: Option<&str>,
    ) {
        included_pages.push(Self::wikidot_image_block_page_ref(
            site,
            "component:image-block",
        ));
        included_pages.push(Self::wikidot_image_block_page_ref(
            site,
            "component:image-block-base",
        ));
    }

    pub(super) fn wikidot_image_block_page_ref(
        site: Option<&str>,
        page: &str,
    ) -> PageRef {
        match site {
            Some(site) => PageRef::page_and_site(
                ftml::data::canonical_include_site(site).into_owned(),
                page,
            ),
            None => PageRef::page_only(page),
        }
    }

    fn wikidot_image_block_needs_leading_paragraph_break(before: &str) -> bool {
        let Some(rest) = before
            .strip_suffix('\n')
            .map(|rest| rest.strip_suffix('\r').unwrap_or(rest))
        else {
            return false;
        };
        if rest.is_empty() || rest.ends_with('\n') {
            return false;
        }
        let previous_line = rest.lines().next_back().unwrap_or_default().trim();
        !previous_line.is_empty()
            && !(previous_line.len() >= 4
                && previous_line.chars().all(|character| character == '-'))
    }

    fn wikidot_image_block_needs_paragraph_break(after: &str) -> bool {
        let Some(rest) = after
            .strip_prefix('\n')
            .or_else(|| after.strip_prefix("\r\n"))
        else {
            return false;
        };
        if rest.is_empty() || rest.starts_with('\n') || rest.starts_with("\r\n") {
            return false;
        }
        let next_line = rest.lines().next().unwrap_or_default().trim();
        !(next_line.len() >= 4 && next_line.chars().all(|character| character == '-'))
    }

    fn wikidot_image_block_include_is_whole_line(
        source: &str,
        start: usize,
        end: usize,
    ) -> bool {
        let starts_line = start == 0 || source.as_bytes()[start - 1] == b'\n';
        if !starts_line {
            return false;
        }
        let after = &source[end..];
        after.is_empty() || after.starts_with('\n') || after.starts_with("\r\n")
    }

    pub(super) fn should_expand_wikidot_image_block_include(
        include_site: Option<&str>,
        page_info: &PageInfo<'_>,
    ) -> bool {
        page_info.site.as_ref() == "scp-wiki"
            && include_site.is_none_or(|site| {
                ftml::data::canonical_include_site(site).into_owned() == "scp-wiki"
            })
    }

    pub(super) fn is_inside_wikidot_code_block(source: &str, start: usize) -> bool {
        Self::is_inside_wikidot_line_block(source, start, "[[code", "[[/code]]")
    }

    pub(super) fn is_inside_wikidot_html_block(source: &str, start: usize) -> bool {
        Self::is_inside_wikidot_line_block(source, start, "[[html", "[[/html]]")
    }

    fn is_inside_wikidot_line_block(
        source: &str,
        start: usize,
        opener: &str,
        closer: &str,
    ) -> bool {
        let mut inside = false;
        for line in source[..start].lines() {
            let marker = line.trim_start().as_bytes();
            if marker
                .get(..opener.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(opener.as_bytes()))
            {
                if !inside
                    && marker[opener.len()..]
                        .windows(closer.len())
                        .any(|part| part.eq_ignore_ascii_case(closer.as_bytes()))
                {
                    continue;
                }
                inside = true;
            } else if marker
                .get(..closer.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(closer.as_bytes()))
            {
                inside = false;
            }
        }
        inside
    }

    pub(super) fn is_inside_wikidot_escape(source: &str, start: usize) -> bool {
        let line_start = source[..start].rfind('\n').map_or(0, |newline| newline + 1);
        source[line_start..start].matches("@@").count() % 2 == 1
    }

    pub(in crate::services::render) fn is_inside_wikidot_literal_region(
        source: &str,
        start: usize,
    ) -> bool {
        Self::is_inside_wikidot_code_block(source, start)
            || Self::is_inside_wikidot_escape(source, start)
            || Self::is_inside_wikidot_html_block(source, start)
            || Self::is_inside_wikidot_comment(source, start)
    }

    pub(super) fn is_inside_wikidot_comment(source: &str, start: usize) -> bool {
        let before = &source[..start];
        let last_open = before.rfind("[!--");
        let last_close = before.rfind("--]");
        match (last_open, last_close) {
            (Some(open), Some(close)) => open > close,
            (Some(_), None) => true,
            _ => false,
        }
    }

    pub(in crate::services::render) fn mask_wikidot_literal_include_markers(
        wikitext: &mut String,
    ) {
        if !has_include_opening_candidate(wikitext) {
            return;
        }
        let source = wikitext.clone();
        let literal_regions = IncludeLiteralRegions::new(&source);
        let mut replacements = Vec::new();

        for captures in WIKIDOT_INCLUDE_OPEN_REGEX.captures_iter(&source) {
            let keyword = captures
                .name("keyword")
                .expect("include keyword capture exists");
            let opening = captures.get(0).expect("whole match exists");
            if literal_regions.hides_include(&source, opening.start()) {
                replacements.push(keyword.range());
            }
        }

        for range in replacements.into_iter().rev() {
            wikitext.replace_range(range, WIKIDOT_LITERAL_INCLUDE_SENTINEL);
        }
    }

    pub(super) fn unmask_wikidot_literal_include_markers(wikitext: &mut String) {
        if wikitext.contains(WIKIDOT_LITERAL_INCLUDE_SENTINEL) {
            *wikitext = wikitext.replace(WIKIDOT_LITERAL_INCLUDE_SENTINEL, "include");
        }
    }

    pub(super) fn parse_wikidot_include_arguments(
        args: &str,
    ) -> Option<BTreeMap<String, String>> {
        let segments = split_wikidot_image_block_argument_segments(args)?;
        let mut arguments = BTreeMap::new();

        for segment in segments {
            if wikidot_include_segment_is_space(segment) {
                continue;
            }
            let argument = parse_wikidot_include_argument(segment)?;
            if argument
                .value
                .trim_matches(|character: char| character.is_ascii_whitespace())
                .is_empty()
            {
                continue;
            }
            let self_reference = argument
                .value
                .strip_prefix("{$")
                .and_then(|value| value.strip_suffix('}'))
                == Some(argument.raw_key);
            if !self_reference {
                arguments
                    .entry(argument.raw_key.to_ascii_lowercase())
                    .or_insert_with(|| argument.value.to_owned());
            }
        }

        Some(arguments)
    }

    pub(super) fn wikitext_line_ranges(wikitext: &str) -> Vec<(usize, usize, &str)> {
        let mut lines = Vec::new();
        let mut start = 0;

        for (index, character) in wikitext.char_indices() {
            if character == '\n' {
                let end = index + character.len_utf8();
                lines.push((start, end, &wikitext[start..end]));
                start = end;
            }
        }

        if start < wikitext.len() {
            lines.push((start, wikitext.len(), &wikitext[start..]));
        }

        lines
    }

    pub(super) fn trim_wikitext_line(line: &str) -> &str {
        line.trim_end_matches(['\r', '\n'])
            .trim_matches(|character: char| character.is_ascii_whitespace())
    }
}
