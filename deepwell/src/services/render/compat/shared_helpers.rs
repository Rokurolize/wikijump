/*
 * services/render/compat/shared_helpers.rs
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

use super::super::ftml_render::collect_fallback_page_references;
use super::super::service::{RenderProtectionBundle, RenderService};
use crate::error::prelude::Result;
use crate::services::LinkService;
use crate::services::PageExistenceSnapshot;
use crate::services::ServiceContext;
use std::sync::LazyLock;

static RESIDUAL_WIKIDOT_PROTECTION_MARKER_REGEX: LazyLock<regex::Regex> = LazyLock::new(
    || {
        regex::Regex::new(
            r"(?i)WIKIJUMPWIKIDOT(?:COMPAT(?:HTML|TEXT|LINK)|INLINEHTML|COLORSPAN|LISTPAGESELLIPSIS)[0-9a-f]{32}(?:I[0-9]+)?X",
        )
        .expect("residual Wikidot protection marker pattern is valid")
    },
);

impl RenderProtectionBundle {
    pub(in crate::services::render) fn restore_compat_text_with_cleanup(
        &self,
        text: &str,
        cleanup: impl Fn(&str) -> String,
    ) -> String {
        self.wikidot_compat_text.restore_with_resolver_and_cleanup(
            text,
            |fragment| self.restore_nested_compatibility_markers(fragment),
            cleanup,
        )
    }

    pub(in crate::services::render) fn take_css_modules(
        &mut self,
        cleanup: impl Fn(&str) -> String,
    ) -> Vec<String> {
        std::mem::take(&mut self.wikidot_css_modules)
            .into_iter()
            .map(|css| {
                self.wikidot_compat_text
                    .restore_with_cleanup(&css, &cleanup)
            })
            .collect()
    }
}

impl RenderService {
    pub(in crate::services::render) fn strip_residual_wikidot_protection_markers(
        html: &str,
    ) -> String {
        RESIDUAL_WIKIDOT_PROTECTION_MARKER_REGEX
            .replace_all(html, "")
            .into_owned()
    }

    pub(in crate::services::render) fn strip_residual_markers_if_nested(
        html: &str,
        nested_render: bool,
    ) -> String {
        if nested_render {
            html.to_owned()
        } else {
            Self::strip_residual_wikidot_protection_markers(html)
        }
    }

    pub(in crate::services::render) async fn resolve_list_pages_page_existence(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        site_slug: &str,
        wikitext: &str,
        viewer_user_id: Option<i64>,
    ) -> Result<PageExistenceSnapshot> {
        let page_refs = collect_fallback_page_references(wikitext);
        LinkService::resolve_page_existence(
            ctx,
            site_id,
            site_slug,
            &page_refs,
            viewer_user_id,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::test_database::TestDatabase;

    #[tokio::test]
    async fn list_pages_page_existence_resolves_page_links() {
        let runtime = TestDatabase::new().start().await;
        let snapshot = RenderService::resolve_list_pages_page_existence(
            &runtime.ctx(),
            1,
            "test-site",
            "[[[sample]]]",
            None,
        )
        .await
        .unwrap();
        assert_eq!(
            snapshot.known_page_exists("test-site", "sample"),
            Some(false)
        );
    }

    #[test]
    fn nested_render_skips_residual_marker_stripping() {
        let marker = format!("WIKIJUMPWIKIDOTCOMPATHTML{}X", "0".repeat(32));
        let html = format!("<p>{marker}</p>");

        assert_eq!(
            RenderService::strip_residual_markers_if_nested(&html, true),
            html
        );
        assert_eq!(
            RenderService::strip_residual_markers_if_nested(&html, false),
            "<p></p>"
        );
    }
}
