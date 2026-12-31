/*
 * services/render/include_mode.rs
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

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum IncludeMode {
    #[default]
    All,
    ElementsOnly,
    None,
}

const MESSY_INCLUDE_SENTINEL: &str = "WIKIJUMPMESSYINCLUDEOPEN";

impl IncludeMode {
    pub fn allows_any(self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn allows_messy(self) -> bool {
        matches!(self, Self::All)
    }
}

pub fn is_element_include_span(wikitext: &str, start: usize, end: usize) -> bool {
    if start > end || end > wikitext.len() {
        return false;
    }

    let before = &wikitext[..start];
    let line_start = before.rfind('\n').map_or(0, |idx| idx + 1);
    let prefix_on_line = &wikitext[line_start..start];
    if !prefix_on_line
        .bytes()
        .all(|byte| matches!(byte, b' ' | b'\t'))
    {
        return false;
    }

    let after = &wikitext[end..];
    let line_end = after.find('\n').map_or(wikitext.len(), |idx| end + idx);
    let suffix_on_line = &wikitext[end..line_end];
    suffix_on_line
        .bytes()
        .all(|byte| matches!(byte, b' ' | b'\t' | b'\r'))
}

pub fn protect_messy_includes(wikitext: &mut String) -> bool {
    let bytes = wikitext.as_bytes();
    let mut cursor = 0;
    let mut replacements = Vec::new();

    while cursor + 9 <= bytes.len() {
        let Some(rel) = wikitext[cursor..].find("[[") else {
            break;
        };
        let open_start = cursor + rel;
        let after_open = &wikitext[open_start + 2..];
        let trimmed_ws_len = after_open
            .bytes()
            .take_while(|byte| matches!(byte, b' ' | b'\t'))
            .count();
        let keyword_start = open_start + 2 + trimmed_ws_len;
        let rest = &wikitext[keyword_start..];
        let is_include = rest.len() >= 8
            && rest
                .as_bytes()
                .get(..7)
                .is_some_and(|slice| slice.eq_ignore_ascii_case(b"include"))
            && rest
                .as_bytes()
                .get(7)
                .is_some_and(|byte| byte.is_ascii_whitespace());

        if !is_include {
            cursor = open_start + 2;
            continue;
        }

        let Some(close_rel) = wikitext[keyword_start..].find("]]") else {
            break;
        };
        let close_end = keyword_start + close_rel + 2;
        if !is_element_include_span(wikitext, open_start, close_end) {
            replacements.push(open_start);
        }
        cursor = close_end;
    }

    if replacements.is_empty() {
        return false;
    }

    let mut out = String::with_capacity(
        wikitext.len() + replacements.len() * MESSY_INCLUDE_SENTINEL.len(),
    );
    let mut last = 0;
    for open_start in replacements {
        out.push_str(&wikitext[last..open_start]);
        out.push_str(MESSY_INCLUDE_SENTINEL);
        last = open_start + 2;
    }
    out.push_str(&wikitext[last..]);
    *wikitext = out;
    true
}

pub fn restore_messy_includes(wikitext: &mut String) {
    if wikitext.contains(MESSY_INCLUDE_SENTINEL) {
        *wikitext = wikitext.replace(MESSY_INCLUDE_SENTINEL, "[[");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn include_mode_helpers_and_serde() {
        assert_eq!(IncludeMode::default(), IncludeMode::All);
        assert!(IncludeMode::All.allows_any());
        assert!(IncludeMode::All.allows_messy());
        assert!(IncludeMode::ElementsOnly.allows_any());
        assert!(!IncludeMode::ElementsOnly.allows_messy());
        assert!(!IncludeMode::None.allows_any());
        assert!(!IncludeMode::None.allows_messy());

        assert_eq!(
            serde_json::to_string(&IncludeMode::ElementsOnly).unwrap(),
            "\"elements_only\""
        );
        assert_eq!(
            serde_json::from_str::<IncludeMode>("\"none\"").unwrap(),
            IncludeMode::None
        );
    }

    #[test]
    fn classifies_element_vs_messy_includes() {
        let standalone = "Intro\n\n[[include component:theme]]\n\nOutro";
        let start = standalone.find("[[include").unwrap();
        let end = standalone.find("]]").unwrap() + 2;
        assert!(is_element_include_span(standalone, start, end));

        let inline = "Before [[include frag:inline]] after";
        let start = inline.find("[[include").unwrap();
        let end = inline.find("]]").unwrap() + 2;
        assert!(!is_element_include_span(inline, start, end));

        let multiline = "  [[include component:card\n|title=Hello\n]]  \nNext";
        let start = multiline.find("[[include").unwrap();
        let end = multiline.find("]]").unwrap() + 2;
        assert!(is_element_include_span(multiline, start, end));
    }

    #[test]
    fn protects_and_restores_only_messy_includes() {
        let mut text = "[[include component:header]]\nHello [[include frag:name]]!\n  [[include component:footer]]".to_owned();
        let protected = protect_messy_includes(&mut text);
        assert!(protected);
        assert!(text.starts_with("[[include component:header]]"));
        assert!(text.contains("Hello WIKIJUMPMESSYINCLUDEOPENinclude frag:name]]!"));
        assert!(text.ends_with("  [[include component:footer]]"));

        restore_messy_includes(&mut text);
        assert_eq!(
            text,
            "[[include component:header]]\nHello [[include frag:name]]!\n  [[include component:footer]]"
        );
    }

    #[test]
    fn protect_messy_includes_handles_multibyte_utf8_brackets_without_panicking() {
        let mut text = "[[日本語テスト]] Hello [[include frag:name]]!".to_owned();
        let protected = protect_messy_includes(&mut text);
        assert!(protected);
        assert_eq!(
            text,
            "[[日本語テスト]] Hello WIKIJUMPMESSYINCLUDEOPENinclude frag:name]]!"
        );
    }

    #[test]
    fn invalid_spans_are_never_element_includes() {
        let source = "[[include a]]";
        assert!(is_element_include_span(source, 0, source.len()));
        assert!(!is_element_include_span(source, 5, 2));
        assert!(!is_element_include_span(source, 0, source.len() + 1));
    }

    #[test]
    fn sources_without_messy_includes_are_unchanged() {
        for source in [
            "ordinary text",
            "[[div]] text",
            "x [[include unterminated",
            "[[ include a ]]",
        ] {
            let mut wikitext = source.to_owned();
            assert!(!protect_messy_includes(&mut wikitext), "{source}");
            assert_eq!(wikitext, source);
            restore_messy_includes(&mut wikitext);
            assert_eq!(wikitext, source);
        }
    }
}
