/*
 * services/membership/service/applications.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::super::structs::{
    ApplicationPreviousAttemptView, ApplicationPreviousUsernameView,
    ApplicationRevocationView, ApplicationSiteBanView, MembershipApplicationData,
    MembershipApplicationOutcome, MembershipApplicationReviewDecision,
    MembershipApplicationStatus, MembershipApplicationUserHistory,
    MembershipApplicationView, ReviewMembershipApplication, SubmitMembershipApplication,
};
use super::MembershipService;
use crate::constants::{SYSTEM_IP_ADDRESS, SYSTEM_USER_ID};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::audit_log::{self, Entity as AuditLog, Model as AuditLogModel};
use crate::models::relation::{self, Entity as Relation, Model as RelationModel};
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::relation::{
    CreateSiteBan, CreateSiteMember, GetSiteBan, GetSiteMember, RelationDirection,
    RelationObject, RelationReference, SiteBanData, SiteMemberAccepted, SiteMemberData,
    SiteMemberRemovalKind, SiteMemberStoredMetadata, relation_type_condition,
};
use crate::services::render::MembershipActionKind;
use crate::services::{RelationService, ServiceContext, UserService};
use crate::types::{Reference, RelationObjectType, RelationType};
use crate::utils::now;
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder};
use std::collections::HashMap;
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Debug, Default)]
struct ApplicationHistoryRows {
    applications: Vec<RelationModel>,
    memberships: Vec<RelationModel>,
    bans: Vec<RelationModel>,
    renames: Vec<AuditLogModel>,
}

impl ApplicationHistoryRows {
    fn view(
        &self,
        user_id: i64,
        exclude_application_relation_id: Option<i64>,
        reference_time: OffsetDateTime,
    ) -> MembershipApplicationUserHistory {
        MembershipApplicationUserHistory {
            previous_applications: MembershipService::extract_previous_applications(
                &self.applications,
                exclude_application_relation_id,
            ),
            previous_revocations: MembershipService::extract_previous_revocations(
                &self.memberships,
                user_id,
            ),
            previous_site_bans: MembershipService::extract_previous_site_bans(
                &self.bans,
                reference_time,
            ),
            previous_usernames: MembershipService::extract_previous_usernames(
                &self.renames,
            ),
        }
    }
}

impl MembershipService {
    async fn current_application_data(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<Option<MembershipApplicationData>> {
        let Some(relation) = RelationService::get_optional(
            ctx,
            RelationReference::Relationship {
                relation_type: RelationType::SiteApplication,
                dest: RelationObject::Site(site_id),
                from: RelationObject::User(user_id),
            },
        )
        .await?
        else {
            return Ok(None);
        };
        let data =
            serde_json::from_value::<MembershipApplicationData>(relation.metadata).ok();
        Ok(data)
    }

    async fn log_application_submission_events(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        actor_user_id: i64,
        ip_address: IpAddr,
        prior_ban_count: u64,
        outcome: &'static str,
    ) -> Result<()> {
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::SiteApplicationSubmit {
                site_id,
                user_id: actor_user_id,
                outcome,
            },
        )
        .await?;
        if prior_ban_count > 0 {
            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::SiteApplicationPreviouslyBanned {
                    site_id,
                    user_id: actor_user_id,
                    prior_ban_count,
                    outcome,
                },
            )
            .await?;
        }
        Ok(())
    }

    pub async fn submit_application(
        ctx: &ServiceContext<'_>,
        input: SubmitMembershipApplication,
    ) -> Result<MembershipApplicationOutcome> {
        let (site, actor_user_id) = Self::authorize_renderer_action(
            ctx,
            input.page_id,
            input.last_revision_id,
            MembershipActionKind::Application,
            input.action_index,
            &input.action_fingerprint,
        )
        .await?;
        let site_id = site.site_id;
        let ip_address = input.ip_address.unwrap_or(SYSTEM_IP_ADDRESS);
        if !site.membership_by_application {
            return Err(Self::denied().into());
        }
        if RelationService::site_member_exists(
            ctx,
            GetSiteMember {
                site_id,
                user_id: actor_user_id,
            },
        )
        .await?
        {
            return Ok(MembershipApplicationOutcome::AlreadyMember);
        }
        if !Self::has_acknowledged_required_read_page(
            site.membership_required_read_page.as_deref(),
            input.required_page_read,
        ) {
            return Ok(MembershipApplicationOutcome::RequiredPageNotRead);
        }
        if RelationService::active_site_ban_exists(
            ctx,
            GetSiteBan {
                site_id,
                user_id: actor_user_id,
            },
        )
        .await?
        {
            return Err(Self::denied().into());
        }
        let Some(comment) = Self::validate_application_comment(&input.comment)? else {
            return Ok(MembershipApplicationOutcome::NoText);
        };
        let submitted_at = now();
        if let Some(existing) =
            Self::current_application_data(ctx, site_id, actor_user_id).await?
        {
            match existing.status {
                MembershipApplicationStatus::Pending
                | MembershipApplicationStatus::Accepted => {
                    return Ok(MembershipApplicationOutcome::AlreadyApplied);
                }
                MembershipApplicationStatus::Declined => {
                    if Self::is_application_cooldown_active(
                        existing.status,
                        existing.reviewed_at,
                        site.membership_application_cooldown_days,
                        submitted_at,
                    ) {
                        return Ok(MembershipApplicationOutcome::CooldownActive);
                    }
                }
                MembershipApplicationStatus::Withdrawn => {}
            }
        }

        let prior_ban_count =
            RelationService::count_prior_site_bans(ctx, site_id, actor_user_id).await?;
        let previously_banned = prior_ban_count > 0;

        if let Some(minimum_age) = site.membership_minimum_age {
            let applicant = UserService::get(ctx, Reference::Id(actor_user_id)).await?;
            if let Some(birthday) = applicant.birthday()
                && let Some(banned_until) = Self::calculate_age_requirement_ban_until(
                    birthday,
                    minimum_age,
                    submitted_at.date(),
                )
            {
                let public_reason = format!(
                    "Automatic temporary ban: applicant does not meet the site minimum age requirement ({minimum_age})."
                );
                let private_reason = format!(
                    "Automatic age-requirement ban until {banned_until} (minimum_age={minimum_age})."
                );
                RelationService::create_site_ban(
                    ctx,
                    CreateSiteBan {
                        site_id,
                        user_id: actor_user_id,
                        created_by: SYSTEM_USER_ID,
                        metadata: SiteBanData {
                            banned_until: Some(banned_until),
                            public_reason: public_reason.clone(),
                            private_reason,
                            age_requirement_ban: true,
                        },
                    },
                    ip_address,
                )
                .await
                .or_raise(Self::denied)?;
                RelationService::create(
                    ctx,
                    RelationType::SiteApplication,
                    RelationObject::Site(site_id),
                    RelationObject::User(actor_user_id),
                    SYSTEM_USER_ID,
                    &MembershipApplicationData {
                        status: MembershipApplicationStatus::Declined,
                        comment: comment.to_owned(),
                        reply: Some(public_reason),
                        submitted_at: Some(submitted_at),
                        reviewed_at: Some(submitted_at),
                        reviewed_by: Some(SYSTEM_USER_ID),
                        previously_banned,
                        prior_ban_count,
                    },
                )
                .await
                .or_raise(Self::denied)?;
                Self::log_application_submission_events(
                    ctx,
                    site_id,
                    actor_user_id,
                    ip_address,
                    prior_ban_count,
                    "underage_temp_banned",
                )
                .await?;
                return Ok(MembershipApplicationOutcome::UnderageTempBanned);
            }
        }

        if let Some(decline_reply) = Self::evaluate_application_passcode(
            site.membership_application_passcode.as_deref(),
            site.membership_application_decline_message.as_deref(),
            comment,
        ) {
            RelationService::create(
                ctx,
                RelationType::SiteApplication,
                RelationObject::Site(site_id),
                RelationObject::User(actor_user_id),
                SYSTEM_USER_ID,
                &MembershipApplicationData {
                    status: MembershipApplicationStatus::Declined,
                    comment: comment.to_owned(),
                    reply: Some(decline_reply),
                    submitted_at: Some(submitted_at),
                    reviewed_at: Some(submitted_at),
                    reviewed_by: Some(SYSTEM_USER_ID),
                    previously_banned,
                    prior_ban_count,
                },
            )
            .await
            .or_raise(Self::denied)?;
            Self::log_application_submission_events(
                ctx,
                site_id,
                actor_user_id,
                ip_address,
                prior_ban_count,
                "declined",
            )
            .await?;
            return Ok(MembershipApplicationOutcome::Declined);
        }
        RelationService::create(
            ctx,
            RelationType::SiteApplication,
            RelationObject::Site(site_id),
            RelationObject::User(actor_user_id),
            actor_user_id,
            &MembershipApplicationData {
                status: MembershipApplicationStatus::Pending,
                comment: comment.to_owned(),
                reply: None,
                submitted_at: Some(submitted_at),
                reviewed_at: None,
                reviewed_by: None,
                previously_banned,
                prior_ban_count,
            },
        )
        .await
        .or_raise(Self::denied)?;
        Self::log_application_submission_events(
            ctx,
            site_id,
            actor_user_id,
            ip_address,
            prior_ban_count,
            "submitted",
        )
        .await?;
        Ok(MembershipApplicationOutcome::Submitted)
    }

    pub async fn withdraw_application(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<bool> {
        let Some(current) =
            Self::current_application_data(ctx, site_id, actor_user_id).await?
        else {
            return Ok(false);
        };
        if current.status != MembershipApplicationStatus::Pending {
            return Ok(false);
        }
        RelationService::create(
            ctx,
            RelationType::SiteApplication,
            RelationObject::Site(site_id),
            RelationObject::User(actor_user_id),
            actor_user_id,
            &MembershipApplicationData {
                status: MembershipApplicationStatus::Withdrawn,
                comment: current.comment,
                reply: current.reply,
                submitted_at: current.submitted_at,
                reviewed_at: Some(now()),
                reviewed_by: Some(actor_user_id),
                previously_banned: current.previously_banned,
                prior_ban_count: current.prior_ban_count,
            },
        )
        .await?;
        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::SiteApplicationWithdraw {
                site_id,
                user_id: actor_user_id,
            },
        )
        .await?;
        Ok(true)
    }

    pub async fn get_user_application(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
    ) -> Result<Option<MembershipApplicationView>> {
        let Some(data) = Self::current_application_data(ctx, site_id, user_id).await?
        else {
            return Ok(None);
        };
        let mut ids = std::collections::BTreeSet::new();
        ids.insert(user_id);
        let identities = UserService::get_public_identities(ctx, &ids).await?;
        let user_name = identities
            .get(&user_id)
            .map(|id| id.user_name.to_string())
            .unwrap_or_default();
        Ok(Some(MembershipApplicationView {
            user_id,
            user_name,
            status: data.status,
            comment: data.comment,
            reply: data.reply,
            submitted_at: data.submitted_at,
            reviewed_at: data.reviewed_at,
            reviewed_by: data.reviewed_by,
            previously_banned: data.previously_banned,
            prior_ban_count: data.prior_ban_count,
            history: MembershipApplicationUserHistory::default(),
        }))
    }

    pub async fn review_application(
        ctx: &ServiceContext<'_>,
        input: ReviewMembershipApplication,
        reviewer_user_id: i64,
    ) -> Result<MembershipApplicationStatus> {
        let reply = Self::validate_application_reply(&input.reply)?;
        let reference = RelationReference::Relationship {
            relation_type: RelationType::SiteApplication,
            dest: RelationObject::Site(input.site_id),
            from: RelationObject::User(input.user_id),
        };
        let relation = RelationService::get(ctx, reference).await.or_raise(|| {
            Error::new(
                "membership application does not exist",
                ErrorType::SiteMembership,
            )
        })?;
        let current: MembershipApplicationData =
            serde_json::from_value(relation.metadata).or_raise(|| {
                Error::new(
                    "membership application metadata is invalid",
                    ErrorType::SiteMembership,
                )
            })?;
        if current.status != MembershipApplicationStatus::Pending {
            return Err(Error::new(
                "membership application has already been reviewed",
                ErrorType::BadRequest,
            )
            .into());
        }
        let status = match input.decision {
            MembershipApplicationReviewDecision::Accept => {
                if !RelationService::site_member_exists(
                    ctx,
                    GetSiteMember {
                        site_id: input.site_id,
                        user_id: input.user_id,
                    },
                )
                .await?
                {
                    RelationService::create_site_member(
                        ctx,
                        CreateSiteMember {
                            site_id: input.site_id,
                            user_id: input.user_id,
                            metadata: SiteMemberData {
                                accepted: SiteMemberAccepted::Accepted(reviewer_user_id),
                            },
                            created_by: reviewer_user_id,
                        },
                        input.ip_address,
                    )
                    .await?;
                }
                MembershipApplicationStatus::Accepted
            }
            MembershipApplicationReviewDecision::Decline => {
                MembershipApplicationStatus::Declined
            }
        };
        RelationService::create(
            ctx,
            RelationType::SiteApplication,
            RelationObject::Site(input.site_id),
            RelationObject::User(input.user_id),
            reviewer_user_id,
            &MembershipApplicationData {
                status,
                comment: current.comment,
                reply: Some(reply.to_owned()),
                submitted_at: current.submitted_at,
                reviewed_at: Some(now()),
                reviewed_by: Some(reviewer_user_id),
                previously_banned: current.previously_banned,
                prior_ban_count: current.prior_ban_count,
            },
        )
        .await?;
        let decision_label = match input.decision {
            MembershipApplicationReviewDecision::Accept => "accept",
            MembershipApplicationReviewDecision::Decline => "decline",
        };
        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::SiteApplicationReview {
                site_id: input.site_id,
                user_id: input.user_id,
                reviewer_user_id,
                decision: decision_label,
            },
        )
        .await?;
        Ok(status)
    }

    pub async fn list_applications(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        status_filter: Option<MembershipApplicationStatus>,
    ) -> Result<Vec<MembershipApplicationView>> {
        let relations = RelationService::get_entries(
            ctx,
            RelationType::SiteApplication,
            RelationObject::Site(site_id),
            RelationDirection::Dest,
        )
        .await?;
        let mut listed = Vec::new();
        let mut applicant_ids = std::collections::BTreeSet::new();
        for relation in relations {
            let relation_id = relation.relation_id;
            let metadata: MembershipApplicationData =
                serde_json::from_value(relation.metadata).or_raise(|| {
                    Error::new(
                        "membership application metadata is invalid",
                        ErrorType::SiteMembership,
                    )
                })?;
            match status_filter {
                Some(filter) => {
                    if metadata.status != filter {
                        continue;
                    }
                }
                None => {
                    if matches!(
                        metadata.status,
                        MembershipApplicationStatus::Accepted
                            | MembershipApplicationStatus::Withdrawn
                    ) {
                        continue;
                    }
                }
            }
            applicant_ids.insert(relation.from_id);
            listed.push((relation_id, relation.from_id, metadata));
        }

        let identities = UserService::get_public_identities(ctx, &applicant_ids).await?;
        let applicant_ids = identities.keys().copied().collect::<Vec<_>>();
        let histories =
            Self::get_application_history_rows(ctx, site_id, &applicant_ids).await?;
        let reference_time = now();
        let mut applications = Vec::with_capacity(listed.len());
        for (current_relation_id, user_id, metadata) in listed {
            let Some(identity) = identities.get(&user_id) else {
                continue;
            };
            let history = histories
                .get(&user_id)
                .map(|rows| rows.view(user_id, Some(current_relation_id), reference_time))
                .unwrap_or_default();
            applications.push(MembershipApplicationView {
                user_id,
                user_name: identity.user_name.to_string(),
                status: metadata.status,
                comment: metadata.comment,
                reply: metadata.reply,
                submitted_at: metadata.submitted_at,
                reviewed_at: metadata.reviewed_at,
                reviewed_by: metadata.reviewed_by,
                previously_banned: metadata.previously_banned,
                prior_ban_count: metadata.prior_ban_count,
                history,
            });
        }
        Ok(applications)
    }

    pub async fn get_application_user_history(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_id: i64,
        exclude_application_relation_id: Option<i64>,
    ) -> Result<MembershipApplicationUserHistory> {
        let histories =
            Self::get_application_history_rows(ctx, site_id, &[user_id]).await?;
        Ok(histories
            .get(&user_id)
            .map(|rows| rows.view(user_id, exclude_application_relation_id, now()))
            .unwrap_or_default())
    }

    async fn get_application_history_rows(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        user_ids: &[i64],
    ) -> Result<HashMap<i64, ApplicationHistoryRows>> {
        let mut histories = HashMap::<i64, ApplicationHistoryRows>::new();
        if user_ids.is_empty() {
            return Ok(histories);
        }

        let relations = Relation::find()
            .filter(
                Condition::any()
                    .add(relation_type_condition(RelationType::SiteApplication))
                    .add(relation_type_condition(RelationType::SiteMember))
                    .add(relation_type_condition(RelationType::SiteBan)),
            )
            .filter(relation::Column::DestType.eq(RelationObjectType::Site))
            .filter(relation::Column::DestId.eq(site_id))
            .filter(relation::Column::FromType.eq(RelationObjectType::User))
            .filter(relation::Column::FromId.eq_any(user_ids.iter().copied()))
            .order_by_asc(relation::Column::CreatedAt)
            .order_by_asc(relation::Column::RelationId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load applicant history in site ID {site_id}"),
                    ErrorType::SiteMembership,
                )
            })?;
        for relation in relations {
            let history = histories.entry(relation.from_id).or_default();
            match relation.relation_type {
                RelationType::SiteApplication => history.applications.push(relation),
                RelationType::SiteMember => history.memberships.push(relation),
                _ => history.bans.push(relation),
            }
        }

        let renames = AuditLog::find()
            .filter(audit_log::Column::EventType.eq("user.update"))
            .filter(audit_log::Column::UserId.eq_any(user_ids.iter().copied()))
            .order_by_asc(audit_log::Column::CreatedAt)
            .order_by_asc(audit_log::Column::EventId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load applicant username history",
                    ErrorType::SiteMembership,
                )
            })?;
        for (user_id, rename) in renames
            .into_iter()
            .filter_map(|rename| rename.user_id.map(|user_id| (user_id, rename)))
        {
            histories.entry(user_id).or_default().renames.push(rename);
        }
        Ok(histories)
    }

    pub(crate) fn extract_previous_applications(
        relations: &[crate::models::relation::Model],
        exclude_relation_id: Option<i64>,
    ) -> Vec<ApplicationPreviousAttemptView> {
        let mut attempts = Vec::new();
        for relation in relations {
            if exclude_relation_id == Some(relation.relation_id) {
                continue;
            }
            let Ok(metadata) = serde_json::from_value::<MembershipApplicationData>(
                relation.metadata.clone(),
            ) else {
                continue;
            };
            attempts.push(ApplicationPreviousAttemptView {
                relation_id: relation.relation_id,
                status: metadata.status,
                comment: metadata.comment,
                reply: metadata.reply,
                submitted_at: relation.created_at,
            });
        }
        attempts
    }

    pub(crate) fn extract_previous_revocations(
        relations: &[crate::models::relation::Model],
        user_id: i64,
    ) -> Vec<ApplicationRevocationView> {
        let mut revocations = Vec::new();
        for relation in relations {
            let Some(deleted_at) = relation.deleted_at else {
                continue;
            };
            let stored = serde_json::from_value::<SiteMemberStoredMetadata>(
                relation.metadata.clone(),
            )
            .ok();
            let removal_kind = Self::infer_removal_kind(
                stored.as_ref().and_then(|meta| meta.removed_kind),
                user_id,
                relation.deleted_by,
            );
            if removal_kind == SiteMemberRemovalKind::Revoked {
                revocations.push(ApplicationRevocationView {
                    relation_id: relation.relation_id,
                    revoked_at: deleted_at,
                    revoked_by_user_id: relation.deleted_by,
                    reason: stored.and_then(|meta| meta.removed_reason),
                });
            }
        }
        revocations
    }

    pub(crate) fn extract_previous_site_bans(
        relations: &[crate::models::relation::Model],
        reference_time: time::OffsetDateTime,
    ) -> Vec<ApplicationSiteBanView> {
        let mut bans = Vec::new();
        for relation in relations {
            let Ok(data) =
                serde_json::from_value::<SiteBanData>(relation.metadata.clone())
            else {
                continue;
            };
            let lifted_at = relation.deleted_at.or(relation.overwritten_at);
            let expired = data
                .banned_until
                .is_some_and(|expiration| expiration <= reference_time.date());
            let is_active = lifted_at.is_none() && !expired;
            bans.push(ApplicationSiteBanView {
                relation_id: relation.relation_id,
                created_at: relation.created_at,
                lifted_at,
                expiration: data.banned_until,
                public_reason: data.public_reason,
                private_reason: data.private_reason,
                is_active,
            });
        }
        bans
    }

    pub(crate) fn extract_previous_usernames(
        audit_rows: &[crate::models::audit_log::Model],
    ) -> Vec<ApplicationPreviousUsernameView> {
        let mut names = Vec::new();
        for row in audit_rows {
            let Some(previous_json) = row.extra_string_1.as_deref() else {
                continue;
            };
            let Ok(value) = serde_json::from_str::<serde_json::Value>(previous_json)
            else {
                continue;
            };
            let Some(previous_name) =
                value.get("name").and_then(serde_json::Value::as_str)
            else {
                continue;
            };
            let trimmed = previous_name.trim();
            if trimmed.is_empty() {
                continue;
            }
            names.push(ApplicationPreviousUsernameView {
                previous_name: trimmed.to_owned(),
                changed_at: row.created_at,
            });
        }
        names
    }
}

#[cfg(test)]
mod tests;
