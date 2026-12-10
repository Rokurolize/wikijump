use super::structs::{
    LinkWikidotBridgeInput, ProfileSyncPlan, SyncWikidotBridgeInput,
    WikidotBridgeSyncResult, WikidotBridgeSyncStatus, WikidotBridgeView,
    WikidotUserSnapshot,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::known_user::{self, Entity as KnownUser};
use crate::models::user::{self, Entity as WikijumpUser, Model as UserModel};
use crate::models::wikidot_user::{self, Entity as WikidotUser};
use crate::models::wikidot_user_bridge::{self, Entity as WikidotUserBridge};
use crate::services::ServiceContext;
use crate::utils::{normalize_slug_without_category_separator, now};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, ExprTrait, QueryFilter, QueryOrder,
    QuerySelect, Set,
};

#[derive(Debug)]
pub struct WikidotBridgeService;

pub fn validate_wikidot_snapshot(
    snapshot: &WikidotUserSnapshot,
) -> Result<(String, String)> {
    if snapshot.wikidot_user_id <= 0 {
        bail!(Error::new(
            "wikidot_user_id must be a positive integer",
            ErrorType::BadRequest,
        ));
    }
    let name = snapshot.name.trim();
    if name.is_empty() || name.len() > 128 {
        bail!(Error::new(
            "Wikidot username must be between 1 and 128 characters",
            ErrorType::BadRequest,
        ));
    }
    let raw_slug = snapshot
        .slug
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(name);
    let slug = normalize_slug_without_category_separator(str!(raw_slug));
    if slug.is_empty() {
        bail!(Error::new(
            "Wikidot user slug cannot be empty after normalization",
            ErrorType::BadRequest,
        ));
    }
    Ok((name.to_owned(), slug))
}

fn non_empty_trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub fn compute_profile_sync_plan(
    user: &UserModel,
    snapshot: &WikidotUserSnapshot,
    overwrite_existing: bool,
) -> ProfileSyncPlan {
    let mut plan = ProfileSyncPlan::default();

    let mut consider_text = |field: &str,
                             current: Option<&str>,
                             incoming: Option<&str>,
                             slot: &mut Option<String>| {
        let Some(next) = non_empty_trimmed(incoming) else {
            return;
        };
        let has_current = current.is_some_and(|c| !c.trim().is_empty());
        if (!has_current || overwrite_existing) && current != Some(next.as_str()) {
            *slot = Some(next);
            plan.updated_fields.push(field.to_owned());
        }
    };

    consider_text(
        "real_name",
        user.real_name.as_deref(),
        snapshot.real_name.as_deref(),
        &mut plan.real_name,
    );
    consider_text(
        "gender",
        user.pronouns.as_deref(),
        snapshot.gender.as_deref(),
        &mut plan.gender,
    );
    consider_text(
        "location",
        user.location.as_deref(),
        snapshot.location.as_deref(),
        &mut plan.location,
    );
    consider_text(
        "biography",
        user.biography.as_deref(),
        snapshot.biography.as_deref(),
        &mut plan.biography,
    );
    consider_text(
        "website",
        user.website.as_deref(),
        snapshot.website.as_deref(),
        &mut plan.website,
    );

    if let Some(birthday) = snapshot.birthday
        && (user.birthday.is_none() || overwrite_existing)
        && user.birthday != Some(birthday)
    {
        plan.birthday = Some(birthday);
        plan.updated_fields.push(str!("birthday"));
    }

    plan
}

impl WikidotBridgeService {
    /// Upserts a `wikidot_user` record (and `known_user` anchor) so Wikidot
    /// accounts created after the initial backfill are registered and syncable.
    /// Returns `true` if a new post-backfill `wikidot_user` row was created.
    pub async fn upsert_wikidot_user_snapshot(
        ctx: &ServiceContext<'_>,
        snapshot: &WikidotUserSnapshot,
    ) -> Result<bool> {
        let (name, slug) = validate_wikidot_snapshot(snapshot)?;
        let current_time = now();
        let wikidot_id_i64 = i64::from(snapshot.wikidot_user_id);

        if KnownUser::find_by_id(wikidot_id_i64)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check known_user for Wikidot bridge",
                    ErrorType::WikidotBridge,
                )
            })?
            .is_none()
        {
            known_user::ActiveModel {
                user_id: Set(wikidot_id_i64),
            }
            .insert(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to insert known_user for post-backfill Wikidot user",
                    ErrorType::WikidotBridge,
                )
            })?;
        }

        let existing = WikidotUser::find_by_id(snapshot.wikidot_user_id)
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to look up wikidot_user for bridge",
                    ErrorType::WikidotBridge,
                )
            })?;

        if let Some(model) = existing {
            let mut active: wikidot_user::ActiveModel = model.into();
            active.fetched_at = Set(current_time);
            active.is_deleted = Set(false);
            active.name = Set(Some(name));
            active.slug = Set(Some(slug));
            active.real_name = Set(non_empty_trimmed(snapshot.real_name.as_deref()));
            active.gender = Set(non_empty_trimmed(snapshot.gender.as_deref()));
            active.birthday = Set(snapshot.birthday);
            active.location = Set(non_empty_trimmed(snapshot.location.as_deref()));
            active.biography = Set(non_empty_trimmed(snapshot.biography.as_deref()));
            active.website = Set(non_empty_trimmed(snapshot.website.as_deref()));
            active.karma = Set(snapshot.karma);
            active.is_pro = Set(snapshot.is_pro);
            active.update(ctx.transaction()).await.or_raise(|| {
                Error::new(
                    "failed to update wikidot_user snapshot",
                    ErrorType::WikidotBridge,
                )
            })?;
            Ok(false)
        } else {
            let active = wikidot_user::ActiveModel {
                user_id: Set(snapshot.wikidot_user_id),
                created_at: Set(current_time),
                fetched_at: Set(current_time),
                is_deleted: Set(false),
                name: Set(Some(name)),
                slug: Set(Some(slug)),
                avatar_s3_hash: Set(None),
                real_name: Set(non_empty_trimmed(snapshot.real_name.as_deref())),
                gender: Set(non_empty_trimmed(snapshot.gender.as_deref())),
                birthday: Set(snapshot.birthday),
                location: Set(non_empty_trimmed(snapshot.location.as_deref())),
                biography: Set(non_empty_trimmed(snapshot.biography.as_deref())),
                website: Set(non_empty_trimmed(snapshot.website.as_deref())),
                karma: Set(snapshot.karma),
                is_pro: Set(snapshot.is_pro),
            };
            active.insert(ctx.transaction()).await.or_raise(|| {
                Error::new(
                    "failed to insert post-backfill wikidot_user snapshot",
                    ErrorType::WikidotBridge,
                )
            })?;
            Ok(true)
        }
    }

    pub async fn link_account(
        ctx: &ServiceContext<'_>,
        input: LinkWikidotBridgeInput,
    ) -> Result<WikidotBridgeSyncResult> {
        let (name, slug) = validate_wikidot_snapshot(&input.snapshot)?;

        let Some(wj_user) = WikijumpUser::find()
            .filter(user::Column::UserId.eq(input.wikijump_user_id))
            .filter(user::Column::DeletedAt.is_null())
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load Wikijump user", ErrorType::WikidotBridge)
            })?
        else {
            bail!(Error::new(
                "Wikijump user not found",
                ErrorType::UserNotFound,
            ));
        };

        let conflict = WikidotUserBridge::find()
            .filter(
                wikidot_user_bridge::Column::WikijumpUserId
                    .eq(input.wikijump_user_id)
                    .or(wikidot_user_bridge::Column::WikidotUserId
                        .eq(input.snapshot.wikidot_user_id)),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to check existing Wikidot user bridge",
                    ErrorType::WikidotBridge,
                )
            })?;
        if conflict.is_some() {
            bail!(Error::new(
                "either the Wikijump account or the Wikidot account is already bridged",
                ErrorType::UserExists,
            ));
        }

        let created_post_backfill =
            Self::upsert_wikidot_user_snapshot(ctx, &input.snapshot).await?;

        let updated_fields = if input.sync_profile_fields {
            Self::apply_profile_sync(ctx, wj_user, &input.snapshot, false).await?
        } else {
            Vec::new()
        };

        let current_time = now();
        let active = wikidot_user_bridge::ActiveModel {
            bridge_id: sea_orm::ActiveValue::NotSet,
            wikijump_user_id: Set(input.wikijump_user_id),
            wikidot_user_id: Set(input.snapshot.wikidot_user_id),
            wikidot_username: Set(name),
            wikidot_slug: Set(slug),
            sync_profile_fields: Set(input.sync_profile_fields),
            last_synced_at: Set(Some(current_time)),
            last_sync_status: Set(str!(WikidotBridgeSyncStatus::Synced.as_str())),
            last_sync_error: Set(None),
            verified_via: Set(str!(input.verified_via.as_str())),
            created_at: Set(current_time),
            updated_at: Set(Some(current_time)),
        };
        let inserted = active.insert(ctx.transaction()).await.or_raise(|| {
            Error::new(
                "failed to create Wikidot user bridge",
                ErrorType::WikidotBridge,
            )
        })?;

        Ok(WikidotBridgeSyncResult {
            bridge: WikidotBridgeView::from(inserted),
            created_post_backfill_record: created_post_backfill,
            updated_fields,
        })
    }

    pub async fn sync_bridged_user(
        ctx: &ServiceContext<'_>,
        input: SyncWikidotBridgeInput,
    ) -> Result<WikidotBridgeSyncResult> {
        let (name, slug) = validate_wikidot_snapshot(&input.snapshot)?;

        let Some(bridge) = WikidotUserBridge::find()
            .filter(
                wikidot_user_bridge::Column::WikijumpUserId.eq(input.wikijump_user_id),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load Wikidot user bridge",
                    ErrorType::WikidotBridge,
                )
            })?
        else {
            bail!(Error::new(
                "Wikidot user bridge not found",
                ErrorType::WikidotBridgeNotFound,
            ));
        };

        if bridge.wikidot_user_id != input.snapshot.wikidot_user_id {
            bail!(Error::new(
                "snapshot wikidot_user_id does not match the linked bridge record",
                ErrorType::BadRequest,
            ));
        }

        let Some(wj_user) = WikijumpUser::find()
            .filter(user::Column::UserId.eq(input.wikijump_user_id))
            .filter(user::Column::DeletedAt.is_null())
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load Wikijump user", ErrorType::WikidotBridge)
            })?
        else {
            bail!(Error::new(
                "Wikijump user not found",
                ErrorType::UserNotFound,
            ));
        };

        let created_post_backfill =
            Self::upsert_wikidot_user_snapshot(ctx, &input.snapshot).await?;

        let updated_fields = if bridge.sync_profile_fields {
            Self::apply_profile_sync(
                ctx,
                wj_user,
                &input.snapshot,
                input.overwrite_existing,
            )
            .await?
        } else {
            Vec::new()
        };

        let current_time = now();
        let mut active: wikidot_user_bridge::ActiveModel = bridge.into();
        active.wikidot_username = Set(name);
        active.wikidot_slug = Set(slug);
        active.last_synced_at = Set(Some(current_time));
        active.last_sync_status = Set(str!(WikidotBridgeSyncStatus::Synced.as_str()));
        active.last_sync_error = Set(None);
        active.updated_at = Set(Some(current_time));
        let updated = active.update(ctx.transaction()).await.or_raise(|| {
            Error::new(
                "failed to update Wikidot user bridge sync status",
                ErrorType::WikidotBridge,
            )
        })?;

        Ok(WikidotBridgeSyncResult {
            bridge: WikidotBridgeView::from(updated),
            created_post_backfill_record: created_post_backfill,
            updated_fields,
        })
    }

    pub async fn get_status(
        ctx: &ServiceContext<'_>,
        wikijump_user_id: i64,
    ) -> Result<Option<WikidotBridgeView>> {
        let row = WikidotUserBridge::find()
            .filter(wikidot_user_bridge::Column::WikijumpUserId.eq(wikijump_user_id))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to load Wikidot user bridge",
                    ErrorType::WikidotBridge,
                )
            })?;
        Ok(row.map(WikidotBridgeView::from))
    }

    pub async fn unlink_account(
        ctx: &ServiceContext<'_>,
        wikijump_user_id: i64,
    ) -> Result<bool> {
        let result = WikidotUserBridge::delete_many()
            .filter(wikidot_user_bridge::Column::WikijumpUserId.eq(wikijump_user_id))
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to unlink Wikidot user bridge",
                    ErrorType::WikidotBridge,
                )
            })?;
        Ok(result.rows_affected > 0)
    }

    pub async fn list_bridges(
        ctx: &ServiceContext<'_>,
        offset: u64,
        limit: u64,
    ) -> Result<Vec<WikidotBridgeView>> {
        let bounded_limit = limit.clamp(1, 100);
        let rows = WikidotUserBridge::find()
            .order_by_desc(wikidot_user_bridge::Column::CreatedAt)
            .offset(offset)
            .limit(bounded_limit)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to list Wikidot user bridges",
                    ErrorType::WikidotBridge,
                )
            })?;
        Ok(rows.into_iter().map(WikidotBridgeView::from).collect())
    }

    async fn apply_profile_sync(
        ctx: &ServiceContext<'_>,
        user: UserModel,
        snapshot: &WikidotUserSnapshot,
        overwrite_existing: bool,
    ) -> Result<Vec<String>> {
        let plan = compute_profile_sync_plan(&user, snapshot, overwrite_existing);
        if plan.updated_fields.is_empty() {
            return Ok(Vec::new());
        }

        let mut active: user::ActiveModel = user.into();
        if let Some(val) = plan.real_name {
            active.real_name = Set(Some(val));
        }
        if let Some(val) = plan.gender {
            active.pronouns = Set(Some(val));
        }
        if let Some(val) = plan.birthday {
            active.birthday = Set(Some(val));
        }
        if let Some(val) = plan.location {
            active.location = Set(Some(val));
        }
        if let Some(val) = plan.biography {
            active.biography = Set(Some(val));
        }
        if let Some(val) = plan.website {
            active.website = Set(Some(val));
        }
        active.updated_at = Set(Some(now()));
        active.update(ctx.transaction()).await.or_raise(|| {
            Error::new(
                "failed to apply Wikidot bridge profile sync",
                ErrorType::WikidotBridge,
            )
        })?;

        Ok(plan.updated_fields)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{UserColorScheme, UserFontPreference, UserType};
    use time::macros::{date, datetime};

    fn sample_user() -> UserModel {
        UserModel {
            user_id: 99,
            user_type: UserType::Regular,
            created_at: datetime!(2026-01-01 00:00:00 UTC),
            updated_at: None,
            revision: 1,
            deleted_at: None,
            platform_banned_at: None,
            platform_banned_by: None,
            platform_ban_reason: None,
            name: str!("BridgeUser"),
            slug: str!("bridgeuser"),
            name_changes_left: 3,
            last_name_change_added_at: datetime!(2026-01-01 00:00:00 UTC),
            last_renamed_at: None,
            email: str!("bridge@example.org"),
            email_verified_at: Some(datetime!(2026-01-01 00:00:00 UTC)),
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
            real_name: Some(str!("Existing Name")),
            pronouns: None,
            birthday: None,
            location: Some(str!("Osaka")),
            biography: None,
            website: None,
            user_page: None,
            analytics_opt_out: false,
            data_processing_consent_at: None,
            privacy_policy_version: None,
        }
    }

    #[test]
    fn validates_wikidot_snapshot_and_derives_slug() {
        let snapshot = WikidotUserSnapshot {
            wikidot_user_id: 9_000_001,
            name: str!("Dr. Post Backfill"),
            slug: None,
            real_name: None,
            gender: None,
            birthday: None,
            location: None,
            biography: None,
            website: None,
            karma: 2,
            is_pro: false,
        };
        let (name, slug) = validate_wikidot_snapshot(&snapshot).unwrap();
        assert_eq!(name, "Dr. Post Backfill");
        assert_eq!(slug, "dr-post-backfill");

        let bad = WikidotUserSnapshot {
            wikidot_user_id: 0,
            ..snapshot
        };
        assert!(validate_wikidot_snapshot(&bad).is_err());
    }

    #[test]
    fn profile_sync_plan_preserves_existing_unless_overwrite_enabled() {
        let user = sample_user();
        let snapshot = WikidotUserSnapshot {
            wikidot_user_id: 9_000_001,
            name: str!("BridgeUser"),
            slug: Some(str!("bridgeuser")),
            real_name: Some(str!("Wikidot Name")),
            gender: Some(str!("non-binary")),
            birthday: Some(date!(1995 - 05 - 15)),
            location: Some(str!("Tokyo")),
            biography: Some(str!("SCP author")),
            website: Some(str!("https://example.org")),
            karma: 4,
            is_pro: true,
        };

        let fill_only = compute_profile_sync_plan(&user, &snapshot, false);
        assert_eq!(fill_only.real_name, None);
        assert_eq!(fill_only.location, None);
        assert_eq!(fill_only.gender.as_deref(), Some("non-binary"));
        assert_eq!(fill_only.birthday, Some(date!(1995 - 05 - 15)));
        assert_eq!(fill_only.biography.as_deref(), Some("SCP author"));
        assert_eq!(fill_only.website.as_deref(), Some("https://example.org"));
        assert_eq!(
            fill_only.updated_fields,
            vec!["gender", "biography", "website", "birthday"]
        );

        let overwrite = compute_profile_sync_plan(&user, &snapshot, true);
        assert_eq!(overwrite.real_name.as_deref(), Some("Wikidot Name"));
        assert_eq!(overwrite.location.as_deref(), Some("Tokyo"));
        assert_eq!(overwrite.updated_fields.len(), 6);
    }
}
