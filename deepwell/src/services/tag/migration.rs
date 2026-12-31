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
use std::collections::{BTreeMap, BTreeSet};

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

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct TagCatalogPlan {
    pub deleted_ids: Vec<i64>,
    /// Renamed tags whose current name is the final name of another renamed tag.
    pub displaced_ids: Vec<i64>,
    pub renamed: Vec<(i64, String)>,
    pub created_names: Vec<String>,
    pub updated: usize,
}

struct CatalogEntry<'a> {
    stored: Option<(i64, &'a str)>,
    name: Option<&'a str>,
    renamed: bool,
}

pub(super) fn catalog_tag_names(ops: &[TagMigrationOperation]) -> BTreeSet<&str> {
    let mut names = BTreeSet::new();
    for op in ops {
        match op {
            TagMigrationOperation::Rename { from, to } => {
                names.extend([from.as_str(), to.as_str()]);
            }
            TagMigrationOperation::Remove { tag } => {
                names.insert(tag);
            }
            TagMigrationOperation::Replace { from, to } => {
                names.insert(from);
                names.extend(to.iter().map(String::as_str));
            }
            TagMigrationOperation::AddIfPresent { .. } => {}
        }
    }
    names
}

pub(super) fn plan_catalog_migration(
    stored_tags: &[(i64, String)],
    ops: &[TagMigrationOperation],
) -> TagCatalogPlan {
    let mut entries: Vec<CatalogEntry<'_>> = stored_tags
        .iter()
        .map(|(id, name)| CatalogEntry {
            stored: Some((*id, name)),
            name: Some(name),
            renamed: false,
        })
        .collect();
    let mut by_name: BTreeMap<&str, usize> = stored_tags
        .iter()
        .enumerate()
        .map(|(index, (_, name))| (name.as_str(), index))
        .collect();
    let mut plan = TagCatalogPlan::default();

    for op in ops {
        match op {
            TagMigrationOperation::Rename { from, to } => {
                if let Some(index) = by_name.remove(from.as_str()) {
                    if by_name.contains_key(to.as_str()) {
                        entries[index].name = None;
                    } else {
                        by_name.insert(to, index);
                        entries[index].name = Some(to);
                        entries[index].renamed = true;
                    }
                    plan.updated += 1;
                }
            }
            TagMigrationOperation::Remove { tag } => {
                if let Some(index) = by_name.remove(tag.as_str()) {
                    entries[index].name = None;
                    plan.updated += 1;
                }
            }
            TagMigrationOperation::Replace { from, to } => {
                if let Some(index) = by_name.remove(from.as_str()) {
                    entries[index].name = None;
                    plan.updated += 1;
                }
                for target in to {
                    if !by_name.contains_key(target.as_str()) {
                        by_name.insert(target, entries.len());
                        entries.push(CatalogEntry {
                            stored: None,
                            name: Some(target),
                            renamed: false,
                        });
                        plan.updated += 1;
                    }
                }
            }
            TagMigrationOperation::AddIfPresent { .. } => {}
        }
    }

    for (index, entry) in entries.iter().enumerate() {
        match (entry.stored, entry.name) {
            (Some((id, _)), None) => plan.deleted_ids.push(id),
            (Some((id, stored_name)), Some(name)) if entry.renamed => {
                let displaced = by_name.get(stored_name).is_some_and(|&holder| {
                    holder != index && entries[holder].stored.is_some()
                });
                if displaced {
                    plan.displaced_ids.push(id);
                }
                plan.renamed.push((id, name.to_owned()));
            }
            (None, Some(name)) => plan.created_names.push(name.to_owned()),
            _ => {}
        }
    }
    plan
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

    fn rename(from: &str, to: &str) -> TagMigrationOperation {
        TagMigrationOperation::Rename {
            from: from.into(),
            to: to.into(),
        }
    }

    fn remove(tag: &str) -> TagMigrationOperation {
        TagMigrationOperation::Remove { tag: tag.into() }
    }

    fn replace(from: &str, to: &[&str]) -> TagMigrationOperation {
        TagMigrationOperation::Replace {
            from: from.into(),
            to: to.iter().map(|tag| String::from(*tag)).collect(),
        }
    }

    fn plan(stored: &[(i64, &str)], ops: &[TagMigrationOperation]) -> TagCatalogPlan {
        let stored: Vec<(i64, String)> = stored
            .iter()
            .map(|(id, name)| (*id, String::from(*name)))
            .collect();
        plan_catalog_migration(&stored, ops)
    }

    #[test]
    fn catalog_plan_is_empty_without_operations_or_sources() {
        let stored = [(1, "scp")];
        assert_eq!(plan(&stored, &[]), TagCatalogPlan::default());
        assert_eq!(
            plan(&stored, &[rename("ghost", "other")]),
            TagCatalogPlan::default()
        );
        assert_eq!(plan(&stored, &[remove("ghost")]), TagCatalogPlan::default());
        assert_eq!(
            plan(&stored, &[replace("ghost", &["scp"])]),
            TagCatalogPlan::default()
        );
    }

    #[test]
    fn catalog_plan_renames_or_merges_depending_on_target() {
        assert_eq!(
            plan(&[(1, "old")], &[rename("old", "new")]),
            TagCatalogPlan {
                renamed: vec![(1, "new".into())],
                updated: 1,
                ..Default::default()
            }
        );
        assert_eq!(
            plan(&[(1, "old"), (2, "new")], &[rename("old", "new")]),
            TagCatalogPlan {
                deleted_ids: vec![1],
                updated: 1,
                ..Default::default()
            }
        );
    }

    #[test]
    fn catalog_plan_replaces_with_existing_new_and_duplicate_targets() {
        assert_eq!(
            plan(
                &[(1, "stale"), (2, "kept")],
                &[replace("stale", &["kept", "fresh", "fresh", "stale"])]
            ),
            TagCatalogPlan {
                deleted_ids: vec![1],
                created_names: vec!["fresh".into(), "stale".into()],
                updated: 3,
                ..Default::default()
            }
        );
        assert_eq!(
            plan(&[], &[replace("ghost", &["fresh"])]),
            TagCatalogPlan {
                created_names: vec!["fresh".into()],
                updated: 1,
                ..Default::default()
            }
        );
    }

    #[test]
    fn catalog_plan_counts_steps_whose_effects_cancel_out() {
        assert_eq!(
            plan(
                &[],
                &[
                    replace("ghost", &["a", "b"]),
                    rename("a", "c"),
                    rename("b", "c"),
                    remove("c"),
                ]
            ),
            TagCatalogPlan {
                updated: 5,
                ..Default::default()
            }
        );
        assert_eq!(
            plan(&[(1, "a")], &[rename("a", "b"), rename("b", "a")]),
            TagCatalogPlan {
                renamed: vec![(1, "a".into())],
                updated: 2,
                ..Default::default()
            }
        );
    }

    #[test]
    fn catalog_plan_displaces_only_names_taken_by_other_stored_tags() {
        assert_eq!(
            plan(
                &[(1, "a"), (2, "b")],
                &[
                    rename("a", "spare"),
                    rename("b", "a"),
                    replace("ghost", &["b"])
                ]
            ),
            TagCatalogPlan {
                displaced_ids: vec![1],
                renamed: vec![(1, "spare".into()), (2, "a".into())],
                created_names: vec!["b".into()],
                updated: 3,
                ..Default::default()
            }
        );
    }

    #[test]
    fn an_execute_request_updates_the_catalog_unless_told_otherwise() {
        let parse = |extra: &str| {
            serde_json::from_str::<TagMigrationExecuteInput>(&format!(
                r#"{{"site_id":1,"operations":[{{"op":"remove","tag":"scp"}}]{extra}}}"#
            ))
            .unwrap()
        };
        assert_eq!(parse("").operations, [remove("scp")]);
        assert!(parse("").update_tag_catalog);
        assert!(!parse(r#","update_tag_catalog":false"#).update_tag_catalog);
    }

    #[test]
    fn a_migration_holds_a_limited_number_of_operations() {
        let ops = vec![remove("scp"); MAX_MIGRATION_OPERATIONS + 1];
        let allowed = &ops[..MAX_MIGRATION_OPERATIONS];
        assert_eq!(validate_migration_operations(allowed).unwrap(), allowed);
        let error = validate_migration_operations(&ops).unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(error.to_string().contains("at most 64 operations"));
    }

    #[test]
    fn replacements_and_additions_need_their_trigger_tag() {
        let ops = [
            replace("absent", &["fresh"]),
            TagMigrationOperation::AddIfPresent {
                when_present: "absent".into(),
                add: "extra".into(),
            },
        ];
        let diff = apply_migration_operations(&["scp".into()], &ops);
        assert!(!diff.changed);
        assert_eq!(diff.after_tags, ["scp"]);
    }

    #[test]
    fn a_comment_describes_every_operation_unless_one_is_given() {
        let ops = [
            rename("a", "b"),
            remove("c"),
            replace("d", &[]),
            replace("e", &["f", "g"]),
            TagMigrationOperation::AddIfPresent {
                when_present: "h".into(),
                add: "i".into(),
            },
        ];
        assert_eq!(
            format_migration_comment(&ops, Some("  ")),
            "Tag migration: rename a -> b; remove c; remove d; replace e -> f g; add i when h"
        );
        assert_eq!(format_migration_comment(&ops, Some(" tidy ")), "tidy");
    }
}
