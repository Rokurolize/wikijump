use crate::services::anonymization::{
    AnonymizationService, AnonymizePagesInput, AnonymizePagesOutput, AnonymizeUserInput,
    AnonymizeUserOutput,
};
use crate::services::permission::PermissionService;
use crate::services::relation::{
    RemoveUserCustodian, UserCustodian, UserCustodianMetadata,
};
/*
 * endpoints/user.rs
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
use crate::constants::ADMIN_USER_ID;
use crate::models::user::Model as UserModel;
use crate::models::wikidot_user::Entity as WikidotUser;
use crate::services::authentication::AuthenticateUser;
use crate::services::email::{
    EmailService, EmailTokenPurpose, EmailTokenService, IssueEmailToken,
    IssueEmailTokenOutcome,
};
use crate::services::user::{
    ActivateUserFromWikidot, CreateUser, CreateUserOutput, DeleteUser, GetUser,
    GetUserOutput, IssuedWikidotClaimToken, UpdateUser, User, UserOutput,
    WikidotClaimService, WikidotProfileChallengeVerifier, WikidotProofKind,
    WikijumpUserOutput,
};
use crate::services::user_contributions::{
    ListUserContributionsInput, ListUserContributionsOutput, UserContributionsService,
};
use crate::services::user_merge::{
    GetUserMergeHistoryInput, MergeUserAccountsInput, MergeUserAccountsOutput,
    ResolveCanonicalUserInput, ResolveCanonicalUserOutput, UserMergeHistoryOutput,
    UserMergeService,
};
use crate::services::{
    AuthenticationAttemptService, AuthenticationService, MutationAuthorization,
    PasswordService, PlatformSettingsService, RegistrationChallengeService,
    SessionService,
};

const REGISTER_IP_WINDOW_SECONDS: i64 = 3600;
const REGISTER_GLOBAL_WINDOW_SECONDS: i64 = 3600;

#[derive(Deserialize, Debug, Clone)]
struct CreateUserRequest {
    #[serde(flatten)]
    user: CreateUser,
    #[serde(default)]
    registration_proof: Option<String>,
}

use crate::types::{AliasType, Maybe, Reference, UserType};
use sea_orm::EntityTrait;
use std::net::IpAddr;

pub async fn user_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CreateUserOutput> {
    info!("Creating new regular user");
    let request: CreateUserRequest = parse!(params, User);
    let registration_proof = request.registration_proof;
    let input = request.user;

    let privileged_creation = input.user_type != UserType::Regular
        || input.bypass_filter
        || input.bypass_email_verification
        || input.override_user_id.is_some();
    if privileged_creation {
        MutationAuthorization::require_platform_staff(ctx, "privileged user creation")?;
    } else {
        check_registration_rate_limit(ctx, &input.ip_address.to_string()).await?;

        if PlatformSettingsService::effective_registration_challenge_required(ctx).await?
        {
            RegistrationChallengeService::consume_proof(
                ctx,
                registration_proof.as_deref(),
                input.ip_address,
            )
            .await?;
        }

        if !PlatformSettingsService::effective_allow_registration(ctx).await? {
            let consumed = match input
                .passcode
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(passcode) => {
                    PlatformSettingsService::consume_passcode(ctx, passcode).await?
                }
                None => None,
            };

            if consumed.is_none() {
                ctx.commit_expected_authentication_rejection();
                return Err(Error::new(
                    "user registration is disabled on this instance",
                    ErrorType::PermissionDenied,
                )
                .into());
            }
        }
    }

    UserService::create(ctx, input)
        .await
        .or_raise(|| Error::new("failed to create user", ErrorType::User))
}

async fn check_registration_rate_limit(
    ctx: &ServiceContext<'_>,
    ip_address: &str,
) -> Result<()> {
    let ip_cap = ctx.config().register_ip_max_attempts;
    let global_cap = ctx.config().register_global_max_attempts;
    let make_error =
        || Error::new("failed to check registration rate limit", ErrorType::User);

    if ip_cap > 0 {
        let ip_allowed = AuthenticationAttemptService::reserve(
            ctx,
            &AuthenticationAttemptService::register_ip_bucket(ip_address),
            ip_cap,
            REGISTER_IP_WINDOW_SECONDS,
        )
        .await
        .or_raise(make_error)?;
        if !ip_allowed {
            ctx.commit_expected_authentication_rejection();
            bail!(Error::new(
                "too many account registrations, try again later",
                ErrorType::RateLimited,
            ));
        }
    }

    if global_cap > 0 {
        let global_allowed = AuthenticationAttemptService::reserve(
            ctx,
            &AuthenticationAttemptService::register_global_bucket(),
            global_cap,
            REGISTER_GLOBAL_WINDOW_SECONDS,
        )
        .await
        .or_raise(make_error)?;
        if !global_allowed {
            ctx.commit_expected_authentication_rejection();
            bail!(Error::new(
                "too many account registrations, try again later",
                ErrorType::RateLimited,
            ));
        }
    }

    Ok(())
}

pub async fn user_import(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<CreateUserOutput> {
    let input: CreateUser = parse!(params, User);
    let Some(user_id) = input.override_user_id else {
        return Err(Error::new(
            "Wikidot user import requires override_user_id",
            ErrorType::BadRequest,
        )
        .into());
    };

    let wikidot_user_id = i32::try_from(user_id).map_err(|_| {
        Error::new(
            format!("Wikidot user ID {user_id} is outside the importable range"),
            ErrorType::BadRequest,
        )
    })?;

    MutationAuthorization::require_platform_staff(ctx, "Wikidot user import")?;

    let make_error = || {
        Error::new(
            format!("failed to import Wikidot user ID {user_id}"),
            ErrorType::User,
        )
    };

    match WikidotUser::find_by_id(wikidot_user_id)
        .one(ctx.transaction())
        .await
        .or_raise(make_error)?
    {
        Some(user) if !user.is_deleted => {
            info!("Importing Wikidot user ID {user_id} into a Wikijump account");
            UserService::import_wikidot(ctx, input)
                .await
                .or_raise(make_error)
        }
        Some(_) => Err(Error::new(
            format!("cannot import deleted Wikidot user ID {user_id}"),
            ErrorType::User,
        )
        .into()),
        None => Err(Error::new(
            format!("cannot import missing Wikidot user ID {user_id}"),
            ErrorType::User,
        )
        .into()),
    }
}

pub async fn user_activate_from_wikidot(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserModel> {
    info!("Activating a new user from a Wikidot user record");
    MutationAuthorization::require_platform_staff(ctx, "Wikidot user activation")?;
    let input: ActivateUserFromWikidot = parse!(params, User);
    UserService::activate_from_wikidot(ctx, input)
        .await
        .or_raise(|| {
            Error::new(
                "failed to create a Wikijump user by activating a Wikidot user record",
                ErrorType::User,
            )
        })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IssueWikidotClaimInput {
    wikidot_user_id: i64,
    ip_address: IpAddr,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartWikidotClaimChallengeInput {
    wikidot_user_id: i64,
    proof_kind: WikidotProofKind,
    ip_address: IpAddr,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VerifyWikidotClaimChallengeInput {
    token: String,
    ip_address: IpAddr,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SelfActivateFromWikidotInput {
    claim_token: String,
    email: String,
    locales: Vec<String>,
    password: String,
    ip_address: IpAddr,
}

pub async fn wikidot_claim_issue(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<IssuedWikidotClaimToken> {
    MutationAuthorization::require_platform_staff(ctx, "Wikidot claim token issuance")?;
    let input: IssueWikidotClaimInput = parse!(params, User);
    WikidotClaimService::issue_staff_claim(ctx, input.wikidot_user_id, input.ip_address)
        .await
}

pub async fn wikidot_claim_challenge_start(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<IssuedWikidotClaimToken> {
    let input: StartWikidotClaimChallengeInput = parse!(params, User);
    check_registration_rate_limit(ctx, &input.ip_address.to_string()).await?;
    if !PlatformSettingsService::effective_allow_wikidot_db_import(ctx).await? {
        ctx.commit_expected_authentication_rejection();
        return Err(Error::new(
            "importing Wikidot users from the database is disabled on this instance",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    WikidotClaimService::start_challenge(
        ctx,
        input.wikidot_user_id,
        input.proof_kind,
        input.ip_address,
    )
    .await
}

pub async fn wikidot_claim_challenge_verify(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<WikidotProofKind> {
    let input: VerifyWikidotClaimChallengeInput = parse!(params, User);
    check_registration_rate_limit(ctx, &input.ip_address.to_string()).await?;
    if !PlatformSettingsService::effective_allow_wikidot_db_import(ctx).await? {
        ctx.commit_expected_authentication_rejection();
        return Err(Error::new(
            "importing Wikidot users from the database is disabled on this instance",
            ErrorType::PermissionDenied,
        )
        .into());
    }
    let verifier = WikidotProfileChallengeVerifier::default();
    WikidotClaimService::verify_challenge(ctx, &input.token, &verifier).await
}

pub async fn user_self_activate_from_wikidot(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserModel> {
    info!("Self-service activating a Wikijump user from a Wikidot user record");
    let input: SelfActivateFromWikidotInput = parse!(params, User);
    check_registration_rate_limit(ctx, &input.ip_address.to_string()).await?;
    if !PlatformSettingsService::effective_allow_wikidot_db_import(ctx).await? {
        ctx.commit_expected_authentication_rejection();
        return Err(Error::new(
            "importing Wikidot users from the database is disabled on this instance",
            ErrorType::PermissionDenied,
        )
        .into());
    }

    let redeemed = WikidotClaimService::redeem(ctx, &input.claim_token).await?;
    let user = UserService::activate_from_wikidot(
        ctx,
        ActivateUserFromWikidot {
            user_id: redeemed.wikidot_user_id,
            user_type: UserType::Regular,
            email: input.email,
            locales: input.locales,
            password: input.password,
            bypass_filter: false,
            bypass_email_verification: false,
            ip_address: input.ip_address,
        },
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to self-activate a Wikijump user from a Wikidot user record",
            ErrorType::User,
        )
    })?;

    if let IssueEmailTokenOutcome::Issued(issued) = EmailTokenService::issue(
        ctx,
        IssueEmailToken {
            user_id: user.user_id,
            email: user.email.clone(),
            purpose: EmailTokenPurpose::VerifyEmail,
            ip_address: input.ip_address,
        },
    )
    .await
    .or_raise(|| {
        Error::new(
            "failed to issue verification email for activated Wikidot user",
            ErrorType::Email,
        )
    })? {
        EmailService::send_token_email(
            ctx,
            &user.email,
            EmailTokenPurpose::VerifyEmail,
            &issued,
            &user.locales,
        )
        .await;
    }

    Ok(user)
}

pub async fn user_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<GetUserOutput>> {
    let GetUser { user: reference } = parse!(params, User);

    let make_error = || Error::new("failed to get user", ErrorType::User);
    let user = UserService::get_optional(ctx, reference)
        .await
        .or_raise(make_error)?;

    let viewer_user_id = ctx.request().user_id;

    match user {
        None => Ok(None),

        Some(User::Wikijump(user)) => {
            let aliases = AliasService::get_all(ctx, AliasType::User, user.user_id)
                .await
                .or_raise(make_error)?;

            Ok(Some(GetUserOutput {
                user: UserOutput::new(User::Wikijump(user), viewer_user_id),
                aliases,
            }))
        }

        Some(user) => Ok(Some(GetUserOutput {
            user: UserOutput::new(user, viewer_user_id),
            aliases: vec![],
        })),
    }
}

pub async fn user_edit(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<WikijumpUserOutput> {
    let UpdateUser {
        user: reference,
        ip_address,
        body,
        current_password,
    } = parse!(params, User);

    let target = UserService::get_real(ctx, reference)
        .await
        .or_raise(|| Error::new("failed to authorize user update", ErrorType::User))?;
    let actor_user_id = MutationAuthorization::require_self_or_platform_staff(
        ctx,
        target.user_id,
        "update this user",
    )?;
    if actor_user_id != ADMIN_USER_ID
        && (body.email_verified.is_set() || body.bypass_filter || body.password.is_set())
    {
        return Err(Error::new(
            "only platform staff may set user verification, filter bypass or password fields",
            ErrorType::PermissionDenied,
        )
        .into());
    }

    let email_changing = match &body.email {
        Maybe::Set(new_email) => {
            !new_email.trim().eq_ignore_ascii_case(target.email.trim())
        }
        _ => false,
    };
    if email_changing && actor_user_id == target.user_id && actor_user_id != ADMIN_USER_ID
    {
        let proof = current_password
            .as_deref()
            .map(str::trim)
            .filter(|proof| !proof.is_empty())
            .ok_or_else(|| {
                Error::new(
                    "current password verification failed",
                    ErrorType::InvalidAuthentication,
                )
            })?;
        PasswordService::verify(ctx, proof, &target.password)
            .await
            .map_err(|_| {
                Error::new(
                    "current password verification failed",
                    ErrorType::InvalidAuthentication,
                )
            })?;
    }

    info!("Updating user ID {}", target.user_id);
    let updated =
        UserService::update(ctx, Reference::Id(target.user_id), ip_address, body)
            .await
            .or_raise(|| Error::new("failed to update user", ErrorType::User))?;

    let content_flags = updated.content_flags.clone();
    Ok(WikijumpUserOutput::new(updated.user, ctx.request().user_id)
        .with_content_flags(content_flags))
}

pub async fn user_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<WikijumpUserOutput> {
    let DeleteUser {
        user: reference,
        ip_address,
    } = parse!(params, User);
    let target = UserService::get_real(ctx, reference)
        .await
        .or_raise(|| Error::new("failed to authorize user deletion", ErrorType::User))?;
    let deleting_user_id = MutationAuthorization::require_self_or_platform_staff(
        ctx,
        target.user_id,
        "delete this user",
    )?;

    info!("Deleting user ID {}", target.user_id);
    let deleted = UserService::delete(
        ctx,
        Reference::Id(target.user_id),
        deleting_user_id,
        ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to delete user", ErrorType::User))?;

    SessionService::invalidate_all(ctx, target.user_id)
        .await
        .or_raise(|| {
            Error::new(
                "failed to revoke sessions for deleted user",
                ErrorType::Session,
            )
        })?;

    Ok(WikijumpUserOutput::new(deleted, ctx.request().user_id))
}

pub async fn user_add_name_change(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<i16> {
    let GetUser { user: reference } = parse!(params, User);
    let make_error = || Error::new("failed to add name change to user", ErrorType::User);

    MutationAuthorization::require_platform_staff(
        ctx,
        "granting a user name-change token",
    )?;

    info!("Adding user name change token to {reference:?}");

    let user = UserService::get_real(ctx, reference)
        .await
        .or_raise(make_error)?;

    UserService::add_name_change_token(ctx, &user)
        .await
        .or_raise(make_error)
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct ChangeUserPassword {
    current_password: String,
    new_password: String,
    ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone)]
pub struct ChangeUserPasswordOutput {
    pub password_changed: bool,
    pub other_sessions_revoked: u64,
}

pub async fn user_password_change(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ChangeUserPasswordOutput> {
    let ChangeUserPassword {
        current_password,
        new_password,
        ip_address,
    } = parse!(params, User);
    let session = ctx
        .request()
        .user_session()
        .or_raise(|| {
            Error::new(
                "changing a password requires a signed-in session",
                ErrorType::PermissionDenied,
            )
        })?
        .clone();
    let user = UserService::get_real(ctx, Reference::Id(session.user_id))
        .await
        .or_raise(|| Error::new("failed to load the signed-in user", ErrorType::User))?;

    let authenticated = AuthenticationService::auth_password(
        ctx,
        AuthenticateUser {
            name_or_email: user.name.clone(),
            password: current_password.clone(),
        },
        ip_address,
    )
    .await?;
    if authenticated.user_id != user.user_id {
        bail!(Error::new(
            "the current password belongs to another account",
            ErrorType::InvalidAuthentication,
        ));
    }

    info!("Changing the password of user ID {}", user.user_id);
    let outcome = UserService::change_password(
        ctx,
        user.user_id,
        &current_password,
        &session.session_token,
        new_password,
        ip_address,
    )
    .await?;

    Ok(ChangeUserPasswordOutput {
        password_changed: outcome.password_changed,
        other_sessions_revoked: outcome.other_sessions_revoked,
    })
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct AdminResetUserPasswordInput<'a> {
    user: Reference<'a>,
    new_password: String,
    ip_address: IpAddr,
}

pub async fn user_admin_reset_password(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<crate::services::user::AdminResetPasswordOutcome> {
    let actor_user_id = MutationAuthorization::require_platform_staff(
        ctx,
        "reset another user's password",
    )?;
    let input: AdminResetUserPasswordInput<'_> = parse!(params, User);

    info!(
        "Platform admin user ID {} resetting password for {:?}",
        actor_user_id, input.user,
    );

    UserService::admin_reset_password(
        ctx,
        actor_user_id,
        input.user,
        input.new_password,
        input.ip_address,
    )
    .await
}

pub async fn user_anonymize_pages(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<AnonymizePagesOutput> {
    let input: AnonymizePagesInput = parse!(params, Page);
    MutationAuthorization::require_matching_actor(
        ctx,
        input.actor_user_id,
        "anonymize pages",
    )?;
    let is_platform_staff = input.actor_user_id == ADMIN_USER_ID;
    if !is_platform_staff {
        let is_site_admin = PermissionService::check_user_can_access_admin(
            ctx,
            Some(input.actor_user_id),
            input.site_id,
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to check site admin permission for page anonymization",
                ErrorType::Page,
            )
        })?;
        if !is_site_admin {
            bail!(Error::new(
                "anonymizing pages requires site administrator or platform staff permissions",
                ErrorType::PermissionDenied,
            ));
        }
    }
    AnonymizationService::anonymize_pages(ctx, input).await
}

pub async fn user_anonymize_account(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<AnonymizeUserOutput> {
    let mut input: AnonymizeUserInput = parse!(params, User);
    input.actor_user_id =
        MutationAuthorization::require_platform_staff(ctx, "anonymize user account")?;
    AnonymizationService::anonymize_user(ctx, input).await
}

#[derive(Deserialize, Debug, Clone)]
struct ConvertMemorialInput {
    user_id: i64,
    ip_address: IpAddr,
}

pub async fn user_convert_memorial(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserModel> {
    let actor_user_id = MutationAuthorization::require_platform_staff(
        ctx,
        "convert user account to memorial",
    )?;
    let input: ConvertMemorialInput = parse!(params, User);
    UserService::convert_to_memorial(
        ctx,
        Reference::Id(input.user_id),
        actor_user_id,
        input.ip_address,
    )
    .await
}

#[derive(Deserialize, Debug, Clone)]
struct UserCustodianAddInput {
    managed_user_id: i64,
    custodian_user_id: i64,
    #[serde(default)]
    note: String,
}

#[derive(Deserialize, Debug, Clone)]
struct UserCustodianRemoveInput {
    managed_user_id: i64,
    custodian_user_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
struct UserCustodianListInput {
    managed_user_id: i64,
}

pub async fn user_custodian_add(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let actor_user_id =
        MutationAuthorization::require_platform_staff(ctx, "add user custodian")?;
    let input: UserCustodianAddInput = parse!(params, User);
    let managed = UserService::get_real(ctx, Reference::Id(input.managed_user_id))
        .await
        .or_raise(|| Error::new("failed to load managed user", ErrorType::User))?;
    let custodian = UserService::get_real(ctx, Reference::Id(input.custodian_user_id))
        .await
        .or_raise(|| Error::new("failed to load custodian user", ErrorType::User))?;
    RelationService::add_user_custodian(
        ctx,
        &managed,
        &custodian,
        actor_user_id,
        &UserCustodianMetadata { note: input.note },
    )
    .await
}

pub async fn user_custodian_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let actor_user_id =
        MutationAuthorization::require_platform_staff(ctx, "remove user custodian")?;
    let input: UserCustodianRemoveInput = parse!(params, User);
    RelationService::remove_user_custodian(
        ctx,
        RemoveUserCustodian {
            managed_user_id: input.managed_user_id,
            custodian_user_id: input.custodian_user_id,
            removed_by: actor_user_id,
        },
    )
    .await
    .or_raise(|| Error::new("failed to remove user custodian", ErrorType::User))?;
    Ok(())
}

pub async fn user_custodian_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<UserCustodian>> {
    let input: UserCustodianListInput = parse!(params, User);
    let actor = ctx.request().user_id.ok_or_else(|| {
        Error::new(
            "listing user custodians requires authentication",
            ErrorType::NotAuthenticated,
        )
    })?;
    if actor != ADMIN_USER_ID && actor != input.managed_user_id {
        bail!(Error::new(
            "user does not have permission to list custodians for this account",
            ErrorType::PermissionDenied,
        ));
    }
    RelationService::get_custodians_for_user(ctx, input.managed_user_id).await
}

pub async fn user_merge_accounts(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MergeUserAccountsOutput> {
    let actor_user_id =
        MutationAuthorization::require_platform_staff(ctx, "merge user accounts")?;
    let mut input: MergeUserAccountsInput = parse!(params, User);
    input.actor_user_id = actor_user_id;
    UserMergeService::merge_accounts(ctx, input).await
}

pub async fn user_merge_history(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserMergeHistoryOutput> {
    let input: GetUserMergeHistoryInput = parse!(params, User);
    let actor = ctx.request().user_id.ok_or_else(|| {
        Error::new(
            "viewing user merge history requires authentication",
            ErrorType::NotAuthenticated,
        )
    })?;
    if actor != ADMIN_USER_ID && actor != input.user_id {
        bail!(Error::new(
            "user does not have permission to view merge history for this account",
            ErrorType::PermissionDenied,
        ));
    }
    UserMergeService::get_history(ctx, input).await
}

pub async fn user_resolve_canonical(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ResolveCanonicalUserOutput> {
    let input: ResolveCanonicalUserInput = parse!(params, User);
    UserMergeService::resolve_canonical(ctx, input).await
}

pub async fn user_contributions_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ListUserContributionsOutput> {
    let input: ListUserContributionsInput = parse!(params, User);
    UserContributionsService::list(ctx, input).await
}

#[derive(Debug, Deserialize)]
struct UserUsernameHistoryParam {
    user: Reference<'static>,
}

#[derive(Debug, Deserialize)]
struct ResolveUsernameParam {
    username: String,
}

pub async fn user_username_history(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Vec<crate::services::user::UsernameChangeRecord>> {
    let UserUsernameHistoryParam { user } = parse!(params, User);
    let resolved = UserService::get_real(ctx, user).await.or_raise(|| {
        Error::new("failed to load user for username history", ErrorType::User)
    })?;
    crate::services::user::UsernameHistoryService::list_for_user(ctx, resolved.user_id)
        .await
}

pub async fn user_resolve_username(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<crate::services::user::UsernameResolution> {
    let ResolveUsernameParam { username } = parse!(params, User);
    crate::services::user::UsernameHistoryService::resolve_username(ctx, &username).await
}

pub async fn user_activity_timeline(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<crate::services::user_contributions::UserActivityTimelineOutput> {
    let input: crate::services::user_contributions::UserActivityTimelineInput =
        parse!(params, User);
    UserContributionsService::activity_timeline(ctx, input).await
}

#[derive(Deserialize, Debug)]
struct UserBlockSetInput {
    target_user_id: i64,
    #[serde(default)]
    reason: String,
    #[serde(default = "default_user_block_ip")]
    ip_address: std::net::IpAddr,
}

#[derive(Deserialize, Debug)]
struct UserBlockRemoveInput {
    target_user_id: i64,
    #[serde(default = "default_user_block_ip")]
    ip_address: std::net::IpAddr,
}

#[derive(Deserialize, Debug)]
struct UserBlockStatusInput {
    target_user_id: i64,
}

#[derive(Serialize, Debug, Clone)]
pub struct UserBlockStatusOutput {
    pub blocked_by_me: bool,
    pub blocked_by_them: bool,
}

fn default_user_block_ip() -> std::net::IpAddr {
    std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
}

pub async fn user_block_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let input: UserBlockSetInput = parse!(params, User);
    let actor = MutationAuthorization::require_authenticated(ctx, "block a user")?;
    crate::services::RelationService::user_block_set(
        ctx,
        actor,
        input.target_user_id,
        input.reason,
        input.ip_address,
    )
    .await
}

pub async fn user_block_remove(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<bool> {
    let input: UserBlockRemoveInput = parse!(params, User);
    let actor = MutationAuthorization::require_authenticated(ctx, "unblock a user")?;
    crate::services::RelationService::user_block_remove(
        ctx,
        actor,
        input.target_user_id,
        input.ip_address,
    )
    .await
}

pub async fn user_block_status(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<UserBlockStatusOutput> {
    let input: UserBlockStatusInput = parse!(params, User);
    let actor =
        MutationAuthorization::require_authenticated(ctx, "check user block status")?;
    let (blocked_by_me, blocked_by_them) =
        crate::services::RelationService::user_block_status(
            ctx,
            actor,
            input.target_user_id,
        )
        .await?;
    Ok(UserBlockStatusOutput {
        blocked_by_me,
        blocked_by_them,
    })
}

pub async fn user_block_list(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<Vec<i64>> {
    let actor = MutationAuthorization::require_authenticated(ctx, "list blocked users")?;
    crate::services::RelationService::user_block_list_ids(ctx, actor).await
}

#[derive(Deserialize)]
struct SetPlatformBanInput {
    user_id: i64,
    banned: bool,
    #[serde(default)]
    reason: Option<String>,
    ip_address: std::net::IpAddr,
}

pub async fn user_platform_ban_set(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<WikijumpUserOutput> {
    let input: SetPlatformBanInput = parse!(params, User);
    let actor_user_id = ctx.request().user_id.ok_or_else(|| {
        Error::new(
            "updating platform ban status requires authentication",
            ErrorType::NotAuthenticated,
        )
    })?;
    let updated = UserService::set_platform_ban(
        ctx,
        crate::services::user::SetPlatformBan {
            user_id: input.user_id,
            actor_user_id,
            banned: input.banned,
            reason: input.reason,
            ip_address: input.ip_address,
        },
    )
    .await?;
    Ok(WikijumpUserOutput::new(updated, Some(actor_user_id)))
}
