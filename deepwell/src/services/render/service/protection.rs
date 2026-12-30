/*
 * services/render/service/protection.rs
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

#[cfg(test)]
use super::constants::GENERATED_COMPAT_TABLE_REGEX;
use super::{
    CompatHtmlFragments, CompatTextFragments, RenderService, WikidotWikipediaLink,
};
#[cfg(test)]
use super::{
    LiteralRegionIndex, ProtectedWikidotCompatHtml, WikitextSettings,
    find_balanced_ul_end, neutralize_authored_markers,
    protect_css_modules_before_first_list_pages, wikidot_compat_html_marker,
};

#[derive(Debug)]
struct ArmedProtectionGuard {
    armed: bool,
}

impl Drop for ArmedProtectionGuard {
    fn drop(&mut self) {
        if !self.armed || std::thread::panicking() {
            return;
        }
        panic!("render protection bundle dropped before restoration");
    }
}

#[must_use = "restore the Wikidot protection bundle before dropping it"]
#[derive(Debug)]
pub(in crate::services::render) struct RenderProtectionBundle {
    pub(in crate::services::render) wikidot_css_modules: Vec<String>,
    pub(in crate::services::render) wikidot_compat_html: CompatHtmlFragments,
    pub(in crate::services::render) wikidot_compat_text: CompatTextFragments,
    native_list_wikipedia_links: Vec<WikidotWikipediaLink>,
    armed: ArmedProtectionGuard,
}

#[derive(Debug)]
pub(in crate::services::render) struct DefusedRenderProtection;

#[derive(Debug)]
pub(in crate::services::render) struct RenderProtectionParts {
    pub(in crate::services::render) wikidot_css_modules: Vec<String>,
    pub(in crate::services::render) wikidot_compat_html: CompatHtmlFragments,
    pub(in crate::services::render) wikidot_compat_text: CompatTextFragments,
    pub(in crate::services::render) native_list_wikipedia_links:
        Vec<WikidotWikipediaLink>,
}

impl RenderProtectionBundle {
    pub(in crate::services::render) fn new(
        wikidot_css_modules: Vec<String>,
        wikidot_compat_html: CompatHtmlFragments,
        wikidot_compat_text: CompatTextFragments,
        native_list_wikipedia_links: Vec<WikidotWikipediaLink>,
    ) -> Self {
        Self {
            wikidot_css_modules,
            wikidot_compat_html,
            wikidot_compat_text,
            native_list_wikipedia_links,
            armed: ArmedProtectionGuard { armed: true },
        }
    }

    pub(in crate::services::render) fn restore<R>(
        mut self,
        restore: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let result = restore(&mut self);
        self.defuse();
        result
    }

    pub(in crate::services::render) fn defuse(mut self) -> DefusedRenderProtection {
        self.defuse_in_place();
        DefusedRenderProtection
    }

    /// Disarm the drop guard without consuming the bundle, for error
    /// paths that hold the bundle inside a larger struct.
    pub(in crate::services::render) fn defuse_in_place(&mut self) {
        self.armed.armed = false;
    }

    /// Await a fallible operation while this bundle is armed, defusing
    /// it unless the operation succeeds. The defuse runs from a drop
    /// guard rather than an error arm because the wait can also end by
    /// cancellation: when an outer deadline drops this future (for
    /// example the expansion timeout cancelling a nested render), no
    /// error is returned, but the bundle is still abandoned and must
    /// not panic in Drop. On success the bundle stays armed for the
    /// restoration that follows.
    pub(in crate::services::render) async fn await_or_defuse<T, E>(
        &mut self,
        operation: impl std::future::Future<Output = Result<T, E>>,
    ) -> Result<T, E> {
        struct DefuseUnlessSucceeded<'a> {
            protection: &'a mut RenderProtectionBundle,
            succeeded: bool,
        }

        impl Drop for DefuseUnlessSucceeded<'_> {
            fn drop(&mut self) {
                if !self.succeeded {
                    self.protection.defuse_in_place();
                }
            }
        }

        let mut guard = DefuseUnlessSucceeded {
            protection: self,
            succeeded: false,
        };
        let result = operation.await;
        guard.succeeded = result.is_ok();
        result
    }

    pub(in crate::services::render) fn into_parts(self) -> RenderProtectionParts {
        let Self {
            wikidot_css_modules,
            wikidot_compat_html,
            wikidot_compat_text,
            native_list_wikipedia_links,
            mut armed,
            ..
        } = self;
        armed.armed = false;
        RenderProtectionParts {
            wikidot_css_modules,
            wikidot_compat_html,
            wikidot_compat_text,
            native_list_wikipedia_links,
        }
    }

    pub(in crate::services::render) fn take_native_list_wikipedia_links(
        &mut self,
    ) -> Vec<WikidotWikipediaLink> {
        std::mem::take(&mut self.native_list_wikipedia_links)
    }

    pub(in crate::services::render) fn compat_html(&self) -> &CompatHtmlFragments {
        &self.wikidot_compat_html
    }

    pub(in crate::services::render) fn compat_text(&self) -> &CompatTextFragments {
        &self.wikidot_compat_text
    }

    pub(in crate::services::render) fn compat_text_mut(
        &mut self,
    ) -> &mut CompatTextFragments {
        &mut self.wikidot_compat_text
    }
}

impl RenderService {
    #[cfg(test)]
    pub(in crate::services::render) fn protect_wikidot_css_modules_before_first_list_pages(
        wikitext: &mut String,
        settings: &WikitextSettings,
    ) -> Option<CompatTextFragments> {
        protect_css_modules_before_first_list_pages(wikitext, settings)
    }

    #[cfg(test)]
    pub(in crate::services::render) fn neutralize_authored_wikidot_compat_markers(
        wikitext: &mut String,
    ) {
        neutralize_authored_markers(wikitext);
    }

    #[cfg(test)]
    pub(in crate::services::render) fn protect_generated_wikidot_compat_html(
        wikitext: &mut String,
        settings: &WikitextSettings,
    ) -> Vec<ProtectedWikidotCompatHtml> {
        if !settings.enable_page_syntax {
            return Vec::new();
        }

        let mut fragments = Vec::new();
        *wikitext =
            Self::protect_generated_wikidot_compat_lists(wikitext, &mut fragments);
        let literal_regions = LiteralRegionIndex::new(wikitext);
        let protected = GENERATED_COMPAT_TABLE_REGEX
            .replace_all(wikitext, |captures: &regex::Captures<'_>| {
                let full_match = captures.get(0).expect("compat fragment capture exists");
                if literal_regions.contains(full_match.start()) {
                    return full_match.as_str().to_owned();
                }
                let marker = wikidot_compat_html_marker();
                let html = captures[0]
                    .replace(r#" data-wikijump-compat-listpages="1""#, "")
                    .replace(r#" data-wikijump-compat-list="1""#, "")
                    .replace(r#" data-wikijump-compat-members="1""#, "")
                    .replace(r#" data-wikijump-compat-backlinks="1""#, "")
                    .replace(r#" data-wikijump-compat-new-page="1""#, "")
                    .replace(r#" data-wikijump-compat-clone="1""#, "")
                    .replace(r#" data-wikijump-compat-date="1""#, "");
                fragments.push(ProtectedWikidotCompatHtml {
                    marker: marker.clone(),
                    html,
                });
                marker
            })
            .into_owned();
        *wikitext = protected;
        fragments
    }

    #[cfg(test)]
    pub(in crate::services::render) fn protect_generated_wikidot_compat_lists(
        wikitext: &str,
        fragments: &mut Vec<ProtectedWikidotCompatHtml>,
    ) -> String {
        let mut output = String::with_capacity(wikitext.len());
        let mut rest = wikitext;
        let mut rest_offset = 0usize;
        let list_start = r#"<ul data-wikijump-compat-list="1">"#;
        let literal_regions = LiteralRegionIndex::new(wikitext);

        while let Some(start) = rest.find(list_start) {
            let (before, from_start) = rest.split_at(start);
            output.push_str(before);
            let absolute_start = rest_offset + start;

            if literal_regions.contains(absolute_start) {
                output.push_str(list_start);
                rest = &from_start[list_start.len()..];
                rest_offset = absolute_start + list_start.len();
                continue;
            }

            if let Some(end) = find_balanced_ul_end(from_start) {
                let fragment = &from_start[..end];
                let marker = wikidot_compat_html_marker();
                fragments.push(ProtectedWikidotCompatHtml {
                    marker: marker.clone(),
                    html: fragment.replace(r#" data-wikijump-compat-list="1""#, ""),
                });
                output.push_str(&marker);
                rest = &from_start[end..];
                rest_offset = absolute_start + end;
            } else {
                output.push_str(list_start);
                rest = &from_start[list_start.len()..];
                rest_offset = absolute_start + list_start.len();
            }
        }

        output.push_str(rest);
        output
    }

    #[cfg(test)]
    pub(in crate::services::render) fn restore_protected_generated_wikidot_compat_html(
        mut html: String,
        fragments: &[ProtectedWikidotCompatHtml],
    ) -> String {
        for fragment in fragments {
            html = html.replace(&fragment.marker, &fragment.html);
        }
        html
    }
}
