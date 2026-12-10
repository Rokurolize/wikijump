/*
 * services/import/wikicomma.rs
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

use super::structs::{ImportMetaTag, ImportPageVote};
use crate::types::PageRevisionType;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct WikicommaRevisionDump {
    pub revision_id: i64,
    pub revision_type: PageRevisionType,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option", default)]
    pub updated_at: Option<OffsetDateTime>,
    pub revision_number: i32,
    pub user_id: Option<i64>,
    #[serde(default)]
    pub anonymous_ip: Option<String>,
    pub wikitext: String,
    #[serde(default)]
    pub comments: String,
    pub title: String,
    pub slug: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct WikicommaPageVotesDump {
    pub rating_system: String,
    pub votes: Vec<ImportPageVote>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct WikicommaPageDump {
    pub page_id: i64,
    pub site_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub slug: String,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub discussion_thread_id: Option<i64>,
    pub ip_address: IpAddr,
    #[serde(default)]
    pub meta_tags: Vec<ImportMetaTag>,
    pub revisions: Vec<WikicommaRevisionDump>,
    #[serde(default)]
    pub votes: Option<WikicommaPageVotesDump>,
}

#[derive(Serialize, Debug, Copy, Clone, PartialEq, Eq)]
pub struct ImportWikicommaPageOutput {
    pub site_id: i64,
    pub page_id: i64,
    pub page_created: bool,
    pub revisions_imported: usize,
    pub revisions_skipped: usize,
    pub meta_tags_stored: usize,
    pub votes_inserted: usize,
}

#[derive(Deserialize, Serialize, Debug, Clone, PartialEq, Eq)]
pub struct WikicommaPageDigest {
    pub page_id: i64,
    pub slug: String,
    pub latest_revision_number: i32,
    pub content_sha256: String,
}

#[derive(Deserialize, Serialize, Debug, Clone, PartialEq, Eq)]
pub struct WikicommaFileDigest {
    pub page_slug: String,
    pub name: String,
    pub size: u64,
    pub content_sha256: String,
}

#[derive(Deserialize, Serialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct WikicommaSyncManifest {
    pub site_slug: String,
    pub pages: BTreeMap<String, WikicommaPageDigest>,
    pub files: BTreeMap<String, WikicommaFileDigest>,
}

#[derive(Serialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct WikicommaSyncDiff {
    pub added_pages: Vec<String>,
    pub updated_pages: Vec<String>,
    pub removed_pages: Vec<String>,
    pub unchanged_pages: usize,
    pub added_files: Vec<String>,
    pub updated_files: Vec<String>,
    pub removed_files: Vec<String>,
    pub unchanged_files: usize,
}

impl WikicommaSyncDiff {
    pub fn is_empty(&self) -> bool {
        self.added_pages.is_empty()
            && self.updated_pages.is_empty()
            && self.removed_pages.is_empty()
            && self.added_files.is_empty()
            && self.updated_files.is_empty()
            && self.removed_files.is_empty()
    }
}

pub fn normalize_and_validate_wikicomma_page_dump(
    dump: &WikicommaPageDump,
) -> std::result::Result<Vec<WikicommaRevisionDump>, String> {
    if dump.slug.trim().is_empty() {
        return Err("page slug must not be empty".to_string());
    }
    if dump.revisions.is_empty() {
        return Err(format!(
            "page '{}' (ID {}) has no revisions",
            dump.slug, dump.page_id
        ));
    }

    let mut ordered = dump.revisions.clone();
    ordered.sort_by_key(|rev| rev.revision_number);

    let mut seen_ids = BTreeSet::new();
    for (index, rev) in ordered.iter().enumerate() {
        let expected_number = i32::try_from(index)
            .map_err(|_| "revision count exceeds i32 range".to_string())?;
        if rev.revision_number != expected_number {
            return Err(format!(
                "page '{}' revisions must be contiguous starting at 0 (expected {}, found {})",
                dump.slug, expected_number, rev.revision_number
            ));
        }
        if !seen_ids.insert(rev.revision_id) {
            return Err(format!(
                "page '{}' has duplicate revision ID {}",
                dump.slug, rev.revision_id
            ));
        }
        if expected_number == 0 && rev.revision_type != PageRevisionType::Create {
            return Err(format!(
                "page '{}' revision 0 must have type create, found {}",
                dump.slug, rev.revision_type
            ));
        }
        if rev.user_id.is_some() && rev.anonymous_ip.is_some() {
            return Err(format!(
                "page '{}' revision {} cannot specify both user_id and anonymous_ip",
                dump.slug, rev.revision_number
            ));
        }
        if rev.slug.trim().is_empty() {
            return Err(format!(
                "page '{}' revision {} has an empty slug",
                dump.slug, rev.revision_number
            ));
        }
    }

    Ok(ordered)
}

pub fn compute_wikicomma_sync_diff(
    previous: &WikicommaSyncManifest,
    current: &WikicommaSyncManifest,
) -> WikicommaSyncDiff {
    let mut diff = WikicommaSyncDiff::default();

    for (slug, current_page) in &current.pages {
        match previous.pages.get(slug) {
            None => diff.added_pages.push(slug.clone()),
            Some(prev_page) if prev_page != current_page => {
                diff.updated_pages.push(slug.clone());
            }
            Some(_) => diff.unchanged_pages += 1,
        }
    }
    for slug in previous.pages.keys() {
        if !current.pages.contains_key(slug) {
            diff.removed_pages.push(slug.clone());
        }
    }

    for (key, current_file) in &current.files {
        match previous.files.get(key) {
            None => diff.added_files.push(key.clone()),
            Some(prev_file) if prev_file != current_file => {
                diff.updated_files.push(key.clone());
            }
            Some(_) => diff.unchanged_files += 1,
        }
    }
    for key in previous.files.keys() {
        if !current.files.contains_key(key) {
            diff.removed_files.push(key.clone());
        }
    }

    diff
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn sample_revision(
        revision_id: i64,
        revision_number: i32,
        revision_type: PageRevisionType,
    ) -> WikicommaRevisionDump {
        WikicommaRevisionDump {
            revision_id,
            revision_type,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            revision_number,
            user_id: Some(100),
            anonymous_ip: None,
            wikitext: format!("revision {revision_number}"),
            comments: String::new(),
            title: "Sample Page".to_string(),
            slug: "sample-page".to_string(),
            tags: vec!["tale".to_string()],
        }
    }

    fn sample_page_dump(revisions: Vec<WikicommaRevisionDump>) -> WikicommaPageDump {
        WikicommaPageDump {
            page_id: 42,
            site_id: 7,
            created_at: OffsetDateTime::UNIX_EPOCH,
            slug: "sample-page".to_string(),
            locked: false,
            discussion_thread_id: None,
            ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
            meta_tags: Vec::new(),
            revisions,
            votes: None,
        }
    }

    #[test]
    fn normalize_sorts_out_of_order_revisions_and_validates_sequence() {
        let dump = sample_page_dump(vec![
            sample_revision(102, 1, PageRevisionType::Regular),
            sample_revision(101, 0, PageRevisionType::Create),
        ]);

        let ordered = normalize_and_validate_wikicomma_page_dump(&dump)
            .expect("valid dump should normalize");
        assert_eq!(ordered.len(), 2);
        assert_eq!(ordered[0].revision_id, 101);
        assert_eq!(ordered[1].revision_id, 102);
    }

    #[test]
    fn normalize_rejects_gaps_non_create_zero_duplicate_ids_and_dual_authors() {
        let gap = sample_page_dump(vec![
            sample_revision(101, 0, PageRevisionType::Create),
            sample_revision(103, 2, PageRevisionType::Regular),
        ]);
        assert!(normalize_and_validate_wikicomma_page_dump(&gap).is_err());

        let bad_first =
            sample_page_dump(vec![sample_revision(101, 0, PageRevisionType::Regular)]);
        assert!(normalize_and_validate_wikicomma_page_dump(&bad_first).is_err());

        let dup_id = sample_page_dump(vec![
            sample_revision(101, 0, PageRevisionType::Create),
            sample_revision(101, 1, PageRevisionType::Regular),
        ]);
        assert!(normalize_and_validate_wikicomma_page_dump(&dup_id).is_err());

        let mut dual_author_rev = sample_revision(101, 0, PageRevisionType::Create);
        dual_author_rev.anonymous_ip = Some("127.0.0.1".to_string());
        let dual_author = sample_page_dump(vec![dual_author_rev]);
        assert!(normalize_and_validate_wikicomma_page_dump(&dual_author).is_err());
    }

    #[test]
    fn compute_sync_diff_tracks_added_updated_unchanged_and_removed_entries() {
        let mut previous = WikicommaSyncManifest {
            site_slug: "example-wiki".to_string(),
            ..Default::default()
        };
        previous.pages.insert(
            "keep".to_string(),
            WikicommaPageDigest {
                page_id: 1,
                slug: "keep".to_string(),
                latest_revision_number: 2,
                content_sha256: "aaa".to_string(),
            },
        );
        previous.pages.insert(
            "edit".to_string(),
            WikicommaPageDigest {
                page_id: 2,
                slug: "edit".to_string(),
                latest_revision_number: 1,
                content_sha256: "bbb".to_string(),
            },
        );
        previous.pages.insert(
            "drop".to_string(),
            WikicommaPageDigest {
                page_id: 3,
                slug: "drop".to_string(),
                latest_revision_number: 0,
                content_sha256: "ccc".to_string(),
            },
        );
        previous.files.insert(
            "keep/a.png".to_string(),
            WikicommaFileDigest {
                page_slug: "keep".to_string(),
                name: "a.png".to_string(),
                size: 10,
                content_sha256: "f1".to_string(),
            },
        );
        previous.files.insert(
            "drop/old.png".to_string(),
            WikicommaFileDigest {
                page_slug: "drop".to_string(),
                name: "old.png".to_string(),
                size: 5,
                content_sha256: "f2".to_string(),
            },
        );

        let mut current = WikicommaSyncManifest {
            site_slug: "example-wiki".to_string(),
            ..Default::default()
        };
        current
            .pages
            .insert("keep".to_string(), previous.pages["keep"].clone());
        current.pages.insert(
            "edit".to_string(),
            WikicommaPageDigest {
                page_id: 2,
                slug: "edit".to_string(),
                latest_revision_number: 2,
                content_sha256: "bbb2".to_string(),
            },
        );
        current.pages.insert(
            "new".to_string(),
            WikicommaPageDigest {
                page_id: 4,
                slug: "new".to_string(),
                latest_revision_number: 0,
                content_sha256: "ddd".to_string(),
            },
        );
        current.files.insert(
            "keep/a.png".to_string(),
            WikicommaFileDigest {
                page_slug: "keep".to_string(),
                name: "a.png".to_string(),
                size: 12,
                content_sha256: "f1-updated".to_string(),
            },
        );
        current.files.insert(
            "new/b.png".to_string(),
            WikicommaFileDigest {
                page_slug: "new".to_string(),
                name: "b.png".to_string(),
                size: 20,
                content_sha256: "f3".to_string(),
            },
        );

        let diff = compute_wikicomma_sync_diff(&previous, &current);
        assert!(!diff.is_empty());
        assert_eq!(diff.added_pages, vec!["new"]);
        assert_eq!(diff.updated_pages, vec!["edit"]);
        assert_eq!(diff.removed_pages, vec!["drop"]);
        assert_eq!(diff.unchanged_pages, 1);
        assert_eq!(diff.added_files, vec!["new/b.png"]);
        assert_eq!(diff.updated_files, vec!["keep/a.png"]);
        assert_eq!(diff.removed_files, vec!["drop/old.png"]);
        assert_eq!(diff.unchanged_files, 0);

        let noop = compute_wikicomma_sync_diff(&current, &current);
        assert!(noop.is_empty());
        assert_eq!(noop.unchanged_pages, 3);
        assert_eq!(noop.unchanged_files, 2);
    }
}
