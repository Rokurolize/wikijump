/*
 * services/tag/structs.rs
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

use crate::types::Maybe;
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use time::OffsetDateTime;

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq)]
pub struct Rfc3339Timestamp(#[serde(with = "time::serde::rfc3339")] pub OffsetDateTime);

impl From<OffsetDateTime> for Rfc3339Timestamp {
    fn from(value: OffsetDateTime) -> Self {
        Self(value)
    }
}

impl From<Rfc3339Timestamp> for OffsetDateTime {
    fn from(value: Rfc3339Timestamp) -> Self {
        value.0
    }
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Hash, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TagRelationType {
    Requires,
    Conflicts,
    Suggests,
    WarnsConflict,
    Related,
}

impl TagRelationType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Requires => "requires",
            Self::Conflicts => "conflicts",
            Self::Suggests => "suggests",
            Self::WarnsConflict => "warns_conflict",
            Self::Related => "related",
        }
    }
}

impl FromStr for TagRelationType {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "requires" => Ok(Self::Requires),
            "conflicts" => Ok(Self::Conflicts),
            "suggests" => Ok(Self::Suggests),
            "warns_conflict" => Ok(Self::WarnsConflict),
            "related" => Ok(Self::Related),
            _ => Err(()),
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TagDefinition {
    pub site_tag_id: i64,
    pub site_id: i64,
    pub name: String,
    pub description_wikitext: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub lock_start_at: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub lock_end_at: Option<OffsetDateTime>,
    pub locked_role_ids: Vec<i64>,
    pub created_by: Option<i64>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_count: Option<u64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TagRelation {
    pub site_tag_relation_id: i64,
    pub site_id: i64,
    pub source_tag_id: i64,
    pub source_tag_name: String,
    pub target_tag_id: i64,
    pub target_tag_name: String,
    pub relation_type: TagRelationType,
    pub note: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CreateSiteTag {
    pub site_id: i64,
    pub name: String,
    #[serde(default)]
    pub description_wikitext: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub lock_start_at: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub lock_end_at: Option<OffsetDateTime>,
    #[serde(default)]
    pub locked_role_ids: Option<Vec<i64>>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct UpdateSiteTag {
    pub site_id: i64,
    #[serde(default)]
    pub site_tag_id: Option<i64>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description_wikitext: Maybe<String>,
    #[serde(default)]
    pub lock_start_at: Maybe<Option<Rfc3339Timestamp>>,
    #[serde(default)]
    pub lock_end_at: Maybe<Option<Rfc3339Timestamp>>,
    #[serde(default)]
    pub locked_role_ids: Maybe<Vec<i64>>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeleteSiteTag {
    pub site_id: i64,
    #[serde(default)]
    pub site_tag_id: Option<i64>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AddTagRelation {
    pub site_id: i64,
    pub source_tag: String,
    pub target_tag: String,
    pub relation_type: TagRelationType,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RemoveTagRelation {
    pub site_id: i64,
    pub site_tag_relation_id: i64,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TagApplicationCheckInput {
    pub site_id: i64,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub current_tags: Vec<String>,
    pub proposed_tags: Vec<String>,
    #[serde(default)]
    pub user_role_ids: Vec<i64>,
    #[serde(default)]
    pub can_override_locks: bool,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub now: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagRuleSnapshot {
    pub name: String,
    pub description_wikitext: String,
    pub lock_start_at: Option<OffsetDateTime>,
    pub lock_end_at: Option<OffsetDateTime>,
    pub locked_role_ids: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagRelationRule {
    pub source_tag: String,
    pub target_tag: String,
    pub relation_type: TagRelationType,
    pub note: String,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum TagViolation {
    AdHocTagDisallowed {
        tag: String,
    },
    RoleLocked {
        tag: String,
        required_role_ids: Vec<i64>,
        description_wikitext: String,
    },
    TimeLocked {
        tag: String,
        #[serde(default, with = "time::serde::rfc3339::option")]
        lock_start_at: Option<OffsetDateTime>,
        #[serde(default, with = "time::serde::rfc3339::option")]
        lock_end_at: Option<OffsetDateTime>,
    },
    MissingRequiredTag {
        tag: String,
        required_tag: String,
        note: String,
    },
    ConflictingTags {
        tag: String,
        conflicting_tag: String,
        note: String,
    },
    RuleViolated {
        rule_name: String,
        rule_type: String,
        message: String,
        offending_tags: Vec<String>,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum TagWarning {
    SuggestedTag {
        tag: String,
        suggested_tag: String,
        note: String,
    },
    PotentialConflict {
        tag: String,
        conflicting_tag: String,
        note: String,
    },
    RelatedTag {
        tag: String,
        related_tag: String,
        note: String,
    },
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TagApplicationCheckResult {
    pub allowed: bool,
    pub violations: Vec<TagViolation>,
    pub warnings: Vec<TagWarning>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum TagGraphConsistencyError {
    SelfRelation {
        tag: String,
    },
    UnsatisfiableTag {
        tag: String,
        required_closure: Vec<String>,
        conflict_pair: (String, String),
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relation_types_are_read_back_from_their_stored_names() {
        for (relation_type, name) in [
            (TagRelationType::Requires, "requires"),
            (TagRelationType::Conflicts, "conflicts"),
            (TagRelationType::Suggests, "suggests"),
            (TagRelationType::WarnsConflict, "warns_conflict"),
            (TagRelationType::Related, "related"),
        ] {
            assert_eq!(relation_type.as_str(), name);
            assert_eq!(TagRelationType::from_str(name), Ok(relation_type));
        }
        assert_eq!(TagRelationType::from_str("replaces"), Err(()));
    }

    #[test]
    fn timestamps_are_written_as_rfc_3339_and_convert_both_ways() {
        let timestamp = Rfc3339Timestamp::from(OffsetDateTime::UNIX_EPOCH);
        assert_eq!(
            serde_json::to_string(&timestamp).unwrap(),
            r#""1970-01-01T00:00:00Z""#
        );
        assert_eq!(OffsetDateTime::from(timestamp), OffsetDateTime::UNIX_EPOCH);
    }
}
