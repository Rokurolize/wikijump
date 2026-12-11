/*
 * services/render/ftml_remote_handle.rs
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

//! Remote handle trait and snapshot implementation for FTML rendering
//! (WJ-499 / WJ-501).
//!
//! Provides a unified synchronous handle contract bridging Deepwell's
//! pre-fetched page, user, file, include, and hosted-code state into FTML
//! rendering and Sheaf (`ftml.wasm`) preview snapshots.

#![warn(missing_docs)]

use ftml::data::{ScoreValue, UserInfo};
use ftml::render::{PageExistenceResolver, UserInfoResolver};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Metadata for a remote page resolved during FTML rendering.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct RemotePageMetadata {
    /// Site slug owning the page.
    pub site: String,
    /// Full page slug (including category prefix if non-default).
    pub page: String,
    /// Display title of the page.
    pub title: String,
    /// Optional alternate title (e.g., SCP-series title).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt_title: Option<String>,
    /// Current rating score.
    #[serde(default)]
    pub score: i64,
    /// Page tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Whether the page currently exists and is visible to the viewer.
    pub exists: bool,
}

impl RemotePageMetadata {
    /// Converts the numeric score into an FTML `ScoreValue`.
    pub const fn ftml_score(&self) -> ScoreValue {
        ScoreValue::Integer(self.score)
    }
}

/// Artifact returned when a remote handle records a hosted `[[code]]` block.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct PostedCodeArtifact {
    /// Sequential 1-based code block index on the page.
    pub index: usize,
    /// Optional block name attribute.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Hosted URL or path where the code block can be fetched.
    pub url: String,
    /// Byte length of the posted code contents.
    pub byte_len: usize,
}

/// Unified synchronous remote handle trait for FTML rendering (WJ-499 / WJ-501).
///
/// Extends FTML's `PageExistenceResolver` and `UserInfoResolver` so any
/// implementor works directly with `ftml::render::html::HtmlRender` as well as
/// Deepwell's extended file, include, and hosted-code resolution paths.
pub trait FtmlRemoteHandle:
    PageExistenceResolver + UserInfoResolver + Send + Sync
{
    /// Returns full metadata for `(site, page)` if known and accessible.
    fn page_metadata(&self, site: &str, page: &str) -> Option<RemotePageMetadata>;

    /// Resolves the canonical URL for an attachment on `(site, page)`.
    fn file_url(&self, site: &str, page: &str, filename: &str) -> Option<String>;

    /// Resolves the raw wikitext source for an included `(site, page)`.
    fn include_source(&self, site: &str, page: &str) -> Option<String>;

    /// Records a hosted `[[code]]` block and returns its generated artifact
    /// descriptor when code hosting is enabled.
    fn post_code(
        &self,
        site: &str,
        page: &str,
        name: Option<&str>,
        contents: &str,
    ) -> Option<PostedCodeArtifact>;

    /// Returns the base URL (scheme + host) for `site`, if configured.
    fn site_base_url(&self, site: &str) -> Option<String>;
}

/// Safe no-op remote handle for offline, preview, or unauthenticated contexts.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopRemoteHandle;

impl PageExistenceResolver for NoopRemoteHandle {
    fn page_exists(&self, _site: &str, _page: &str) -> bool {
        false
    }

    fn page_title(&self, _site: &str, _page: &str) -> Option<String> {
        None
    }
}

impl UserInfoResolver for NoopRemoteHandle {
    fn user_info(&self, _name: &str) -> Option<UserInfo<'static>> {
        None
    }
}

impl FtmlRemoteHandle for NoopRemoteHandle {
    fn page_metadata(&self, _site: &str, _page: &str) -> Option<RemotePageMetadata> {
        None
    }

    fn file_url(&self, _site: &str, _page: &str, _filename: &str) -> Option<String> {
        None
    }

    fn include_source(&self, _site: &str, _page: &str) -> Option<String> {
        None
    }

    fn post_code(
        &self,
        _site: &str,
        _page: &str,
        _name: Option<&str>,
        _contents: &str,
    ) -> Option<PostedCodeArtifact> {
        None
    }

    fn site_base_url(&self, _site: &str) -> Option<String> {
        None
    }
}

fn normalize_key(value: &str) -> String {
    value.trim().to_ascii_lowercase()
}

/// Pre-fetched, thread-safe snapshot implementation of [`FtmlRemoteHandle`].
///
/// Designed to be hydrated once before rendering (from Deepwell DB queries or a
/// Sheaf JSON-RPC payload) and shared synchronously across the entire render
/// pass without blocking on I/O.
#[derive(Debug, Default)]
pub struct SnapshotRemoteHandle {
    pages: BTreeMap<(String, String), RemotePageMetadata>,
    users: BTreeMap<String, UserInfo<'static>>,
    files: BTreeMap<(String, String, String), String>,
    includes: BTreeMap<(String, String), String>,
    site_base_urls: BTreeMap<String, String>,
    posted_codes: Mutex<Vec<PostedCodeArtifact>>,
}

impl SnapshotRemoteHandle {
    /// Creates an empty snapshot handle.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers metadata for a page.
    pub fn with_page(mut self, metadata: RemotePageMetadata) -> Self {
        let key = (normalize_key(&metadata.site), normalize_key(&metadata.page));
        self.pages.insert(key, metadata);
        self
    }

    /// Registers a resolved user record under both its name and slug.
    pub fn with_user(mut self, user: UserInfo<'static>) -> Self {
        let name_key = normalize_key(&user.user_name);
        let slug_key = normalize_key(&user.user_slug);
        self.users.insert(name_key, user.clone());
        self.users.insert(slug_key, user);
        self
    }

    /// Registers an attachment file URL for `(site, page, filename)`.
    pub fn with_file_url(
        mut self,
        site: impl Into<String>,
        page: impl Into<String>,
        filename: impl Into<String>,
        url: impl Into<String>,
    ) -> Self {
        self.files.insert(
            (
                normalize_key(&site.into()),
                normalize_key(&page.into()),
                filename.into(),
            ),
            url.into(),
        );
        self
    }

    /// Registers raw wikitext source for an included `(site, page)`.
    pub fn with_include_source(
        mut self,
        site: impl Into<String>,
        page: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        self.includes.insert(
            (normalize_key(&site.into()), normalize_key(&page.into())),
            source.into(),
        );
        self
    }

    /// Registers a canonical base URL (e.g. `https://scp-wiki.wikidot.com`) for
    /// a site slug.
    pub fn with_site_base_url(
        mut self,
        site: impl Into<String>,
        base_url: impl Into<String>,
    ) -> Self {
        self.site_base_urls
            .insert(normalize_key(&site.into()), base_url.into());
        self
    }

    /// Returns a snapshot of all hosted `[[code]]` artifacts posted during the
    /// render pass.
    pub fn posted_codes(&self) -> Vec<PostedCodeArtifact> {
        self.posted_codes
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

impl PageExistenceResolver for SnapshotRemoteHandle {
    fn page_exists(&self, site: &str, page: &str) -> bool {
        self.pages
            .get(&(normalize_key(site), normalize_key(page)))
            .is_some_and(|meta| meta.exists)
    }

    fn page_title(&self, site: &str, page: &str) -> Option<String> {
        self.pages
            .get(&(normalize_key(site), normalize_key(page)))
            .filter(|meta| meta.exists)
            .map(|meta| meta.title.clone())
    }
}

impl UserInfoResolver for SnapshotRemoteHandle {
    fn user_info(&self, name: &str) -> Option<UserInfo<'static>> {
        self.users.get(&normalize_key(name)).cloned()
    }
}

impl FtmlRemoteHandle for SnapshotRemoteHandle {
    fn page_metadata(&self, site: &str, page: &str) -> Option<RemotePageMetadata> {
        self.pages
            .get(&(normalize_key(site), normalize_key(page)))
            .cloned()
    }

    fn file_url(&self, site: &str, page: &str, filename: &str) -> Option<String> {
        self.files
            .get(&(
                normalize_key(site),
                normalize_key(page),
                filename.to_owned(),
            ))
            .cloned()
    }

    fn include_source(&self, site: &str, page: &str) -> Option<String> {
        self.includes
            .get(&(normalize_key(site), normalize_key(page)))
            .cloned()
    }

    fn post_code(
        &self,
        site: &str,
        page: &str,
        name: Option<&str>,
        contents: &str,
    ) -> Option<PostedCodeArtifact> {
        let mut guard = self.posted_codes.lock().ok()?;
        let index = guard.len() + 1;
        let base = self
            .site_base_urls
            .get(&normalize_key(site))
            .map(|s| s.trim_end_matches('/'))
            .unwrap_or("");
        let url = format!("{base}/local--code/{}/{index}", normalize_key(page));
        let artifact = PostedCodeArtifact {
            index,
            name: name.map(str::to_owned),
            url,
            byte_len: contents.len(),
        };
        guard.push(artifact.clone());
        Some(artifact)
    }

    fn site_base_url(&self, site: &str) -> Option<String> {
        self.site_base_urls.get(&normalize_key(site)).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ftml::data::{KarmaLevel, PageInfo};
    use ftml::layout::Layout;
    use ftml::render::html::HtmlRender;
    use ftml::settings::{WikitextMode, WikitextSettings};
    use std::borrow::Cow;

    fn sample_page_info() -> PageInfo<'static> {
        PageInfo {
            page: Cow::Borrowed("scp-173"),
            category: None,
            site: Cow::Borrowed("scp-wiki"),
            title: Cow::Borrowed("SCP-173"),
            alt_title: None,
            score: ScoreValue::Integer(100),
            tags: vec![Cow::Borrowed("euclid")],
            language: Cow::Borrowed("en"),
        }
    }

    #[test]
    fn snapshot_handle_resolves_pages_users_files_includes_and_code() {
        let handle = SnapshotRemoteHandle::new()
            .with_site_base_url("scp-wiki", "https://scp-wiki.wikidot.com")
            .with_page(RemotePageMetadata {
                site: "scp-wiki".to_owned(),
                page: "scp-173".to_owned(),
                title: "The Sculpture".to_owned(),
                alt_title: Some("Original".to_owned()),
                score: 420,
                tags: vec!["euclid".to_owned()],
                exists: true,
            })
            .with_user(UserInfo {
                user_id: 42,
                user_name: Cow::Borrowed("Dr Clef"),
                user_slug: Cow::Borrowed("dr-clef"),
                user_karma: KarmaLevel::Zero,
                user_avatar_data: Cow::Borrowed("https://example.test/avatar.png"),
                user_profile_url: Cow::Borrowed("https://example.test/dr-clef"),
            })
            .with_file_url(
                "scp-wiki",
                "scp-173",
                "statue.jpg",
                "https://cdn.example.test/statue.jpg",
            )
            .with_include_source("scp-wiki", "component:theme", "[[module CSS]]");

        assert!(handle.page_exists("scp-wiki", "SCP-173"));
        assert!(!handle.page_exists("scp-wiki", "scp-9999"));
        assert_eq!(
            handle.page_title("scp-wiki", "scp-173").as_deref(),
            Some("The Sculpture")
        );
        assert_eq!(
            handle
                .page_metadata("scp-wiki", "scp-173")
                .unwrap()
                .ftml_score(),
            ScoreValue::Integer(420)
        );
        assert_eq!(handle.user_info("dr-clef").unwrap().user_id, 42);
        assert_eq!(
            handle
                .file_url("scp-wiki", "scp-173", "statue.jpg")
                .as_deref(),
            Some("https://cdn.example.test/statue.jpg")
        );
        assert_eq!(
            handle
                .include_source("scp-wiki", "component:theme")
                .as_deref(),
            Some("[[module CSS]]")
        );
        assert_eq!(
            handle.site_base_url("scp-wiki").as_deref(),
            Some("https://scp-wiki.wikidot.com")
        );

        let posted = handle
            .post_code("scp-wiki", "scp-173", Some("snippet"), "fn main() {}")
            .expect("posted code artifact");
        assert_eq!(posted.index, 1);
        assert_eq!(
            posted.url,
            "https://scp-wiki.wikidot.com/local--code/scp-173/1"
        );
        assert_eq!(handle.posted_codes().len(), 1);
    }

    #[test]
    fn snapshot_handle_integrates_directly_with_ftml_html_renderer() {
        let handle = SnapshotRemoteHandle::new().with_page(RemotePageMetadata {
            site: "scp-wiki".to_owned(),
            page: "scp-173".to_owned(),
            title: "The Sculpture".to_owned(),
            alt_title: None,
            score: 10,
            tags: Vec::new(),
            exists: true,
        });

        let wikitext = "[[[scp-173]]] and [[[missing-page]]]";
        let page_info = sample_page_info();
        let settings = WikitextSettings::from_mode(WikitextMode::Page, Layout::Wikidot);
        let tokens = ftml::tokenize(wikitext);
        let (tree, _) = ftml::parse(&tokens, &page_info, &settings).into();
        let rendered = HtmlRender.render_with_resolvers_and_code_link_allowlist(
            &tree, &page_info, &settings, &handle, &handle, None,
        );

        assert!(rendered.body.contains("href=\"/scp-173\""));
        assert!(rendered.body.contains("newpage"));
    }

    #[test]
    fn noop_handle_returns_safe_defaults() {
        let noop = NoopRemoteHandle;
        assert!(!noop.page_exists("scp-wiki", "scp-173"));
        assert!(noop.page_title("scp-wiki", "scp-173").is_none());
        assert!(noop.user_info("dr-clef").is_none());
        assert!(noop.page_metadata("scp-wiki", "scp-173").is_none());
        assert!(noop.file_url("scp-wiki", "scp-173", "a.png").is_none());
        assert!(noop.include_source("scp-wiki", "a").is_none());
        assert!(noop.post_code("scp-wiki", "a", None, "x").is_none());
        assert!(noop.site_base_url("scp-wiki").is_none());
    }
}
