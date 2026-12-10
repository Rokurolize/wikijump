/*
 * services/import/admin_bridge.rs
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

//! One-time administrative bridge from Wikidot `_admin` settings and ban lists to Wikijump.

use super::ImportService;
use crate::constants::SYSTEM_IP_ADDRESS;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::site::{self, Entity as Site};
use crate::models::user::{self, Entity as User};
use crate::services::ServiceContext;
use crate::services::relation::{
    CreateSiteBan, GetSiteBan, RelationService, SiteBanData,
};
use crate::types::AccessPolicy;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};
use std::collections::BTreeSet;
use time::Date;

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct WikidotAdminSettingsSnapshot {
    pub name: Option<String>,
    pub tagline: Option<String>,
    pub description: Option<String>,
    pub locale: Option<String>,
    pub default_page: Option<String>,
    pub top_bar_page: Option<String>,
    pub side_bar_page: Option<String>,
    pub access_policy: Option<String>,
    pub forum_max_nest_level: Option<i16>,
    pub enable_section_editing: Option<bool>,
    pub enable_append_editing: Option<bool>,
    pub enable_data_forms: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WikidotAdminBanRecord {
    pub wikidot_user_id: Option<i64>,
    pub username: String,
    pub banned_until: Option<Date>,
    #[serde(default)]
    pub public_reason: String,
    #[serde(default)]
    pub private_reason: String,
    pub banned_by: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct WikidotAdminBridgeBundle {
    pub site_id: i64,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub settings: Option<WikidotAdminSettingsSnapshot>,
    #[serde(default)]
    pub bans: Vec<WikidotAdminBanRecord>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct ImportAdminBridgeOutput {
    pub site_id: i64,
    pub dry_run: bool,
    pub settings_applied: bool,
    pub settings_fields_updated: Vec<String>,
    pub bans_imported: usize,
    pub bans_already_present: usize,
    pub bans_skipped: usize,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedAdminBridgePlan {
    pub site_id: i64,
    pub dry_run: bool,
    pub settings: Option<WikidotAdminSettingsSnapshot>,
    pub access_policy: Option<AccessPolicy>,
    pub bans: Vec<WikidotAdminBanRecord>,
    pub duplicate_bans_removed: usize,
}

pub fn map_wikidot_access_policy(raw: &str) -> Result<AccessPolicy> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "open" | "public" => Ok(AccessPolicy::Open),
        "closed" | "apply" | "by_application" | "password" | "invite" => {
            Ok(AccessPolicy::Closed)
        }
        "private" => Ok(AccessPolicy::Private),
        other => Err(Error::new(
            format!("unsupported Wikidot access policy '{other}'"),
            ErrorType::BadRequest,
        )
        .into()),
    }
}

pub fn normalize_and_validate_admin_bridge_bundle(
    bundle: &WikidotAdminBridgeBundle,
) -> Result<NormalizedAdminBridgePlan> {
    if bundle.site_id <= 0 {
        return Err(Error::new(
            "admin bridge site_id must be positive",
            ErrorType::BadRequest,
        )
        .into());
    }

    let access_policy = match bundle
        .settings
        .as_ref()
        .and_then(|s| s.access_policy.as_deref())
    {
        Some(raw) if !raw.trim().is_empty() => Some(map_wikidot_access_policy(raw)?),
        _ => None,
    };

    if let Some(level) = bundle
        .settings
        .as_ref()
        .and_then(|s| s.forum_max_nest_level)
        && !(1..=10).contains(&level)
    {
        return Err(Error::new(
            format!("forum_max_nest_level {level} is out of range (1..=10)"),
            ErrorType::BadRequest,
        )
        .into());
    }

    let mut seen_keys = BTreeSet::new();
    let mut normalized_bans = Vec::with_capacity(bundle.bans.len());
    let mut duplicate_bans_removed = 0usize;

    for ban in &bundle.bans {
        let trimmed_user = ban.username.trim();
        if trimmed_user.is_empty() && ban.wikidot_user_id.is_none() {
            return Err(Error::new(
                "ban entry must specify username or wikidot_user_id",
                ErrorType::BadRequest,
            )
            .into());
        }

        let dedup_key = match ban.wikidot_user_id {
            Some(id) => format!("id:{id}"),
            None => format!("name:{}", trimmed_user.to_ascii_lowercase()),
        };
        if !seen_keys.insert(dedup_key) {
            duplicate_bans_removed += 1;
            continue;
        }

        let mut private_reason = ban.private_reason.trim().to_owned();
        if let Some(ref banner) = ban.banned_by
            && !banner.trim().is_empty()
        {
            if !private_reason.is_empty() {
                private_reason.push_str(" | ");
            }
            private_reason.push_str(&format!("Wikidot banner: {}", banner.trim()));
        }

        normalized_bans.push(WikidotAdminBanRecord {
            wikidot_user_id: ban.wikidot_user_id,
            username: trimmed_user.to_owned(),
            banned_until: ban.banned_until,
            public_reason: ban.public_reason.trim().to_owned(),
            private_reason,
            banned_by: ban.banned_by.as_ref().map(|s| s.trim().to_owned()),
        });
    }

    Ok(NormalizedAdminBridgePlan {
        site_id: bundle.site_id,
        dry_run: bundle.dry_run,
        settings: bundle.settings.clone(),
        access_policy,
        bans: normalized_bans,
        duplicate_bans_removed,
    })
}

impl ImportService {
    pub async fn import_wikidot_admin_bridge(
        ctx: &ServiceContext<'_>,
        bundle: WikidotAdminBridgeBundle,
        actor_user_id: i64,
    ) -> Result<ImportAdminBridgeOutput> {
        let plan = normalize_and_validate_admin_bridge_bundle(&bundle)?;
        let mut warnings = Vec::new();
        if plan.duplicate_bans_removed > 0 {
            warnings.push(format!(
                "deduplicated {} duplicate ban entries in bundle",
                plan.duplicate_bans_removed
            ));
        }

        let site = Site::find_by_id(plan.site_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load site for admin bridge",
                    ErrorType::DatabaseQuery,
                )
            })?
            .ok_or_else(|| Error::new("site does not exist", ErrorType::SiteNotFound))?;

        let mut settings_fields_updated = Vec::new();
        let mut settings_applied = false;

        if let Some(ref settings) = plan.settings {
            let mut active: site::ActiveModel = site.into();
            if let Some(ref name) = settings.name
                && !name.trim().is_empty()
            {
                active.name = Set(name.trim().to_owned());
                settings_fields_updated.push("name".into());
            }
            if let Some(ref tagline) = settings.tagline {
                active.tagline = Set(tagline.trim().to_owned());
                settings_fields_updated.push("tagline".into());
            }
            if let Some(ref description) = settings.description {
                active.description = Set(description.trim().to_owned());
                settings_fields_updated.push("description".into());
            }
            if let Some(ref locale) = settings.locale
                && !locale.trim().is_empty()
            {
                active.locale = Set(locale.trim().to_owned());
                settings_fields_updated.push("locale".into());
            }
            if let Some(ref default_page) = settings.default_page
                && !default_page.trim().is_empty()
            {
                active.default_page = Set(default_page.trim().to_owned());
                settings_fields_updated.push("default_page".into());
            }
            if let Some(ref top_bar_page) = settings.top_bar_page {
                active.top_bar_page = Set(top_bar_page.trim().to_owned());
                settings_fields_updated.push("top_bar_page".into());
            }
            if let Some(ref side_bar_page) = settings.side_bar_page {
                active.side_bar_page = Set(side_bar_page.trim().to_owned());
                settings_fields_updated.push("side_bar_page".into());
            }
            if let Some(policy) = plan.access_policy {
                active.access_policy = Set(policy);
                settings_fields_updated.push("access_policy".into());
            }
            if let Some(level) = settings.forum_max_nest_level {
                active.forum_max_nest_level = Set(level);
                settings_fields_updated.push("forum_max_nest_level".into());
            }
            if let Some(flag) = settings.enable_section_editing {
                active.enable_section_editing = Set(flag);
                settings_fields_updated.push("enable_section_editing".into());
            }
            if let Some(flag) = settings.enable_append_editing {
                active.enable_append_editing = Set(flag);
                settings_fields_updated.push("enable_append_editing".into());
            }
            if let Some(flag) = settings.enable_data_forms {
                active.enable_data_forms = Set(flag);
                settings_fields_updated.push("enable_data_forms".into());
            }

            if !settings_fields_updated.is_empty() && !plan.dry_run {
                active.update(ctx.transaction()).await.or_raise(|| {
                    Error::new(
                        "failed to apply admin bridge site settings",
                        ErrorType::DatabaseQuery,
                    )
                })?;
                settings_applied = true;
            }
        }

        let mut bans_imported = 0usize;
        let mut bans_already_present = 0usize;
        let mut bans_skipped = 0usize;

        for ban in plan.bans {
            let target_user = if let Some(wd_id) = ban.wikidot_user_id {
                User::find()
                    .filter(user::Column::UserId.eq(wd_id))
                    .one(ctx.transaction())
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to resolve user by wikidot_user_id",
                            ErrorType::DatabaseQuery,
                        )
                    })?
            } else {
                User::find()
                    .filter(user::Column::Name.eq(&ban.username))
                    .one(ctx.transaction())
                    .await
                    .or_raise(|| {
                        Error::new(
                            "failed to resolve user by username",
                            ErrorType::DatabaseQuery,
                        )
                    })?
            };

            let Some(user_model) = target_user else {
                bans_skipped += 1;
                warnings.push(format!(
                    "ban target '{}' (wikidot_id={:?}) not found in users table",
                    ban.username, ban.wikidot_user_id
                ));
                continue;
            };

            let already_banned = RelationService::get_site_ban(
                ctx,
                GetSiteBan {
                    site_id: plan.site_id,
                    user_id: user_model.user_id,
                },
            )
            .await
            .is_ok();
            if already_banned {
                bans_already_present += 1;
                continue;
            }

            if !plan.dry_run {
                RelationService::create_site_ban(
                    ctx,
                    CreateSiteBan {
                        site_id: plan.site_id,
                        user_id: user_model.user_id,
                        metadata: SiteBanData {
                            banned_until: ban.banned_until,
                            public_reason: ban.public_reason,
                            private_reason: ban.private_reason,
                            age_requirement_ban: false,
                        },
                        created_by: actor_user_id,
                    },
                    SYSTEM_IP_ADDRESS,
                )
                .await?;
            }
            bans_imported += 1;
        }

        Ok(ImportAdminBridgeOutput {
            site_id: plan.site_id,
            dry_run: plan.dry_run,
            settings_applied,
            settings_fields_updated,
            bans_imported,
            bans_already_present,
            bans_skipped,
            warnings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_wikidot_access_policies() {
        assert_eq!(
            map_wikidot_access_policy("open").unwrap(),
            AccessPolicy::Open
        );
        assert_eq!(
            map_wikidot_access_policy("by_application").unwrap(),
            AccessPolicy::Closed
        );
        assert_eq!(
            map_wikidot_access_policy("Private").unwrap(),
            AccessPolicy::Private
        );
        assert!(map_wikidot_access_policy("unknown-policy").is_err());
    }

    #[test]
    fn normalizes_and_deduplicates_admin_bridge_bundle() {
        let bundle = WikidotAdminBridgeBundle {
            site_id: 7,
            dry_run: true,
            settings: Some(WikidotAdminSettingsSnapshot {
                name: Some("SCP Foundation".into()),
                access_policy: Some("apply".into()),
                forum_max_nest_level: Some(4),
                ..Default::default()
            }),
            bans: vec![
                WikidotAdminBanRecord {
                    wikidot_user_id: Some(12345),
                    username: " VandalOne ".into(),
                    banned_until: None,
                    public_reason: " Spam ".into(),
                    private_reason: "Repeat offenses".into(),
                    banned_by: Some("StaffAdmin".into()),
                },
                WikidotAdminBanRecord {
                    wikidot_user_id: Some(12345),
                    username: "VandalOne".into(),
                    banned_until: None,
                    public_reason: "Duplicate".into(),
                    private_reason: String::new(),
                    banned_by: None,
                },
            ],
        };

        let plan = normalize_and_validate_admin_bridge_bundle(&bundle)
            .expect("bundle should normalize");
        assert_eq!(plan.access_policy, Some(AccessPolicy::Closed));
        assert_eq!(plan.bans.len(), 1);
        assert_eq!(plan.duplicate_bans_removed, 1);
        assert_eq!(plan.bans[0].username, "VandalOne");
        assert!(
            plan.bans[0]
                .private_reason
                .contains("Wikidot banner: StaffAdmin")
        );
    }
}
