/*
 * services/revert_monitor.rs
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

use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::moderation_review_item::{
    self, ActiveModel as ItemActiveModel, Entity as ModerationReviewItem,
};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::models::platform_setting::{self, Entity as PlatformSetting};
use crate::models::role::{self, Entity as Role};
use crate::models::user_role::{self, Entity as UserRole};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::types::PageRevisionType;
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::net::IpAddr;
use time::Duration;

pub const REVERT_MONITOR_SETTING_KEY: &str = "revert_monitor";

fn default_enabled() -> bool {
    true
}

fn default_window_minutes() -> i64 {
    60
}

fn default_min_revert_count() -> u64 {
    2
}

fn default_min_tag_churn_count() -> u64 {
    3
}

fn default_staff_revert_weight() -> u64 {
    2
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct RevertMonitorConfig {
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub disabled_site_ids: Vec<i64>,
    #[serde(default = "default_window_minutes")]
    pub window_minutes: i64,
    #[serde(default = "default_min_revert_count")]
    pub min_revert_count: u64,
    #[serde(default = "default_min_tag_churn_count")]
    pub min_tag_churn_count: u64,
    #[serde(default = "default_staff_revert_weight")]
    pub staff_revert_weight: u64,
}

impl Default for RevertMonitorConfig {
    fn default() -> Self {
        Self {
            enabled: default_enabled(),
            disabled_site_ids: Vec::new(),
            window_minutes: default_window_minutes(),
            min_revert_count: default_min_revert_count(),
            min_tag_churn_count: default_min_tag_churn_count(),
            staff_revert_weight: default_staff_revert_weight(),
        }
    }
}

impl RevertMonitorConfig {
    pub fn validate(&self) -> Result<()> {
        if !(1..=1440).contains(&self.window_minutes) {
            bail!(Error::new(
                "window_minutes must be between 1 and 1440",
                ErrorType::BadRequest,
            ));
        }
        if self.min_revert_count == 0 {
            bail!(Error::new(
                "min_revert_count must be at least 1",
                ErrorType::BadRequest,
            ));
        }
        if self.min_tag_churn_count == 0 {
            bail!(Error::new(
                "min_tag_churn_count must be at least 1",
                ErrorType::BadRequest,
            ));
        }
        if self.staff_revert_weight == 0 {
            bail!(Error::new(
                "staff_revert_weight must be at least 1",
                ErrorType::BadRequest,
            ));
        }
        Ok(())
    }

    pub fn is_enabled_for_site(&self, site_id: i64) -> bool {
        self.enabled && !self.disabled_site_ids.contains(&site_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReversionSample {
    pub actor_user_id: i64,
    pub is_revert_action: bool,
    pub reverted_staff_edit: bool,
    pub restores_earlier_content: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ReversionAlertAssessment {
    pub should_alert: bool,
    pub effective_revert_score: u64,
    pub revert_count: u64,
    pub reverted_staff_edit: bool,
    pub summary: String,
}

pub fn evaluate_reversion_pattern(
    actor_user_id: i64,
    actor_is_staff: bool,
    recent_samples: &[ReversionSample],
    config: &RevertMonitorConfig,
) -> ReversionAlertAssessment {
    if !config.enabled || actor_is_staff {
        return ReversionAlertAssessment {
            should_alert: false,
            effective_revert_score: 0,
            revert_count: 0,
            reverted_staff_edit: false,
            summary: str!("none"),
        };
    }

    let mut revert_count = 0u64;
    let mut effective_score = 0u64;
    let mut reverted_staff_edit = false;

    for sample in recent_samples {
        if sample.actor_user_id != actor_user_id {
            continue;
        }
        if sample.is_revert_action || sample.restores_earlier_content {
            revert_count += 1;
            effective_score += if sample.reverted_staff_edit {
                reverted_staff_edit = true;
                config.staff_revert_weight
            } else {
                1
            };
        }
    }

    let should_alert = effective_score >= config.min_revert_count;
    let summary = if reverted_staff_edit && revert_count > 1 {
        format!("repeated_reversions_including_staff({revert_count})")
    } else if reverted_staff_edit {
        str!("reverted_staff_edit")
    } else if should_alert {
        format!("repeated_reversions({revert_count})")
    } else {
        str!("below_threshold")
    };

    ReversionAlertAssessment {
        should_alert,
        effective_revert_score: effective_score,
        revert_count,
        reverted_staff_edit,
        summary,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagChangeSample {
    pub actor_user_id: i64,
    pub actor_is_staff: bool,
    pub added_tags: Vec<String>,
    pub removed_tags: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct TagChurnAlertAssessment {
    pub should_alert: bool,
    pub tag_churn_count: u64,
    pub reapplied_removed_tags: Vec<String>,
}

pub fn diff_tags(previous: &[String], current: &[String]) -> (Vec<String>, Vec<String>) {
    let prev_set: BTreeSet<&str> = previous.iter().map(String::as_str).collect();
    let curr_set: BTreeSet<&str> = current.iter().map(String::as_str).collect();
    let added = curr_set
        .difference(&prev_set)
        .map(|tag| (*tag).to_owned())
        .collect();
    let removed = prev_set
        .difference(&curr_set)
        .map(|tag| (*tag).to_owned())
        .collect();
    (added, removed)
}

pub fn evaluate_tag_churn_pattern(
    actor_user_id: i64,
    actor_is_staff: bool,
    current_added: &[String],
    current_removed: &[String],
    recent_history: &[TagChangeSample],
    config: &RevertMonitorConfig,
) -> TagChurnAlertAssessment {
    if !config.enabled
        || actor_is_staff
        || (current_added.is_empty() && current_removed.is_empty())
    {
        return TagChurnAlertAssessment {
            should_alert: false,
            tag_churn_count: 0,
            reapplied_removed_tags: Vec::new(),
        };
    }

    let mut removed_by_others = BTreeSet::new();
    let mut actor_tag_edits = 1u64;
    for sample in recent_history {
        if sample.actor_user_id == actor_user_id {
            if !sample.added_tags.is_empty() || !sample.removed_tags.is_empty() {
                actor_tag_edits += 1;
            }
        } else {
            for tag in &sample.removed_tags {
                removed_by_others.insert(tag.as_str());
            }
        }
    }

    let reapplied_removed_tags: Vec<String> = current_added
        .iter()
        .filter(|tag| removed_by_others.contains(tag.as_str()))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let should_alert = !reapplied_removed_tags.is_empty()
        || actor_tag_edits >= config.min_tag_churn_count;

    TagChurnAlertAssessment {
        should_alert,
        tag_churn_count: actor_tag_edits,
        reapplied_removed_tags,
    }
}

fn revert_monitor_dedupe_key(
    item_type: &str,
    site_id: i64,
    page_id: i64,
    actor_user_id: i64,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(
        format!("revert-monitor:{item_type}:{site_id}:{page_id}:{actor_user_id}")
            .as_bytes(),
    );
    hex::encode(hasher.finalize())
}

#[derive(Debug)]
pub struct RevertMonitorService;

impl RevertMonitorService {
    pub async fn get_config(ctx: &ServiceContext<'_>) -> Result<RevertMonitorConfig> {
        let row = PlatformSetting::find_by_id(REVERT_MONITOR_SETTING_KEY)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query revert monitor configuration",
                    ErrorType::DatabaseQuery,
                )
            })?;
        match row {
            Some(model) => serde_json::from_value(model.value).or_raise(|| {
                Error::new(
                    "invalid revert monitor configuration JSON",
                    ErrorType::DatabaseQuery,
                )
            }),
            None => Ok(RevertMonitorConfig::default()),
        }
    }

    pub async fn set_config(
        ctx: &ServiceContext<'_>,
        actor_user_id: i64,
        config: RevertMonitorConfig,
        ip_address: IpAddr,
    ) -> Result<RevertMonitorConfig> {
        config.validate()?;
        let previous = Self::get_config(ctx).await?;
        let value = serde_json::to_value(&config).or_raise(|| {
            Error::new(
                "failed to serialize revert monitor configuration",
                ErrorType::BadRequest,
            )
        })?;
        let txn = ctx.transaction();
        let existing = PlatformSetting::find_by_id(REVERT_MONITOR_SETTING_KEY)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load revert monitor configuration",
                    ErrorType::DatabaseQuery,
                )
            })?;
        let active = platform_setting::ActiveModel {
            key: Set(str!(REVERT_MONITOR_SETTING_KEY)),
            value: Set(value),
            updated_at: Set(now()),
            updated_by: Set(Some(actor_user_id)),
        };
        match existing {
            Some(_) => active.update(txn).await,
            None => active.insert(txn).await,
        }
        .or_raise(|| {
            Error::new(
                "failed to save revert monitor configuration",
                ErrorType::DatabaseQuery,
            )
        })?;

        let previous_json = serde_json::to_string(&previous).unwrap_or_default();
        let new_json = serde_json::to_string(&config).unwrap_or_default();
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::PlatformSettingUpdate {
                user_id: actor_user_id,
                key: REVERT_MONITOR_SETTING_KEY,
                previous_value: Some(&previous_json),
                new_value: Some(&new_json),
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit revert monitor configuration update",
                ErrorType::AuditLog,
            )
        })?;

        Ok(config)
    }

    async fn is_site_staff(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<bool> {
        if user_id == ADMIN_USER_ID {
            return Ok(true);
        }
        let txn = ctx.transaction();
        let staff_role_ids: Vec<i64> = Role::find()
            .filter(role::Column::SiteId.eq(site_id))
            .filter(role::Column::Name.eq("staff"))
            .filter(role::Column::DeletedAt.is_null())
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load site staff roles for revert monitor",
                    ErrorType::DatabaseQuery,
                )
            })?
            .into_iter()
            .map(|r| r.role_id)
            .collect();
        if staff_role_ids.is_empty() {
            return Ok(false);
        }
        let count = UserRole::find()
            .filter(user_role::Column::UserId.eq(user_id))
            .filter(user_role::Column::SiteId.eq(site_id))
            .filter(user_role::Column::RoleId.is_in(staff_role_ids))
            .filter(user_role::Column::DeletedAt.is_null())
            .count(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check staff role for revert monitor",
                    ErrorType::DatabaseQuery,
                )
            })?;
        Ok(count > 0)
    }

    async fn upsert_review_item(
        ctx: &ServiceContext<'_>,
        item_type: &'static str,
        field: &'static str,
        site_id: i64,
        page_id: i64,
        actor_user_id: i64,
    ) -> Result<i64> {
        let txn = ctx.transaction();
        let dedupe_key =
            revert_monitor_dedupe_key(item_type, site_id, page_id, actor_user_id);
        let existing = ModerationReviewItem::find()
            .filter(
                Condition::all()
                    .add(moderation_review_item::Column::DedupeKey.eq(dedupe_key.clone()))
                    .add(moderation_review_item::Column::Status.eq("open")),
            )
            .one(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load revert monitor review item",
                    ErrorType::ModerationReview,
                )
            })?;
        match existing {
            Some(item) => {
                ItemActiveModel {
                    review_item_id: Set(item.review_item_id),
                    occurrence_count: Set(item.occurrence_count + 1),
                    updated_at: Set(now()),
                    ..Default::default()
                }
                .update(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to update revert monitor review item",
                        ErrorType::ModerationReview,
                    )
                })?;
                Ok(item.review_item_id)
            }
            None => {
                let created = ItemActiveModel {
                    site_id: Set(Some(site_id)),
                    item_type: Set(str!(item_type)),
                    object_type: Set(str!("page")),
                    object_id: Set(page_id.to_string()),
                    filter_id: Set(None),
                    field: Set(Some(str!(field))),
                    status: Set(str!("open")),
                    dedupe_key: Set(dedupe_key),
                    occurrence_count: Set(1),
                    ..Default::default()
                }
                .insert(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to create revert monitor review item",
                        ErrorType::ModerationReview,
                    )
                })?;
                Ok(created.review_item_id)
            }
        }
    }

    pub async fn check_reversion(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
        actor_user_id: i64,
        overwritten_author_id: Option<i64>,
        ip_address: IpAddr,
    ) -> Result<Option<ReversionAlertAssessment>> {
        let config = Self::get_config(ctx).await?;
        if !config.is_enabled_for_site(site_id) {
            return Ok(None);
        }
        let actor_is_staff = Self::is_site_staff(ctx, site_id, actor_user_id).await?;
        if actor_is_staff {
            return Ok(None);
        }

        let reverted_staff_edit = match overwritten_author_id {
            Some(author_id) if author_id != actor_user_id => {
                Self::is_site_staff(ctx, site_id, author_id).await?
            }
            _ => false,
        };

        let cutoff = now() - Duration::minutes(config.window_minutes);
        let recent_revisions = PageRevision::find()
            .filter(page_revision::Column::PageId.eq(page_id))
            .filter(page_revision::Column::UserId.eq(actor_user_id))
            .filter(page_revision::Column::CreatedAt.gte(cutoff))
            .order_by_desc(page_revision::Column::RevisionNumber)
            .limit(20)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query recent revisions for revert monitor",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let mut samples = Vec::new();
        for rev in recent_revisions {
            let is_current = rev.revision_id == revision_id;
            let is_revert = is_current
                || matches!(
                    rev.revision_type,
                    PageRevisionType::Rollback | PageRevisionType::Undo
                );
            if is_revert {
                samples.push(ReversionSample {
                    actor_user_id,
                    is_revert_action: true,
                    reverted_staff_edit: is_current && reverted_staff_edit,
                    restores_earlier_content: false,
                });
            }
        }
        if samples.is_empty() {
            samples.push(ReversionSample {
                actor_user_id,
                is_revert_action: true,
                reverted_staff_edit,
                restores_earlier_content: false,
            });
        }

        let assessment =
            evaluate_reversion_pattern(actor_user_id, actor_is_staff, &samples, &config);
        if assessment.should_alert {
            let review_item_id = Self::upsert_review_item(
                ctx,
                "revert_alert",
                "reversion",
                site_id,
                page_id,
                actor_user_id,
            )
            .await?;
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::RepeatedReversionDetected {
                    user_id: actor_user_id,
                    site_id,
                    page_id,
                    revision_id,
                    review_item_id,
                    revert_count: assessment.revert_count as i64,
                    reverted_staff_edit: assessment.reverted_staff_edit,
                    summary: &assessment.summary,
                },
            )
            .await
            .or_raise(|| {
                Error::new(
                    "failed to audit repeated reversion detection",
                    ErrorType::AuditLog,
                )
            })?;
        }

        Ok(Some(assessment))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn check_tag_change(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
        actor_user_id: i64,
        previous_tags: &[String],
        new_tags: &[String],
        ip_address: IpAddr,
    ) -> Result<Option<TagChurnAlertAssessment>> {
        let config = Self::get_config(ctx).await?;
        if !config.is_enabled_for_site(site_id) {
            return Ok(None);
        }
        let (current_added, current_removed) = diff_tags(previous_tags, new_tags);
        if current_added.is_empty() && current_removed.is_empty() {
            return Ok(None);
        }
        let actor_is_staff = Self::is_site_staff(ctx, site_id, actor_user_id).await?;
        if actor_is_staff {
            return Ok(None);
        }

        let cutoff = now() - Duration::minutes(config.window_minutes);
        let recent_revisions = PageRevision::find()
            .filter(page_revision::Column::PageId.eq(page_id))
            .filter(page_revision::Column::RevisionId.ne(revision_id))
            .filter(page_revision::Column::CreatedAt.gte(cutoff))
            .order_by_asc(page_revision::Column::RevisionNumber)
            .limit(25)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query recent revisions for tag churn monitor",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let mut history = Vec::new();
        for pair in recent_revisions.windows(2) {
            let prev_tags = &pair[0].tags;
            let curr_tags = &pair[1].tags;
            let (added, removed) = diff_tags(prev_tags, curr_tags);
            if !added.is_empty() || !removed.is_empty() {
                history.push(TagChangeSample {
                    actor_user_id: pair[1].user_id,
                    actor_is_staff: false,
                    added_tags: added,
                    removed_tags: removed,
                });
            }
        }

        let assessment = evaluate_tag_churn_pattern(
            actor_user_id,
            actor_is_staff,
            &current_added,
            &current_removed,
            &history,
            &config,
        );
        if assessment.should_alert {
            let review_item_id = Self::upsert_review_item(
                ctx,
                "tag_churn_alert",
                "tags",
                site_id,
                page_id,
                actor_user_id,
            )
            .await?;
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::RepeatedTagChangeDetected {
                    user_id: actor_user_id,
                    site_id,
                    page_id,
                    revision_id,
                    review_item_id,
                    tag_churn_count: assessment.tag_churn_count as i64,
                    reapplied_removed_tags: assessment.reapplied_removed_tags.clone(),
                },
            )
            .await
            .or_raise(|| {
                Error::new(
                    "failed to audit repeated tag change detection",
                    ErrorType::AuditLog,
                )
            })?;
        }

        Ok(Some(assessment))
    }

    pub async fn check_tag_change_for_revision(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_id: i64,
        revision_id: i64,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<Option<TagChurnAlertAssessment>> {
        let config = Self::get_config(ctx).await?;
        if !config.is_enabled_for_site(site_id) {
            return Ok(None);
        }
        let latest_two = PageRevision::find()
            .filter(page_revision::Column::PageId.eq(page_id))
            .order_by_desc(page_revision::Column::RevisionNumber)
            .limit(2)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load latest revisions for tag churn check",
                    ErrorType::DatabaseQuery,
                )
            })?;
        if latest_two.len() < 2 || latest_two[0].revision_id != revision_id {
            return Ok(None);
        }
        let new_tags = &latest_two[0].tags;
        let previous_tags = &latest_two[1].tags;
        Self::check_tag_change(
            ctx,
            site_id,
            page_id,
            revision_id,
            actor_user_id,
            previous_tags,
            new_tags,
            ip_address,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_validation_rejects_invalid_values() {
        let mut cfg = RevertMonitorConfig::default();
        assert!(cfg.validate().is_ok());
        cfg.window_minutes = 0;
        assert!(cfg.validate().is_err());
        cfg.window_minutes = 60;
        cfg.min_revert_count = 0;
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn reverting_staff_edit_triggers_alert_immediately_with_default_weight() {
        let cfg = RevertMonitorConfig::default();
        let samples = vec![ReversionSample {
            actor_user_id: 10,
            is_revert_action: true,
            reverted_staff_edit: true,
            restores_earlier_content: false,
        }];
        let result = evaluate_reversion_pattern(10, false, &samples, &cfg);
        assert!(result.should_alert);
        assert!(result.reverted_staff_edit);
        assert_eq!(result.effective_revert_score, 2);
    }

    #[test]
    fn repeated_non_staff_reversions_trigger_at_threshold() {
        let cfg = RevertMonitorConfig::default();
        let one = vec![ReversionSample {
            actor_user_id: 10,
            is_revert_action: true,
            reverted_staff_edit: false,
            restores_earlier_content: false,
        }];
        assert!(!evaluate_reversion_pattern(10, false, &one, &cfg).should_alert);

        let two = vec![
            ReversionSample {
                actor_user_id: 10,
                is_revert_action: true,
                reverted_staff_edit: false,
                restores_earlier_content: false,
            },
            ReversionSample {
                actor_user_id: 10,
                is_revert_action: true,
                reverted_staff_edit: false,
                restores_earlier_content: false,
            },
        ];
        let result = evaluate_reversion_pattern(10, false, &two, &cfg);
        assert!(result.should_alert);
        assert_eq!(result.revert_count, 2);
    }

    #[test]
    fn staff_actor_is_exempt_from_revert_and_tag_alerts() {
        let cfg = RevertMonitorConfig::default();
        let samples = vec![ReversionSample {
            actor_user_id: 5,
            is_revert_action: true,
            reverted_staff_edit: true,
            restores_earlier_content: false,
        }];
        assert!(!evaluate_reversion_pattern(5, true, &samples, &cfg).should_alert);

        let history = vec![TagChangeSample {
            actor_user_id: 9,
            actor_is_staff: true,
            added_tags: vec![],
            removed_tags: vec![str!("invalid-tag")],
        }];
        assert!(
            !evaluate_tag_churn_pattern(
                5,
                true,
                &[str!("invalid-tag")],
                &[],
                &history,
                &cfg
            )
            .should_alert
        );
    }

    #[test]
    fn reapplying_removed_tag_triggers_tag_churn_alert() {
        let cfg = RevertMonitorConfig::default();
        let history = vec![TagChangeSample {
            actor_user_id: 99,
            actor_is_staff: true,
            added_tags: vec![],
            removed_tags: vec![str!("in-rewrite"), str!("invalid-tag")],
        }];
        let assessment = evaluate_tag_churn_pattern(
            10,
            false,
            &[str!("invalid-tag"), str!("scp")],
            &[],
            &history,
            &cfg,
        );
        assert!(assessment.should_alert);
        assert_eq!(assessment.reapplied_removed_tags, vec![str!("invalid-tag")]);
    }

    #[test]
    fn repeated_tag_edits_by_same_user_trigger_at_threshold() {
        let cfg = RevertMonitorConfig::default();
        let history = vec![
            TagChangeSample {
                actor_user_id: 10,
                actor_is_staff: false,
                added_tags: vec![str!("a")],
                removed_tags: vec![],
            },
            TagChangeSample {
                actor_user_id: 10,
                actor_is_staff: false,
                added_tags: vec![str!("b")],
                removed_tags: vec![],
            },
        ];
        let assessment =
            evaluate_tag_churn_pattern(10, false, &[str!("c")], &[], &history, &cfg);
        assert!(assessment.should_alert);
        assert_eq!(assessment.tag_churn_count, 3);
        assert!(assessment.reapplied_removed_tags.is_empty());
    }
}
