/*
 * services/render/noindex_module.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::literal_regions::LiteralRegionIndex;
use super::module_tokens::scan_source_modules;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NoIndexExtraction {
    pub(crate) wikitext: String,
    pub(crate) noindex: bool,
}

pub(crate) fn extract_noindex_module(wikitext: &str) -> NoIndexExtraction {
    let literals = LiteralRegionIndex::new_wikidot_module_recognition(wikitext);
    let modules = scan_source_modules(wikitext, &literals, &["NoIndex"]);
    let valid = modules
        .iter()
        .filter(|module| {
            module.head.trim().is_empty()
                && module.body.is_none()
                && module.blank_body_close_end.is_none()
        })
        .collect::<Vec<_>>();
    if valid.is_empty() {
        return NoIndexExtraction {
            wikitext: wikitext.to_owned(),
            noindex: false,
        };
    }

    let mut output = String::with_capacity(wikitext.len());
    let mut cursor = 0usize;
    for module in valid {
        output.push_str(&wikitext[cursor..module.start]);
        cursor = module.end;
    }
    output.push_str(&wikitext[cursor..]);
    NoIndexExtraction {
        wikitext: output,
        noindex: true,
    }
}

pub(crate) fn wikitext_requests_noindex(wikitext: &str) -> bool {
    extract_noindex_module(wikitext).noindex
}

#[cfg(test)]
mod tests {
    use super::extract_noindex_module;

    #[test]
    fn noindex_module_is_removed_and_detected() {
        let extraction = extract_noindex_module(
            "before
[[module NoIndex]]
after
[[module noindex]]
end",
        );
        assert!(extraction.noindex);
        assert_eq!(
            extraction.wikitext,
            "before

after

end"
        );
    }

    #[test]
    fn bodiless_noindex_leaves_following_text_in_the_page() {
        let extraction = extract_noindex_module(
            "[[module NoIndex]]
body
[[/module]]",
        );
        assert!(extraction.noindex);
        assert_eq!(
            extraction.wikitext,
            "
body
[[/module]]"
        );
    }

    #[test]
    fn literal_inline_and_argument_modules_are_not_owned() {
        for source in [
            "x [[module NoIndex]]",
            "[[module NoIndex yes=\"true\"]]",
            "[[code]]
[[module NoIndex]]
[[/code]]",
        ] {
            let extraction = extract_noindex_module(source);
            assert!(!extraction.noindex, "{source}");
            assert_eq!(extraction.wikitext, source, "{source}");
        }
    }
}
