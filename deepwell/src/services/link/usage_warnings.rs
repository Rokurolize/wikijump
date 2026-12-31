/*
 * services/link/usage_warnings.rs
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

use crate::types::Reference;
use serde::{Deserialize, Serialize};

pub const DEFAULT_EDIT_INCLUSION_THRESHOLD: u64 = 25;
pub const DEFAULT_MOVE_DELETE_INCLUSION_THRESHOLD: u64 = 10;
pub const DEFAULT_COMPONENT_BANNER_THRESHOLD: u64 = 25;
pub const DEFAULT_AUTO_LOCK_DESCENDANT_THRESHOLD: u64 = 50;

#[derive(Deserialize, Serialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageUsageWarningThresholds {
    #[serde(default = "default_edit_inclusion_threshold")]
    pub edit_inclusion_threshold: u64,
    #[serde(default = "default_move_delete_inclusion_threshold")]
    pub move_delete_inclusion_threshold: u64,
    #[serde(default = "default_component_banner_threshold")]
    pub component_banner_threshold: u64,
    #[serde(default = "default_auto_lock_descendant_threshold")]
    pub auto_lock_descendant_threshold: u64,
}

const fn default_edit_inclusion_threshold() -> u64 {
    DEFAULT_EDIT_INCLUSION_THRESHOLD
}

const fn default_move_delete_inclusion_threshold() -> u64 {
    DEFAULT_MOVE_DELETE_INCLUSION_THRESHOLD
}

const fn default_component_banner_threshold() -> u64 {
    DEFAULT_COMPONENT_BANNER_THRESHOLD
}

const fn default_auto_lock_descendant_threshold() -> u64 {
    DEFAULT_AUTO_LOCK_DESCENDANT_THRESHOLD
}

impl Default for PageUsageWarningThresholds {
    fn default() -> Self {
        Self {
            edit_inclusion_threshold: DEFAULT_EDIT_INCLUSION_THRESHOLD,
            move_delete_inclusion_threshold: DEFAULT_MOVE_DELETE_INCLUSION_THRESHOLD,
            component_banner_threshold: DEFAULT_COMPONENT_BANNER_THRESHOLD,
            auto_lock_descendant_threshold: DEFAULT_AUTO_LOCK_DESCENDANT_THRESHOLD,
        }
    }
}

#[derive(Deserialize, Serialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum PageUsageAction {
    Edit,
    Move,
    Delete,
}

#[derive(Deserialize, Serialize, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum PageUsageWarningKind {
    HighInclusionEdit,
    HighInclusionMove,
    HighInclusionDelete,
    HighComponentUsage,
    HighDescendantCountAutoLock,
}

#[derive(Deserialize, Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageUsageWarning {
    pub kind: PageUsageWarningKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<PageUsageAction>,
    pub count: u64,
    pub threshold: u64,
    pub message: String,
}

#[derive(Deserialize, Serialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PageUsageMetrics {
    pub inclusion_count: u64,
    pub component_usage_count: u64,
    pub descendant_count: u64,
    pub is_component_or_template: bool,
}

#[derive(Deserialize, Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageUsageAssessment {
    pub page_id: i64,
    pub slug: String,
    pub metrics: PageUsageMetrics,
    pub thresholds: PageUsageWarningThresholds,
    pub warnings: Vec<PageUsageWarning>,
    pub should_auto_lock: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageUsageWarnings<'a> {
    pub site_id: i64,
    pub page: Reference<'a>,
    #[serde(default)]
    pub thresholds: Option<PageUsageWarningThresholds>,
    #[serde(default)]
    pub actions: Option<Vec<PageUsageAction>>,
}

pub fn is_component_or_template_slug(slug: &str) -> bool {
    let trimmed = slug.trim();
    if trimmed.eq_ignore_ascii_case("_template") {
        return true;
    }

    if let Some((category, name)) = trimmed.split_once(':') {
        if name.eq_ignore_ascii_case("_template") {
            return true;
        }
        return category.eq_ignore_ascii_case("component")
            || category.eq_ignore_ascii_case("theme")
            || category.eq_ignore_ascii_case("include");
    }

    false
}

pub fn evaluate_page_usage_warnings(
    page_id: i64,
    slug: &str,
    metrics: PageUsageMetrics,
    thresholds: PageUsageWarningThresholds,
    actions: Option<&[PageUsageAction]>,
) -> PageUsageAssessment {
    let mut warnings = Vec::new();
    let check_action = |target: PageUsageAction| {
        actions.is_none_or(|requested| requested.contains(&target))
    };

    if thresholds.edit_inclusion_threshold > 0
        && check_action(PageUsageAction::Edit)
        && metrics.inclusion_count >= thresholds.edit_inclusion_threshold
    {
        warnings.push(PageUsageWarning {
            kind: PageUsageWarningKind::HighInclusionEdit,
            action: Some(PageUsageAction::Edit),
            count: metrics.inclusion_count,
            threshold: thresholds.edit_inclusion_threshold,
            message: format!(
                "Editing '{}' affects {} pages that include it (threshold: {}).",
                slug, metrics.inclusion_count, thresholds.edit_inclusion_threshold,
            ),
        });
    }

    if thresholds.move_delete_inclusion_threshold > 0
        && metrics.inclusion_count >= thresholds.move_delete_inclusion_threshold
    {
        if check_action(PageUsageAction::Move) {
            warnings.push(PageUsageWarning {
                kind: PageUsageWarningKind::HighInclusionMove,
                action: Some(PageUsageAction::Move),
                count: metrics.inclusion_count,
                threshold: thresholds.move_delete_inclusion_threshold,
                message: format!(
                    "Moving '{}' may break {} pages that include it (threshold: {}).",
                    slug,
                    metrics.inclusion_count,
                    thresholds.move_delete_inclusion_threshold,
                ),
            });
        }
        if check_action(PageUsageAction::Delete) {
            warnings.push(PageUsageWarning {
                kind: PageUsageWarningKind::HighInclusionDelete,
                action: Some(PageUsageAction::Delete),
                count: metrics.inclusion_count,
                threshold: thresholds.move_delete_inclusion_threshold,
                message: format!(
                    "Deleting '{}' may break {} pages that include it (threshold: {}).",
                    slug,
                    metrics.inclusion_count,
                    thresholds.move_delete_inclusion_threshold,
                ),
            });
        }
    }

    let template_usage_count = metrics.inclusion_count.max(metrics.component_usage_count);
    if thresholds.component_banner_threshold > 0
        && (metrics.is_component_or_template || metrics.component_usage_count > 0)
        && template_usage_count >= thresholds.component_banner_threshold
    {
        warnings.push(PageUsageWarning {
            kind: PageUsageWarningKind::HighComponentUsage,
            action: None,
            count: template_usage_count,
            threshold: thresholds.component_banner_threshold,
            message: format!(
                "Template or component '{}' is used by {} pages (threshold: {}). Test changes before saving.",
                slug, template_usage_count, thresholds.component_banner_threshold,
            ),
        });
    }

    let should_auto_lock = thresholds.auto_lock_descendant_threshold > 0
        && metrics.descendant_count >= thresholds.auto_lock_descendant_threshold;
    if should_auto_lock {
        warnings.push(PageUsageWarning {
            kind: PageUsageWarningKind::HighDescendantCountAutoLock,
            action: None,
            count: metrics.descendant_count,
            threshold: thresholds.auto_lock_descendant_threshold,
            message: format!(
                "Page '{}' has {} descendant pages (auto-lock threshold: {}).",
                slug, metrics.descendant_count, thresholds.auto_lock_descendant_threshold,
            ),
        });
    }

    PageUsageAssessment {
        page_id,
        slug: slug.to_owned(),
        metrics,
        thresholds,
        warnings,
        should_auto_lock,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_component_and_template_slugs() {
        for slug in [
            "_template",
            "scp:_template",
            "component:image-block",
            "COMPONENT:Info-Bar",
            "theme:black-highlighter-theme",
            "include:credit-box",
        ] {
            assert!(is_component_or_template_slug(slug), "{slug}");
        }

        for slug in ["scp-173", "hub:series-1", "fragment:page-1", "template"] {
            assert!(!is_component_or_template_slug(slug), "{slug}");
        }
    }

    #[test]
    fn move_and_delete_warn_before_edit_threshold() {
        let assessment = evaluate_page_usage_warnings(
            42,
            "component:box",
            PageUsageMetrics {
                inclusion_count: 15,
                component_usage_count: 0,
                descendant_count: 3,
                is_component_or_template: true,
            },
            PageUsageWarningThresholds::default(),
            None,
        );

        let kinds: Vec<_> = assessment.warnings.iter().map(|w| w.kind).collect();
        assert_eq!(
            kinds,
            vec![
                PageUsageWarningKind::HighInclusionMove,
                PageUsageWarningKind::HighInclusionDelete,
            ]
        );
        assert!(!assessment.should_auto_lock);
    }

    #[test]
    fn high_usage_component_and_descendants_trigger_all_warnings_and_auto_lock() {
        let assessment = evaluate_page_usage_warnings(
            7,
            "component:banner",
            PageUsageMetrics {
                inclusion_count: 40,
                component_usage_count: 30,
                descendant_count: 60,
                is_component_or_template: true,
            },
            PageUsageWarningThresholds::default(),
            None,
        );

        let kinds: Vec<_> = assessment.warnings.iter().map(|w| w.kind).collect();
        assert_eq!(
            kinds,
            vec![
                PageUsageWarningKind::HighInclusionEdit,
                PageUsageWarningKind::HighInclusionMove,
                PageUsageWarningKind::HighInclusionDelete,
                PageUsageWarningKind::HighComponentUsage,
                PageUsageWarningKind::HighDescendantCountAutoLock,
            ]
        );
        assert!(assessment.should_auto_lock);
    }

    #[test]
    fn action_filter_and_zero_thresholds_disable_specific_checks() {
        let thresholds = PageUsageWarningThresholds {
            edit_inclusion_threshold: 5,
            move_delete_inclusion_threshold: 0,
            component_banner_threshold: 0,
            auto_lock_descendant_threshold: 0,
        };
        let assessment = evaluate_page_usage_warnings(
            9,
            "shared-page",
            PageUsageMetrics {
                inclusion_count: 100,
                component_usage_count: 50,
                descendant_count: 200,
                is_component_or_template: false,
            },
            thresholds,
            Some(&[PageUsageAction::Edit]),
        );

        assert_eq!(assessment.warnings.len(), 1);
        assert_eq!(
            assessment.warnings[0].kind,
            PageUsageWarningKind::HighInclusionEdit
        );
        assert!(!assessment.should_auto_lock);
    }
    #[test]
    fn thresholds_left_out_of_a_request_take_their_defaults() {
        let parse = serde_json::from_str::<PageUsageWarningThresholds>;
        assert_eq!(parse("{}").unwrap(), PageUsageWarningThresholds::default());
        assert_eq!(
            parse(r#"{"edit_inclusion_threshold": 3}"#).unwrap(),
            PageUsageWarningThresholds {
                edit_inclusion_threshold: 3,
                ..Default::default()
            }
        );
    }

    #[test]
    fn only_the_requested_actions_are_warned_about() {
        for (action, kind) in [
            (
                PageUsageAction::Move,
                PageUsageWarningKind::HighInclusionMove,
            ),
            (
                PageUsageAction::Delete,
                PageUsageWarningKind::HighInclusionDelete,
            ),
        ] {
            let assessment = evaluate_page_usage_warnings(
                9,
                "shared-page",
                PageUsageMetrics {
                    inclusion_count: DEFAULT_EDIT_INCLUSION_THRESHOLD,
                    ..Default::default()
                },
                PageUsageWarningThresholds::default(),
                Some(&[action]),
            );
            assert_eq!(assessment.warnings.len(), 1);
            assert_eq!(assessment.warnings[0].kind, kind);
            assert_eq!(assessment.warnings[0].action, Some(action));
        }
    }
}
