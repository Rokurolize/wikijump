use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::iter;
use uuid::Uuid;

pub const COMPAT_TEXT_MARKER_PREFIX: &str = "WIKIJUMPWIKIDOTCOMPATTEXT";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompatTextFragments {
    namespace: String,
    fragments: Vec<String>,
    #[serde(default)]
    cleanup_exempt_fragments: BTreeSet<usize>,
    #[serde(default)]
    gate_token_fragments: BTreeSet<usize>,
}

impl CompatTextFragments {
    pub fn new(untrusted_source: &str) -> Self {
        let namespace = iter::repeat_with(|| {
            let uuid = Uuid::new_v4().as_simple().to_string();
            format!("{COMPAT_TEXT_MARKER_PREFIX}{}I", &uuid[..16])
        })
        .find(|candidate| !untrusted_source.contains(candidate))
        .expect("an endless supply of candidates holds an unused one");
        Self {
            namespace,
            fragments: Vec::new(),
            cleanup_exempt_fragments: BTreeSet::new(),
            gate_token_fragments: BTreeSet::new(),
        }
    }

    pub fn empty_for_source(&self, untrusted_source: &str) -> Self {
        if untrusted_source.contains(&self.namespace) {
            return Self::new(untrusted_source);
        }
        Self {
            namespace: self.namespace.clone(),
            fragments: Vec::new(),
            cleanup_exempt_fragments: BTreeSet::new(),
            gate_token_fragments: BTreeSet::new(),
        }
    }

    pub fn has_gate_tokens(&self) -> bool {
        !self.gate_token_fragments.is_empty()
    }

    pub fn fragment_count(&self) -> usize {
        self.fragments.len()
    }

    fn push_owned(&mut self, text: String) -> (String, usize) {
        let index = self.fragments.len();
        self.fragments.push(text);
        (format!("{}{index}X", self.namespace), index)
    }

    pub fn push(&mut self, text: &str) -> String {
        self.push_owned(text.to_owned()).0
    }

    pub fn push_authored_runtime_marker_literal(&mut self, text: &str) -> String {
        let (marker, index) = self.push_owned(text.to_owned());
        self.cleanup_exempt_fragments.insert(index);
        marker
    }

    pub fn push_escaped_html_text(&mut self, text: &str) -> String {
        let (marker, index) = self.push_owned(escape_html_text(text));
        self.cleanup_exempt_fragments.insert(index);
        marker
    }

    // Exhibited [[iftags]] tokens are recorded so the render-stage
    // head-truncation pass can tell gate-token markers apart from the
    // registry's other fragments without matching on content.
    pub fn push_gate_token_escaped_html_text(&mut self, text: &str) -> String {
        let (marker, index) = self.push_owned(escape_html_text(text));
        self.cleanup_exempt_fragments.insert(index);
        self.gate_token_fragments.insert(index);
        marker
    }

    // If `text` starts with a marker standing for an exhibited gate
    // token, returns that marker's byte length.
    pub fn gate_token_marker_len_at(&self, text: &str) -> Option<usize> {
        let (index, len) = self.marker_at(text)?;
        self.gate_token_fragments.contains(&index).then_some(len)
    }

    // If `text` starts with a marker standing for an exhibited gate
    // token, returns (marker byte length, the token's escaped text).
    // Used by the spill junk-link rewrite to recognise an adjacent
    // `[[/iftags]]` + `[[iftags ...]]` pair without content matching
    // against the surrounding wikitext.
    pub fn gate_token_marker_info_at(&self, text: &str) -> Option<(usize, &str)> {
        let (index, len) = self.marker_at(text)?;
        self.gate_token_fragments
            .contains(&index)
            .then(|| (len, self.fragments[index].as_str()))
    }

    // Register a fragment whose text is already final HTML and must be
    // inserted verbatim by `restore` (escaping would break the markup).
    // Cleanup-exempt so a cleanup pass cannot strip the emitted anchors.
    pub fn push_raw_html_fragment(&mut self, html: &str) -> String {
        let (marker, index) = self.push_owned(html.to_owned());
        self.cleanup_exempt_fragments.insert(index);
        marker
    }

    // The first marker at or after `from` that stands for an exhibited
    // gate token, as (start, byte length).
    pub fn first_gate_token_marker(
        &self,
        text: &str,
        from: usize,
    ) -> Option<(usize, usize)> {
        let mut search = from;
        while let Some(offset) = text[search..].find(&self.namespace) {
            let start = search + offset;
            if let Some(len) = self.gate_token_marker_len_at(&text[start..]) {
                return Some((start, len));
            }
            search = start + self.namespace.len();
        }
        None
    }

    pub fn push_tracked_escaped_html_text(&mut self, text: &str) -> (String, usize) {
        let (marker, index) = self.push_owned(escape_html_text(text));
        self.cleanup_exempt_fragments.insert(index);
        (marker, index)
    }

    pub fn logical_len_for_tracked_fragments(
        &self,
        text: &str,
        tracked: &BTreeSet<usize>,
    ) -> Option<usize> {
        if tracked.is_empty() {
            return Some(text.len());
        }
        self.logical_len_inner(text, Some(tracked))
    }

    pub fn logical_len(&self, text: &str) -> Option<usize> {
        self.logical_len_inner(text, None)
    }

    fn logical_len_inner(
        &self,
        text: &str,
        tracked: Option<&BTreeSet<usize>>,
    ) -> Option<usize> {
        if self.fragments.is_empty() || !text.contains(&self.namespace) {
            return Some(text.len());
        }

        let mut logical_len = text.len();
        let mut cursor = 0;
        while let Some(offset) = text[cursor..].find(&self.namespace) {
            let start = cursor + offset;
            if let Some((index, marker_len)) = self.marker_at(&text[start..]) {
                let count_fragment = match tracked {
                    Some(tracked) => tracked.contains(&index),
                    None => true,
                };
                if count_fragment {
                    logical_len = logical_len
                        .checked_sub(marker_len)?
                        .checked_add(self.fragments[index].len())?;
                }
                cursor = start + marker_len;
            } else {
                cursor = start + self.namespace.len();
            }
        }
        Some(logical_len)
    }

    pub fn is_empty(&self) -> bool {
        self.fragments.is_empty()
    }

    pub fn contains_marker(&self, text: &str) -> bool {
        !self.fragments.is_empty()
            && text
                .to_ascii_lowercase()
                .contains(&self.namespace.to_ascii_lowercase())
    }

    pub fn restore(&self, text: &str) -> String {
        if self.fragments.is_empty() || !text.contains(&self.namespace) {
            return text.to_owned();
        }

        let mut output = String::with_capacity(text.len());
        let mut cursor = 0;
        while let Some(offset) = text[cursor..].find(&self.namespace) {
            let start = cursor + offset;
            output.push_str(&text[cursor..start]);
            if let Some((index, len)) = self.marker_at(&text[start..]) {
                output.push_str(&self.fragments[index]);
                cursor = start + len;
            } else {
                output.push_str(&self.namespace);
                cursor = start + self.namespace.len();
            }
        }
        output.push_str(&text[cursor..]);
        output
    }

    pub fn restore_with_cleanup(
        &self,
        text: &str,
        cleanup: impl Fn(&str) -> String,
    ) -> String {
        self.restore_with_resolver_and_cleanup(text, str::to_owned, cleanup)
    }

    pub fn restore_with_resolver_and_cleanup(
        &self,
        text: &str,
        resolve: impl Fn(&str) -> String,
        cleanup: impl Fn(&str) -> String,
    ) -> String {
        if self.fragments.is_empty() || !text.contains(&self.namespace) {
            return cleanup(&resolve(text));
        }

        let mut output = String::with_capacity(text.len());
        let mut cursor = 0;
        while let Some(offset) = text[cursor..].find(&self.namespace) {
            let start = cursor + offset;
            output.push_str(&cleanup(&resolve(&text[cursor..start])));
            if let Some((index, len)) = self.marker_at(&text[start..]) {
                let fragment = &self.fragments[index];
                let fragment = resolve(fragment);
                if self.cleanup_exempt_fragments.contains(&index) {
                    output.push_str(&fragment);
                } else {
                    output.push_str(&cleanup(&fragment));
                }
                cursor = start + len;
            } else {
                output.push_str(&self.namespace);
                cursor = start + self.namespace.len();
            }
        }
        output.push_str(&cleanup(&resolve(&text[cursor..])));
        output
    }

    pub fn restore_ignoring_case(&self, text: &str) -> String {
        if self.fragments.is_empty() {
            return text.to_owned();
        }
        let namespace = self.namespace.to_ascii_lowercase();
        let lowered = text.to_ascii_lowercase();
        if !lowered.contains(&namespace) {
            return text.to_owned();
        }

        let mut output = String::with_capacity(text.len());
        let mut cursor = 0;
        while let Some(offset) = lowered[cursor..].find(&namespace) {
            let start = cursor + offset;
            output.push_str(&text[cursor..start]);
            let suffix = &lowered[start + namespace.len()..];
            let digits = suffix.bytes().take_while(u8::is_ascii_digit).count();
            let index = (digits > 0 && suffix.as_bytes().get(digits) == Some(&b'x'))
                .then(|| suffix[..digits].parse::<usize>().ok())
                .flatten()
                .filter(|index| *index < self.fragments.len());
            match index {
                Some(index) => {
                    output.push_str(&self.fragments[index]);
                    cursor = start + namespace.len() + digits + 1;
                }
                None => {
                    output.push_str(&text[start..start + namespace.len()]);
                    cursor = start + namespace.len();
                }
            }
        }
        output.push_str(&text[cursor..]);
        output
    }

    fn marker_at(&self, text: &str) -> Option<(usize, usize)> {
        let suffix = text.strip_prefix(&self.namespace)?;
        let digits = suffix.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || suffix.as_bytes().get(digits) != Some(&b'X') {
            return None;
        }
        let index = suffix[..digits].parse::<usize>().ok()?;
        (index < self.fragments.len())
            .then_some((index, self.namespace.len() + digits + 1))
    }

    pub fn issued_marker_len_at(&self, text: &str) -> Option<usize> {
        self.marker_at(text).map(|(_, len)| len).or_else(|| {
            let lowered = text.to_ascii_lowercase();
            let namespace = self.namespace.to_ascii_lowercase();
            let suffix = lowered.strip_prefix(&namespace)?;
            let digits = suffix.bytes().take_while(u8::is_ascii_digit).count();
            let index = (digits > 0 && suffix.as_bytes().get(digits) == Some(&b'x'))
                .then(|| suffix[..digits].parse::<usize>().ok())
                .flatten()?;
            (index < self.fragments.len()).then_some(namespace.len() + digits + 1)
        })
    }

    pub fn trailing_marker_len(&self, text: &str) -> Option<usize> {
        if self.fragments.is_empty() {
            return None;
        }
        let start = text.rfind(&self.namespace)?;
        let (_, len) = self.marker_at(&text[start..])?;
        (start + len == text.len()).then_some(len)
    }
}

pub fn escape_html_text(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(character),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_presence_tracks_the_registration_kind_instead_of_the_token_text() {
        let mut fragments = CompatTextFragments::new("");
        assert!(!fragments.has_gate_tokens());
        fragments.push_escaped_html_text("[[iftags +example]]");
        assert!(!fragments.has_gate_tokens());
        let marker = fragments.push_gate_token_escaped_html_text("[[iftags +example]]");
        assert!(fragments.has_gate_tokens());
        assert_eq!(
            fragments.first_gate_token_marker(&marker, 0),
            Some((0, marker.len()))
        );
    }

    #[test]
    fn restores_only_registered_fragments_without_recursion() {
        let mut fragments = CompatTextFragments::new("authored source");
        let marker_shaped = format!("{COMPAT_TEXT_MARKER_PREFIX}deadbeefI0X");
        let first = fragments.push(&format!("{{$first-{marker_shaped}}}"));
        let second = fragments.push("{$second}");
        let foreign =
            format!("{COMPAT_TEXT_MARKER_PREFIX}ffffffffffffffffffffffffffffffffI0X");

        assert_eq!(
            fragments.restore(&format!("{first}|{second}|{foreign}")),
            format!("{{$first-{marker_shaped}}}|{{$second}}|{foreign}"),
        );
    }

    #[test]
    fn malformed_and_out_of_range_markers_remain_literal() {
        let mut fragments = CompatTextFragments::new("");
        let valid = fragments.push("{$valid}");
        let malformed = format!("{}nopeX", fragments.namespace);
        let out_of_range = format!("{}9X", fragments.namespace);

        assert_eq!(fragments.restore(&valid), "{$valid}");
        assert_eq!(fragments.restore(&malformed), malformed);
        assert_eq!(fragments.restore(&out_of_range), out_of_range);
    }

    #[test]
    fn cleanup_preserves_authored_marker_text_in_registered_fragments() {
        let mut fragments = CompatTextFragments::new("");
        let marker =
            fragments.push_authored_runtime_marker_literal("authored INTERNAL text");
        let text = format!("before INTERNAL {marker} after");

        assert_eq!(
            fragments.restore_with_cleanup(&text, |text| text.replace("INTERNAL", "")),
            "before  authored INTERNAL text after",
        );
    }

    #[test]
    fn cleanup_removes_nested_runtime_markers_but_preserves_authored_literals() {
        let nested_runtime_marker =
            "WIKIJUMPWIKIDOTCOMPATHTML0123456789abcdef0123456789abcdefI7X";
        let mut fragments = CompatTextFragments::new("");
        let generated_fragment =
            fragments.push(&format!("generated {nested_runtime_marker}"));
        let authored_literal =
            fragments.push_authored_runtime_marker_literal(nested_runtime_marker);
        let text = format!("{generated_fragment}|{authored_literal}");

        assert_eq!(
            fragments.restore_with_cleanup(&text, |text| {
                text.replace(nested_runtime_marker, "")
            }),
            format!("generated |{nested_runtime_marker}"),
        );
    }

    #[test]
    fn nested_registry_resolution_keeps_escaped_authored_marker_literals() {
        let nested_runtime_marker =
            "WIKIJUMPWIKIDOTCOMPATHTML0123456789abcdef0123456789abcdefI7X";
        let authored_marker =
            "WIKIJUMPWIKIDOTCOMPATTEXTffffffffffffffffffffffffffffffffI0X";
        let mut fragments = CompatTextFragments::new("");
        let nested = fragments.push(&format!("generated {nested_runtime_marker}"));
        let authored = fragments.push_escaped_html_text(authored_marker);
        let text = format!("{nested}|{authored}");

        assert_eq!(
            fragments.restore_with_resolver_and_cleanup(
                &text,
                |text| text.replace(nested_runtime_marker, "resolved HTML"),
                |text| {
                    text.replace(nested_runtime_marker, "")
                        .replace(authored_marker, "")
                },
            ),
            format!("generated resolved HTML|{authored_marker}"),
        );
    }

    #[test]
    fn escaped_html_text_uses_the_same_unforgeable_registry() {
        let authored_marker =
            format!("{COMPAT_TEXT_MARKER_PREFIX}ffffffffffffffffffffffffffffffffI0X");
        let mut fragments = CompatTextFragments::new(&authored_marker);
        let dangerous = fragments.push_escaped_html_text("<script>&\"'");
        let second = fragments.push_escaped_html_text("[[module ListPages]]");

        assert_eq!(
            fragments.restore(&format!("{dangerous}|{second}|{authored_marker}")),
            format!(
                "&lt;script&gt;&amp;&quot;&#39;|[[module ListPages]]|{authored_marker}"
            ),
        );
    }

    #[test]
    fn logical_length_counts_every_registered_fragment() {
        let mut fragments = CompatTextFragments::new("");
        let first = fragments.push_escaped_html_text("[[<unsafe>&]]");
        let second = fragments.push("ordinary");
        let source = format!("before{first}middle{second}after");
        let expected = "before".len()
            + escape_html_text("[[<unsafe>&]]").len()
            + "middle".len()
            + "ordinary".len()
            + "after".len();

        assert_eq!(fragments.logical_len(&source), Some(expected));
    }

    #[test]
    fn tracked_logical_length_counts_surviving_restored_fragments_once_per_marker() {
        let mut fragments = CompatTextFragments::new("");
        let (tracked, tracked_index) =
            fragments.push_tracked_escaped_html_text("[[<unsafe>&]]");
        let untracked = fragments.push("ordinary");
        let source = format!("{tracked}|{tracked}|{untracked}");
        let tracked_indices = BTreeSet::from([tracked_index]);
        let restored_tracked_len = escape_html_text("[[<unsafe>&]]").len();

        assert_eq!(
            fragments.logical_len_for_tracked_fragments(&source, &tracked_indices,),
            Some(restored_tracked_len * 2 + 2 + untracked.len()),
        );
        assert_eq!(
            fragments.logical_len_for_tracked_fragments(
                "marker was removed",
                &tracked_indices,
            ),
            Some("marker was removed".len()),
        );
    }

    #[test]
    fn trailing_marker_len_matches_only_registered_suffixes() {
        let mut fragments = CompatTextFragments::new("");
        assert_eq!(fragments.trailing_marker_len("plain"), None);
        let marker = fragments.push("value");
        assert_eq!(
            fragments.trailing_marker_len(&format!("email@example.com{marker}")),
            Some(marker.len()),
        );
        assert_eq!(
            fragments.trailing_marker_len(&format!("{marker}email@example.com")),
            None,
        );
        assert_eq!(
            fragments.trailing_marker_len(&format!("{}99X", fragments.namespace)),
            None,
        );
    }

    #[test]
    fn derived_registries_start_empty_and_avoid_the_source() {
        let mut fragments = CompatTextFragments::new("");
        let marker = fragments.push("one");
        assert_eq!(fragments.fragment_count(), 1);

        let reused = fragments.empty_for_source("ordinary text");
        assert!(reused.is_empty());
        assert_eq!(reused.namespace, fragments.namespace);

        let renamed = fragments.empty_for_source(&marker);
        assert!(renamed.is_empty());
        assert_ne!(renamed.namespace, fragments.namespace);
        assert!(!marker.contains(&renamed.namespace));
    }

    #[test]
    fn gate_token_lookups_ignore_other_markers() {
        let mut fragments = CompatTextFragments::new("");
        let plain = fragments.push("plain");
        let gate = fragments.push_gate_token_escaped_html_text("[[iftags +a<b]]");
        let namespace = fragments.namespace.clone();
        let text = format!("{namespace}é {plain} {gate} tail");
        let gate_start = text.rfind(&gate).unwrap();

        assert_eq!(
            fragments.first_gate_token_marker(&text, 0),
            Some((gate_start, gate.len())),
        );
        assert_eq!(
            fragments.first_gate_token_marker(&text, gate_start + 1),
            None
        );
        assert_eq!(
            fragments.gate_token_marker_info_at(&text[gate_start..]),
            Some((gate.len(), "[[iftags +a&lt;b]]")),
        );
        assert_eq!(fragments.gate_token_marker_info_at(&plain), None);
        assert_eq!(fragments.gate_token_marker_len_at(&plain), None);
        assert_eq!(fragments.gate_token_marker_info_at("text"), None);
    }

    #[test]
    fn raw_html_fragments_survive_cleanup() {
        let mut fragments = CompatTextFragments::new("");
        let html = fragments.push_raw_html_fragment("<a>x</a>");
        let text = fragments.push("<a>y</a>");

        assert_eq!(
            fragments.restore_with_cleanup(&format!("x{html}{text}x"), |text| {
                text.replace('x', "-").replace("<a>", "")
            }),
            "-<a>x</a>y</a>-",
        );
    }

    #[test]
    fn logical_length_counts_only_the_tracked_fragments() {
        let mut fragments = CompatTextFragments::new("");
        let (tracked, index) = fragments.push_tracked_escaped_html_text("a<b");
        let other = fragments.push("longer text");
        let namespace = fragments.namespace.clone();
        let text = format!("{tracked}{other}{namespace}");

        assert_eq!(
            fragments.logical_len_for_tracked_fragments(&text, &BTreeSet::from([index])),
            Some("a&lt;b".len() + other.len() + namespace.len()),
        );
        assert_eq!(
            fragments.logical_len_for_tracked_fragments(&text, &BTreeSet::new()),
            Some(text.len()),
        );
        assert_eq!(
            fragments.logical_len(&text),
            Some("a&lt;b".len() + "longer text".len() + namespace.len()),
        );
        assert_eq!(
            fragments.logical_len("no markers"),
            Some("no markers".len())
        );
    }

    #[test]
    fn an_empty_registry_leaves_text_unchanged() {
        let fragments = CompatTextFragments::new("");
        let text = format!("{}0X", fragments.namespace);

        assert!(!fragments.contains_marker(&text));
        assert_eq!(fragments.restore(&text), text);
        assert_eq!(fragments.restore_ignoring_case(&text), text);
        assert_eq!(fragments.trailing_marker_len(&text), None);
        assert_eq!(fragments.logical_len(&text), Some(text.len()));
        assert_eq!(
            fragments.restore_with_cleanup("x", |text| text.replace('x', "y")),
            "y",
        );
    }

    #[test]
    fn case_insensitive_restoration_keeps_unissued_markers() {
        let mut fragments = CompatTextFragments::new("");
        let marker = fragments.push("Fragment");
        let lowered = marker.to_ascii_lowercase();
        let namespace = fragments.namespace.to_ascii_lowercase();

        assert!(fragments.contains_marker(&lowered));
        assert_eq!(fragments.restore_ignoring_case("plain"), "plain");
        assert_eq!(
            fragments.restore_ignoring_case(&format!(
                "a{lowered}b{namespace}9x{namespace}x{namespace}0c"
            )),
            format!("aFragmentb{namespace}9x{namespace}x{namespace}0c"),
        );
    }

    #[test]
    fn issued_marker_lengths_accept_lowercased_markers_only_when_registered() {
        let mut fragments = CompatTextFragments::new("");
        let marker = fragments.push("x");
        let namespace = fragments.namespace.to_ascii_lowercase();

        assert_eq!(fragments.issued_marker_len_at(&marker), Some(marker.len()));
        assert_eq!(
            fragments
                .issued_marker_len_at(&format!("{}tail", marker.to_ascii_lowercase())),
            Some(marker.len()),
        );
        assert_eq!(
            fragments.issued_marker_len_at(&format!("{namespace}1x")),
            None
        );
        assert_eq!(
            fragments.issued_marker_len_at(&format!("{namespace}x")),
            None
        );
        assert_eq!(fragments.issued_marker_len_at("text"), None);
    }

    #[test]
    fn a_namespace_without_an_issued_marker_is_left_in_place() {
        let mut fragments = CompatTextFragments::new("");
        let marker = fragments.push("<kept>");
        let forged = marker.replace("I0X", "I9X");
        assert_ne!(forged, marker);
        assert_eq!(
            fragments
                .restore_with_cleanup(&format!("{forged} {marker}"), str::to_uppercase),
            format!("{} <KEPT>", forged)
        );
    }
}
