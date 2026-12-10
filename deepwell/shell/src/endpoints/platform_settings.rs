/*
 * endpoints/platform_settings.rs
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

use super::prelude::*;
use crate::services::MutationAuthorization;
use crate::services::platform_settings::{
    IssueRegistrationPasscode, IssuedRegistrationPasscode, PlatformSettingsService,
    PlatformSettingsSnapshot, RegistrationPasscodeSummary,
};
use crate::services::registration_spike::{
    RegistrationSpikeConfig, RegistrationSpikeService,
};
use crate::types::Maybe;
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Serialize, Debug, Clone)]
pub struct PlatformSettingsGetOutput {
    pub settings: PlatformSettingsSnapshot,
    pub passcodes: Vec<RegistrationPasscodeSummary>,
}

#[derive(Deserialize, Debug, Clone)]
struct PlatformSettingUpdateInput {
    #[serde(default)]
    allow_registration: Maybe<Option<bool>>,
    #[serde(default)]
    registration_challenge_required: Maybe<Option<bool>>,
    #[serde(default)]
    allow_wikidot_db_import: Maybe<Option<bool>>,
    #[serde(default)]
    allow_wikidot_live_import: Maybe<Option<bool>>,
    #[serde(default, with = "maybe_rfc3339_option")]
    wikidot_live_import_cutoff: Maybe<Option<OffsetDateTime>>,
    ip_address: IpAddr,
}

mod maybe_rfc3339_option {
    use crate::types::Maybe;
    use serde::{Deserialize, Deserializer};
    use time::OffsetDateTime;

    pub fn deserialize<'de, D>(
        deserializer: D,
    ) -> std::result::Result<Maybe<Option<OffsetDateTime>>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = Option::<String>::deserialize(deserializer)?;
        match raw {
            None => Ok(Maybe::Set(None)),
            Some(text) if text.trim().is_empty() => Ok(Maybe::Set(None)),
            Some(text) => OffsetDateTime::parse(
                text.trim(),
                &time::format_description::well_known::Rfc3339,
            )
            .map(|dt| Maybe::Set(Some(dt)))
            .map_err(serde::de::Error::custom),
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
struct RegistrationPasscodeIssueInput {
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    expires_in_seconds: Option<i64>,
    #[serde(default)]
    max_uses: Option<i32>,
    #[serde(default)]
    passcode: Option<String>,
    ip_address: IpAddr,
}

#[derive(Deserialize, Debug, Clone)]
struct RegistrationPasscodeRevokeInput {
    passcode_id: i64,
    ip_address: IpAddr,
}

pub async fn platform_settings_get(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<PlatformSettingsGetOutput> {
    MutationAuthorization::require_platform_staff(ctx, "view platform settings")?;

    let settings = PlatformSettingsService::get_snapshot(ctx).await?;
    let passcodes = PlatformSettingsService::list_passcodes(ctx).await?;

    Ok(PlatformSettingsGetOutput {
        settings,
        passcodes,
    })
}

pub async fn platform_setting_update(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PlatformSettingsSnapshot> {
    let actor_user_id =
        MutationAuthorization::require_platform_staff(ctx, "update platform settings")?;
    let input: PlatformSettingUpdateInput = parse!(params, Site);

    let mut settings = PlatformSettingsService::get_snapshot(ctx).await?;
    if let Maybe::Set(value) = input.allow_registration {
        settings = PlatformSettingsService::set_allow_registration(
            ctx,
            actor_user_id,
            value,
            input.ip_address,
        )
        .await?;
    }
    if let Maybe::Set(value) = input.registration_challenge_required {
        settings = PlatformSettingsService::set_registration_challenge_required(
            ctx,
            actor_user_id,
            value,
            input.ip_address,
        )
        .await?;
    }
    if let Maybe::Set(value) = input.allow_wikidot_db_import {
        settings = PlatformSettingsService::set_allow_wikidot_db_import(
            ctx,
            actor_user_id,
            value,
            input.ip_address,
        )
        .await?;
    }
    if let Maybe::Set(value) = input.allow_wikidot_live_import {
        settings = PlatformSettingsService::set_allow_wikidot_live_import(
            ctx,
            actor_user_id,
            value,
            input.ip_address,
        )
        .await?;
    }
    if let Maybe::Set(value) = input.wikidot_live_import_cutoff {
        settings = PlatformSettingsService::set_wikidot_live_import_cutoff(
            ctx,
            actor_user_id,
            value,
            input.ip_address,
        )
        .await?;
    }

    Ok(settings)
}

pub async fn registration_passcode_issue(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<IssuedRegistrationPasscode> {
    let actor_user_id = MutationAuthorization::require_platform_staff(
        ctx,
        "issue registration passcode",
    )?;
    let input: RegistrationPasscodeIssueInput = parse!(params, User);

    PlatformSettingsService::issue_passcode(
        ctx,
        IssueRegistrationPasscode {
            issuer_user_id: actor_user_id,
            label: input.label,
            expires_in_seconds: input.expires_in_seconds,
            max_uses: input.max_uses,
            passcode: input.passcode,
            ip_address: input.ip_address,
        },
    )
    .await
}

pub async fn registration_passcode_revoke(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let actor_user_id = MutationAuthorization::require_platform_staff(
        ctx,
        "revoke registration passcode",
    )?;
    let input: RegistrationPasscodeRevokeInput = parse!(params, User);

    PlatformSettingsService::revoke_passcode(
        ctx,
        input.passcode_id,
        actor_user_id,
        input.ip_address,
    )
    .await
}

pub async fn registration_spike_config_get(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<RegistrationSpikeConfig> {
    let _ = MutationAuthorization::require_platform_staff(
        ctx,
        "view registration spike detection configuration",
    )?;
    RegistrationSpikeService::get_config(ctx).await
}

pub async fn registration_spike_config_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<RegistrationSpikeConfig> {
    let actor_user_id = MutationAuthorization::require_platform_staff(
        ctx,
        "update registration spike detection configuration",
    )?;
    let config: RegistrationSpikeConfig = parse!(params, ModerationReview);
    RegistrationSpikeService::set_config(ctx, config, actor_user_id).await
}
