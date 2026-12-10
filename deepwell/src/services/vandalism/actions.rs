use super::config::{VandalismConfig, VandalismConfigService};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::moderation_review_item::{
    ActiveModel as ReviewItemActiveModel, Entity as ModerationReviewItem,
};
use crate::models::vandalism_action::{
    self, ActiveModel as ActionActiveModel, Entity as VandalismAction,
    Model as ActionModel,
};
use crate::models::vandalism_score::{
    self, Entity as VandalismScore, Model as ScoreModel,
};
use crate::models::vandalism_user_restriction::{
    self, ActiveModel as RestrictionActiveModel, Entity as VandalismUserRestriction,
    Model as RestrictionModel,
};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::utils::now;
use sea_orm::prelude::TimeDateTimeWithTimeZone;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set,
};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::net::IpAddr;
use time::Duration;

const PRIOR_FLAG_LOOKBACK_DAYS: i64 = 30;
const MAX_PRIOR_FLAG_ESCALATION: f64 = 0.25;
const DEFAULT_QUEUE_LIMIT: u64 = 50;
const MAX_QUEUE_LIMIT: u64 = 200;

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VandalismActionKind {
    AutoRevert,
    SendNoticePm,
    ApplyRateLimit,
    BlockContributions,
    FreezeUser,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct VandalismActionPlan {
    pub effective_score: f64,
    pub prior_flag_count: u64,
    pub actions: Vec<VandalismActionKind>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VandalismReviewDecision {
    Approve,
    Undo,
}

impl VandalismReviewDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "approved",
            Self::Undo => "undone",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct VandalismActionView {
    pub action_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    pub score_id: i64,
    pub review_item_id: i64,
    pub site_id: i64,
    pub page_id: i64,
    pub target_user_id: i64,
    pub reverted_revision_id: Option<i64>,
    pub revert_revision_id: Option<i64>,
    pub effective_score: f64,
    pub prior_flag_count: i64,
    pub actions_taken: JsonValue,
    pub status: String,
    pub reviewed_by: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub reviewed_at: Option<TimeDateTimeWithTimeZone>,
    pub review_note: Option<String>,
}

impl From<ActionModel> for VandalismActionView {
    fn from(model: ActionModel) -> Self {
        Self {
            action_id: model.action_id,
            created_at: model.created_at,
            score_id: model.score_id,
            review_item_id: model.review_item_id,
            site_id: model.site_id,
            page_id: model.page_id,
            target_user_id: model.target_user_id,
            reverted_revision_id: model.reverted_revision_id,
            revert_revision_id: model.revert_revision_id,
            effective_score: model.effective_score,
            prior_flag_count: model.prior_flag_count,
            actions_taken: model.actions_taken,
            status: model.status,
            reviewed_by: model.reviewed_by,
            reviewed_at: model.reviewed_at,
            review_note: model.review_note,
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct VandalismUserRestrictionView {
    pub restriction_id: i64,
    pub user_id: i64,
    pub site_id: Option<i64>,
    pub vandalism_action_id: Option<i64>,
    pub rate_limit_multiplier: f64,
    #[serde(with = "time::serde::rfc3339::option")]
    pub posting_blocked_until: Option<TimeDateTimeWithTimeZone>,
    pub frozen: bool,
}

impl From<RestrictionModel> for VandalismUserRestrictionView {
    fn from(model: RestrictionModel) -> Self {
        Self {
            restriction_id: model.restriction_id,
            user_id: model.user_id,
            site_id: model.site_id,
            vandalism_action_id: model.vandalism_action_id,
            rate_limit_multiplier: model.rate_limit_multiplier,
            posting_blocked_until: model.posting_blocked_until,
            frozen: model.frozen,
        }
    }
}

pub fn determine_vandalism_actions(
    score: f64,
    prior_flag_count: u64,
    is_edit: bool,
    config: &VandalismConfig,
) -> VandalismActionPlan {
    let escalation = (prior_flag_count as f64 * config.prior_flag_escalation_step)
        .clamp(0.0, MAX_PRIOR_FLAG_ESCALATION);
    let effective_score = (score + escalation).clamp(0.0, 1.0);

    if !config.enabled || !config.automatic_action_enabled {
        return VandalismActionPlan {
            effective_score,
            prior_flag_count,
            actions: Vec::new(),
        };
    }

    let mut actions = Vec::new();
    if is_edit && effective_score >= config.auto_revert_threshold {
        actions.push(VandalismActionKind::AutoRevert);
    }
    if effective_score >= config.rate_limit_threshold {
        actions.push(VandalismActionKind::ApplyRateLimit);
    }
    if effective_score >= config.block_posting_threshold {
        actions.push(VandalismActionKind::BlockContributions);
    }
    if effective_score >= config.freeze_user_threshold {
        actions.push(VandalismActionKind::FreezeUser);
    }
    if !actions.is_empty() && config.send_notice_pm {
        actions.push(VandalismActionKind::SendNoticePm);
    }

    VandalismActionPlan {
        effective_score,
        prior_flag_count,
        actions,
    }
}

#[derive(Debug)]
pub struct VandalismActionService;

impl VandalismActionService {
    pub async fn execute_for_flagged_score(
        ctx: &ServiceContext<'_>,
        score: &ScoreModel,
        review_item_id: i64,
        ip_address: IpAddr,
    ) -> Result<Option<VandalismActionView>> {
        let config = VandalismConfigService::get(ctx).await?;
        if !config.enabled
            || config.disabled_site_ids.contains(&score.site_id)
            || !config.automatic_action_enabled
        {
            return Ok(None);
        }
        let Some(target_user_id) = score.actor_user_id else {
            return Ok(None);
        };

        let txn = ctx.transaction();
        let cutoff = now() - Duration::days(PRIOR_FLAG_LOOKBACK_DAYS);
        let prior_flag_count = VandalismScore::find()
            .filter(vandalism_score::Column::ActorUserId.eq(target_user_id))
            .filter(vandalism_score::Column::Flagged.eq(true))
            .filter(vandalism_score::Column::ScoreId.ne(score.score_id))
            .filter(vandalism_score::Column::CreatedAt.gte(cutoff))
            .count(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to count prior vandalism flags",
                    ErrorType::Vandalism,
                )
            })?;

        let plan = determine_vandalism_actions(
            score.score,
            prior_flag_count,
            score.event_type == "edit",
            &config,
        );
        if plan.actions.is_empty() {
            return Ok(None);
        }

        let actions_json = serde_json::to_value(&plan.actions).or_raise(|| {
            Error::new(
                "failed to serialize vandalism actions",
                ErrorType::Vandalism,
            )
        })?;
        let reverted_revision_id = plan
            .actions
            .contains(&VandalismActionKind::AutoRevert)
            .then_some(score.revision_id);

        let action_model = ActionActiveModel {
            score_id: Set(score.score_id),
            review_item_id: Set(review_item_id),
            site_id: Set(score.site_id),
            page_id: Set(score.page_id),
            target_user_id: Set(target_user_id),
            reverted_revision_id: Set(reverted_revision_id),
            revert_revision_id: Set(None),
            effective_score: Set(plan.effective_score),
            prior_flag_count: Set(prior_flag_count as i64),
            actions_taken: Set(actions_json),
            status: Set(str!("pending_review")),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(|| {
            Error::new(
                "failed to record vandalism auto action",
                ErrorType::Vandalism,
            )
        })?;

        let apply_rate_limit =
            plan.actions.contains(&VandalismActionKind::ApplyRateLimit);
        let block_posting = plan
            .actions
            .contains(&VandalismActionKind::BlockContributions);
        let freeze_user = plan.actions.contains(&VandalismActionKind::FreezeUser);

        if apply_rate_limit || block_posting || freeze_user {
            let posting_blocked_until = block_posting
                .then(|| now() + Duration::hours(config.posting_block_hours.max(1)));
            let multiplier = if apply_rate_limit {
                config.rate_limit_multiplier.max(1.0)
            } else {
                1.0
            };
            RestrictionActiveModel {
                user_id: Set(target_user_id),
                site_id: Set(Some(score.site_id)),
                vandalism_action_id: Set(Some(action_model.action_id)),
                rate_limit_multiplier: Set(multiplier),
                posting_blocked_until: Set(posting_blocked_until),
                frozen: Set(freeze_user),
                ..Default::default()
            }
            .insert(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to apply vandalism user restriction",
                    ErrorType::Vandalism,
                )
            })?;
        }

        let actions_summary = plan
            .actions
            .iter()
            .map(|kind| format!("{kind:?}"))
            .collect::<Vec<_>>()
            .join(",");
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::VandalismAutoAction {
                user_id: target_user_id,
                site_id: score.site_id,
                page_id: score.page_id,
                action_id: action_model.action_id,
                review_item_id,
                effective_score: plan.effective_score,
                actions_summary: &actions_summary,
            },
        )
        .await
        .or_raise(|| {
            Error::new("failed to audit vandalism auto action", ErrorType::AuditLog)
        })?;

        Ok(Some(action_model.into()))
    }

    pub async fn list_queue(
        ctx: &ServiceContext<'_>,
        site_id: Option<i64>,
        status: Option<String>,
        limit: Option<u64>,
    ) -> Result<Vec<VandalismActionView>> {
        let mut cond = Condition::all();
        if let Some(site_id) = site_id {
            cond = cond.add(vandalism_action::Column::SiteId.eq(site_id));
        }
        if let Some(status) = status {
            cond = cond.add(vandalism_action::Column::Status.eq(status));
        }
        let limit = limit
            .unwrap_or(DEFAULT_QUEUE_LIMIT)
            .clamp(1, MAX_QUEUE_LIMIT);
        let rows = VandalismAction::find()
            .filter(cond)
            .order_by_desc(vandalism_action::Column::ActionId)
            .limit(limit)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list vandalism action queue",
                    ErrorType::Vandalism,
                )
            })?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn review_action(
        ctx: &ServiceContext<'_>,
        action_id: i64,
        decision: VandalismReviewDecision,
        actor_user_id: i64,
        note: Option<String>,
        ip_address: IpAddr,
    ) -> Result<VandalismActionView> {
        let txn = ctx.transaction();
        let existing = VandalismAction::find_by_id(action_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load vandalism action", ErrorType::Vandalism)
            })?
            .ok_or_else(|| {
                Error::new("vandalism action not found", ErrorType::BadRequest)
            })?;

        let ts = now();
        let updated = ActionActiveModel {
            action_id: Set(existing.action_id),
            updated_at: Set(ts),
            status: Set(str!(decision.as_str())),
            reviewed_by: Set(Some(actor_user_id)),
            reviewed_at: Set(Some(ts)),
            review_note: Set(note.clone()),
            ..Default::default()
        }
        .update(txn)
        .await
        .or_raise(|| {
            Error::new(
                "failed to update vandalism action review",
                ErrorType::Vandalism,
            )
        })?;

        if decision == VandalismReviewDecision::Undo {
            let restrictions = VandalismUserRestriction::find()
                .filter(
                    vandalism_user_restriction::Column::VandalismActionId.eq(action_id),
                )
                .filter(vandalism_user_restriction::Column::LiftedAt.is_null())
                .all(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to load restrictions for vandalism action undo",
                        ErrorType::Vandalism,
                    )
                })?;
            for restriction in restrictions {
                RestrictionActiveModel {
                    restriction_id: Set(restriction.restriction_id),
                    updated_at: Set(ts),
                    lifted_at: Set(Some(ts)),
                    lifted_by: Set(Some(actor_user_id)),
                    lift_reason: Set(note
                        .clone()
                        .or_else(|| Some(str!("vandalism_action_undone")))),
                    ..Default::default()
                }
                .update(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to lift vandalism restriction on undo",
                        ErrorType::Vandalism,
                    )
                })?;
            }
        }

        let resolution_outcome = match decision {
            VandalismReviewDecision::Approve => "action_taken",
            VandalismReviewDecision::Undo => "no_action",
        };
        if let Some(review_item) =
            ModerationReviewItem::find_by_id(existing.review_item_id)
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to load linked moderation review item",
                        ErrorType::ModerationReview,
                    )
                })?
            && review_item.status == "open"
        {
            ReviewItemActiveModel {
                review_item_id: Set(review_item.review_item_id),
                status: Set(str!("resolved")),
                resolved_at: Set(Some(ts)),
                updated_at: Set(ts),
                resolution_outcome: Set(Some(str!(resolution_outcome))),
                resolved_by: Set(Some(actor_user_id)),
                resolution_note: Set(note.clone()),
                ..Default::default()
            }
            .update(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to resolve linked moderation review item",
                    ErrorType::ModerationReview,
                )
            })?;
        }

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::VandalismActionReview {
                actor_user_id,
                site_id: existing.site_id,
                page_id: existing.page_id,
                action_id: existing.action_id,
                review_item_id: existing.review_item_id,
                decision: decision.as_str(),
                note: note.as_deref(),
            },
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to audit vandalism action review",
                ErrorType::AuditLog,
            )
        })?;

        Ok(updated.into())
    }

    pub async fn get_active_user_restriction(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<Option<VandalismUserRestrictionView>> {
        let model = VandalismUserRestriction::find()
            .filter(vandalism_user_restriction::Column::UserId.eq(user_id))
            .filter(vandalism_user_restriction::Column::LiftedAt.is_null())
            .order_by_desc(vandalism_user_restriction::Column::RestrictionId)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load active vandalism user restriction",
                    ErrorType::Vandalism,
                )
            })?;
        Ok(model.map(Into::into))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_actions_disabled_returns_empty_plan() {
        let cfg = VandalismConfig::default();
        let plan = determine_vandalism_actions(0.99, 5, true, &cfg);
        assert!(plan.actions.is_empty());
    }

    #[test]
    fn graduated_actions_escalate_across_thresholds_and_prior_flags() {
        let cfg = VandalismConfig {
            automatic_action_enabled: true,
            ..Default::default()
        };

        let low = determine_vandalism_actions(0.65, 0, true, &cfg);
        assert!(low.actions.is_empty());

        let auto_revert = determine_vandalism_actions(0.76, 0, true, &cfg);
        assert_eq!(
            auto_revert.actions,
            vec![
                VandalismActionKind::AutoRevert,
                VandalismActionKind::SendNoticePm,
            ]
        );

        let escalated = determine_vandalism_actions(0.76, 2, true, &cfg);
        assert!((escalated.effective_score - 0.86).abs() < 1e-6);
        assert!(escalated.actions.contains(&VandalismActionKind::AutoRevert));
        assert!(
            escalated
                .actions
                .contains(&VandalismActionKind::ApplyRateLimit)
        );
        assert!(
            escalated
                .actions
                .contains(&VandalismActionKind::BlockContributions)
        );
        assert!(!escalated.actions.contains(&VandalismActionKind::FreezeUser));

        let frozen = determine_vandalism_actions(0.95, 0, true, &cfg);
        assert!(frozen.actions.contains(&VandalismActionKind::FreezeUser));
        assert!(frozen.actions.contains(&VandalismActionKind::SendNoticePm));
    }

    #[test]
    fn page_creation_skips_auto_revert_but_applies_user_restrictions() {
        let cfg = VandalismConfig {
            automatic_action_enabled: true,
            ..Default::default()
        };
        let plan = determine_vandalism_actions(0.93, 0, false, &cfg);
        assert!(!plan.actions.contains(&VandalismActionKind::AutoRevert));
        assert!(plan.actions.contains(&VandalismActionKind::ApplyRateLimit));
        assert!(
            plan.actions
                .contains(&VandalismActionKind::BlockContributions)
        );
        assert!(plan.actions.contains(&VandalismActionKind::FreezeUser));
    }
}
