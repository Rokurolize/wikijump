/*
 * services/tag/migration.rs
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

use super::structs::TagViolation;
use super::validation::normalize_tag_name;
use crate::error::prelude::{Error, ErrorType, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const DEFAULT_MIGRATION_PREVIEW_LIMIT: usize = 200;
pub const MAX_MIGRATION_PREVIEW_LIMIT: usize = 2000;
pub const MAX_MIGRATION_OPERATIONS: usize = 64;

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "op")]
pub enum TagMigrationOperation {
    Rename { from: String, to: String },
    Remove { tag: String },
    Replace { from: String, to: Vec<String> },
    AddIfPresent { when_present: String, add: String },
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TagMigrationPreviewInput {
    pub site_id: i64,
    pub operations: Vec<TagMigrationOperation>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub page_ids: Option<Vec<i64>>,
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TagMigrationExecuteInput {
    pub site_id: i64,
    pub operations: Vec<TagMigrationOperation>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub page_ids: Option<Vec<i64>>,
    #[serde(default)]
    pub comments: Option<String>,
    #[serde(default = "default_true")]
    pub update_tag_catalog: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TagMigrationPageDiff {
    pub before_tags: Vec<String>,
    pub after_tags: Vec<String>,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TagMigrationPagePreview {
    pub page_id: i64,
    pub slug: String,
    pub title: String,
    pub before_tags: Vec<String>,
    pub after_tags: Vec<String>,
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub violations: Vec<TagViolation>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TagMigrationPreview {
    pub total_pages_scanned: usize,
    pub affected_pages_count: usize,
    pub affected_pages: Vec<TagMigrationPagePreview>,
    pub has_violations: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TagMigrationExecuteResult {
    pub migrated_page_count: usize,
    pub skipped_page_count: usize,
    pub updated_catalog_tags: usize,
    pub affected_page_ids: Vec<i64>,
}

pub fn validate_migration_operations(
    ops: &[TagMigrationOperation],
) -> Result<Vec<TagMigrationOperation>> {
    if ops.is_empty() {
        return Err(Error::new(
            "tag migration requires at least one operation",
            ErrorType::BadRequest,
        )
        .into());
    }
    if ops.len() > MAX_MIGRATION_OPERATIONS {
        return Err(Error::new(
            format!(
                "tag migration supports at most {MAX_MIGRATION_OPERATIONS} operations"
            ),
            ErrorType::BadRequest,
        )
        .into());
    }

    let mut normalized = Vec::with_capacity(ops.len());
    for op in ops {
        match op {
            TagMigrationOperation::Rename { from, to } => {
                let from = normalize_tag_name(from)?;
                let to = normalize_tag_name(to)?;
                if from == to {
                    return Err(Error::new(
                        format!("rename source and target tag must differ ('{from}')"),
                        ErrorType::BadRequest,
                    )
                    .into());
                }
                normalized.push(TagMigrationOperation::Rename { from, to });
            }
            TagMigrationOperation::Remove { tag } => {
                normalized.push(TagMigrationOperation::Remove {
                    tag: normalize_tag_name(tag)?,
                });
            }
            TagMigrationOperation::Replace { from, to } => {
                let from = normalize_tag_name(from)?;
                let mut targets = BTreeSet::new();
                for item in to {
                    targets.insert(normalize_tag_name(item)?);
                }
                normalized.push(TagMigrationOperation::Replace {
                    from,
                    to: targets.into_iter().collect(),
                });
            }
            TagMigrationOperation::AddIfPresent { when_present, add } => {
                let when_present = normalize_tag_name(when_present)?;
                let add = normalize_tag_name(add)?;
                if when_present == add {
                    return Err(Error::new(
                        format!(
                            "add_if_present trigger and added tag must differ ('{add}')"
                        ),
                        ErrorType::BadRequest,
                    )
                    .into());
                }
                normalized
                    .push(TagMigrationOperation::AddIfPresent { when_present, add });
            }
        }
    }
    Ok(normalized)
}

pub fn apply_migration_operations(
    current_tags: &[String],
    ops: &[TagMigrationOperation],
) -> TagMigrationPageDiff {
    let before_set: BTreeSet<String> = current_tags
        .iter()
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    let mut working = before_set.clone();

    for op in ops {
        match op {
            TagMigrationOperation::Rename { from, to } => {
                if working.remove(from) {
                    working.insert(to.clone());
                }
            }
            TagMigrationOperation::Remove { tag } => {
                working.remove(tag);
            }
            TagMigrationOperation::Replace { from, to } => {
                if working.remove(from) {
                    for target in to {
                        working.insert(target.clone());
                    }
                }
            }
            TagMigrationOperation::AddIfPresent { when_present, add } => {
                if working.contains(when_present) {
                    working.insert(add.clone());
                }
            }
        }
    }

    let added: Vec<String> = working.difference(&before_set).cloned().collect();
    let removed: Vec<String> = before_set.difference(&working).cloned().collect();
    let changed = !added.is_empty() || !removed.is_empty();

    TagMigrationPageDiff {
        before_tags: before_set.into_iter().collect(),
        after_tags: working.into_iter().collect(),
        added,
        removed,
        changed,
    }
}

pub fn format_migration_comment(
    ops: &[TagMigrationOperation],
    custom: Option<&str>,
) -> String {
    if let Some(custom) = custom.map(str::trim).filter(|s| !s.is_empty()) {
        return custom.to_owned();
    }
    let parts: Vec<String> = ops
        .iter()
        .map(|op| match op {
            TagMigrationOperation::Rename { from, to } => {
                format!("rename {from} -> {to}")
            }
            TagMigrationOperation::Remove { tag } => format!("remove {tag}"),
            TagMigrationOperation::Replace { from, to } => {
                if to.is_empty() {
                    format!("remove {from}")
                } else {
                    format!("replace {from} -> {}", to.join(" "))
                }
            }
            TagMigrationOperation::AddIfPresent { when_present, add } => {
                format!("add {add} when {when_present}")
            }
        })
        .collect();
    format!("Tag migration: {}", parts.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_and_merge_deduplicates_tags() {
        let ops = validate_migration_operations(&[TagMigrationOperation::Rename {
            from: "OLD-Tag".into(),
            to: "new-tag".into(),
        }])
        .unwrap();

        let diff = apply_migration_operations(&["old-tag".into(), "scp".into()], &ops);
        assert!(diff.changed);
        assert_eq!(diff.after_tags, vec!["new-tag", "scp"]);
        assert_eq!(diff.added, vec!["new-tag"]);
        assert_eq!(diff.removed, vec!["old-tag"]);

        // Merging when target tag already exists removes source without duplicating target
        let merge_diff = apply_migration_operations(
            &["old-tag".into(), "new-tag".into(), "scp".into()],
            &ops,
        );
        assert!(merge_diff.changed);
        assert_eq!(merge_diff.after_tags, vec!["new-tag", "scp"]);
        assert!(merge_diff.added.is_empty());
        assert_eq!(merge_diff.removed, vec!["old-tag"]);
    }

    #[test]
    fn remove_replace_and_add_if_present_chain_cleanly() {
        let ops = validate_migration_operations(&[
            TagMigrationOperation::Replace {
                from: "legacy".into(),
                to: vec!["modern".into(), "migrated".into()],
            },
            TagMigrationOperation::AddIfPresent {
                when_present: "modern".into(),
                add: "reviewed".into(),
            },
            TagMigrationOperation::Remove {
                tag: "obsolete".into(),
            },
        ])
        .unwrap();

        let diff = apply_migration_operations(
            &["legacy".into(), "obsolete".into(), "scp".into()],
            &ops,
        );
        assert!(diff.changed);
        assert_eq!(
            diff.after_tags,
            vec!["migrated", "modern", "reviewed", "scp"]
        );
        assert_eq!(diff.added, vec!["migrated", "modern", "reviewed"]);
        assert_eq!(diff.removed, vec!["legacy", "obsolete"]);
    }

    #[test]
    fn unaffected_page_reports_unchanged() {
        let ops = validate_migration_operations(&[TagMigrationOperation::Remove {
            tag: "missing".into(),
        }])
        .unwrap();
        let diff = apply_migration_operations(&["scp".into(), "safe".into()], &ops);
        assert!(!diff.changed);
        assert!(diff.added.is_empty());
        assert!(diff.removed.is_empty());
    }

    #[test]
    fn validation_rejects_empty_and_noop_operations() {
        assert!(validate_migration_operations(&[]).is_err());
        assert!(
            validate_migration_operations(&[TagMigrationOperation::Rename {
                from: "scp".into(),
                to: "SCP".into(),
            }])
            .is_err()
        );
        assert!(
            validate_migration_operations(&[TagMigrationOperation::AddIfPresent {
                when_present: "scp".into(),
                add: "scp".into(),
            }])
            .is_err()
        );
    }
}
