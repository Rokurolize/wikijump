/*
 * services/user/service/profile.rs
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

use super::super::locale::validate_locales;
use super::super::structs::{UpdateUserBody, UpdateUserOutput};
use super::validation::{
    UserUniqueViolation, check_email_validation, get_user_slug, lock_email_claims,
    nfkc_email_eq, normalize_pronouns, should_check_filter, user_unique_violation,
    validate_forum_signature,
};
use super::{DISABLED_PASSWORD_HASH, UserService};
use crate::error::exn_any_error;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::user::{self, Entity as WikijumpUser};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService, ObjectScope};
use crate::services::blob::{BlobService, FinalizeAvatarUploadOutput};
use crate::services::email::{EmailService, EmailTokenService, check_email_nfkc};
use crate::services::moderation_review::ModerationReviewService;
use crate::services::{AliasService, PasswordService};
use crate::types::{AliasType, UserType};
use crate::types::{Maybe, Reference};
use crate::utils::contains_invisible_format_characters;
use crate::utils::now;
use sea_orm::{ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, Set};
use std::borrow::Cow;
use std::net::IpAddr;

impl UserService {
    pub async fn update(
        ctx: &ServiceContext<'_>,
        reference: Reference<'_>,
        ip_address: IpAddr,
        input: UpdateUserBody,
    ) -> Result<UpdateUserOutput> {
        use crate::services::audit::UserFields;

        let txn = ctx.transaction();
        let preliminary_user = Self::get_real(ctx, reference.clone())
            .await
            .or_raise(|| Error::new("failed to update user", ErrorType::User))?;
        let preliminary_email = match &input.email {
            Maybe::Set(email) => email.clone(),
            _ => preliminary_user.email.clone(),
        };
        if preliminary_user.user_type == UserType::Regular
            && !preliminary_email.is_empty()
            && (matches!(&input.email, Maybe::Set(_))
                || matches!(&input.email_verified, Maybe::Set(true)))
        {
            lock_email_claims(ctx, &preliminary_email)
                .await
                .or_raise(|| Error::new("failed to update user", ErrorType::User))?;
        }
        let user = Self::get_real_for_update(ctx, reference)
            .await
            .or_raise(|| Error::new("failed to update user", ErrorType::User))?;

        let make_error = || {
            Error::new(
                format!(
                    "failed to update user '{}' (ID {})",
                    user.slug, user.user_id,
                ),
                ErrorType::User,
            )
        };

        if input.require_unverified_email && user.email_verified_at.is_some() {
            bail!(Error::new(
                "cannot recover email, the current email is already verified",
                ErrorType::EmailVerification,
            ));
        }

        if let Some(expected_revision) = input.expected_user_revision
            && expected_revision != user.revision
        {
            bail!(Error::new(
                format!(
                    "user record changed since revision {expected_revision}; current revision is {}",
                    user.revision,
                ),
                ErrorType::UserRevisionConflict {
                    expected_revision,
                    current_revision: user.revision,
                },
            ));
        }

        if let Maybe::Set(Some(signature)) = &input.forum_signature {
            validate_forum_signature(signature)?;
        }

        {
            let mut previous_fields = UserFields::default();
            let mut changed_fields = UserFields::default();

            macro_rules! add_changed_field {
                ($field:ident) => {{
                    if let Maybe::Set(value) = &input.$field {
                        previous_fields.$field = Maybe::Set(&user.$field);
                        changed_fields.$field = Maybe::Set(value);
                    }
                }};
                (move $field:ident) => {{
                    if let Maybe::Set(value) = input.$field {
                        previous_fields.$field = Maybe::Set(user.$field);
                        changed_fields.$field = Maybe::Set(value);
                    }
                }};
                (ref $field:ident) => {{
                    if let Maybe::Set(value) = &input.$field {
                        previous_fields.$field = Maybe::Set(user.$field.as_deref());
                        changed_fields.$field = Maybe::Set(value.as_deref());
                    }
                }};
            }

            add_changed_field!(email);
            add_changed_field!(locales);

            if let Maybe::Set(value) = &input.color_scheme {
                previous_fields.color_scheme = Maybe::Set(user.color_scheme.as_str());
                changed_fields.color_scheme = Maybe::Set(value.as_str());
            }
            if let Maybe::Set(value) = &input.font_preference {
                previous_fields.font_preference =
                    Maybe::Set(user.font_preference.as_str());
                changed_fields.font_preference = Maybe::Set(value.as_str());
            }
            if let Maybe::Set(value) = &input.no_redirect {
                previous_fields.no_redirect = Maybe::Set(user.no_redirect);
                changed_fields.no_redirect = Maybe::Set(*value);
            }
            if let Maybe::Set(value) = &input.desktop_notifications_enabled {
                previous_fields.desktop_notifications_enabled =
                    Maybe::Set(user.desktop_notifications_enabled);
                changed_fields.desktop_notifications_enabled = Maybe::Set(*value);
            }
            if let Maybe::Set(value) = &input.notify_forum_replies {
                previous_fields.notify_forum_replies =
                    Maybe::Set(user.notify_forum_replies);
                changed_fields.notify_forum_replies = Maybe::Set(*value);
            }
            if let Maybe::Set(value) = &input.message_email_forwarding {
                previous_fields.message_email_forwarding =
                    Maybe::Set(user.message_email_forwarding.clone());
                changed_fields.message_email_forwarding =
                    Maybe::Set(value.as_str().to_owned());
            }
            if let Maybe::Set(value) = &input.notification_display_mode {
                previous_fields.notification_display_mode =
                    Maybe::Set(user.notification_display_mode.as_str());
                changed_fields.notification_display_mode = Maybe::Set(value.as_str());
            }
            add_changed_field!(ref real_name);
            add_changed_field!(ref pronouns);
            add_changed_field!(move birthday);
            add_changed_field!(ref location);
            add_changed_field!(ref biography);
            add_changed_field!(ref website);
            add_changed_field!(ref user_page);

            if let Maybe::Set(name) = &input.name {
                previous_fields.name = Maybe::Set(&user.name);
                changed_fields.name = Maybe::Set(name);

                let new_slug = get_user_slug(name, user.user_type);
                if user.slug != new_slug {
                    previous_fields.slug = Maybe::Set(Cow::Borrowed(&user.slug));
                    changed_fields.slug = Maybe::Set(Cow::Owned(new_slug));
                }
            }

            if let Maybe::Set(password) = &input.password {
                previous_fields.password =
                    Maybe::Set(user.password != DISABLED_PASSWORD_HASH);
                changed_fields.password = Maybe::Set(!password.is_empty());
            }

            if let Maybe::Set(blob_id) = &input.avatar_uploaded_blob_id {
                previous_fields.avatar = Maybe::Set(user.avatar_s3_hash.is_some());
                changed_fields.avatar = Maybe::Set(blob_id.is_some());
            }
            if let Maybe::Set(signature) = &input.forum_signature {
                previous_fields.forum_signature = Maybe::Set(
                    user.forum_signature
                        .as_deref()
                        .is_some_and(|value| !value.is_empty()),
                );
                changed_fields.forum_signature = Maybe::Set(
                    signature.as_deref().is_some_and(|value| !value.is_empty()),
                );
            }

            AuditService::log(
                ctx,
                ip_address,
                AuditEvent::UserUpdate {
                    user_id: user.user_id,
                    previous_fields,
                    changed_fields,
                },
            )
            .await
            .or_raise(make_error)?;
        }

        let should_check_filter =
            should_check_filter(input.bypass_filter, user.user_type, Some(user.user_id));

        let mut filter_flags = Vec::new();
        let mut model = user::ActiveModel {
            user_id: Set(user.user_id),
            ..Default::default()
        };

        if let Maybe::Set(name) = input.name {
            let flags = Self::update_name(
                ctx,
                name,
                &user,
                &mut model,
                should_check_filter,
                ip_address,
                input.bypass_filter,
            )
            .await
            .or_raise(make_error)?;
            filter_flags.extend(flags);
        }

        let updated_email = match &input.email {
            Maybe::Set(email) => email.clone(),
            _ => user.email.clone(),
        };
        let email_changed = updated_email != user.email;
        if let Maybe::Set(email) = input.email {
            if contains_invisible_format_characters(&email) {
                error!("User email contains invisible format characters");
                bail!(Error::new(
                    "cannot use email, it contains invisible format characters",
                    ErrorType::InvalidEmail,
                ));
            }
            check_email_nfkc(&email)?;

            if should_check_filter || input.bypass_filter {
                let flags = Self::run_email_filter(
                    ctx,
                    &email,
                    ObjectScope::User(user.user_id),
                    ip_address,
                    input.bypass_filter,
                )
                .await
                .or_raise(make_error)?;
                filter_flags.extend(flags);
            }

            if email_changed
                && !email.is_empty()
                && user.user_type == UserType::Regular
                && Self::verified_email_owner_exists(ctx, &email, Some(user.user_id))
                    .await
                    .or_raise(make_error)?
            {
                bail!(Error::new(
                    "cannot change email, another active user already owns it",
                    ErrorType::UserExists,
                ));
            }

            let email_validation_json =
                match EmailService::validate_when_available(ctx, &email)
                    .await
                    .or_raise(make_error)?
                {
                    Some(email_validation_output) => Some(
                        check_email_validation(&user.slug, &email_validation_output)
                            .or_raise(make_error)?,
                    ),
                    None => None,
                };

            model.email = Set(email);
            model.email_validation_at =
                Set(email_validation_json.as_ref().map(|_| now()));
            model.email_validation_info = Set(email_validation_json);

            if email_changed {
                model.email_verified_at = Set(None);
            }

            if email_changed {
                EmailTokenService::revoke_all_for_user(ctx, user.user_id)
                    .await
                    .or_raise(make_error)?;
            }
        }

        if let Maybe::Set(email_verified) = input.email_verified {
            if email_verified && email_changed {
                bail!(Error::new(
                    "cannot change and verify an email in the same update",
                    ErrorType::BadRequest,
                ));
            }

            if email_verified
                && matches!(user.user_type, UserType::Regular | UserType::Bot)
                && updated_email.is_empty()
            {
                bail!(Error::new(
                    "cannot verify email, the user has no email address set",
                    ErrorType::UserEmailEmpty,
                ));
            }

            let verified_owner_exists = email_verified
                && user.user_type == UserType::Regular
                && Self::verified_email_owner_exists(
                    ctx,
                    &updated_email,
                    Some(user.user_id),
                )
                .await
                .or_raise(make_error)?;
            let skip_conditional_verify =
                verified_owner_exists && input.verify_email_if_unclaimed;

            if verified_owner_exists && !input.verify_email_if_unclaimed {
                bail!(Error::new(
                    "cannot verify email, another active user already owns it",
                    ErrorType::UserExists,
                ));
            }

            if !skip_conditional_verify {
                if email_verified && user.user_type == UserType::Regular {
                    Self::displace_pending_email_claims(
                        ctx,
                        &updated_email,
                        user.user_id,
                    )
                    .await
                    .or_raise(make_error)?;
                }

                let timestamp = if email_verified { Some(now()) } else { None };
                model.email_verified_at = Set(timestamp);
            }
        }

        if let Maybe::Set(password) = input.password {
            let password_hash = match user.user_type {
                UserType::Regular if password.is_empty() => str!(DISABLED_PASSWORD_HASH),
                UserType::Regular => {
                    PasswordService::new_account_hash_with_config(ctx.config(), &password)
                        .await?
                }
                _ => PasswordService::new_hash_async(password.clone()).await?,
            };
            model.password = Set(password_hash);
        }

        if let Maybe::Set(locales) = input.locales {
            validate_locales(user.user_type, &locales)?;
            model.locales = Set(locales);
        }

        if let Maybe::Set(color_scheme) = input.color_scheme {
            model.color_scheme = Set(color_scheme);
        }

        if let Maybe::Set(font_preference) = input.font_preference {
            model.font_preference = Set(font_preference);
        }

        if let Maybe::Set(no_redirect) = input.no_redirect {
            model.no_redirect = Set(no_redirect);
        }

        if let Maybe::Set(desktop_notifications_enabled) =
            input.desktop_notifications_enabled
        {
            model.desktop_notifications_enabled = Set(desktop_notifications_enabled);
        }

        if let Maybe::Set(notify_forum_replies) = input.notify_forum_replies {
            model.notify_forum_replies = Set(notify_forum_replies);
        }

        if let Maybe::Set(message_email_forwarding) = input.message_email_forwarding {
            model.message_email_forwarding =
                Set(message_email_forwarding.as_str().to_owned());
        }
        if let Maybe::Set(notification_display_mode) = input.notification_display_mode {
            model.notification_display_mode = Set(notification_display_mode);
        }

        if let Maybe::Set(real_name) = input.real_name {
            model.real_name = Set(real_name);
        }

        if let Maybe::Set(pronouns) = input.pronouns {
            model.pronouns = Set(normalize_pronouns(pronouns)?);
        }

        if let Maybe::Set(birthday) = input.birthday {
            model.birthday = Set(birthday);
        }

        if let Maybe::Set(location) = input.location {
            model.location = Set(location);
        }

        if let Maybe::Set(biography) = input.biography {
            model.biography = Set(biography);
        }

        if let Maybe::Set(website) = input.website {
            model.website = Set(website);
        }

        if let Maybe::Set(user_page) = input.user_page {
            model.user_page = Set(user_page);
        }

        let avatar_changed = matches!(input.avatar_uploaded_blob_id, Maybe::Set(_));
        if let Maybe::Set(uploaded_blob_id) = input.avatar_uploaded_blob_id {
            let (s3_hash, tinyavatar_s3_hash) = match uploaded_blob_id {
                None => (None, None),
                Some(uploaded_blob_id) => {
                    let FinalizeAvatarUploadOutput {
                        avatar,
                        tinyavatar_s3_hash,
                    } = BlobService::finish_avatar_upload_with_tinyavatar(
                        ctx,
                        user.user_id,
                        &uploaded_blob_id,
                    )
                    .await
                    .or_raise(make_error)?;

                    (
                        Some(avatar.s3_hash.to_vec()),
                        tinyavatar_s3_hash.map(|hash| hash.to_vec()),
                    )
                }
            };

            model.avatar_s3_hash = Set(s3_hash);
            model.tinyavatar_s3_hash = Set(tinyavatar_s3_hash);
        }

        if let Maybe::Set(signature) = input.forum_signature {
            model.forum_signature = Set(signature.filter(|value| !value.is_empty()));
        }

        model.updated_at = Set(Some(now()));
        model.revision = Set(user.revision + 1);
        let new_user = match model.update(txn).await {
            Ok(user) => user,
            Err(error) => match user_unique_violation(&error) {
                Some(UserUniqueViolation::VerifiedEmail) => {
                    bail!(Error::new(
                        "cannot verify email, another active user already owns it",
                        ErrorType::UserExists,
                    ));
                }
                Some(UserUniqueViolation::Slug) => {
                    bail!(Error::new(
                        "cannot rename user, another user already has the slug",
                        ErrorType::UserExists,
                    ));
                }
                None => return Err(error).or_raise(make_error),
            },
        };
        if avatar_changed {
            Self::invalidate_avatar_cache(ctx, new_user.user_id)
                .await
                .or_raise(make_error)?;
        }

        if user.slug != new_user.slug {
            let (result1, result2) = join!(
                AliasService::verify(ctx, AliasType::User, &user.slug),
                AliasService::verify(ctx, AliasType::User, &new_user.slug),
            );
            raise_multiple!(result1, result2; make_error);
        }

        let content_flags = ModerationReviewService::commit_filter_flags(
            ctx,
            filter_flags,
            None,
            "user",
            &new_user.user_id.to_string(),
            ip_address,
        )
        .await
        .or_raise(make_error)?;

        Ok(UpdateUserOutput {
            user: new_user,
            content_flags,
        })
    }

    pub async fn update_unverified_email(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        email: String,
        ip_address: IpAddr,
    ) -> Result<bool> {
        let user = Self::get_real(ctx, Reference::Id(user_id)).await?;
        if user.user_type != UserType::Regular || user.email_verified_at.is_some() {
            return Ok(false);
        }

        match Self::update(
            ctx,
            Reference::Id(user_id),
            ip_address,
            UpdateUserBody {
                email: Maybe::Set(email),
                require_unverified_email: true,
                ..Default::default()
            },
        )
        .await
        {
            Ok(_) => Ok(true),
            Err(error)
                if exn_any_error(&error, |error| {
                    error.error_type == ErrorType::EmailVerification
                }) =>
            {
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }

    async fn displace_pending_email_claims(
        ctx: &ServiceContext<'_>,
        email: &str,
        keeper_user_id: i64,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let displaced = WikijumpUser::find()
            .filter(
                Condition::all()
                    .add(nfkc_email_eq(email))
                    .add(user::Column::UserType.eq(UserType::Regular))
                    .add(user::Column::EmailVerifiedAt.is_null())
                    .add(user::Column::DeletedAt.is_null())
                    .add(user::Column::UserId.ne(keeper_user_id)),
            )
            .all(txn)
            .await
            .or_raise(|| {
                Error::new("failed to list pending email claims", ErrorType::User)
            })?;

        for other in displaced {
            EmailTokenService::revoke_all_for_user(ctx, other.user_id)
                .await
                .or_raise(|| {
                    Error::new("failed to revoke displaced email tokens", ErrorType::User)
                })?;
            let model = user::ActiveModel {
                user_id: Set(other.user_id),
                email: Set(String::new()),
                email_verified_at: Set(None),
                email_validation_at: Set(None),
                email_validation_info: Set(None),
                updated_at: Set(Some(now())),
                revision: Set(other.revision + 1),
                ..Default::default()
            };
            model.update(txn).await.or_raise(|| {
                Error::new("failed to displace pending email claim", ErrorType::User)
            })?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests;
