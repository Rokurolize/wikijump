/*
 * services/render/cross_site_files.rs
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

use super::percent_encoding::percent_decode_path_segment;
use super::wikidot_hosts::is_wikidot_www_host;
use regex::Regex;
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::LazyLock;

static CROSS_SITE_WDFILES_LOCAL_FILE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:https?:)?//(?P<host>[A-Za-z0-9.-]+)(?::[0-9]+)?(?P<path>/+local--files/[^"'<>\s)|\]|]+)"#,
    )
    .unwrap()
});

thread_local! {
    static GATE: RefCell<Option<CrossSiteImportedFiles>> = const { RefCell::new(None) };
}

/// Page/filename pairs the current site actually holds.
///
/// Wikidot serves `*.wdfiles.com/local--files/<page>/<file>` from the site
/// named by the host. A mirror may retarget that URL onto itself only when
/// it holds that same page and filename. An uninstalled gate means the caller
/// has not loaded attachment presence, and the historical claim-all behavior
/// remains. An installed gate, including an empty one, claims only listed
/// attachments.
#[derive(Clone, Debug, Default)]
pub(super) struct CrossSiteImportedFiles {
    keys: HashSet<String>,
}

impl CrossSiteImportedFiles {
    pub(super) fn insert(&mut self, page: &str, name: &str) {
        self.keys.insert(attachment_map_key(page, name));
    }

    fn contains(&self, page: &str, name: &str) -> bool {
        self.keys.contains(&attachment_map_key(page, name))
    }
}

pub(super) struct CrossSiteFileGate {
    previous: Option<CrossSiteImportedFiles>,
}

impl CrossSiteFileGate {
    /// Installs `files` on this thread. Drop the guard on this same thread
    /// before the task awaits; a `spawn_blocking` worker installs its own guard.
    pub(super) fn install(files: CrossSiteImportedFiles) -> Self {
        let previous = GATE.with(|cell| cell.replace(Some(files)));
        Self { previous }
    }
}

pub(super) fn install_cross_site_file_gate(
    files: Option<&CrossSiteImportedFiles>,
) -> Option<CrossSiteFileGate> {
    files.cloned().map(CrossSiteFileGate::install)
}

impl Drop for CrossSiteFileGate {
    fn drop(&mut self) {
        let previous = self.previous.take();
        GATE.with(|cell| *cell.borrow_mut() = previous);
    }
}

pub(super) fn cross_site_local_file_is_held(path: &str) -> bool {
    GATE.with(|cell| {
        let borrowed = cell.borrow();
        let Some(files) = borrowed.as_ref() else {
            return true;
        };
        let Some((page, name)) = local_files_attachment_key(path) else {
            return false;
        };
        files.contains(&page, &name)
    })
}

pub(super) fn local_files_attachment_key(path: &str) -> Option<(String, String)> {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let rest = path.trim_start_matches('/');
    let rest = rest.strip_prefix("local--files/")?;
    let (page, name) = rest.split_once('/')?;
    if page.is_empty() || name.is_empty() || name.contains('/') {
        return None;
    }
    let page = percent_decode_path_segment(page)?;
    let name = percent_decode_path_segment(name)?;
    if page.is_empty()
        || name.is_empty()
        || page.contains(['/', '\\'])
        || matches!(page.as_str(), "." | "..")
        || name.contains(['/', '\\'])
    {
        return None;
    }
    Some((page, name))
}

pub(super) fn collect_cross_site_wdfiles_attachment_keys(
    text: &str,
    current_site_slug: &str,
) -> Vec<(String, String)> {
    let mut keys = HashSet::new();
    for captures in CROSS_SITE_WDFILES_LOCAL_FILE_REGEX.captures_iter(text) {
        let host = &captures["host"];
        if is_wikidot_www_host(host) {
            continue;
        }
        let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
        let site_slug = host
            .strip_suffix(".wdfiles.com")
            .or_else(|| host.strip_suffix(".wikidot.com"));
        let Some(site_slug) = site_slug else {
            continue;
        };
        if site_slug.is_empty() || site_slug.eq_ignore_ascii_case(current_site_slug) {
            continue;
        }
        let path = format!("/{}", captures["path"].trim_start_matches('/'));
        if let Some(key) = local_files_attachment_key(&path) {
            keys.insert(key);
        }
    }
    keys.into_iter().collect()
}

fn attachment_map_key(page: &str, name: &str) -> String {
    let mut key = String::with_capacity(page.len() + 1 + name.len());
    key.push_str(page);
    key.push('\n');
    key.push_str(name);
    key
}

#[cfg(test)]
mod tests {
    use super::{collect_cross_site_wdfiles_attachment_keys, local_files_attachment_key};

    #[test]
    fn scoped_gate_claims_only_listed_files_until_it_drops() {
        use super::{
            CrossSiteFileGate, CrossSiteImportedFiles, cross_site_local_file_is_held,
        };

        let mut imported = CrossSiteImportedFiles::default();
        imported.insert("component:theme", "wl_logo.png");
        {
            let _gate = CrossSiteFileGate::install(imported);
            assert!(cross_site_local_file_is_held(
                "/local--files/component:theme/wl_logo.png"
            ));
            assert!(!cross_site_local_file_is_held(
                "/local--files/component:theme/wlheader_bg.png"
            ));
        }
        assert!(cross_site_local_file_is_held(
            "/local--files/component:theme/wlheader_bg.png"
        ));
    }

    #[test]
    fn decodes_sister_site_page_slugs_and_drops_the_query() {
        assert_eq!(
            local_files_attachment_key(
                "/local--files/component%3Atheme/wlheader_bg.png?download=true#full",
            ),
            Some(("component:theme".to_owned(), "wlheader_bg.png".to_owned(),)),
        );
        assert_eq!(
            local_files_attachment_key(
                "/local--files/tech-team:graphic-templates/scp-logo-int-full-400.png",
            ),
            Some((
                "tech-team:graphic-templates".to_owned(),
                "scp-logo-int-full-400.png".to_owned(),
            )),
        );
        assert_eq!(
            local_files_attachment_key("/local--files/..%2Fexisting-page/present.txt"),
            None,
        );
    }

    #[test]
    fn collects_foreign_wdfiles_attachments_and_skips_www() {
        let text = concat!(
            r#"background: url("https://wanderers-library.wdfiles.com/local--files/component%3Atheme/wlheader_bg.png");"#,
            "\n[[image https://o5command-int.wdfiles.com/local--files/tech-team:graphic-templates/scp-logo-int-full-400.png]]\n",
            r#"https://www.wdfiles.com/local--files/files/logo.png"#,
            "\n",
            r#"https://scp-wiki.wikidot.com/local--files/main/logo.png"#,
            "\n",
            r#"https://scp-sandbox-3.wikidot.com/local--files/harry-blank-9/Lillihammer_Preview.png"#,
        );
        let mut keys = collect_cross_site_wdfiles_attachment_keys(text, "scp-wiki");
        keys.sort();
        assert_eq!(
            keys,
            vec![
                ("component:theme".to_owned(), "wlheader_bg.png".to_owned(),),
                (
                    "harry-blank-9".to_owned(),
                    "Lillihammer_Preview.png".to_owned(),
                ),
                (
                    "tech-team:graphic-templates".to_owned(),
                    "scp-logo-int-full-400.png".to_owned(),
                ),
            ],
        );
    }
}
