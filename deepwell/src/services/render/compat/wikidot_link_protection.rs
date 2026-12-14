/*
 * services/render/compat/wikidot_link_protection.rs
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

use super::super::service::{
    RenderService, escape_list_pages_html_attr, escape_list_pages_html_text,
};
use std::borrow::Cow;

// FTML parses Wikidot single-bracket links natively (wikipedia interwiki,
// described email, current-page anchors, and starred local links), so the
// FTML render pipeline needs no pre-protection for them. The builder below
// remains for the native list renderer, which builds inline HTML without
// running FTML over list item bodies.

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::services::render) struct WikidotWikipediaLink {
    pub(in crate::services::render) anchor: String,
    pub(in crate::services::render) href: String,
}

impl RenderService {
    pub(in crate::services::render) fn record_wikidot_wikipedia_backlinks(
        backlinks: &mut ftml::data::Backlinks<'_>,
        links: &[WikidotWikipediaLink],
    ) {
        backlinks
            .external_links
            .extend(links.iter().map(|link| Cow::Owned(link.href.clone())));
    }
}

pub(in crate::services::render) fn build_wikidot_wikipedia_link(
    target: &str,
    label: Option<&str>,
) -> WikidotWikipediaLink {
    let href = wikidot_wikipedia_href(target);
    let label = label.filter(|value| !value.is_empty()).unwrap_or(target);
    let anchor = format!(
        r#"<a href="{href}" onclick="window.open(this.href, '_blank'); return false;">{label}</a>"#,
        href = escape_list_pages_html_attr(&href),
        label = escape_list_pages_html_text(label),
    );
    WikidotWikipediaLink { anchor, href }
}

pub(in crate::services::render) fn wikidot_wikipedia_href(page: &str) -> String {
    format!("https://en.wikipedia.org/wiki/{page}")
}
