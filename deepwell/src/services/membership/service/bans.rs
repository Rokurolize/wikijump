/*
 * services/membership/service/bans.rs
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
    AgeRequirementBanReevaluationResult, AgeRequirementBanUpdate, AgeRequirementBanView,
};
use super::MembershipService;
use crate::error::prelude::Result;
use crate::services::relation::{CreateSiteBan, RemoveSiteBan, SiteBanData};
use crate::services::{RelationService, ServiceContext, UserService};
use crate::types::Reference;
use crate::utils::now;
use std::net::IpAddr;

impl MembershipService {
    pub async fn list_age_requirement_bans(
        ctx: &ServiceContext<'_>,
        site_id: i64,
    ) -> Result<Vec<AgeRequirementBanView>> {
        let active_bans =
            RelationService::list_active_age_requirement_bans(ctx, site_id).await?;
        let user_ids: std::collections::BTreeSet<i64> =
            active_bans.iter().map(|(rel, _)| rel.from_id).collect();
        let identities = UserService::get_public_identities(ctx, &user_ids).await?;
        let mut views = Vec::with_capacity(active_bans.len());
        for (rel, meta) in active_bans {
            let user_name = identities
                .get(&rel.from_id)
                .map(|id| id.user_name.to_string())
                .unwrap_or_default();
            views.push(AgeRequirementBanView {
                user_id: rel.from_id,
                user_name,
                banned_until: meta.banned_until,
                public_reason: meta.public_reason,
            });
        }
        Ok(views)
    }

    pub async fn reevaluate_age_requirement_bans(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        new_minimum_age: Option<i16>,
        actor_user_id: i64,
        ip_address: IpAddr,
    ) -> Result<AgeRequirementBanReevaluationResult> {
        let active_bans =
            RelationService::list_active_age_requirement_bans(ctx, site_id).await?;
        let today = now().date();
        let mut lifted_user_ids = Vec::new();
        let mut updated_bans = Vec::new();
        let mut unchanged_user_ids = Vec::new();
        let mut missing_birthday_user_ids = Vec::new();

        for (rel, meta) in active_bans {
            let user_id = rel.from_id;
            let Some(min_age) = new_minimum_age else {
                RelationService::remove_site_ban(
                    ctx,
                    RemoveSiteBan {
                        site_id,
                        user_id,
                        removed_by: actor_user_id,
                    },
                    ip_address,
                    "Site minimum age requirement removed",
                )
                .await?;
                lifted_user_ids.push(user_id);
                continue;
            };

            let user = UserService::get(ctx, Reference::Id(user_id)).await?;
            let Some(birthday) = user.birthday() else {
                missing_birthday_user_ids.push(user_id);
                continue;
            };

            match Self::calculate_age_requirement_ban_until(birthday, min_age, today) {
                None => {
                    RelationService::remove_site_ban(
                        ctx,
                        RemoveSiteBan {
                            site_id,
                            user_id,
                            removed_by: actor_user_id,
                        },
                        ip_address,
                        "Applicant now meets updated site minimum age requirement",
                    )
                    .await?;
                    lifted_user_ids.push(user_id);
                }
                Some(new_until) => {
                    if meta.banned_until == Some(new_until) {
                        unchanged_user_ids.push(user_id);
                    } else {
                        let previous_banned_until = meta.banned_until;
                        RelationService::create_site_ban(
                            ctx,
                            CreateSiteBan {
                                site_id,
                                user_id,
                                created_by: actor_user_id,
                                metadata: SiteBanData {
                                    banned_until: Some(new_until),
                                    public_reason: format!(
                                        "Automatic temporary ban: applicant does not meet the site minimum age requirement ({min_age})."
                                    ),
                                    private_reason: format!(
                                        "Re-evaluated age-requirement ban until {new_until} (minimum_age={min_age})."
                                    ),
                                    age_requirement_ban: true,
                                },
                            },
                            ip_address,
                        )
                        .await?;
                        updated_bans.push(AgeRequirementBanUpdate {
                            user_id,
                            previous_banned_until,
                            new_banned_until: new_until,
                        });
                    }
                }
            }
        }

        Ok(AgeRequirementBanReevaluationResult {
            site_id,
            minimum_age: new_minimum_age,
            lifted_user_ids,
            updated_bans,
            unchanged_user_ids,
            missing_birthday_user_ids,
        })
    }
}

#[cfg(test)]
mod tests;
