use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::user::{self, Entity as WikijumpUser, Model as UserModel};
use crate::models::user_username_history::{
    self, Entity as UserUsernameHistory, Model as UserUsernameHistoryModel,
};
use crate::services::{AliasService, ServiceContext};
use crate::types::AliasType;
use crate::utils::{normalize_slug_without_category_separator, now};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use time::OffsetDateTime;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsernameChangeRecord {
    pub history_id: i64,
    pub user_id: i64,
    pub previous_name: String,
    pub previous_slug: String,
    pub new_name: String,
    pub new_slug: String,
    pub changed_by: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub changed_at: OffsetDateTime,
}

impl From<UserUsernameHistoryModel> for UsernameChangeRecord {
    fn from(model: UserUsernameHistoryModel) -> Self {
        Self {
            history_id: model.history_id,
            user_id: model.user_id,
            previous_name: model.previous_name,
            previous_slug: model.previous_slug,
            new_name: model.new_name,
            new_slug: model.new_slug,
            changed_by: model.changed_by,
            changed_at: model.changed_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum UsernameResolution {
    Current {
        user_id: i64,
        name: String,
        slug: String,
    },
    Renamed {
        user_id: i64,
        current_name: String,
        current_slug: String,
        matched_previous_name: String,
        matched_previous_slug: String,
        #[serde(with = "time::serde::rfc3339::option")]
        changed_at: Option<OffsetDateTime>,
    },
    Deleted {
        user_id: i64,
        last_known_name: String,
        last_known_slug: String,
        #[serde(with = "time::serde::rfc3339::option")]
        deleted_at: Option<OffsetDateTime>,
    },
    NotFound {
        queried_slug: String,
    },
}

#[derive(Debug)]
pub struct UsernameHistoryService;

pub fn normalize_username_lookup(raw: &str) -> String {
    normalize_slug_without_category_separator(str!(raw.trim()))
}

pub fn classify_user_for_slug(
    queried_slug: &str,
    user: &UserModel,
    matched_history: Option<&UserUsernameHistoryModel>,
) -> UsernameResolution {
    if user.deleted_at.is_some() {
        return UsernameResolution::Deleted {
            user_id: user.user_id,
            last_known_name: user.name.clone(),
            last_known_slug: user.slug.clone(),
            deleted_at: user.deleted_at,
        };
    }

    if user.slug == queried_slug {
        return UsernameResolution::Current {
            user_id: user.user_id,
            name: user.name.clone(),
            slug: user.slug.clone(),
        };
    }

    let (matched_previous_name, matched_previous_slug, changed_at) = match matched_history
    {
        Some(record) => (
            record.previous_name.clone(),
            record.previous_slug.clone(),
            Some(record.changed_at),
        ),
        None => (
            queried_slug.to_owned(),
            queried_slug.to_owned(),
            user.last_renamed_at,
        ),
    };

    UsernameResolution::Renamed {
        user_id: user.user_id,
        current_name: user.name.clone(),
        current_slug: user.slug.clone(),
        matched_previous_name,
        matched_previous_slug,
        changed_at,
    }
}

impl UsernameHistoryService {
    pub async fn record_change(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        previous_name: &str,
        previous_slug: &str,
        new_name: &str,
        new_slug: &str,
        changed_by: i64,
    ) -> Result<UsernameChangeRecord> {
        let active = user_username_history::ActiveModel {
            history_id: sea_orm::ActiveValue::NotSet,
            user_id: Set(user_id),
            previous_name: Set(previous_name.to_owned()),
            previous_slug: Set(previous_slug.to_owned()),
            new_name: Set(new_name.to_owned()),
            new_slug: Set(new_slug.to_owned()),
            changed_by: Set(changed_by),
            changed_at: Set(now()),
        };
        let inserted = active.insert(ctx.transaction()).await.or_raise(|| {
            Error::new("failed to record username change history", ErrorType::User)
        })?;
        Ok(UsernameChangeRecord::from(inserted))
    }

    pub async fn list_for_user(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<Vec<UsernameChangeRecord>> {
        let rows = UserUsernameHistory::find()
            .filter(user_username_history::Column::UserId.eq(user_id))
            .order_by_desc(user_username_history::Column::ChangedAt)
            .order_by_desc(user_username_history::Column::HistoryId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to list username change history", ErrorType::User)
            })?;
        Ok(rows.into_iter().map(UsernameChangeRecord::from).collect())
    }

    pub async fn resolve_username(
        ctx: &ServiceContext<'_>,
        name_or_slug: &str,
    ) -> Result<UsernameResolution> {
        let slug = normalize_username_lookup(name_or_slug);
        if slug.is_empty() {
            return Ok(UsernameResolution::NotFound { queried_slug: slug });
        }

        if let Some(active_user) = WikijumpUser::find()
            .filter(user::Column::Slug.eq(&slug))
            .filter(user::Column::DeletedAt.is_null())
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to look up current username", ErrorType::User)
            })?
        {
            return Ok(classify_user_for_slug(&slug, &active_user, None));
        }

        let latest_history = UserUsernameHistory::find()
            .filter(user_username_history::Column::PreviousSlug.eq(&slug))
            .order_by_desc(user_username_history::Column::ChangedAt)
            .order_by_desc(user_username_history::Column::HistoryId)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to look up username history", ErrorType::User)
            })?;

        let alias_target_id = AliasService::get_optional(ctx, AliasType::User, &slug)
            .await
            .or_raise(|| Error::new("failed to look up user alias", ErrorType::User))?
            .map(|alias| alias.target_id);

        let target_user_id = latest_history
            .as_ref()
            .map(|h| h.user_id)
            .or(alias_target_id);

        if let Some(user_id) = target_user_id
            && let Some(target_user) = WikijumpUser::find_by_id(user_id)
                .one(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to load target user for historical username",
                        ErrorType::User,
                    )
                })?
        {
            return Ok(classify_user_for_slug(
                &slug,
                &target_user,
                latest_history.as_ref(),
            ));
        }

        if let Some(deleted_user) = WikijumpUser::find()
            .filter(user::Column::Slug.eq(&slug))
            .order_by_desc(user::Column::DeletedAt)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to look up deleted username", ErrorType::User)
            })?
        {
            return Ok(classify_user_for_slug(&slug, &deleted_user, None));
        }

        Ok(UsernameResolution::NotFound { queried_slug: slug })
    }

    pub async fn resolve_historical_slugs_to_active_users(
        ctx: &ServiceContext<'_>,
        slugs: &BTreeSet<String>,
    ) -> Result<BTreeMap<String, UserModel>> {
        if slugs.is_empty() {
            return Ok(BTreeMap::new());
        }

        let history_rows = UserUsernameHistory::find()
            .filter(
                user_username_history::Column::PreviousSlug.is_in(slugs.iter().cloned()),
            )
            .order_by_desc(user_username_history::Column::ChangedAt)
            .order_by_desc(user_username_history::Column::HistoryId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query historical usernames for render",
                    ErrorType::User,
                )
            })?;

        let mut slug_to_user_id = BTreeMap::new();
        for row in history_rows {
            slug_to_user_id
                .entry(row.previous_slug)
                .or_insert(row.user_id);
        }
        if slug_to_user_id.is_empty() {
            return Ok(BTreeMap::new());
        }

        let user_ids: BTreeSet<i64> = slug_to_user_id.values().copied().collect();
        let users = WikijumpUser::find()
            .filter(user::Column::UserId.is_in(user_ids))
            .filter(user::Column::DeletedAt.is_null())
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load active users for historical usernames",
                    ErrorType::User,
                )
            })?;
        let users_by_id: BTreeMap<i64, UserModel> =
            users.into_iter().map(|u| (u.user_id, u)).collect();

        let mut resolved = BTreeMap::new();
        for (old_slug, user_id) in slug_to_user_id {
            if let Some(user) = users_by_id.get(&user_id) {
                resolved.insert(old_slug, user.clone());
            }
        }
        Ok(resolved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{UserColorScheme, UserFontPreference, UserType};
    use time::macros::datetime;

    fn sample_user(deleted: bool) -> UserModel {
        UserModel {
            user_id: 55,
            user_type: UserType::Regular,
            created_at: datetime!(2026-01-01 00:00:00 UTC),
            updated_at: None,
            revision: 2,
            deleted_at: deleted.then_some(datetime!(2026-06-01 00:00:00 UTC)),
            platform_banned_at: None,
            platform_banned_by: None,
            platform_ban_reason: None,
            name: str!("New Handle"),
            slug: str!("new-handle"),
            name_changes_left: 2,
            last_name_change_added_at: datetime!(2026-01-01 00:00:00 UTC),
            last_renamed_at: Some(datetime!(2026-05-01 00:00:00 UTC)),
            email: str!("user@example.org"),
            email_verified_at: None,
            email_validation_info: None,
            email_validation_at: None,
            password: str!("hash"),
            multi_factor_secret: None,
            multi_factor_recovery_codes: None,
            multi_factor_last_totp_step: None,
            locales: vec![str!("en")],
            color_scheme: UserColorScheme::System,
            font_preference: UserFontPreference::Default,
            no_redirect: false,
            desktop_notifications_enabled: false,
            notify_forum_replies: true,
            message_email_forwarding: str!("none"),
            notification_display_mode: Default::default(),
            avatar_s3_hash: None,
            tinyavatar_s3_hash: None,
            forum_signature: None,
            real_name: None,
            pronouns: None,
            birthday: None,
            location: None,
            biography: None,
            website: None,
            user_page: None,
            analytics_opt_out: false,
            data_processing_consent_at: None,
            privacy_policy_version: None,
        }
    }

    #[test]
    fn classifies_current_renamed_and_deleted_users() {
        let active = sample_user(false);
        assert_eq!(
            classify_user_for_slug("new-handle", &active, None),
            UsernameResolution::Current {
                user_id: 55,
                name: str!("New Handle"),
                slug: str!("new-handle"),
            }
        );

        let history = UserUsernameHistoryModel {
            history_id: 1,
            user_id: 55,
            previous_name: str!("Old Handle"),
            previous_slug: str!("old-handle"),
            new_name: str!("New Handle"),
            new_slug: str!("new-handle"),
            changed_by: 55,
            changed_at: datetime!(2026-05-01 00:00:00 UTC),
        };
        assert_eq!(
            classify_user_for_slug("old-handle", &active, Some(&history)),
            UsernameResolution::Renamed {
                user_id: 55,
                current_name: str!("New Handle"),
                current_slug: str!("new-handle"),
                matched_previous_name: str!("Old Handle"),
                matched_previous_slug: str!("old-handle"),
                changed_at: Some(datetime!(2026-05-01 00:00:00 UTC)),
            }
        );

        let deleted = sample_user(true);
        assert_eq!(
            classify_user_for_slug("old-handle", &deleted, Some(&history)),
            UsernameResolution::Deleted {
                user_id: 55,
                last_known_name: str!("New Handle"),
                last_known_slug: str!("new-handle"),
                deleted_at: Some(datetime!(2026-06-01 00:00:00 UTC)),
            }
        );
    }

    #[test]
    fn normalizes_username_lookup_consistently() {
        assert_eq!(normalize_username_lookup("  Old Handle "), "old-handle");
        assert_eq!(normalize_username_lookup("Dr_Clef"), "dr-clef");
    }
}
