/*
 * services/render/ftml_css.rs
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

//! Standard FTML `wj-*` stylesheet asset and class registry.
//!
//! Exposes the bundled `ftml-standard.css` stylesheet defining every standard
//! `wj-`-namespaced class emitted by FTML under `Layout::Wikijump` so themes,
//! clients, and RPC consumers can load consistent base rules without relying
//! on inline `style="..."` attributes.

#![warn(missing_docs)]

/// Bundled standard FTML stylesheet defining all `wj-*` classes.
pub const FTML_STANDARD_CSS: &str = include_str!("../../../misc/ftml-standard.css");

/// Canonical inventory of `wj-*` CSS classes defined in [`FTML_STANDARD_CSS`].
pub const FTML_STANDARD_CLASSES: &[&str] = &[
    "wj-hidden",
    "wj-invisible",
    "wj-fallback",
    "wj-monospace",
    "wj-raw",
    "wj-note",
    "wj-align-left",
    "wj-align-right",
    "wj-align-center",
    "wj-align-justify",
    "wj-float-left",
    "wj-float-right",
    "wj-float-center",
    "wj-float-justify",
    "wj-clear-float",
    "wj-clear-float-left",
    "wj-clear-float-right",
    "wj-clear-float-both",
    "wj-anchor",
    "wj-anchor-target",
    "wj-link",
    "wj-link-internal",
    "wj-link-external",
    "wj-link-anchor",
    "wj-link-interwiki",
    "wj-link-missing",
    "wj-error",
    "wj-error-block",
    "wj-error-inline",
    "wj-collapsible",
    "wj-collapsible-button",
    "wj-collapsible-button-top",
    "wj-collapsible-button-bottom",
    "wj-collapsible-show-text",
    "wj-collapsible-hide-text",
    "wj-collapsible-content",
    "wj-tabs",
    "wj-tabs-content",
    "wj-table",
    "wj-table-simple",
    "wj-table-advanced",
    "wj-title",
    "wj-footnote-ref",
    "wj-footnote-ref-marker",
    "wj-footnote-ref-tooltip",
    "wj-footnote-ref-tooltip-label",
    "wj-footnote-ref-contents",
    "wj-footnote-list",
    "wj-footnote-list-item",
    "wj-footnote-list-item-marker",
    "wj-footnote-list-item-contents",
    "wj-footnote-sep",
    "wj-bibliography",
    "wj-bibliography-title",
    "wj-bibliography-item",
    "wj-bibliography-item-marker",
    "wj-bibliography-sep",
    "wj-bibliography-ref",
    "wj-bibliography-ref-marker",
    "wj-bibliography-ref-tooltip",
    "wj-bibliography-ref-tooltip-label",
    "wj-bibliography-ref-contents",
    "wj-math",
    "wj-math-block",
    "wj-math-inline",
    "wj-math-source",
    "wj-math-ml",
    "wj-equation-number",
    "wj-equation-paren",
    "wj-equation-paren-open",
    "wj-equation-paren-close",
    "wj-equation-ref",
    "wj-equation-ref-marker",
    "wj-equation-ref-tooltip",
    "wj-image-container",
    "wj-image",
    "wj-audio",
    "wj-video",
    "wj-gallery",
    "wj-embed",
    "wj-embed-video",
    "wj-social",
    "wj-standalone-button",
    "wj-date",
    "wj-date-hover",
    "wj-sprite",
    "wj-user-info",
    "wj-user-info-name",
];

/// Returns the standard FTML stylesheet defining all `wj-*` classes.
pub const fn ftml_standard_css() -> &'static str {
    FTML_STANDARD_CSS
}

/// Reports whether `class_name` is part of the standard `wj-*` FTML class set.
pub fn is_standard_ftml_class(class_name: &str) -> bool {
    FTML_STANDARD_CLASSES.contains(&class_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_registered_class_has_selector_in_stylesheet() {
        let css = ftml_standard_css();
        for class_name in FTML_STANDARD_CLASSES {
            assert!(
                class_name.starts_with("wj-"),
                "expected wj- namespace for {class_name}"
            );
            let selector = format!(".{class_name}");
            assert!(
                css.contains(&selector),
                "missing selector {selector} in ftml-standard.css"
            );
        }
    }

    #[test]
    fn class_lookup_distinguishes_standard_and_custom_names() {
        assert!(is_standard_ftml_class("wj-hidden"));
        assert!(is_standard_ftml_class("wj-invisible"));
        assert!(is_standard_ftml_class("wj-fallback"));
        assert!(is_standard_ftml_class("wj-anchor"));
        assert!(!is_standard_ftml_class("custom-box"));
    }
}
