/*
 * services/tag/rules.rs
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
use crate::types::Maybe;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::str::FromStr;
use time::OffsetDateTime;

pub const MAX_TAG_RULE_NAME_CHARS: usize = 128;
pub const MAX_TAG_RULE_MESSAGE_CHARS: usize = 512;
pub const MAX_TAG_RULE_PATTERN_CHARS: usize = 256;

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Hash, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TagRuleType {
    RequireAny,
    RequireAll,
    ForbidAll,
    MutuallyExclusive,
    RequireIfPresent,
    MaxTotalTags,
    PatternMatch,
}

impl TagRuleType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RequireAny => "require_any",
            Self::RequireAll => "require_all",
            Self::ForbidAll => "forbid_all",
            Self::MutuallyExclusive => "mutually_exclusive",
            Self::RequireIfPresent => "require_if_present",
            Self::MaxTotalTags => "max_total_tags",
            Self::PatternMatch => "pattern_match",
        }
    }
}

impl FromStr for TagRuleType {
    type Err = ();

    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        match value {
            "require_any" => Ok(Self::RequireAny),
            "require_all" => Ok(Self::RequireAll),
            "forbid_all" => Ok(Self::ForbidAll),
            "mutually_exclusive" => Ok(Self::MutuallyExclusive),
            "require_if_present" => Ok(Self::RequireIfPresent),
            "max_total_tags" => Ok(Self::MaxTotalTags),
            "pattern_match" => Ok(Self::PatternMatch),
            _ => Err(()),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteTagRuleDefinition {
    pub site_tag_rule_id: i64,
    pub site_id: i64,
    pub name: String,
    pub rule_type: TagRuleType,
    pub category_pattern: Option<String>,
    pub trigger_tags: Vec<String>,
    pub tags: Vec<String>,
    pub min_count: Option<i32>,
    pub max_count: Option<i32>,
    pub pattern: Option<String>,
    pub message: String,
    pub enabled: bool,
    pub priority: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CreateSiteTagRule {
    pub site_id: i64,
    pub name: String,
    pub rule_type: TagRuleType,
    #[serde(default)]
    pub category_pattern: Option<String>,
    #[serde(default)]
    pub trigger_tags: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub min_count: Option<i32>,
    #[serde(default)]
    pub max_count: Option<i32>,
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub priority: i32,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct UpdateSiteTagRule {
    pub site_id: i64,
    pub site_tag_rule_id: i64,
    #[serde(default)]
    pub name: Maybe<String>,
    #[serde(default)]
    pub rule_type: Maybe<TagRuleType>,
    #[serde(default)]
    pub category_pattern: Maybe<Option<String>>,
    #[serde(default)]
    pub trigger_tags: Maybe<Vec<String>>,
    #[serde(default)]
    pub tags: Maybe<Vec<String>>,
    #[serde(default)]
    pub min_count: Maybe<Option<i32>>,
    #[serde(default)]
    pub max_count: Maybe<Option<i32>>,
    #[serde(default)]
    pub pattern: Maybe<Option<String>>,
    #[serde(default)]
    pub message: Maybe<String>,
    #[serde(default)]
    pub enabled: Maybe<bool>,
    #[serde(default)]
    pub priority: Maybe<i32>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeleteSiteTagRule {
    pub site_id: i64,
    pub site_tag_rule_id: i64,
}

pub fn normalize_rule_name(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(
            Error::new("tag rule name must not be empty", ErrorType::BadRequest).into(),
        );
    }
    if trimmed.chars().count() > MAX_TAG_RULE_NAME_CHARS {
        return Err(Error::new(
            format!("tag rule name must be at most {MAX_TAG_RULE_NAME_CHARS} characters"),
            ErrorType::BadRequest,
        )
        .into());
    }
    Ok(trimmed.to_owned())
}

pub fn normalize_rule_tags(raw_tags: &[String]) -> Result<Vec<String>> {
    let mut unique = BTreeSet::new();
    for raw in raw_tags {
        unique.insert(normalize_tag_name(raw)?);
    }
    Ok(unique.into_iter().collect())
}

pub fn validate_rule_spec(
    rule_type: TagRuleType,
    trigger_tags: &[String],
    tags: &[String],
    min_count: Option<i32>,
    max_count: Option<i32>,
    pattern: Option<&str>,
    message: &str,
) -> Result<()> {
    if message.chars().count() > MAX_TAG_RULE_MESSAGE_CHARS {
        return Err(Error::new(
            format!(
                "tag rule message must be at most {MAX_TAG_RULE_MESSAGE_CHARS} characters"
            ),
            ErrorType::BadRequest,
        )
        .into());
    }
    if let Some(min) = min_count
        && min < 0
    {
        return Err(
            Error::new("min_count must be non-negative", ErrorType::BadRequest).into(),
        );
    }
    if let Some(max) = max_count
        && max < 0
    {
        return Err(
            Error::new("max_count must be non-negative", ErrorType::BadRequest).into(),
        );
    }
    if let (Some(min), Some(max)) = (min_count, max_count)
        && min > max
    {
        return Err(Error::new(
            "min_count must be less than or equal to max_count",
            ErrorType::BadRequest,
        )
        .into());
    }

    match rule_type {
        TagRuleType::RequireAny
        | TagRuleType::RequireAll
        | TagRuleType::ForbidAll
        | TagRuleType::MutuallyExclusive => {
            if tags.is_empty() {
                return Err(Error::new(
                    format!(
                        "tag rule '{}' requires at least one target tag",
                        rule_type.as_str()
                    ),
                    ErrorType::BadRequest,
                )
                .into());
            }
        }
        TagRuleType::RequireIfPresent => {
            if trigger_tags.is_empty() || tags.is_empty() {
                return Err(Error::new(
                    "require_if_present rule requires both trigger_tags and tags",
                    ErrorType::BadRequest,
                )
                .into());
            }
        }
        TagRuleType::MaxTotalTags => {
            if max_count.is_none() {
                return Err(Error::new(
                    "max_total_tags rule requires max_count",
                    ErrorType::BadRequest,
                )
                .into());
            }
        }
        TagRuleType::PatternMatch => {
            let Some(pat) = pattern.map(str::trim).filter(|s| !s.is_empty()) else {
                return Err(Error::new(
                    "pattern_match rule requires a non-empty regex pattern",
                    ErrorType::BadRequest,
                )
                .into());
            };
            if pat.chars().count() > MAX_TAG_RULE_PATTERN_CHARS {
                return Err(Error::new(
                    format!(
                        "tag rule pattern must be at most {MAX_TAG_RULE_PATTERN_CHARS} characters"
                    ),
                    ErrorType::BadRequest,
                )
                .into());
            }
            Regex::new(pat).map_err(|err| {
                Error::new(
                    format!("invalid tag rule regex pattern: {err}"),
                    ErrorType::BadRequest,
                )
            })?;
        }
    }

    Ok(())
}

pub fn category_matches_pattern(pattern: Option<&str>, category: Option<&str>) -> bool {
    let Some(raw) = pattern.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    if raw == "*" {
        return true;
    }
    let effective_category = category
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("_default")
        .to_lowercase();

    let mut positives = Vec::new();
    let mut negatives = Vec::new();
    for token in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(neg) = token.strip_prefix('!') {
            negatives.push(neg.trim().to_lowercase());
        } else {
            positives.push(token.to_lowercase());
        }
    }
    if negatives.iter().any(|n| n == &effective_category) {
        return false;
    }
    if positives.is_empty() {
        return true;
    }
    positives
        .iter()
        .any(|p| p == "*" || p == &effective_category)
}

pub fn evaluate_site_tag_rules(
    rules: &[SiteTagRuleDefinition],
    category: Option<&str>,
    proposed_tags: &[String],
) -> Vec<TagViolation> {
    let proposed_set: BTreeSet<String> = proposed_tags
        .iter()
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();

    let mut ordered: Vec<&SiteTagRuleDefinition> =
        rules.iter().filter(|r| r.enabled).collect();
    ordered.sort_by_key(|r| (r.priority, r.site_tag_rule_id));

    let mut violations = Vec::new();
    for rule in ordered {
        if !category_matches_pattern(rule.category_pattern.as_deref(), category) {
            continue;
        }
        let target_tags: BTreeSet<String> = rule
            .tags
            .iter()
            .map(|t| t.trim().to_lowercase())
            .filter(|t| !t.is_empty())
            .collect();

        match rule.rule_type {
            TagRuleType::RequireAny => {
                let required = rule.min_count.unwrap_or(1).max(0) as usize;
                let present: usize = target_tags
                    .iter()
                    .filter(|t| proposed_set.contains(*t))
                    .count();
                if present < required {
                    let msg = if rule.message.is_empty() {
                        format!(
                            "Page must include at least {required} of: {}",
                            target_tags.iter().cloned().collect::<Vec<_>>().join(", ")
                        )
                    } else {
                        rule.message.clone()
                    };
                    violations.push(TagViolation::RuleViolated {
                        rule_name: rule.name.clone(),
                        rule_type: rule.rule_type.as_str().to_owned(),
                        message: msg,
                        offending_tags: target_tags.into_iter().collect(),
                    });
                }
            }
            TagRuleType::RequireAll => {
                let missing: Vec<String> = target_tags
                    .iter()
                    .filter(|t| !proposed_set.contains(*t))
                    .cloned()
                    .collect();
                if !missing.is_empty() {
                    let msg = if rule.message.is_empty() {
                        format!("Page is missing required tag(s): {}", missing.join(", "))
                    } else {
                        rule.message.clone()
                    };
                    violations.push(TagViolation::RuleViolated {
                        rule_name: rule.name.clone(),
                        rule_type: rule.rule_type.as_str().to_owned(),
                        message: msg,
                        offending_tags: missing,
                    });
                }
            }
            TagRuleType::ForbidAll => {
                let present: Vec<String> = target_tags
                    .iter()
                    .filter(|t| proposed_set.contains(*t))
                    .cloned()
                    .collect();
                if !present.is_empty() {
                    let msg = if rule.message.is_empty() {
                        format!("Forbidden tag(s) present: {}", present.join(", "))
                    } else {
                        rule.message.clone()
                    };
                    violations.push(TagViolation::RuleViolated {
                        rule_name: rule.name.clone(),
                        rule_type: rule.rule_type.as_str().to_owned(),
                        message: msg,
                        offending_tags: present,
                    });
                }
            }
            TagRuleType::MutuallyExclusive => {
                let max_allowed = rule.max_count.unwrap_or(1).max(0) as usize;
                let present: Vec<String> = target_tags
                    .iter()
                    .filter(|t| proposed_set.contains(*t))
                    .cloned()
                    .collect();
                if present.len() > max_allowed {
                    let msg = if rule.message.is_empty() {
                        format!(
                            "At most {max_allowed} of these mutually exclusive tags may be used: {}",
                            present.join(", ")
                        )
                    } else {
                        rule.message.clone()
                    };
                    violations.push(TagViolation::RuleViolated {
                        rule_name: rule.name.clone(),
                        rule_type: rule.rule_type.as_str().to_owned(),
                        message: msg,
                        offending_tags: present,
                    });
                }
            }
            TagRuleType::RequireIfPresent => {
                let triggers: BTreeSet<String> = rule
                    .trigger_tags
                    .iter()
                    .map(|t| t.trim().to_lowercase())
                    .filter(|t| !t.is_empty())
                    .collect();
                if !triggers.is_empty()
                    && triggers.iter().all(|t| proposed_set.contains(t))
                {
                    let min_req = rule.min_count.unwrap_or(1).max(0) as usize;
                    let present: Vec<String> = target_tags
                        .iter()
                        .filter(|t| proposed_set.contains(*t))
                        .cloned()
                        .collect();
                    let too_few = present.len() < min_req;
                    let too_many = rule
                        .max_count
                        .is_some_and(|max| present.len() > max.max(0) as usize);
                    if too_few || too_many {
                        let msg = if rule.message.is_empty() {
                            format!(
                                "When {} is present, page must have {} of: {}",
                                triggers.iter().cloned().collect::<Vec<_>>().join(" + "),
                                if let Some(max) = rule.max_count {
                                    format!("{min_req}..={max}")
                                } else {
                                    format!("at least {min_req}")
                                },
                                target_tags
                                    .iter()
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        } else {
                            rule.message.clone()
                        };
                        violations.push(TagViolation::RuleViolated {
                            rule_name: rule.name.clone(),
                            rule_type: rule.rule_type.as_str().to_owned(),
                            message: msg,
                            offending_tags: if too_many {
                                present
                            } else {
                                target_tags.into_iter().collect()
                            },
                        });
                    }
                }
            }
            TagRuleType::MaxTotalTags => {
                let max_total = rule.max_count.unwrap_or(0).max(0) as usize;
                if proposed_set.len() > max_total {
                    let msg = if rule.message.is_empty() {
                        format!(
                            "Page has {} tags, exceeding the maximum of {max_total}",
                            proposed_set.len()
                        )
                    } else {
                        rule.message.clone()
                    };
                    violations.push(TagViolation::RuleViolated {
                        rule_name: rule.name.clone(),
                        rule_type: rule.rule_type.as_str().to_owned(),
                        message: msg,
                        offending_tags: proposed_set.iter().cloned().collect(),
                    });
                }
            }
            TagRuleType::PatternMatch => {
                if let Some(pat) = rule.pattern.as_deref()
                    && let Ok(regex) = Regex::new(pat)
                {
                    let invalid: Vec<String> = proposed_set
                        .iter()
                        .filter(|t| !regex.is_match(t))
                        .cloned()
                        .collect();
                    if !invalid.is_empty() {
                        let msg = if rule.message.is_empty() {
                            format!(
                                "Tag(s) do not match required pattern '{pat}': {}",
                                invalid.join(", ")
                            )
                        } else {
                            rule.message.clone()
                        };
                        violations.push(TagViolation::RuleViolated {
                            rule_name: rule.name.clone(),
                            rule_type: rule.rule_type.as_str().to_owned(),
                            message: msg,
                            offending_tags: invalid,
                        });
                    }
                }
            }
        }
    }

    violations
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_rule(id: i64, name: &str, rule_type: TagRuleType) -> SiteTagRuleDefinition {
        let now = OffsetDateTime::UNIX_EPOCH;
        SiteTagRuleDefinition {
            site_tag_rule_id: id,
            site_id: 1,
            name: name.to_owned(),
            rule_type,
            category_pattern: None,
            trigger_tags: Vec::new(),
            tags: Vec::new(),
            min_count: None,
            max_count: None,
            pattern: None,
            message: String::new(),
            enabled: true,
            priority: 0,
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn category_matching_supports_wildcard_lists_and_negation() {
        assert!(category_matches_pattern(None, Some("scp")));
        assert!(category_matches_pattern(Some("*"), Some("tale")));
        assert!(category_matches_pattern(Some("_default,scp"), None));
        assert!(category_matches_pattern(Some("_default,scp"), Some("SCP")));
        assert!(!category_matches_pattern(
            Some("scp,tale"),
            Some("component")
        ));
        assert!(category_matches_pattern(
            Some("!component,!fragment"),
            Some("_default")
        ));
        assert!(!category_matches_pattern(
            Some("!component,!fragment"),
            Some("fragment")
        ));
    }

    #[test]
    fn evaluate_require_any_and_mutually_exclusive_object_classes() {
        let mut require_class =
            make_rule(1, "object-class-required", TagRuleType::RequireAny);
        require_class.tags = vec!["safe".into(), "euclid".into(), "keter".into()];

        let mut exclusive_class =
            make_rule(2, "object-class-exclusive", TagRuleType::MutuallyExclusive);
        exclusive_class.tags = vec!["safe".into(), "euclid".into(), "keter".into()];
        exclusive_class.max_count = Some(1);

        let rules = vec![require_class, exclusive_class];

        let missing = evaluate_site_tag_rules(&rules, Some("_default"), &["scp".into()]);
        assert_eq!(missing.len(), 1);

        let valid = evaluate_site_tag_rules(
            &rules,
            Some("_default"),
            &["scp".into(), "safe".into()],
        );
        assert!(valid.is_empty());

        let conflict = evaluate_site_tag_rules(
            &rules,
            Some("_default"),
            &["scp".into(), "safe".into(), "keter".into()],
        );
        assert_eq!(conflict.len(), 1);
    }

    #[test]
    fn evaluate_require_if_present_forbid_all_max_total_and_pattern() {
        let mut cond = make_rule(1, "scp-needs-class", TagRuleType::RequireIfPresent);
        cond.trigger_tags = vec!["scp".into()];
        cond.tags = vec!["safe".into(), "euclid".into()];
        cond.min_count = Some(1);
        cond.max_count = Some(1);

        let mut forbid = make_rule(2, "no-deprecated", TagRuleType::ForbidAll);
        forbid.tags = vec!["deprecated".into()];

        let mut max_tags = make_rule(3, "max-3", TagRuleType::MaxTotalTags);
        max_tags.max_count = Some(3);

        let mut pattern = make_rule(4, "slug-chars", TagRuleType::PatternMatch);
        pattern.pattern = Some("^[a-z0-9_-]+$".into());

        let rules = vec![cond, forbid, max_tags, pattern];

        // Non-scp page with valid tags passes
        assert!(evaluate_site_tag_rules(&rules, None, &["tale".into()]).is_empty());

        // SCP without class + deprecated + 4 tags + invalid char triggers all 4
        let violations = evaluate_site_tag_rules(
            &rules,
            None,
            &[
                "scp".into(),
                "deprecated".into(),
                "a".into(),
                "bad!tag".into(),
            ],
        );
        assert_eq!(violations.len(), 4);
    }

    #[test]
    fn disabled_and_out_of_category_rules_are_skipped() {
        let mut r1 = make_rule(1, "disabled-rule", TagRuleType::RequireAll);
        r1.tags = vec!["mandatory".into()];
        r1.enabled = false;

        let mut r2 = make_rule(2, "scp-only", TagRuleType::RequireAll);
        r2.tags = vec!["mandatory".into()];
        r2.category_pattern = Some("scp".into());

        assert!(evaluate_site_tag_rules(&[r1, r2], Some("tale"), &[]).is_empty());
    }

    #[test]
    fn validate_rule_spec_rejects_invalid_configs() {
        assert!(
            validate_rule_spec(TagRuleType::RequireAny, &[], &[], None, None, None, "")
                .is_err()
        );
        assert!(
            validate_rule_spec(TagRuleType::MaxTotalTags, &[], &[], None, None, None, "")
                .is_err()
        );
        assert!(
            validate_rule_spec(
                TagRuleType::PatternMatch,
                &[],
                &[],
                None,
                None,
                Some("[invalid"),
                ""
            )
            .is_err()
        );
        assert!(
            validate_rule_spec(
                TagRuleType::RequireAny,
                &[],
                &["a".into()],
                Some(3),
                Some(1),
                None,
                ""
            )
            .is_err()
        );
        assert!(
            validate_rule_spec(
                TagRuleType::PatternMatch,
                &[],
                &[],
                None,
                None,
                Some("^[a-z]+$"),
                "ok"
            )
            .is_ok()
        );
    }

    #[test]
    fn rule_types_are_read_back_from_their_stored_names() {
        for (rule_type, name) in [
            (TagRuleType::RequireAny, "require_any"),
            (TagRuleType::RequireAll, "require_all"),
            (TagRuleType::ForbidAll, "forbid_all"),
            (TagRuleType::MutuallyExclusive, "mutually_exclusive"),
            (TagRuleType::RequireIfPresent, "require_if_present"),
            (TagRuleType::MaxTotalTags, "max_total_tags"),
            (TagRuleType::PatternMatch, "pattern_match"),
        ] {
            assert_eq!(rule_type.as_str(), name);
            assert_eq!(TagRuleType::from_str(name), Ok(rule_type));
        }
        assert_eq!(TagRuleType::from_str("RequireAny"), Err(()));
    }

    #[test]
    fn a_new_rule_is_enabled_unless_told_otherwise() {
        let parse = |extra: &str| {
            serde_json::from_str::<CreateSiteTagRule>(&format!(
                r#"{{"site_id":1,"name":"max","rule_type":"max_total_tags"{extra}}}"#
            ))
            .unwrap()
        };
        assert!(parse("").enabled);
        assert!(!parse(r#","enabled":false"#).enabled);
    }

    #[test]
    fn rule_names_are_trimmed_and_limited() {
        let longest = "n".repeat(MAX_TAG_RULE_NAME_CHARS);
        assert_eq!(
            normalize_rule_name(&format!(" {longest} ")).unwrap(),
            longest
        );
        for (name, expected) in [
            ("  ".to_owned(), "must not be empty"),
            (longest + "n", "must be at most 128 characters"),
        ] {
            let error = normalize_rule_name(&name).unwrap_err();
            assert_eq!(error.error_type, ErrorType::BadRequest);
            assert!(error.to_string().contains(expected), "{error}");
        }
    }

    #[test]
    fn a_rule_without_what_its_type_needs_is_refused() {
        let one = ["a".to_owned()];
        let long_message = "m".repeat(MAX_TAG_RULE_MESSAGE_CHARS + 1);
        let long_pattern = "p".repeat(MAX_TAG_RULE_PATTERN_CHARS + 1);
        let any = TagRuleType::RequireAny;
        let conditional = TagRuleType::RequireIfPresent;
        let pattern = TagRuleType::PatternMatch;
        let checks = [
            (
                validate_rule_spec(any, &[], &one, None, None, None, &long_message),
                "message must be at most 512 characters",
            ),
            (
                validate_rule_spec(any, &[], &one, Some(-1), None, None, ""),
                "min_count must be non-negative",
            ),
            (
                validate_rule_spec(any, &[], &one, None, Some(-1), None, ""),
                "max_count must be non-negative",
            ),
            (
                validate_rule_spec(conditional, &[], &one, None, None, None, ""),
                "requires both trigger_tags and tags",
            ),
            (
                validate_rule_spec(conditional, &one, &[], None, None, None, ""),
                "requires both trigger_tags and tags",
            ),
            (
                validate_rule_spec(pattern, &[], &[], None, None, Some(" "), ""),
                "requires a non-empty regex pattern",
            ),
            (
                validate_rule_spec(
                    pattern,
                    &[],
                    &[],
                    None,
                    None,
                    Some(&long_pattern),
                    "",
                ),
                "pattern must be at most 256 characters",
            ),
        ];
        for (outcome, expected) in checks {
            let error = outcome.unwrap_err();
            assert_eq!(error.error_type, ErrorType::BadRequest);
            assert!(error.to_string().contains(expected), "{error}");
        }

        validate_rule_spec(conditional, &one, &one, Some(1), Some(1), None, "").unwrap();
        validate_rule_spec(TagRuleType::MaxTotalTags, &[], &[], None, Some(3), None, "")
            .unwrap();
    }

    fn classes_rule(
        rule_type: TagRuleType,
        max_count: Option<i32>,
    ) -> SiteTagRuleDefinition {
        SiteTagRuleDefinition {
            trigger_tags: vec!["scp".into()],
            tags: vec!["safe".into(), "euclid".into()],
            max_count,
            pattern: Some("^[a-z]+$".into()),
            ..make_rule(1, "classes", rule_type)
        }
    }

    fn owned(tags: &str) -> Vec<String> {
        tags.split(' ').map(str::to_owned).collect()
    }

    #[test]
    fn a_violation_carries_the_message_of_the_rule_or_a_generated_one() {
        let classes = "euclid safe";
        let cases = [
            (
                TagRuleType::RequireAny,
                None,
                "scp",
                "Page must include at least 1 of: euclid, safe",
                classes,
            ),
            (
                TagRuleType::RequireAll,
                None,
                "safe",
                "Page is missing required tag(s): euclid",
                "euclid",
            ),
            (
                TagRuleType::ForbidAll,
                None,
                "scp safe",
                "Forbidden tag(s) present: safe",
                "safe",
            ),
            (
                TagRuleType::MutuallyExclusive,
                None,
                "safe euclid",
                "At most 1 of these mutually exclusive tags may be used: euclid, safe",
                classes,
            ),
            (
                TagRuleType::RequireIfPresent,
                None,
                "scp",
                "When scp is present, page must have at least 1 of: euclid, safe",
                classes,
            ),
            (
                TagRuleType::RequireIfPresent,
                Some(1),
                "scp safe euclid",
                "When scp is present, page must have 1..=1 of: euclid, safe",
                classes,
            ),
            (
                TagRuleType::MaxTotalTags,
                Some(1),
                "a b",
                "Page has 2 tags, exceeding the maximum of 1",
                "a b",
            ),
            (
                TagRuleType::PatternMatch,
                None,
                "fine no!",
                "Tag(s) do not match required pattern '^[a-z]+$': no!",
                "no!",
            ),
        ];
        for (rule_type, max_count, proposed, generated, offending) in cases {
            for custom in ["", "See the tagging guide"] {
                let rule = SiteTagRuleDefinition {
                    message: custom.to_owned(),
                    ..classes_rule(rule_type, max_count)
                };
                let message = if custom.is_empty() { generated } else { custom };
                assert_eq!(
                    evaluate_site_tag_rules(&[rule], None, &owned(proposed)),
                    [TagViolation::RuleViolated {
                        rule_name: "classes".to_owned(),
                        rule_type: rule_type.as_str().to_owned(),
                        message: message.to_owned(),
                        offending_tags: owned(offending),
                    }]
                );
            }
        }
    }

    #[test]
    fn satisfied_rules_and_unreadable_patterns_raise_nothing() {
        let unreadable = SiteTagRuleDefinition {
            pattern: Some("[".into()),
            ..classes_rule(TagRuleType::PatternMatch, None)
        };
        let cases = [
            (
                classes_rule(TagRuleType::RequireAll, None),
                owned("safe euclid"),
            ),
            (
                classes_rule(TagRuleType::RequireIfPresent, Some(1)),
                owned("scp safe"),
            ),
            (unreadable, owned("no!")),
        ];
        for (rule, proposed) in cases {
            let violations = evaluate_site_tag_rules(&[rule], None, &proposed);
            assert!(violations.is_empty(), "{violations:?}");
        }
    }
}
