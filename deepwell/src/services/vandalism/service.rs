use super::actions::VandalismActionService;
use super::config::VandalismConfigService;
use super::structs::{ScorePageEdit, VandalismScoreView};
use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::forum_post;
use crate::models::page_revision::{self as page_revision_model};
use crate::models::relation::{self as relation_model};
use crate::models::role::{self as role_model};
use crate::models::user::{self as user_model};
use crate::models::user_role::{self as user_role_model};
use crate::models::vandalism_score;
use crate::services::ServiceContext;
use crate::services::moderation_review::ModerationReviewService;
use crate::services::page_revision::PageRevisionService;
use crate::services::relation::relation_type_condition;
use crate::types::{RelationObjectType, RelationType};
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
    Set,
};
use serde_json::{Value as JsonValue, json};
use std::collections::HashSet;
use time::Duration;

const RECENT_WINDOW: Duration = Duration::hours(24);
const RISKY_COMPONENT_MARKERS: &[&str] =
    &["[[redirect", "[[css", "[[module css", "<style", "[[iframe"];

#[derive(Debug)]
pub struct VandalismScoringService;

impl VandalismScoringService {
    pub async fn score_and_flag(
        ctx: &ServiceContext<'_>,
        input: ScorePageEdit<'_>,
    ) -> Result<Option<VandalismScoreView>> {
        if !VandalismConfigService::scoring_enabled(ctx, input.site_id).await? {
            return Ok(None);
        }

        let config = VandalismConfigService::get(ctx).await?;
        let factors = Self::collect_factors(ctx, &input).await?;
        let score = Self::compute_score(&config.weights, &factors);
        let non_flag_risks = [
            factors["account_age_risk"].as_f64().unwrap_or(0.0),
            factors["membership_age_risk"].as_f64().unwrap_or(0.0),
            factors["contribution_risk"].as_f64().unwrap_or(0.0),
            factors["recent_edit_risk"].as_f64().unwrap_or(0.0),
            factors["recent_forum_risk"].as_f64().unwrap_or(0.0),
            factors["replacement_risk"].as_f64().unwrap_or(0.0),
            factors["risky_component_risk"].as_f64().unwrap_or(0.0),
        ]
        .into_iter()
        .filter(|value| *value > 0.0)
        .count();
        let flagged = score >= config.flag_threshold
            && (non_flag_risks > 0 || input.tiered_flag_count > 1);

        let config_snapshot = serde_json::to_value(&config).or_raise(|| {
            Error::new(
                "failed to serialize vandalism scoring configuration snapshot",
                ErrorType::Vandalism,
            )
        })?;
        let inputs = json!({
            "event_type": input.event_type,
            "wikitext_length": input.wikitext.chars().count(),
            "previous_wikitext_length": input.previous_wikitext.map(str::chars).map(|c| c.count()),
            "tiered_flag_count": input.tiered_flag_count,
        });

        let model = vandalism_score::ActiveModel {
            site_id: Set(input.site_id),
            page_id: Set(input.page_id),
            revision_id: Set(input.revision_id),
            actor_user_id: Set(Some(input.actor_user_id)),
            event_type: Set(input.event_type.to_owned()),
            score: Set(score),
            threshold: Set(config.flag_threshold),
            flagged: Set(flagged),
            model_version: Set(config.model_version.clone()),
            heuristic_version: Set(config.heuristic_version.clone()),
            config_snapshot: Set(config_snapshot.clone()),
            factors: Set(factors.clone()),
            inputs: Set(inputs.clone()),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new("failed to record vandalism score", ErrorType::Vandalism)
        })?;

        if flagged {
            let review_item_id = ModerationReviewService::commit_vandalism_score(
                ctx,
                &model,
                input.ip_address,
            )
            .await?;
            VandalismActionService::execute_for_flagged_score(
                ctx,
                &model,
                review_item_id,
                input.ip_address,
            )
            .await?;
        }

        Ok(Some(VandalismScoreView {
            score_id: model.score_id,
            created_at: model.created_at,
            site_id: model.site_id,
            page_id: model.page_id,
            revision_id: model.revision_id,
            actor_user_id: model.actor_user_id,
            event_type: model.event_type,
            score: model.score,
            threshold: model.threshold,
            flagged: model.flagged,
            model_version: model.model_version,
            heuristic_version: model.heuristic_version,
            config_snapshot,
            factors,
            inputs,
        }))
    }

    async fn collect_factors(
        ctx: &ServiceContext<'_>,
        input: &ScorePageEdit<'_>,
    ) -> Result<JsonValue> {
        let txn = ctx.transaction();
        let now_value = now();
        let cutoff = now_value - RECENT_WINDOW;

        let account_age_days = match user_model::Entity::find_by_id(input.actor_user_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load scoring actor", ErrorType::Vandalism)
            })? {
            Some(user) => (now_value - user.created_at).as_seconds_f64() / 86_400.0,
            None => 365.0,
        };
        let account_age_risk = descending_ramp(account_age_days, 1.0, 365.0);

        let membership_age_days = relation_model::Entity::find()
            .filter(relation_type_condition(RelationType::SiteMember))
            .filter(relation_model::Column::DestType.eq(RelationObjectType::Site))
            .filter(relation_model::Column::DestId.eq(input.site_id))
            .filter(relation_model::Column::FromType.eq(RelationObjectType::User))
            .filter(relation_model::Column::FromId.eq(input.actor_user_id))
            .filter(relation_model::Column::DeletedAt.is_null())
            .order_by_asc(relation_model::Column::CreatedAt)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to load scoring membership", ErrorType::Vandalism)
            })?
            .map(|relation| (now_value - relation.created_at).as_seconds_f64() / 86_400.0)
            .unwrap_or(0.0);
        let membership_age_risk = descending_ramp(membership_age_days, 1.0, 180.0);

        let contribution_count = page_revision_model::Entity::find()
            .filter(page_revision_model::Column::UserId.eq(input.actor_user_id))
            .count(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to count scoring contributions",
                    ErrorType::Vandalism,
                )
            })?;
        let contribution_risk = descending_ramp(contribution_count as f64, 0.0, 50.0);

        let recent_edit_count = page_revision_model::Entity::find()
            .filter(page_revision_model::Column::UserId.eq(input.actor_user_id))
            .filter(page_revision_model::Column::CreatedAt.gte(cutoff))
            .count(txn)
            .await
            .or_raise(|| {
                Error::new("failed to count recent edits", ErrorType::Vandalism)
            })?;
        let recent_edit_risk = ascending_ramp(recent_edit_count as f64, 20.0);

        let recent_forum_count = forum_post::Entity::find()
            .filter(forum_post::Column::UserId.eq(input.actor_user_id))
            .filter(forum_post::Column::CreatedAt.gte(cutoff))
            .count(txn)
            .await
            .or_raise(|| {
                Error::new("failed to count recent forum posts", ErrorType::Vandalism)
            })?;
        let recent_forum_risk = ascending_ramp(recent_forum_count as f64, 20.0);

        let staff_role_ids: Vec<i64> = role_model::Entity::find()
            .filter(role_model::Column::SiteId.eq(input.site_id))
            .filter(role_model::Column::Name.eq("staff"))
            .filter(role_model::Column::DeletedAt.is_null())
            .all(txn)
            .await
            .or_raise(|| Error::new("failed to load staff role", ErrorType::Vandalism))?
            .into_iter()
            .map(|role| role.role_id)
            .collect();
        let staff_status = input.actor_user_id == ADMIN_USER_ID
            || (!staff_role_ids.is_empty()
                && user_role_model::Entity::find()
                    .filter(user_role_model::Column::UserId.eq(input.actor_user_id))
                    .filter(user_role_model::Column::SiteId.eq(input.site_id))
                    .filter(user_role_model::Column::RoleId.is_in(staff_role_ids))
                    .filter(user_role_model::Column::DeletedAt.is_null())
                    .count(txn)
                    .await
                    .or_raise(|| {
                        Error::new("failed to check staff status", ErrorType::Vandalism)
                    })?
                    > 0);

        let page_owner = input.event_type == "edit"
            && PageRevisionService::get_earliest_optional(
                ctx,
                input.site_id,
                input.page_id,
            )
            .await
            .or_raise(|| {
                Error::new("failed to load page ownership", ErrorType::Vandalism)
            })?
            .is_some_and(|revision| revision.user_id == input.actor_user_id);

        let replacement_ratio =
            replacement_ratio(input.previous_wikitext, input.wikitext);
        let risky_component = RISKY_COMPONENT_MARKERS
            .iter()
            .any(|marker| input.wikitext.to_lowercase().contains(marker));

        Ok(json!({
            "account_age_days": account_age_days,
            "account_age_risk": account_age_risk,
            "membership_age_days": membership_age_days,
            "membership_age_risk": membership_age_risk,
            "contribution_count": contribution_count,
            "contribution_risk": contribution_risk,
            "recent_edit_count": recent_edit_count,
            "recent_edit_risk": recent_edit_risk,
            "recent_forum_count": recent_forum_count,
            "recent_forum_risk": recent_forum_risk,
            "staff_status": staff_status,
            "staff_risk": if staff_status { 1.0 } else { 0.0 },
            "replacement_ratio": replacement_ratio,
            "replacement_risk": replacement_ratio,
            "page_owner": page_owner,
            "owner_risk": if page_owner { 1.0 } else { 0.0 },
            "risky_component": risky_component,
            "risky_component_risk": if risky_component { 1.0 } else { 0.0 },
            "tiered_flag_count": input.tiered_flag_count,
            "tiered_flag_risk": ascending_ramp(input.tiered_flag_count as f64, 3.0),
        }))
    }

    fn compute_score(
        weights: &super::config::VandalismWeights,
        factors: &JsonValue,
    ) -> f64 {
        let weight = |name: &str, key: &str| -> f64 {
            let w = match name {
                "account_age" => weights.account_age,
                "membership_age" => weights.membership_age,
                "contribution_count" => weights.contribution_count,
                "recent_edit_velocity" => weights.recent_edit_velocity,
                "recent_forum_velocity" => weights.recent_forum_velocity,
                "staff_status" => weights.staff_status,
                "replacement_ratio" => weights.replacement_ratio,
                "page_owner" => weights.page_owner,
                "risky_component" => weights.risky_component,
                "tiered_word_flag" => weights.tiered_word_flag,
                _ => 0.0,
            };
            w * factors[key].as_f64().unwrap_or(0.0)
        };

        let raw = weight("account_age", "account_age_risk")
            + weight("membership_age", "membership_age_risk")
            + weight("contribution_count", "contribution_risk")
            + weight("recent_edit_velocity", "recent_edit_risk")
            + weight("recent_forum_velocity", "recent_forum_risk")
            + weight("staff_status", "staff_risk")
            + weight("replacement_ratio", "replacement_risk")
            + weight("page_owner", "owner_risk")
            + weight("risky_component", "risky_component_risk")
            + weight("tiered_word_flag", "tiered_flag_risk");

        raw.clamp(0.0, 1.0)
    }
}

fn descending_ramp(value: f64, low: f64, high: f64) -> f64 {
    if value <= low {
        return 1.0;
    }
    if value >= high {
        return 0.0;
    }
    1.0 - (value - low) / (high - low)
}

fn ascending_ramp(value: f64, ceiling: f64) -> f64 {
    if ceiling <= 0.0 {
        return 0.0;
    }
    (value / ceiling).clamp(0.0, 1.0)
}

fn replacement_ratio(previous: Option<&str>, current: &str) -> f64 {
    let Some(previous) = previous else {
        return 1.0;
    };
    let before: HashSet<&str> = previous
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let after: HashSet<&str> = current
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if before.is_empty() && after.is_empty() {
        return 0.0;
    }
    let shared = before.intersection(&after).count();
    let total = before.union(&after).count();
    if total == 0 {
        0.0
    } else {
        1.0 - (shared as f64 / total as f64)
    }
}
