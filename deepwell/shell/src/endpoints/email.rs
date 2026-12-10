/*
 * endpoints/email.rs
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
use crate::error::exn_any_error;
use crate::services::authentication::{
    AuthenticateUser, AuthenticationService, LoginOutcome,
};
use crate::services::email::{
    EmailService, EmailTokenPurpose, EmailTokenService, EmailValidationOutput,
    GrantTokenPurpose, IssueEmailToken, IssueEmailTokenOutcome, LinkTokenPurpose,
};
use crate::services::user::UpdateUserBody;
use crate::services::{
    AuthenticationAttemptService, MutationAuthorization, PasswordService,
};
use crate::types::{Maybe, Reference, UserType};
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

pub async fn validate_email(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<EmailValidationOutput> {
    let email: String = parse_one!(params);
    EmailService::validate(ctx, &email)
        .await
        .or_raise(|| Error::new("failed to validate email", ErrorType::Request))
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
struct EmailTokenIssue {
    email: String,
    username: Option<String>,
    ip_address: IpAddr,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmailTokenRedeem {
    token: String,
    ip_address: IpAddr,
}

fn normalize_lookup_email(email: &str) -> String {
    email.trim().to_string()
}

async fn issue_token_quietly(
    ctx: &ServiceContext<'_>,
    email: &str,
    username: Option<&str>,
    purpose: EmailTokenPurpose,
    ip_address: IpAddr,
) -> Result<()> {
    let email = normalize_lookup_email(email);
    if !EmailService::is_well_formed_address(&email) {
        return Err(
            Error::new("email address is malformed", ErrorType::InvalidEmail).into(),
        );
    }

    let claimants = UserService::get_real_email_claimants(ctx, &email)
        .await
        .or_raise(|| Error::new("failed to look up email owner", ErrorType::User))?;
    let username = username.map(str::trim).filter(|value| !value.is_empty());
    let verified_owner = claimants
        .iter()
        .find(|user| user.email_verified_at.is_some())
        .cloned();
    let user = match (verified_owner, username) {
        (Some(owner), _) => Some(owner),
        (None, Some(username)) => claimants
            .into_iter()
            .find(|user| user.name == username || user.slug == username),
        (None, None) => {
            let mut unverified = claimants
                .into_iter()
                .filter(|user| user.email_verified_at.is_none());
            match (unverified.next(), unverified.next()) {
                (Some(user), None) => Some(user),
                _ => None,
            }
        }
    };

    let Some(user) = user else {
        return Ok(());
    };
    if purpose == EmailTokenPurpose::VerifyEmail && user.email_verified_at.is_some() {
        return Ok(());
    }

    match EmailTokenService::issue(
        ctx,
        IssueEmailToken {
            user_id: user.user_id,
            email: user.email.clone(),
            purpose,
            ip_address,
        },
    )
    .await
    .or_raise(|| Error::new("failed to issue email token", ErrorType::Email))?
    {
        IssueEmailTokenOutcome::Issued(issued) => {
            EmailService::send_token_email(
                ctx,
                &user.email,
                purpose,
                &issued,
                &user.locales,
            )
            .await;
        }
        IssueEmailTokenOutcome::Suppressed => {}
    }

    Ok(())
}

pub async fn email_verify_issue(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let EmailTokenIssue {
        email,
        username,
        ip_address,
    } = parse!(params, Request);
    issue_token_quietly(
        ctx,
        &email,
        username.as_deref(),
        EmailTokenPurpose::VerifyEmail,
        ip_address,
    )
    .await
}

pub async fn email_verify_redeem(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let EmailTokenRedeem { token, ip_address } = parse!(params, Request);
    let redeemed =
        EmailTokenService::redeem_link(ctx, &token, LinkTokenPurpose::VerifyEmail)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to redeem verification token",
                    ErrorType::InvalidEmailToken,
                )
            })?;

    let user = UserService::get_real(ctx, Reference::Id(redeemed.user_id))
        .await
        .or_raise(|| Error::new("failed to load verified user", ErrorType::User))?;
    if user.email != redeemed.email {
        return Err(Error::new(
            "verification token no longer matches the account address",
            ErrorType::InvalidEmailToken,
        )
        .into());
    }

    EmailService::verify_user_email(ctx, user.user_id, ip_address).await?;
    Ok(())
}

pub async fn email_one_time_code_issue(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let EmailTokenIssue {
        email,
        username,
        ip_address,
    } = parse!(params, Request);
    issue_token_quietly(
        ctx,
        &email,
        username.as_deref(),
        EmailTokenPurpose::OneTimeCode,
        ip_address,
    )
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmailOneTimeCodeRedeem {
    user_id: i64,
    code: String,
}

pub async fn email_one_time_code_redeem(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let EmailOneTimeCodeRedeem { user_id, code } = parse!(params, Request);
    let redeemed = EmailTokenService::redeem_one_time_code(ctx, user_id, &code)
        .await
        .or_raise(|| {
            Error::new(
                "failed to redeem one-time email code",
                ErrorType::InvalidEmailToken,
            )
        })?;

    let user = UserService::get_real(ctx, Reference::Id(redeemed.user_id))
        .await
        .or_raise(|| Error::new("failed to load one-time code user", ErrorType::User))?;
    if user.email != redeemed.email {
        return Err(Error::new(
            "one-time email code no longer matches the account address",
            ErrorType::InvalidEmailToken,
        )
        .into());
    }

    Ok(())
}

pub async fn password_reset_issue(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let EmailTokenIssue {
        email,
        username,
        ip_address,
    } = parse!(params, Request);
    issue_token_quietly(
        ctx,
        &email,
        username.as_deref(),
        EmailTokenPurpose::ResetPassword,
        ip_address,
    )
    .await
}

#[derive(Serialize, Clone)]
pub struct ResetGrantOutput {
    pub grant: String,
}

impl std::fmt::Debug for ResetGrantOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResetGrantOutput")
            .field("grant", &"..")
            .finish()
    }
}

pub async fn password_reset_redeem(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ResetGrantOutput> {
    let EmailTokenRedeem { token, ip_address } = parse!(params, Request);
    let redeemed =
        EmailTokenService::redeem_link(ctx, &token, LinkTokenPurpose::ResetPassword)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to redeem recovery token",
                    ErrorType::InvalidEmailToken,
                )
            })?;

    let user = UserService::get_real(ctx, Reference::Id(redeemed.user_id))
        .await
        .or_raise(|| Error::new("failed to load recovery user", ErrorType::User))?;
    if user.email != redeemed.email {
        return Err(Error::new(
            "recovery token no longer matches the account address",
            ErrorType::InvalidEmailToken,
        )
        .into());
    }

    let issued = EmailTokenService::issue_grant(
        ctx,
        &redeemed,
        GrantTokenPurpose::ResetGrant,
        ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to issue reset grant", ErrorType::Email))?;

    Ok(ResetGrantOutput {
        grant: issued.token,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PasswordResetComplete {
    grant: String,
    new_password: String,
    ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone)]
pub struct ResetCompleteOutput {
    pub sessions_revoked: u64,
}

pub async fn password_reset_complete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<ResetCompleteOutput> {
    let PasswordResetComplete {
        grant,
        new_password,
        ip_address,
    } = parse!(params, Request);
    let redeemed =
        EmailTokenService::redeem_grant(ctx, &grant, GrantTokenPurpose::ResetGrant)
            .await
            .or_raise(|| {
                Error::new("failed to redeem reset grant", ErrorType::InvalidEmailToken)
            })?;

    let user = UserService::get_real(ctx, Reference::Id(redeemed.user_id))
        .await
        .or_raise(|| Error::new("failed to load recovery user", ErrorType::User))?;
    if user.email != redeemed.email {
        return Err(Error::new(
            "reset grant no longer matches the account address",
            ErrorType::InvalidEmailToken,
        )
        .into());
    }

    PasswordService::new_account_hash_with_config(ctx.config(), &new_password).await?;
    UserService::update(
        ctx,
        Reference::Id(redeemed.user_id),
        ip_address,
        UpdateUserBody {
            password: Maybe::Set(new_password),
            email_verified: if user.user_type == UserType::Regular
                && user.email_verified_at.is_none()
            {
                Maybe::Set(true)
            } else {
                Maybe::Unset
            },
            verify_email_if_unclaimed: true,
            ..Default::default()
        },
    )
    .await
    .or_raise(|| Error::new("failed to set the new password", ErrorType::User))?;

    let sessions_revoked = SessionService::invalidate_all(ctx, redeemed.user_id)
        .await
        .or_raise(|| {
            Error::new(
                "failed to revoke sessions after recovery",
                ErrorType::Session,
            )
        })?;

    EmailTokenService::revoke_all_for_user(ctx, redeemed.user_id)
        .await
        .or_raise(|| {
            Error::new(
                "failed to revoke outstanding email tokens after recovery",
                ErrorType::Email,
            )
        })?;

    Ok(ResetCompleteOutput { sessions_revoked })
}

const EMAIL_RECOVERY_IP_MAX_ATTEMPTS: i64 = 10;
const EMAIL_RECOVERY_IP_WINDOW_SECONDS: i64 = 900;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmailVerifyRecovery {
    username: String,
    password: String,
    email: String,
    ip_address: IpAddr,
}

pub async fn email_verify_recover(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let EmailVerifyRecovery {
        username,
        password,
        email,
        ip_address,
    } = parse!(params, Request);
    let email = normalize_lookup_email(&email);
    if !EmailService::is_well_formed_address(&email) {
        return Err(
            Error::new("email address is malformed", ErrorType::InvalidEmail).into(),
        );
    }
    if username.trim().is_empty() || password.is_empty() {
        return Err(Error::new(
            "username and password are required",
            ErrorType::BadRequest,
        )
        .into());
    }

    if !AuthenticationAttemptService::reserve(
        ctx,
        &AuthenticationAttemptService::email_recovery_ip_bucket(&ip_address.to_string()),
        EMAIL_RECOVERY_IP_MAX_ATTEMPTS,
        EMAIL_RECOVERY_IP_WINDOW_SECONDS,
    )
    .await
    .or_raise(|| {
        Error::new("failed to reserve email recovery attempt", ErrorType::Email)
    })? {
        return Ok(());
    }

    let result = AuthenticationService::auth_password(
        ctx,
        AuthenticateUser {
            name_or_email: username,
            password,
        },
        ip_address,
    )
    .await;
    let authentication = match LoginOutcome::from_result(result) {
        LoginOutcome::Authenticated(output) => output,
        LoginOutcome::InvalidAuthentication(_) => return Ok(()),
        LoginOutcome::Failed(error) => bail!(error),
    };
    if authentication.needs_mfa {
        return Ok(());
    }

    let updated = match UserService::update_unverified_email(
        ctx,
        authentication.user_id,
        email.clone(),
        ip_address,
    )
    .await
    {
        Ok(updated) => updated,
        Err(error) => {
            let expected_rejection = exn_any_error(&error, |error| {
                matches!(
                    error.error_type,
                    ErrorType::InvalidEmail
                        | ErrorType::UserExists
                        | ErrorType::EmailVerification
                        | ErrorType::DisallowedEmail
                )
            });
            if !expected_rejection {
                return Err(error);
            }
            warn!("unverified email recovery update did not complete: {error}");
            return Ok(());
        }
    };
    if !updated {
        return Ok(());
    }

    let user = UserService::get_real(ctx, Reference::Id(authentication.user_id))
        .await
        .or_raise(|| Error::new("failed to load recovered user", ErrorType::User))?;
    if let Ok(outcome) = EmailTokenService::issue(
        ctx,
        IssueEmailToken {
            user_id: user.user_id,
            email: email.clone(),
            purpose: EmailTokenPurpose::VerifyEmail,
            ip_address,
        },
    )
    .await
        && let IssueEmailTokenOutcome::Issued(issued) = outcome
    {
        EmailService::send_token_email(
            ctx,
            &email,
            EmailTokenPurpose::VerifyEmail,
            &issued,
            &user.locales,
        )
        .await;
    }

    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountDeleteIssue {
    ip_address: IpAddr,
}

pub async fn account_delete_issue(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let AccountDeleteIssue { ip_address } = parse!(params, Request);
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "request account deletion")?;

    let user = UserService::get_real(ctx, Reference::Id(actor_user_id))
        .await
        .or_raise(|| {
            Error::new("failed to load account for deletion", ErrorType::User)
        })?;

    match EmailTokenService::issue(
        ctx,
        IssueEmailToken {
            user_id: user.user_id,
            email: user.email.clone(),
            purpose: EmailTokenPurpose::DeleteConfirm,
            ip_address,
        },
    )
    .await
    .or_raise(|| Error::new("failed to issue deletion token", ErrorType::Email))?
    {
        IssueEmailTokenOutcome::Issued(issued) => {
            EmailService::send_token_email(
                ctx,
                &user.email,
                EmailTokenPurpose::DeleteConfirm,
                &issued,
                &user.locales,
            )
            .await;
        }
        IssueEmailTokenOutcome::Suppressed => {}
    }

    Ok(())
}

#[derive(Serialize, Clone)]
pub struct DeleteGrantOutput {
    pub grant: String,
}

impl std::fmt::Debug for DeleteGrantOutput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeleteGrantOutput")
            .field("grant", &"..")
            .finish()
    }
}

pub async fn account_delete_redeem(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<DeleteGrantOutput> {
    let EmailTokenRedeem { token, ip_address } = parse!(params, Request);
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "redeem account deletion")?;
    let redeemed =
        EmailTokenService::redeem_link(ctx, &token, LinkTokenPurpose::DeleteConfirm)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to redeem deletion token",
                    ErrorType::InvalidEmailToken,
                )
            })?;

    if redeemed.user_id != actor_user_id {
        return Err(Error::new(
            "deletion token does not belong to the signed-in account",
            ErrorType::InvalidEmailToken,
        )
        .into());
    }

    let user = UserService::get_real(ctx, Reference::Id(redeemed.user_id))
        .await
        .or_raise(|| {
            Error::new("failed to load account for deletion", ErrorType::User)
        })?;
    if user.email != redeemed.email {
        return Err(Error::new(
            "deletion token no longer matches the account address",
            ErrorType::InvalidEmailToken,
        )
        .into());
    }

    let issued = EmailTokenService::issue_grant(
        ctx,
        &redeemed,
        GrantTokenPurpose::DeleteGrant,
        ip_address,
    )
    .await
    .or_raise(|| Error::new("failed to issue deletion grant", ErrorType::Email))?;

    Ok(DeleteGrantOutput {
        grant: issued.token,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountDeleteComplete {
    grant: String,
    password: String,
    ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone)]
pub struct DeleteCompleteOutput {
    pub sessions_revoked: u64,
}

struct VerifiedAccountDeletion {
    user_id: i64,
}

async fn verify_account_deletion(
    ctx: &ServiceContext<'_>,
    grant: &str,
    password: &str,
) -> Result<VerifiedAccountDeletion> {
    let redeemed =
        EmailTokenService::redeem_grant(ctx, grant, GrantTokenPurpose::DeleteGrant)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to redeem deletion grant",
                    ErrorType::InvalidEmailToken,
                )
            })?;

    MutationAuthorization::require_matching_actor(
        ctx,
        redeemed.user_id,
        "complete account deletion",
    )?;

    let user = UserService::get_real(ctx, Reference::Id(redeemed.user_id))
        .await
        .or_raise(|| {
            Error::new("failed to load account for deletion", ErrorType::User)
        })?;
    if user.email != redeemed.email {
        return Err(Error::new(
            "deletion grant no longer matches the account address",
            ErrorType::InvalidEmailToken,
        )
        .into());
    }

    PasswordService::verify(ctx, password, &user.password)
        .await
        .map_err(|_| {
            Error::new(
                "current password verification failed",
                ErrorType::InvalidAuthentication,
            )
        })?;

    Ok(VerifiedAccountDeletion {
        user_id: user.user_id,
    })
}

async fn complete_account_deletion(
    ctx: &ServiceContext<'_>,
    proof: VerifiedAccountDeletion,
    actor_user_id: i64,
    ip_address: IpAddr,
) -> Result<DeleteCompleteOutput> {
    UserService::delete(ctx, Reference::Id(proof.user_id), actor_user_id, ip_address)
        .await
        .or_raise(|| Error::new("failed to delete account", ErrorType::User))?;

    let sessions_revoked = SessionService::invalidate_all(ctx, proof.user_id)
        .await
        .or_raise(|| {
            Error::new(
                "failed to revoke sessions after deletion",
                ErrorType::Session,
            )
        })?;

    Ok(DeleteCompleteOutput { sessions_revoked })
}

pub async fn account_delete_complete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<DeleteCompleteOutput> {
    let AccountDeleteComplete {
        grant,
        password,
        ip_address,
    } = parse!(params, Request);
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "complete account deletion")?;

    let proof = verify_account_deletion(ctx, &grant, &password).await?;

    complete_account_deletion(ctx, proof, actor_user_id, ip_address).await
}
