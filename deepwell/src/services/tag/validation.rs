/*
 * services/tag/validation.rs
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

use super::structs::{
    TagApplicationCheckResult, TagDefinition, TagGraphConsistencyError, TagRelationRule,
    TagRelationType, TagRuleSnapshot, TagViolation, TagWarning,
};
use crate::error::prelude::{Error, ErrorType, Result};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use time::OffsetDateTime;

pub const MAX_TAG_NAME_CHARS: usize = 64;
pub const MAX_TAG_DESCRIPTION_CHARS: usize = 65_536;
pub const MAX_TAG_RELATION_NOTE_CHARS: usize = 1024;

/// Normalize a tag name to canonical Wikijump/Wikidot form (trimmed, ASCII-lowercased).
pub fn normalize_tag_name(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(Error::new("tag name must not be empty", ErrorType::Page).into());
    }
    if trimmed.chars().count() > MAX_TAG_NAME_CHARS {
        return Err(Error::new(
            format!("tag name exceeds maximum length of {MAX_TAG_NAME_CHARS} characters"),
            ErrorType::Page,
        )
        .into());
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(
            Error::new("tag name must not contain whitespace", ErrorType::Page).into(),
        );
    }
    Ok(trimmed.to_ascii_lowercase())
}

pub fn validate_description_wikitext(text: &str) -> Result<()> {
    if text.chars().count() > MAX_TAG_DESCRIPTION_CHARS {
        return Err(Error::new(
            format!(
                "tag description exceeds maximum length of {MAX_TAG_DESCRIPTION_CHARS} characters"
            ),
            ErrorType::Page,
        )
        .into());
    }
    Ok(())
}

pub fn validate_relation_note(note: &str) -> Result<()> {
    if note.chars().count() > MAX_TAG_RELATION_NOTE_CHARS {
        return Err(Error::new(
            format!(
                "tag relation note exceeds maximum length of {MAX_TAG_RELATION_NOTE_CHARS} characters"
            ),
            ErrorType::Page,
        )
        .into());
    }
    Ok(())
}

pub fn validate_time_lock_window(
    lock_start_at: Option<OffsetDateTime>,
    lock_end_at: Option<OffsetDateTime>,
) -> Result<()> {
    if let (Some(start), Some(end)) = (lock_start_at, lock_end_at)
        && start > end
    {
        return Err(Error::new(
            "tag time-lock start must not be after end",
            ErrorType::Page,
        )
        .into());
    }
    Ok(())
}

pub fn is_within_time_lock(
    lock_start_at: Option<OffsetDateTime>,
    lock_end_at: Option<OffsetDateTime>,
    now: OffsetDateTime,
) -> bool {
    if let Some(start) = lock_start_at
        && now < start
    {
        return false;
    }
    if let Some(end) = lock_end_at
        && now > end
    {
        return false;
    }
    true
}

pub fn user_satisfies_role_lock(
    locked_role_ids: &[i64],
    user_role_ids: &[i64],
    can_override_locks: bool,
) -> bool {
    if can_override_locks || locked_role_ids.is_empty() {
        return true;
    }
    locked_role_ids
        .iter()
        .any(|role_id| user_role_ids.contains(role_id))
}

/// Filter tag definitions to those a user is currently allowed to apply,
/// excluding role-locked or time-locked tags they cannot apply unless they can
/// override locks.
pub fn filter_recommendable_tags<'a>(
    tags: &'a [TagDefinition],
    user_role_ids: &[i64],
    can_override_locks: bool,
    now: OffsetDateTime,
) -> Vec<&'a TagDefinition> {
    tags.iter()
        .filter(|tag| {
            user_satisfies_role_lock(
                &tag.locked_role_ids,
                user_role_ids,
                can_override_locks,
            ) && (can_override_locks
                || is_within_time_lock(tag.lock_start_at, tag.lock_end_at, now))
        })
        .collect()
}

/// Static satisfiability analysis for inter-tag relationships.
///
/// Verifies that:
/// 1. No relation targets itself (`source == target`).
/// 2. Every tag in the graph is satisfiable: its transitive `requires` closure
///    contains no pair of tags connected by a `conflicts` relation (treated
///    symmetrically).
pub fn check_tag_graph_satisfiability(
    relations: &[(String, String, TagRelationType)],
) -> std::result::Result<(), Vec<TagGraphConsistencyError>> {
    let mut errors = Vec::new();
    let mut nodes: BTreeSet<String> = BTreeSet::new();
    let mut requires_adj: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut conflicts: BTreeSet<(String, String)> = BTreeSet::new();

    for (source, target, kind) in relations {
        nodes.insert(source.clone());
        nodes.insert(target.clone());
        if source == target {
            errors.push(TagGraphConsistencyError::SelfRelation {
                tag: source.clone(),
            });
            continue;
        }
        match kind {
            TagRelationType::Requires => {
                requires_adj
                    .entry(source.clone())
                    .or_default()
                    .insert(target.clone());
            }
            TagRelationType::Conflicts => {
                let pair = if source <= target {
                    (source.clone(), target.clone())
                } else {
                    (target.clone(), source.clone())
                };
                conflicts.insert(pair);
            }
            TagRelationType::Suggests
            | TagRelationType::WarnsConflict
            | TagRelationType::Related => {}
        }
    }

    for node in &nodes {
        let mut closure: BTreeSet<String> = BTreeSet::new();
        let mut queue: VecDeque<String> = VecDeque::new();
        closure.insert(node.clone());
        queue.push_back(node.clone());

        while let Some(current) = queue.pop_front() {
            if let Some(targets) = requires_adj.get(&current) {
                for next in targets {
                    if closure.insert(next.clone()) {
                        queue.push_back(next.clone());
                    }
                }
            }
        }

        let closure_vec: Vec<String> = closure.iter().cloned().collect();
        'pair_check: for (i, a) in closure_vec.iter().enumerate() {
            for b in &closure_vec[(i + 1)..] {
                if conflicts.contains(&(a.clone(), b.clone())) {
                    errors.push(TagGraphConsistencyError::UnsatisfiableTag {
                        tag: node.clone(),
                        required_closure: closure_vec.clone(),
                        conflict_pair: (a.clone(), b.clone()),
                    });
                    break 'pair_check;
                }
            }
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Evaluate a proposed tag update on a page against site tag policy, role
/// locks, time locks, and inter-tag relationships.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_tag_application(
    allow_ad_hoc_tags: bool,
    defined_tags: &HashMap<String, TagRuleSnapshot>,
    relations: &[TagRelationRule],
    current_tags: &[String],
    proposed_tags: &[String],
    user_role_ids: &[i64],
    can_override_locks: bool,
    now: OffsetDateTime,
) -> TagApplicationCheckResult {
    let current_set: BTreeSet<String> = current_tags
        .iter()
        .map(|tag| tag.trim().to_ascii_lowercase())
        .filter(|tag| !tag.is_empty())
        .collect();
    let proposed_set: BTreeSet<String> = proposed_tags
        .iter()
        .map(|tag| tag.trim().to_ascii_lowercase())
        .filter(|tag| !tag.is_empty())
        .collect();

    let mut violations = Vec::new();
    let mut warnings = Vec::new();

    // Check newly added tags against ad-hoc policy and locks.
    for added in proposed_set.difference(&current_set) {
        match defined_tags.get(added) {
            None => {
                if !allow_ad_hoc_tags {
                    violations
                        .push(TagViolation::AdHocTagDisallowed { tag: added.clone() });
                }
            }
            Some(tag) => {
                if !user_satisfies_role_lock(
                    &tag.locked_role_ids,
                    user_role_ids,
                    can_override_locks,
                ) {
                    violations.push(TagViolation::RoleLocked {
                        tag: added.clone(),
                        required_role_ids: tag.locked_role_ids.clone(),
                        description_wikitext: tag.description_wikitext.clone(),
                    });
                }
                if !can_override_locks
                    && !is_within_time_lock(tag.lock_start_at, tag.lock_end_at, now)
                {
                    violations.push(TagViolation::TimeLocked {
                        tag: added.clone(),
                        lock_start_at: tag.lock_start_at,
                        lock_end_at: tag.lock_end_at,
                    });
                }
            }
        }
    }

    // Check removed tags against role locks and time locks.
    for removed in current_set.difference(&proposed_set) {
        if let Some(tag) = defined_tags.get(removed) {
            if !user_satisfies_role_lock(
                &tag.locked_role_ids,
                user_role_ids,
                can_override_locks,
            ) {
                violations.push(TagViolation::RoleLocked {
                    tag: removed.clone(),
                    required_role_ids: tag.locked_role_ids.clone(),
                    description_wikitext: tag.description_wikitext.clone(),
                });
            }
            if !can_override_locks
                && !is_within_time_lock(tag.lock_start_at, tag.lock_end_at, now)
            {
                violations.push(TagViolation::TimeLocked {
                    tag: removed.clone(),
                    lock_start_at: tag.lock_start_at,
                    lock_end_at: tag.lock_end_at,
                });
            }
        }
    }

    // Check inter-tag relationships on the resulting proposed tag set.
    let mut seen_conflicts: HashSet<(String, String)> = HashSet::new();
    for relation in relations {
        if !proposed_set.contains(&relation.source_tag) {
            continue;
        }
        let target_present = proposed_set.contains(&relation.target_tag);
        match relation.relation_type {
            TagRelationType::Requires => {
                if !target_present {
                    violations.push(TagViolation::MissingRequiredTag {
                        tag: relation.source_tag.clone(),
                        required_tag: relation.target_tag.clone(),
                        note: relation.note.clone(),
                    });
                }
            }
            TagRelationType::Conflicts => {
                if target_present {
                    let key = if relation.source_tag <= relation.target_tag {
                        (relation.source_tag.clone(), relation.target_tag.clone())
                    } else {
                        (relation.target_tag.clone(), relation.source_tag.clone())
                    };
                    if seen_conflicts.insert(key) {
                        violations.push(TagViolation::ConflictingTags {
                            tag: relation.source_tag.clone(),
                            conflicting_tag: relation.target_tag.clone(),
                            note: relation.note.clone(),
                        });
                    }
                }
            }
            TagRelationType::Suggests => {
                if !target_present {
                    warnings.push(TagWarning::SuggestedTag {
                        tag: relation.source_tag.clone(),
                        suggested_tag: relation.target_tag.clone(),
                        note: relation.note.clone(),
                    });
                }
            }
            TagRelationType::WarnsConflict => {
                if target_present {
                    warnings.push(TagWarning::PotentialConflict {
                        tag: relation.source_tag.clone(),
                        conflicting_tag: relation.target_tag.clone(),
                        note: relation.note.clone(),
                    });
                }
            }
            TagRelationType::Related => {
                warnings.push(TagWarning::RelatedTag {
                    tag: relation.source_tag.clone(),
                    related_tag: relation.target_tag.clone(),
                    note: relation.note.clone(),
                });
            }
        }
    }

    TagApplicationCheckResult {
        allowed: violations.is_empty(),
        violations,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    fn rule(
        name: &str,
        locked_role_ids: Vec<i64>,
        lock_start_at: Option<OffsetDateTime>,
        lock_end_at: Option<OffsetDateTime>,
    ) -> (String, TagRuleSnapshot) {
        (
            name.to_owned(),
            TagRuleSnapshot {
                name: name.to_owned(),
                description_wikitext: format!("Description for **{name}**"),
                lock_start_at,
                lock_end_at,
                locked_role_ids,
            },
        )
    }

    #[test]
    fn normalize_tag_name_lowercases_and_rejects_invalid() {
        assert_eq!(normalize_tag_name("  Euclid ").unwrap(), "euclid");
        assert_eq!(normalize_tag_name("_Admin-Tag").unwrap(), "_admin-tag");
        assert!(normalize_tag_name("").is_err());
        assert!(normalize_tag_name("   ").is_err());
        assert!(normalize_tag_name("two words").is_err());
        assert!(normalize_tag_name(&"a".repeat(MAX_TAG_NAME_CHARS + 1)).is_err());
    }

    #[test]
    fn time_lock_window_validation_and_bounds() {
        let start = datetime!(2026-06-01 00:00:00 UTC);
        let end = datetime!(2026-06-30 23:59:59 UTC);
        assert!(validate_time_lock_window(Some(start), Some(end)).is_ok());
        assert!(validate_time_lock_window(Some(end), Some(start)).is_err());
        assert!(is_within_time_lock(Some(start), Some(end), start));
        assert!(is_within_time_lock(Some(start), Some(end), end));
        assert!(!is_within_time_lock(
            Some(start),
            Some(end),
            datetime!(2026-05-31 23:59:59 UTC),
        ));
        assert!(!is_within_time_lock(
            Some(start),
            Some(end),
            datetime!(2026-07-01 00:00:00 UTC),
        ));
    }

    #[test]
    fn ad_hoc_tag_policy_enforced_only_when_disabled() {
        let defined = HashMap::from([rule("scp", vec![], None, None)]);
        let now = datetime!(2026-06-15 12:00:00 UTC);

        let permissive = evaluate_tag_application(
            true,
            &defined,
            &[],
            &[],
            &[String::from("scp"), String::from("new-ad-hoc")],
            &[],
            false,
            now,
        );
        assert!(permissive.allowed);

        let strict = evaluate_tag_application(
            false,
            &defined,
            &[],
            &[],
            &[String::from("scp"), String::from("new-ad-hoc")],
            &[],
            false,
            now,
        );
        assert!(!strict.allowed);
        assert_eq!(
            strict.violations,
            vec![TagViolation::AdHocTagDisallowed {
                tag: String::from("new-ad-hoc"),
            }]
        );
    }

    #[test]
    fn role_lock_and_time_lock_enforce_add_remove_and_staff_override() {
        let start = datetime!(2026-06-01 00:00:00 UTC);
        let end = datetime!(2026-06-30 23:59:59 UTC);
        let defined = HashMap::from([
            rule("in-deletion", vec![42], None, None),
            rule("jamcon2026", vec![], Some(start), Some(end)),
        ]);

        let outside = datetime!(2026-07-05 00:00:00 UTC);
        let blocked = evaluate_tag_application(
            true,
            &defined,
            &[],
            &[],
            &[String::from("in-deletion"), String::from("jamcon2026")],
            &[7],
            false,
            outside,
        );
        assert!(!blocked.allowed);
        assert_eq!(blocked.violations.len(), 2);
        assert!(matches!(
            blocked.violations[0],
            TagViolation::RoleLocked { .. }
        ));
        assert!(matches!(
            blocked.violations[1],
            TagViolation::TimeLocked { .. }
        ));

        // Staff override bypasses both role and time locks.
        let overridden = evaluate_tag_application(
            true,
            &defined,
            &[],
            &[],
            &[String::from("in-deletion"), String::from("jamcon2026")],
            &[],
            true,
            outside,
        );
        assert!(overridden.allowed);

        // Holder of role 42 can remove in-deletion; non-holder cannot.
        let remove_blocked = evaluate_tag_application(
            true,
            &defined,
            &[],
            &[String::from("in-deletion")],
            &[],
            &[7],
            false,
            outside,
        );
        assert!(!remove_blocked.allowed);
        let remove_ok = evaluate_tag_application(
            true,
            &defined,
            &[],
            &[String::from("in-deletion")],
            &[],
            &[42],
            false,
            outside,
        );
        assert!(remove_ok.allowed);
    }

    #[test]
    fn inter_tag_relations_evaluate_hard_violations_and_soft_warnings() {
        let defined = HashMap::from([
            rule("scp", vec![], None, None),
            rule("euclid", vec![], None, None),
            rule("keter", vec![], None, None),
            rule("cognitohazard", vec![], None, None),
            rule("memetic", vec![], None, None),
        ]);
        let relations = vec![
            TagRelationRule {
                source_tag: String::from("euclid"),
                target_tag: String::from("scp"),
                relation_type: TagRelationType::Requires,
                note: String::from("Object classes require scp"),
            },
            TagRelationRule {
                source_tag: String::from("euclid"),
                target_tag: String::from("keter"),
                relation_type: TagRelationType::Conflicts,
                note: String::from("Cannot be both euclid and keter"),
            },
            TagRelationRule {
                source_tag: String::from("cognitohazard"),
                target_tag: String::from("memetic"),
                relation_type: TagRelationType::Suggests,
                note: String::from("Consider whether memetic also applies"),
            },
        ];
        let now = datetime!(2026-06-15 12:00:00 UTC);

        let result = evaluate_tag_application(
            true,
            &defined,
            &relations,
            &[],
            &[
                String::from("euclid"),
                String::from("keter"),
                String::from("cognitohazard"),
            ],
            &[],
            false,
            now,
        );
        assert!(!result.allowed);
        assert_eq!(result.violations.len(), 2);
        assert_eq!(result.warnings.len(), 1);
        assert!(matches!(
            result.warnings[0],
            TagWarning::SuggestedTag { .. }
        ));
    }

    #[test]
    fn static_satisfiability_detects_direct_and_transitive_contradictions() {
        // Consistent graph: euclid requires scp, keter requires scp, euclid conflicts keter
        let ok_graph = vec![
            (
                String::from("euclid"),
                String::from("scp"),
                TagRelationType::Requires,
            ),
            (
                String::from("keter"),
                String::from("scp"),
                TagRelationType::Requires,
            ),
            (
                String::from("euclid"),
                String::from("keter"),
                TagRelationType::Conflicts,
            ),
        ];
        assert!(check_tag_graph_satisfiability(&ok_graph).is_ok());

        // Direct contradiction: a requires b, b conflicts a
        let direct_bad = vec![
            (
                String::from("a"),
                String::from("b"),
                TagRelationType::Requires,
            ),
            (
                String::from("b"),
                String::from("a"),
                TagRelationType::Conflicts,
            ),
        ];
        assert!(check_tag_graph_satisfiability(&direct_bad).is_err());

        // Transitive contradiction: a requires b, b requires c, a conflicts c
        let transitive_bad = vec![
            (
                String::from("a"),
                String::from("b"),
                TagRelationType::Requires,
            ),
            (
                String::from("b"),
                String::from("c"),
                TagRelationType::Requires,
            ),
            (
                String::from("a"),
                String::from("c"),
                TagRelationType::Conflicts,
            ),
        ];
        let err = check_tag_graph_satisfiability(&transitive_bad).unwrap_err();
        assert!(matches!(
            err[0],
            TagGraphConsistencyError::UnsatisfiableTag { ref tag, .. } if tag == "a"
        ));

        // Mutual requirement cycle without conflict terminates cleanly and is satisfiable
        let mutual_cycle = vec![
            (
                String::from("x"),
                String::from("y"),
                TagRelationType::Requires,
            ),
            (
                String::from("y"),
                String::from("x"),
                TagRelationType::Requires,
            ),
        ];
        assert!(check_tag_graph_satisfiability(&mutual_cycle).is_ok());
    }

    #[test]
    fn recommendable_tags_exclude_locked_tags_for_regular_users() {
        let now = datetime!(2026-06-15 12:00:00 UTC);
        let tags = vec![
            TagDefinition {
                site_tag_id: 1,
                site_id: 1,
                name: String::from("scp"),
                description_wikitext: String::from("SCP article"),
                lock_start_at: None,
                lock_end_at: None,
                locked_role_ids: vec![],
                created_by: None,
                created_at: now,
                updated_at: now,
                usage_count: Some(10),
            },
            TagDefinition {
                site_tag_id: 2,
                site_id: 1,
                name: String::from("in-deletion"),
                description_wikitext: String::from("Staff process tag"),
                lock_start_at: None,
                lock_end_at: None,
                locked_role_ids: vec![99],
                created_by: None,
                created_at: now,
                updated_at: now,
                usage_count: Some(1),
            },
            TagDefinition {
                site_tag_id: 3,
                site_id: 1,
                name: String::from("old-contest"),
                description_wikitext: String::from("Ended contest"),
                lock_start_at: Some(datetime!(2026-01-01 00:00:00 UTC)),
                lock_end_at: Some(datetime!(2026-02-01 00:00:00 UTC)),
                locked_role_ids: vec![],
                created_by: None,
                created_at: now,
                updated_at: now,
                usage_count: Some(5),
            },
        ];

        let regular = filter_recommendable_tags(&tags, &[1], false, now);
        assert_eq!(regular.len(), 1);
        assert_eq!(regular[0].name, "scp");

        let staff = filter_recommendable_tags(&tags, &[1], true, now);
        assert_eq!(staff.len(), 3);
    }

    #[test]
    fn descriptions_and_relation_notes_have_a_maximum_length() {
        validate_description_wikitext(&"é".repeat(MAX_TAG_DESCRIPTION_CHARS)).unwrap();
        validate_relation_note(&"é".repeat(MAX_TAG_RELATION_NOTE_CHARS)).unwrap();
        for (outcome, expected) in [
            (
                validate_description_wikitext(&"d".repeat(MAX_TAG_DESCRIPTION_CHARS + 1)),
                "tag description exceeds maximum length of 65536",
            ),
            (
                validate_relation_note(&"n".repeat(MAX_TAG_RELATION_NOTE_CHARS + 1)),
                "tag relation note exceeds maximum length of 1024",
            ),
        ] {
            let error = outcome.unwrap_err();
            assert_eq!(error.error_type, ErrorType::Page);
            assert!(error.to_string().contains(expected), "{error}");
        }
    }

    #[test]
    fn only_a_relation_of_a_tag_to_itself_breaks_a_graph_of_soft_relations() {
        let soft = [
            TagRelationType::Suggests,
            TagRelationType::WarnsConflict,
            TagRelationType::Related,
        ]
        .map(|kind| (String::from("a"), String::from("b"), kind));
        assert_eq!(check_tag_graph_satisfiability(&soft), Ok(()));

        let mut graph = soft.to_vec();
        graph.push((
            String::from("a"),
            String::from("a"),
            TagRelationType::Requires,
        ));
        assert_eq!(
            check_tag_graph_satisfiability(&graph),
            Err(vec![TagGraphConsistencyError::SelfRelation {
                tag: String::from("a"),
            }])
        );
    }

    #[test]
    fn a_time_locked_tag_cannot_be_removed_outside_its_window() {
        let end = datetime!(2026-06-30 23:59:59 UTC);
        let defined = HashMap::from([rule("jamcon2026", vec![], None, Some(end))]);
        let result = evaluate_tag_application(
            true,
            &defined,
            &[],
            &[String::from("jamcon2026"), String::from("ad-hoc")],
            &[],
            &[],
            false,
            datetime!(2026-07-05 00:00:00 UTC),
        );
        assert_eq!(
            result.violations,
            [TagViolation::TimeLocked {
                tag: String::from("jamcon2026"),
                lock_start_at: None,
                lock_end_at: Some(end),
            }]
        );
    }

    #[test]
    fn relations_are_judged_by_which_of_their_tags_are_proposed() {
        let relations = [
            ("a", "b", TagRelationType::Requires),
            ("b", "a", TagRelationType::Conflicts),
            ("a", "b", TagRelationType::Conflicts),
            ("a", "absent", TagRelationType::Conflicts),
            ("a", "b", TagRelationType::Suggests),
            ("a", "b", TagRelationType::WarnsConflict),
            ("a", "absent", TagRelationType::WarnsConflict),
            ("a", "absent", TagRelationType::Related),
            ("absent", "gone", TagRelationType::Requires),
        ]
        .map(|(source, target, relation_type)| TagRelationRule {
            source_tag: source.to_owned(),
            target_tag: target.to_owned(),
            relation_type,
            note: String::from("why"),
        });
        let result = evaluate_tag_application(
            true,
            &HashMap::new(),
            &relations,
            &[],
            &[String::from("a"), String::from("b")],
            &[],
            false,
            OffsetDateTime::UNIX_EPOCH,
        );
        assert_eq!(
            result.violations,
            [TagViolation::ConflictingTags {
                tag: String::from("b"),
                conflicting_tag: String::from("a"),
                note: String::from("why"),
            }]
        );
        assert_eq!(
            result.warnings,
            [
                TagWarning::PotentialConflict {
                    tag: String::from("a"),
                    conflicting_tag: String::from("b"),
                    note: String::from("why"),
                },
                TagWarning::RelatedTag {
                    tag: String::from("a"),
                    related_tag: String::from("absent"),
                    note: String::from("why"),
                },
            ]
        );
    }
}
