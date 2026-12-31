/*
 * services/user/service/creation.rs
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
use super::super::structs::{
    ActivateUserFromWikidot, CreateUser, CreateUserOutput, UpdateUserBody, User,
};
use super::validation::{
    UserUniqueViolation, check_email_validation, check_user_name, get_user_slug,
    lock_email_claims, nfkc_email_eq, should_check_filter, user_unique_violation,
};
use super::{DISABLED_PASSWORD_HASH, UserService};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::known_user::{self, Entity as KnownUser, Model as KnownUserModel};
use crate::models::user::{self, Entity as WikijumpUser, Model as WikijumpUserModel};
use crate::models::wikidot_user::{
    self, Entity as WikidotUser, Model as WikidotUserModel,
};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService, ObjectScope};
use crate::services::email::{EmailService, check_email_nfkc};
use crate::services::moderation_review::ModerationReviewService;
use crate::services::{
    AliasService, PasswordService, RegistrationSpikeService, RelationService,
    SharedIpRegistrationService,
};
use crate::types::{AliasType, UserType};
use crate::types::{Maybe, Reference};
use crate::utils::contains_invisible_format_characters;
use crate::utils::now;
use crate::utils::regex_replace_in_place;
use sea_orm::{
    ActiveModelTrait, ActiveValue, ColumnTrait, Condition, EntityTrait, NotSet,
    QueryFilter, Set,
};

impl UserService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        input: CreateUser,
    ) -> Result<CreateUserOutput> {
        Self::create_internal(ctx, input, false).await
    }

    pub async fn import_wikidot(
        ctx: &ServiceContext<'_>,
        input: CreateUser,
    ) -> Result<CreateUserOutput> {
        Self::create_internal(ctx, input, true).await
    }

    async fn create_internal(
        ctx: &ServiceContext<'_>,
        CreateUser {
            user_type,
            mut name,
            email,
            locales,
            password,
            bypass_filter,
            bypass_email_verification,
            override_user_id,
            passcode: _,
            ip_address,
        }: CreateUser,
        reuse_existing_known_user: bool,
    ) -> Result<CreateUserOutput> {
        let txn = ctx.transaction();
        let slug = get_user_slug(&name, user_type);

        debug!("Normalizing user data (name '{name}', slug '{slug}')");
        let leading_trailing_regex = regex!(r"(^[\-\s]+)|([\-\s+]$)");
        regex_replace_in_place(&mut name, leading_trailing_regex, "");

        let make_error = || {
            Error::new(
                format!("failed to create user '{}' with email '{}'", slug, email),
                ErrorType::User,
            )
        };

        let user_id = match override_user_id {
            Some(0) => {
                error!(
                    "Caller attempted to create a user with ID 0, which is reserved (never a valid user ID)",
                );
                bail!(Error::new(
                    "cannot create user with ID 0, value is reserved",
                    ErrorType::BadRequest,
                ));
            }
            Some(user_id) => {
                info!("Attempting to create a user with an explicit ID");

                let known_user_exists = KnownUser::find_by_id(user_id)
                    .one(txn)
                    .await
                    .or_raise(make_error)?
                    .is_some();

                if known_user_exists {
                    if reuse_existing_known_user {
                        debug!("Reusing existing known_user entry for ID {user_id}");
                    } else {
                        bail!(Error::new(
                            format!(
                                "cannot create user with ID {user_id}, known_user entry already exists",
                            ),
                            ErrorType::BadRequest,
                        ));
                    }
                } else {
                    known_user::ActiveModel {
                        user_id: ActiveValue::Set(user_id),
                    }
                    .insert(txn)
                    .await
                    .or_raise(make_error)?;

                    debug!("Inserted foreign key entry into known_user for ID {user_id}");
                }
                user_id
            }
            None => {
                info!("Attempting to create user '{name}' ('{slug}') with sequence ID");
                Self::get_next_user_id(ctx).await.or_raise(make_error)?
            }
        };

        check_user_name(ctx.config(), &slug, &name)?;

        if contains_invisible_format_characters(&email) {
            error!("User email contains invisible format characters");
            bail!(Error::new(
                "cannot use email, it contains invisible format characters",
                ErrorType::InvalidEmail,
            ));
        }
        check_email_nfkc(&email)?;

        let mut filter_flags = Vec::new();
        if should_check_filter(bypass_filter, user_type, None) || bypass_filter {
            let object = ObjectScope::User(user_id);
            let (result1, result2) = join!(
                Self::run_name_filter(
                    ctx,
                    &name,
                    &slug,
                    object,
                    ip_address,
                    bypass_filter
                ),
                Self::run_email_filter(ctx, &email, object, ip_address, bypass_filter),
            );
            let (name_flags, email_flags) = raise_multiple!(result1, result2; make_error);
            filter_flags.extend(name_flags);
            filter_flags.extend(email_flags);
        }

        validate_locales(user_type, &locales).or_raise(make_error)?;

        match override_user_id {
            Some(user_id) => {
                let wikidot_user_id = i32::try_from(user_id).map_err(|_| {
                    Error::new(
                        format!(
                            "cannot create user with ID {user_id}, which does not fit in a Wikidot user ID"
                        ),
                        ErrorType::BadRequest,
                    )
                })?;
                let result = WikidotUser::find()
                    .filter(
                        Condition::all()
                            .add(wikidot_user::Column::UserId.eq(wikidot_user_id))
                            .add(wikidot_user::Column::IsDeleted.eq(false)),
                    )
                    .one(txn)
                    .await
                    .or_raise(make_error)?;

                if let Some(found_user) = result
                    && let Some(found_user_slug) = found_user.slug
                    && found_user_slug != slug
                    && !reuse_existing_known_user
                {
                    error!("Wikidot user exists with an incompatible user slug");
                    bail!(Error::new(
                        format!(
                            "cannot create user, a wikidot user with the same ID exists and has a different slug. ID is {}, Wikidot had slug '{}', request had slug '{}'",
                            user_id, found_user_slug, slug,
                        ),
                        ErrorType::UserExists,
                    ));
                }
            }

            None => {
                let result = WikidotUser::find()
                    .filter(
                        Condition::all()
                            .add(
                                Condition::any()
                                    .add(wikidot_user::Column::Name.eq(name.as_str()))
                                    .add(wikidot_user::Column::Slug.eq(slug.as_str())),
                            )
                            .add(wikidot_user::Column::IsDeleted.eq(false)),
                    )
                    .one(txn)
                    .await
                    .or_raise(make_error)?;

                if let Some(found_user) = result {
                    error!(
                        "Wikidot user with conflicting name or slug already exists, cannot create"
                    );
                    error!("Checked name '{name}', slug '{slug}', found {found_user:#?}");
                    bail!(Error::new(
                        format!(
                            "cannot create user, a wikidot user with a conflicting name or slug exists. checked name '{}', slug '{}', found user '{}' (ID {})",
                            name,
                            slug,
                            found_user
                                .slug
                                .expect("No wikidot slug on non-deleted user"),
                            found_user.user_id,
                        ),
                        ErrorType::UserExists,
                    ));
                }
            }
        }

        let result = WikijumpUser::find()
            .filter(
                Condition::all()
                    .add(
                        Condition::any()
                            .add(user::Column::Name.eq(name.as_str()))
                            .add(user::Column::Slug.eq(slug.as_str())),
                    )
                    .add(user::Column::DeletedAt.is_null()),
            )
            .one(txn)
            .await
            .or_raise(make_error)?;

        if let Some(found_user) = result {
            error!("User with conflicting name or slug already exists, cannot create");
            bail!(Error::new(
                format!(
                    "cannot create user, another with a conflicting name or slug already exists. checked name '{}', slug '{}', found user '{}' (ID {})",
                    name, slug, found_user.slug, found_user.user_id,
                ),
                ErrorType::UserExists,
            ));
        }

        if !reuse_existing_known_user
            && matches!(user_type, UserType::Regular | UserType::Bot)
        {
            Self::check_slug_confusable(ctx, &slug, None)
                .await
                .or_raise(make_error)?;
        }

        if matches!(user_type, UserType::Regular | UserType::Bot) && email.is_empty() {
            error!("Attempting to create user with empty email");
            bail!(Error::new(
                "cannot create user, no email was specified",
                ErrorType::UserEmailEmpty
            ));
        }

        let alias_exists = AliasService::exists(ctx, AliasType::User, &slug)
            .await
            .or_raise(make_error)?;

        if alias_exists {
            error!("User alias with conflicting slug already exists, cannot create");
            error!("Checked slug '{slug}'");
            bail!(Error::new(
                "cannot create user, another with a conflicting user slug alias already exists",
                ErrorType::UserExists,
            ));
        }

        let password = match user_type {
            UserType::Regular => {
                info!("Creating regular user '{slug}' with password");
                if password.is_empty() {
                    str!(DISABLED_PASSWORD_HASH)
                } else {
                    PasswordService::new_account_hash_with_config(ctx.config(), &password)
                        .await
                        .or_raise(make_error)?
                }
            }
            UserType::System | UserType::Site => {
                info!("Creating site or system user '{slug}'");

                if !password.is_empty() {
                    warn!("Password was specified for site or system user");
                    bail!(Error::new(
                        "password should not be specified for site or system users",
                        ErrorType::BadRequest,
                    ));
                }

                str!(DISABLED_PASSWORD_HASH)
            }
            UserType::Bot => {
                info!("Creating bot user '{slug}'");
                if password.is_empty() {
                    str!(DISABLED_PASSWORD_HASH)
                } else {
                    PasswordService::new_hash(&password).or_raise(make_error)?
                }
            }
            UserType::Memorial => {
                bail!(Error::new(
                    "cannot directly create a memorial user; convert an existing regular user instead",
                    ErrorType::BadRequest,
                ));
            }
        };

        let (email_validation_json, email_validation_at) =
            if !bypass_email_verification && !email.is_empty() {
                match EmailService::validate_when_available(ctx, &email)
                    .await
                    .or_raise(make_error)?
                {
                    Some(email_validation_output) => {
                        let email_validation_json =
                            check_email_validation(&slug, &email_validation_output)
                                .or_raise(make_error)?;

                        (Some(email_validation_json), Some(now()))
                    }
                    None => (None, None),
                }
            } else {
                (None, None)
            };

        if user_type == UserType::Regular {
            lock_email_claims(ctx, &email).await.or_raise(make_error)?;
            let condition = Condition::all()
                .add(nfkc_email_eq(&email))
                .add(user::Column::UserType.eq(UserType::Regular))
                .add(user::Column::EmailVerifiedAt.is_not_null())
                .add(user::Column::DeletedAt.is_null());

            let result = WikijumpUser::find()
                .filter(condition)
                .one(txn)
                .await
                .or_raise(make_error)?;

            if result.is_some() {
                error!("User with conflicting email already exists, cannot create");
                bail!(Error::new(
                    "cannot create user, another with a conflicting email already exists",
                    ErrorType::UserExists,
                ));
            }
        }

        let user = user::ActiveModel {
            user_id: Set(user_id),
            user_type: Set(user_type),
            name: Set(name),
            slug: Set(slug.clone()),
            name_changes_left: Set(ctx.config().default_name_changes),
            email: Set(email.clone()),
            email_verified_at: Set(None),
            email_validation_info: Set(email_validation_json),
            email_validation_at: Set(email_validation_at),
            password: Set(password),
            multi_factor_secret: Set(None),
            multi_factor_recovery_codes: Set(None),
            locales: Set(locales),
            avatar_s3_hash: Set(None),
            tinyavatar_s3_hash: Set(None),
            real_name: Set(None),
            pronouns: Set(None),
            birthday: Set(None),
            biography: Set(None),
            website: Set(None),
            user_page: Set(None),
            analytics_opt_out: Set(false),
            data_processing_consent_at: Set(None),
            privacy_policy_version: Set(None),
            created_at: Set(now()),
            updated_at: Set(None),
            deleted_at: Set(None),
            ..Default::default()
        };

        let user_id = match WikijumpUser::insert(user).exec(txn).await {
            Ok(insert_result) => insert_result.last_insert_id,
            Err(error) => match user_unique_violation(&error) {
                Some(UserUniqueViolation::Slug) => {
                    error!(
                        "User with conflicting name or slug already exists, cannot create"
                    );
                    bail!(Error::new(
                        format!(
                            "cannot create user, another with a conflicting name or slug already exists. checked slug '{}'",
                            slug,
                        ),
                        ErrorType::UserExists,
                    ));
                }
                Some(UserUniqueViolation::VerifiedEmail) => {
                    error!("User with conflicting email already exists, cannot create");
                    bail!(Error::new(
                        "cannot create user, another with a conflicting email already exists",
                        ErrorType::UserExists,
                    ));
                }
                None => return Err(error).or_raise(make_error),
            },
        };

        AuditService::log(ctx, ip_address, AuditEvent::UserCreate { user_id })
            .await
            .or_raise(make_error)?;

        if user_type == UserType::Regular && !reuse_existing_known_user {
            RelationService::carry_over_site_bans(ctx, user_id, &email, ip_address)
                .await
                .or_raise(make_error)?;
        }

        let content_flags = ModerationReviewService::commit_filter_flags(
            ctx,
            filter_flags,
            None,
            "user",
            &user_id.to_string(),
            ip_address,
        )
        .await
        .or_raise(make_error)?;

        if user_type == UserType::Regular {
            RegistrationSpikeService::check_and_flag_registration(
                ctx, user_id, ip_address,
            )
            .await
            .or_raise(make_error)?;
            SharedIpRegistrationService::check_and_notify(ctx, user_id, ip_address)
                .await
                .or_raise(make_error)?;
        }

        Ok(CreateUserOutput {
            user_id,
            slug,
            content_flags,
        })
    }

    pub async fn activate_from_wikidot(
        ctx: &ServiceContext<'_>,
        ActivateUserFromWikidot {
            user_id,
            user_type,
            email,
            locales,
            password,
            bypass_filter,
            bypass_email_verification,
            ip_address,
        }: ActivateUserFromWikidot,
    ) -> Result<WikijumpUserModel> {
        if !matches!(user_type, UserType::Regular | UserType::Bot) {
            bail!(Error::new(
                format!("illegal type for wikidot user import: {}", user_type),
                ErrorType::DatabaseImport,
            ));
        }

        let make_error = || {
            Error::new(
                format!("failed to import user ID {} from wikidot", user_id),
                ErrorType::DatabaseImport,
            )
        };

        let existing_user = Self::get(ctx, Reference::Id(user_id))
            .await
            .or_raise(make_error)?;

        let WikidotUserModel {
            user_id: _,
            created_at,
            fetched_at,
            is_deleted,
            name,
            slug,
            avatar_s3_hash,
            real_name,
            gender,
            birthday,
            location,
            biography,
            website,
            karma,
            is_pro,
        } = match existing_user {
            User::Wikidot(user) => *user,
            User::Wikijump(user) => {
                bail!(Error::new(
                    format!(
                        "cannot import wikidot user ID {}, wikijump user '{}' (slug '{}') already exists",
                        user_id, user.name, user.slug,
                    ),
                    ErrorType::DatabaseImport
                ));
            }
        };

        let (name, slug) = match (name, slug) {
            (Some(name), Some(slug)) => (name, slug),
            _ => {
                bail!(Error::new(
                    format!("cannot import wikidot user ID {}, is deleted", user_id),
                    ErrorType::DatabaseImport,
                ));
            }
        };

        assert!(
            !is_deleted,
            "Wikidot user ID {} is marked as deleted after name check",
            user_id,
        );
        info!(
            "Fetched wikidot user '{}' (ID {}, slug '{}'), created at {}, fetched at {}, karma level {}, {} account",
            name,
            user_id,
            slug,
            created_at,
            fetched_at,
            karma,
            if is_pro { "pro" } else { "free" },
        );

        AuditService::log(ctx, ip_address, AuditEvent::UserActivateWikidot { user_id })
            .await
            .or_raise(make_error)?;

        Self::import_wikidot(
            ctx,
            CreateUser {
                user_type,
                name,
                email,
                locales,
                password,
                bypass_filter,
                bypass_email_verification,
                override_user_id: Some(user_id),
                passcode: None,
                ip_address,
            },
        )
        .await
        .or_raise(make_error)?;

        let updated_user = Self::update(
            ctx,
            Reference::Id(user_id),
            ip_address,
            UpdateUserBody {
                expected_user_revision: None,
                name: Maybe::Unset,
                email: Maybe::Unset,
                email_verified: Maybe::Unset,
                password: Maybe::Unset,
                locales: Maybe::Unset,
                color_scheme: Maybe::Unset,
                font_preference: Maybe::Unset,
                no_redirect: Maybe::Unset,
                desktop_notifications_enabled: Maybe::Unset,
                notify_forum_replies: Maybe::Unset,
                message_email_forwarding: Maybe::Unset,
                notification_display_mode: Maybe::Unset,

                avatar_uploaded_blob_id: Maybe::Unset,
                forum_signature: Maybe::Unset,

                real_name: Maybe::Set(real_name),
                pronouns: Maybe::Set(gender),
                birthday: Maybe::Set(birthday),
                location: Maybe::Set(location),
                biography: Maybe::Set(biography),
                website: Maybe::Set(website),

                user_page: Maybe::Unset,

                bypass_filter,
                verify_email_if_unclaimed: false,
                require_unverified_email: false,
            },
        )
        .await
        .or_raise(make_error)?;

        let model = user::ActiveModel {
            user_id: Set(user_id),
            created_at: Set(created_at),
            avatar_s3_hash: Set(avatar_s3_hash),
            tinyavatar_s3_hash: Set(None),
            revision: Set(updated_user.revision + 1),
            ..Default::default()
        };

        let txn = ctx.transaction();
        let new_user = model.update(txn).await.or_raise(make_error)?;
        Self::invalidate_avatar_cache(ctx, user_id)
            .await
            .or_raise(make_error)?;
        Ok(new_user)
    }

    pub(crate) async fn insert_known_user_id(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let model = known_user::ActiveModel {
            user_id: Set(user_id),
        };

        KnownUser::insert(model)
            .on_conflict_do_nothing()
            .exec(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to insert user ID {user_id} into known_user"),
                    ErrorType::User,
                )
            })?;

        Ok(())
    }

    async fn get_next_user_id(ctx: &ServiceContext<'_>) -> Result<i64> {
        let txn = ctx.transaction();
        let KnownUserModel { user_id } = known_user::ActiveModel { user_id: NotSet }
            .insert(txn)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to insert into known_user and get next ID in sequence",
                    ErrorType::User,
                )
            })?;

        debug!("Got next user ID {user_id} in sequence from known_user");
        Ok(user_id)
    }
}

#[cfg(test)]
mod tests;
