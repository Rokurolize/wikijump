/*
 * services/mfa/service.rs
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

use super::structs::{
    MfaRequiredRole, MultiFactorResetOutput, MultiFactorSetupOutput, RecoveryCodes,
    UserMfaCompliance, generate_totp_secret,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::role::{self, Entity as Role};
use crate::models::user::Model as UserModel;
use crate::models::user_role;
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService, UpdateMfaOperation};
use crate::services::{AuthenticationAttemptService, PasswordService, UserService};
use crate::types::UserType;
use data_encoding::BASE32_NOPAD;
use rust_otp::{Algorithm as TotpAlgorithm, TOTP};
use sea_orm::{
    ActiveValue, ColumnTrait, Condition, EntityTrait, JoinType, QueryFilter, QuerySelect,
    RelationTrait,
};
use std::net::IpAddr;
use std::time::SystemTime;

const TOTP_ALGORITHM: TotpAlgorithm = TotpAlgorithm::SHA256;
const PASSWORD_MAX_ATTEMPTS: i64 = 100;
const PASSWORD_WINDOW_SECONDS: i64 = 600;

fn commit_if_invalid_authentication(ctx: &ServiceContext<'_>, error: &Error) {
    if error.error_type == ErrorType::InvalidAuthentication {
        ctx.commit_expected_authentication_rejection();
    }
}

pub fn evaluate_mfa_compliance(
    user_id: i64,
    mfa_enabled: bool,
    required_by_roles: Vec<MfaRequiredRole>,
) -> UserMfaCompliance {
    let mfa_required = !required_by_roles.is_empty();
    let compliant = !mfa_required || mfa_enabled;
    UserMfaCompliance {
        user_id,
        mfa_enabled,
        mfa_required,
        compliant,
        required_by_roles,
    }
}

#[derive(Debug)]
pub struct MfaService;

impl MfaService {
    pub async fn setup(
        ctx: &ServiceContext<'_>,
        user: &UserModel,
        ip_address: IpAddr,
    ) -> Result<MultiFactorSetupOutput> {
        info!("Setting up MFA for user ID {}", user.user_id);

        let make_error = || {
            Error::new(
                format!(
                    "failed to set up MFA for user '{}' (ID {})",
                    user.slug, user.user_id,
                ),
                ErrorType::UserMfa,
            )
        };

        if user.user_type != UserType::Regular {
            error!("Only regular users may have MFA");
            bail!(Error::new(
                format!(
                    "cannot setup MFA for user '{}' (ID {}), only permitted for regular users",
                    user.slug, user.user_id
                ),
                ErrorType::BadRequest,
            ));
        }

        if user.multi_factor_secret.is_some()
            || user.multi_factor_recovery_codes.is_some()
        {
            error!("User already has MFA set up");
            bail!(Error::new(
                format!(
                    "cannot setup MFA for user '{}' (ID {}) because it is already set up",
                    user.slug, user.user_id
                ),
                ErrorType::UserMfaExists,
            ));
        }

        debug!("Generating MFA secrets for user ID {}", user.user_id);
        let totp_secret = generate_totp_secret();
        let recovery = RecoveryCodes::generate(ctx.config())
            .await
            .or_raise(make_error)?;

        debug!("Committing MFA secrets for user ID {}", user.user_id);
        let enrolled = UserService::set_mfa_secrets_if_unset(
            ctx,
            user.user_id,
            Some(totp_secret.clone()),
            Some(recovery.recovery_codes_hashed),
        )
        .await
        .or_raise(make_error)?;

        if !enrolled {
            error!("User already has MFA set up");
            bail!(Error::new(
                format!(
                    "cannot setup MFA for user '{}' (ID {}) because it is already set up",
                    user.slug, user.user_id
                ),
                ErrorType::UserMfaExists,
            ));
        }

        UserService::set_mfa_last_totp_step(ctx, user.user_id, ActiveValue::Set(None))
            .await
            .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::UserUpdateMfa {
                user_id: user.user_id,
                operation: UpdateMfaOperation::Setup,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(MultiFactorSetupOutput {
            totp_secret,
            recovery_codes: recovery.recovery_codes,
        })
    }

    pub async fn reset_recovery_codes(
        ctx: &ServiceContext<'_>,
        user: &UserModel,
        ip_address: IpAddr,
    ) -> Result<MultiFactorResetOutput> {
        info!("Resetting MFA recovery codes for user ID {}", user.user_id);

        let make_error = || {
            Error::new(
                format!(
                    "failed to reset recovery codes MFA for user '{}' (ID {})",
                    user.slug, user.user_id,
                ),
                ErrorType::UserMfa,
            )
        };

        if user.multi_factor_secret.is_none()
            || user.multi_factor_recovery_codes.is_none()
        {
            error!("User does not have MFA set up");
            bail!(Error::new(
                format!(
                    "cannot reset MFA recovery codes for user '{}' (ID {}) because they do not have MFA set up",
                    user.slug, user.user_id
                ),
                ErrorType::BadRequest,
            ));
        }

        debug!("Generating recovery codes for user ID {}", user.user_id);
        let recovery = RecoveryCodes::generate(ctx.config())
            .await
            .or_raise(make_error)?;

        debug!("Committing recovery codes for user ID {}", user.user_id);
        UserService::set_mfa_secrets(
            ctx,
            user.user_id,
            ActiveValue::NotSet,
            ActiveValue::Set(Some(recovery.recovery_codes_hashed)),
        )
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::UserUpdateMfa {
                user_id: user.user_id,
                operation: UpdateMfaOperation::ResetRecoveryCodes,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(MultiFactorResetOutput {
            recovery_codes: recovery.recovery_codes,
        })
    }

    pub async fn roles_requiring_mfa_for_user(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        site_id: Option<i64>,
    ) -> Result<Vec<MfaRequiredRole>> {
        let make_error = || {
            Error::new(
                format!("failed to check MFA-requiring roles for user ID {user_id}"),
                ErrorType::UserMfa,
            )
        };
        let now = crate::utils::now();
        let roles = Role::find()
            .join(JoinType::InnerJoin, role::Relation::UserRole.def())
            .filter(
                Condition::all()
                    .add(role::Column::RequireMfa.eq(true))
                    .add(role::Column::DeletedAt.is_null())
                    .add(user_role::Column::UserId.eq(user_id))
                    .add(user_role::Column::DeletedAt.is_null())
                    .add(
                        Condition::any()
                            .add(user_role::Column::ExpiresAt.is_null())
                            .add(user_role::Column::ExpiresAt.gt(now)),
                    )
                    .add_option(site_id.map(|sid| role::Column::SiteId.eq(sid))),
            )
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        Ok(roles
            .into_iter()
            .map(|r| MfaRequiredRole {
                site_id: r.site_id,
                role_id: r.role_id,
                role_name: r.name,
            })
            .collect())
    }

    pub async fn user_mfa_compliance(
        ctx: &ServiceContext<'_>,
        user: &UserModel,
        site_id: Option<i64>,
    ) -> Result<UserMfaCompliance> {
        let required_roles =
            Self::roles_requiring_mfa_for_user(ctx, user.user_id, site_id).await?;
        Ok(evaluate_mfa_compliance(
            user.user_id,
            user.multi_factor_secret.is_some(),
            required_roles,
        ))
    }

    pub async fn disable(
        ctx: &ServiceContext<'_>,
        user: &UserModel,
        password: &str,
        totp_or_code: &str,
        ip_address: IpAddr,
    ) -> Result<()> {
        info!("Tearing down MFA for user ID {}", user.user_id);

        let make_error = || {
            Error::new(
                format!("failed to disable MFA for user ID {}", user.user_id),
                ErrorType::UserMfa,
            )
        };

        let required_roles =
            Self::roles_requiring_mfa_for_user(ctx, user.user_id, None).await?;
        if !required_roles.is_empty() {
            let role_names: Vec<&str> = required_roles
                .iter()
                .map(|r| r.role_name.as_str())
                .collect();
            bail!(Error::new(
                format!(
                    "cannot disable MFA while holding MFA-required role(s): {}",
                    role_names.join(", "),
                ),
                ErrorType::PermissionDenied,
            ));
        }

        let password_bucket =
            AuthenticationAttemptService::login_user_bucket(user.user_id);
        if !AuthenticationAttemptService::reserve(
            ctx,
            &password_bucket,
            PASSWORD_MAX_ATTEMPTS,
            PASSWORD_WINDOW_SECONDS,
        )
        .await
        .or_raise(make_error)?
        {
            ctx.commit_expected_authentication_rejection();
            bail!(Error::new(
                format!(
                    "cannot disable MFA for user '{}' (ID {}) because too many password attempts have been made",
                    user.slug, user.user_id,
                ),
                ErrorType::InvalidAuthentication,
            ));
        }

        if let Err(error) =
            PasswordService::verify_no_sleep(ctx, password, &user.password).await
        {
            commit_if_invalid_authentication(ctx, &error);
            return Err(error);
        }
        AuthenticationAttemptService::release(ctx, &password_bucket)
            .await
            .or_raise(make_error)?;

        if user.multi_factor_secret.is_some() {
            let mfa_bucket = AuthenticationAttemptService::mfa_user_bucket(user.user_id);
            if !AuthenticationAttemptService::reserve(ctx, &mfa_bucket, 5, 600)
                .await
                .or_raise(make_error)?
            {
                ctx.commit_expected_authentication_rejection();
                bail!(Error::new(
                    format!(
                        "cannot disable MFA for user '{}' (ID {}) because too many MFA attempts have been made",
                        user.slug, user.user_id,
                    ),
                    ErrorType::InvalidAuthentication,
                ));
            }

            let verification = match totp_or_code.parse() {
                Ok(totp) => Self::verify(ctx, user, totp).await,
                Err(_) => Self::verify_recovery(ctx, user, totp_or_code).await,
            };
            if let Err(error) = verification {
                commit_if_invalid_authentication(ctx, &error);
                return Err(error);
            }

            AuthenticationAttemptService::clear(ctx, &[mfa_bucket])
                .await
                .or_raise(make_error)?;
        }

        UserService::set_mfa_secrets(
            ctx,
            user.user_id,
            ActiveValue::Set(None),
            ActiveValue::Set(None),
        )
        .await
        .or_raise(make_error)?;

        UserService::set_mfa_last_totp_step(ctx, user.user_id, ActiveValue::Set(None))
            .await
            .or_raise(make_error)?;

        AuditService::log(
            ctx,
            ip_address,
            AuditEvent::UserUpdateMfa {
                user_id: user.user_id,
                operation: UpdateMfaOperation::Disable,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(())
    }

    pub async fn verify(
        ctx: &ServiceContext<'_>,
        user: &UserModel,
        entered_totp: u32,
    ) -> Result<()> {
        info!("Verifying TOTP code for user ID {}", user.user_id);

        let config = ctx.config();
        let make_error = || {
            Error::new(
                format!(
                    "failed to verify MFA for user '{}' (ID {})",
                    user.slug, user.user_id,
                ),
                ErrorType::UserMfa,
            )
        };

        let secret = match &user.multi_factor_secret {
            Some(secret) => secret,
            None => {
                error!("User has no MFA secret, cannot verify TOTP");
                bail!(Error::new(
                    format!(
                        "cannot verify MFA for user '{}' (ID {}) because it is not set up",
                        user.slug, user.user_id,
                    ),
                    ErrorType::InvalidAuthentication,
                ));
            }
        };

        let secret_bytes = BASE32_NOPAD
            .decode(secret.as_bytes())
            .or_raise(make_error)?;
        let totp = TOTP::builder()
            .secret(secret_bytes)
            .algorithm(TOTP_ALGORITHM)
            .digits(config.totp_digits)
            .time_step(config.totp_time_step)
            .build()
            .map_err(|message| Error::new(message, ErrorType::UserMfa))
            .or_raise(make_error)?;

        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .or_raise(make_error)?
            .as_secs();
        let code_verified = verify_totp_at_with_seconds_offset(
            &totp,
            entered_totp,
            now,
            config.totp_time_skew,
        );

        if code_verified {
            let step =
                accepted_totp_step(now, config.totp_time_skew, config.totp_time_step);
            let advanced = match step {
                Some(step) => {
                    UserService::advance_mfa_last_totp_step(ctx, user.user_id, step)
                        .await
                        .or_raise(make_error)?
                }
                None => false,
            };

            if advanced {
                return Ok(());
            }
        }

        bail!(Error::new(
            format!(
                "cannot verify MFA for user '{}' (ID {})",
                user.slug, user.user_id,
            ),
            ErrorType::InvalidAuthentication,
        ));
    }

    pub async fn verify_recovery(
        ctx: &ServiceContext<'_>,
        user: &UserModel,
        recovery_code: &str,
    ) -> Result<()> {
        info!("Verifying recovery code for user ID {}", user.user_id);

        let recovery_code_hashes = match &user.multi_factor_recovery_codes {
            Some(codes) => codes,
            None => {
                error!("User has no MFA recovery codes, but wants to verify recovery");
                bail!(Error::new(
                    format!(
                        "cannot verify MFA recovery code for user '{}' (ID {}) because there are no codes set up",
                        user.slug, user.user_id,
                    ),
                    ErrorType::InvalidAuthentication,
                ));
            }
        };

        let matched = Self::constant_time_recovery_code_match(
            ctx,
            recovery_code,
            recovery_code_hashes,
        )
        .await;

        match matched {
            Some(hash) => {
                UserService::remove_recovery_code(ctx, user, hash).await?;
                Ok(())
            }

            None => bail!(Error::new(
                format!(
                    "cannot verify MFA recovery code for user '{}' (ID {})",
                    user.slug, user.user_id,
                ),
                ErrorType::InvalidAuthentication,
            )),
        }
    }

    async fn constant_time_recovery_code_match<'a>(
        ctx: &ServiceContext<'_>,
        recovery_code: &str,
        recovery_code_hashes: &'a [String],
    ) -> Option<&'a String> {
        let mut matched = None;
        for recovery_code_hash in recovery_code_hashes {
            if PasswordService::verify_no_sleep(ctx, recovery_code, recovery_code_hash)
                .await
                .is_ok()
            {
                matched = Some(recovery_code_hash);
            }
        }

        matched
    }
}

fn verify_totp_at_with_seconds_offset(
    totp: &TOTP,
    code: u32,
    timestamp: u64,
    time_offset_seconds: i64,
) -> bool {
    let Some(adjusted_timestamp) = timestamp.checked_add_signed(time_offset_seconds)
    else {
        return false;
    };

    totp.verify_at(code, adjusted_timestamp, 0)
}

fn accepted_totp_step(
    timestamp: u64,
    time_offset_seconds: i64,
    time_step: u64,
) -> Option<i64> {
    let adjusted_timestamp = timestamp.checked_add_signed(time_offset_seconds)?;
    i64::try_from(adjusted_timestamp / time_step).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::role::Model as RoleModel;
    use crate::runtime::ServerStateInner;
    use crate::services::context::test_state::sample_user;
    use crate::services::user::test_support::Script;
    use std::net::Ipv4Addr;
    use std::sync::LazyLock;
    use time::OffsetDateTime;

    const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    const SECRET: &[u8] = b"12345678901234567890";
    const PASSWORD: &str = "account password";
    const RECOVERY_CODE: &str = "abcd-efgh";
    const OTHER_HASH: &str = "other-recovery-hash";

    static PASSWORD_HASH: LazyLock<String> =
        LazyLock::new(|| PasswordService::new_hash(PASSWORD).unwrap());
    static RECOVERY_HASH: LazyLock<String> =
        LazyLock::new(|| PasswordService::new_hash(RECOVERY_CODE).unwrap());

    fn test_totp() -> TOTP {
        TOTP::builder()
            .secret(SECRET.to_vec())
            .algorithm(TOTP_ALGORITHM)
            .digits(6)
            .time_step(30)
            .build()
            .expect("test TOTP should build")
    }
    #[test]
    fn accepted_totp_step_uses_the_adjusted_timestamp() {
        assert_eq!(accepted_totp_step(900, 0, 30), Some(30));
        assert_eq!(accepted_totp_step(929, 0, 30), Some(30));
        assert_eq!(accepted_totp_step(930, 0, 30), Some(31));
        assert_eq!(accepted_totp_step(899, 1, 30), Some(30));
        assert_eq!(accepted_totp_step(u64::MAX, 1, 30), None);
        assert_eq!(accepted_totp_step(0, -1, 30), None);
    }

    #[test]
    fn totp_time_offset_is_interpreted_as_seconds_not_steps() {
        let totp = test_totp();
        let timestamp = 1_700_000_000;
        let current_step_code = totp.generate_at(timestamp);
        let previous_step_code = totp.generate_at(timestamp - 30);
        let next_step_code = totp.generate_at(timestamp + 30);
        let two_steps_ahead_code = totp.generate_at(timestamp + 60);

        assert!(verify_totp_at_with_seconds_offset(
            &totp,
            current_step_code,
            timestamp,
            1,
        ));
        assert!(!verify_totp_at_with_seconds_offset(
            &totp,
            previous_step_code,
            timestamp,
            1,
        ));
        assert!(!verify_totp_at_with_seconds_offset(
            &totp,
            next_step_code,
            timestamp,
            1,
        ));
        assert!(verify_totp_at_with_seconds_offset(
            &totp,
            two_steps_ahead_code,
            timestamp,
            60,
        ));
        assert!(!verify_totp_at_with_seconds_offset(
            &totp,
            next_step_code,
            timestamp,
            60,
        ));
    }

    #[test]
    fn totp_time_offset_selects_exactly_one_shifted_step() {
        let totp = test_totp();
        let timestamp = 1_700_000_000;
        let current_step_code = totp.generate_at(timestamp);
        let previous_step_code = totp.generate_at(timestamp - 21);
        let next_step_code = totp.generate_at(timestamp + 10);

        assert!(verify_totp_at_with_seconds_offset(
            &totp,
            previous_step_code,
            timestamp,
            -21,
        ));
        assert!(!verify_totp_at_with_seconds_offset(
            &totp,
            current_step_code,
            timestamp,
            -21,
        ));
        assert!(verify_totp_at_with_seconds_offset(
            &totp,
            next_step_code,
            timestamp,
            10,
        ));
        assert!(!verify_totp_at_with_seconds_offset(
            &totp,
            current_step_code,
            timestamp,
            10,
        ));
    }

    #[test]
    fn totp_time_offset_fails_closed_on_timestamp_overflow() {
        let totp = test_totp();

        assert!(!verify_totp_at_with_seconds_offset(
            &totp,
            totp.generate_at(0),
            0,
            -1,
        ));
        assert!(!verify_totp_at_with_seconds_offset(
            &totp,
            totp.generate_at(u64::MAX),
            u64::MAX,
            1,
        ));
    }

    #[test]
    fn evaluate_mfa_compliance_flags_missing_mfa_when_required_by_role() {
        let role = MfaRequiredRole {
            site_id: 1,
            role_id: 5,
            role_name: str!("admin"),
        };
        let non_compliant = evaluate_mfa_compliance(42, false, vec![role.clone()]);
        assert!(non_compliant.mfa_required);
        assert!(!non_compliant.mfa_enabled);
        assert!(!non_compliant.compliant);
        assert_eq!(non_compliant.required_by_roles, vec![role.clone()]);

        let compliant = evaluate_mfa_compliance(42, true, vec![role]);
        assert!(compliant.mfa_required);
        assert!(compliant.mfa_enabled);
        assert!(compliant.compliant);

        let optional = evaluate_mfa_compliance(42, false, vec![]);
        assert!(!optional.mfa_required);
        assert!(optional.compliant);
    }

    /// The step number stays 0 for tens of thousands of years, so the current code cannot change during a test.
    fn freeze_totp(server: &mut ServerStateInner) {
        server.config.totp_time_step = 1 << 40;
    }

    fn current_code() -> u32 {
        test_totp().generate_at(0)
    }

    fn wrong_code() -> u32 {
        (current_code() + 1) % 1_000_000
    }

    fn enrolled_user() -> UserModel {
        UserModel {
            password: PASSWORD_HASH.clone(),
            multi_factor_secret: Some(BASE32_NOPAD.encode(SECRET)),
            multi_factor_recovery_codes: Some(vec![
                RECOVERY_HASH.clone(),
                OTHER_HASH.to_owned(),
            ]),
            ..sample_user(42)
        }
    }

    fn admin_role() -> RoleModel {
        RoleModel {
            role_id: 5,
            site_id: 3,
            name: str!("admin"),
            description: String::new(),
            from_wikidot: false,
            is_virtual: false,
            require_mfa: true,
            parent_role_id: None,
            revision: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
        }
    }

    fn required_admin_role() -> MfaRequiredRole {
        MfaRequiredRole {
            site_id: 3,
            role_id: 5,
            role_name: str!("admin"),
        }
    }

    async fn set_up(ctx: &ServiceContext<'_>) -> Result<MultiFactorSetupOutput> {
        MfaService::setup(ctx, &sample_user(42), IP).await
    }

    #[tokio::test]
    async fn setup_stores_hashed_recovery_codes_and_clears_the_last_step() {
        let script = Script::default()
            .configure(|server| server.config.recovery_code_count = 1)
            .affected(1)
            .affected(1)
            .value("event_id", 1i64);
        let (output, sql) = script.run(set_up).await;
        let output = output.unwrap();
        assert_eq!(output.recovery_codes.len(), 1);
        let code = &output.recovery_codes[0];
        assert!(!sql.iter().any(|sql| sql.contains(code.as_str())));

        let (assignments, condition) = sql[0].split_once(" WHERE ").unwrap();
        assert!(assignments.contains(&format!(
            r#""multi_factor_secret" = '{}'"#,
            output.totp_secret
        )));
        assert!(
            assignments.contains(r#""multi_factor_recovery_codes" = ARRAY ['$argon2id$"#)
        );
        for predicate in [
            r#""user"."user_id" = 42"#,
            r#""user"."multi_factor_secret" IS NULL"#,
            r#""user"."multi_factor_recovery_codes" IS NULL"#,
        ] {
            assert!(condition.contains(predicate), "{predicate}");
        }
        assert!(sql[1].contains(r#""multi_factor_last_totp_step" = NULL"#));
        assert!(sql[2].contains("'user.update_mfa'"));
        assert!(sql[2].contains("'setup'"));

        script
            .assert_failures_surface(ErrorType::UserMfa, set_up)
            .await;
    }

    #[tokio::test]
    async fn setup_is_refused_for_special_and_enrolled_users_without_any_statement() {
        let site_user = UserModel {
            user_type: UserType::Site,
            ..sample_user(42)
        };
        let with_secret = UserModel {
            multi_factor_recovery_codes: None,
            ..enrolled_user()
        };
        let with_codes = UserModel {
            multi_factor_secret: None,
            ..enrolled_user()
        };
        for (user, expected) in [
            (site_user, ErrorType::BadRequest),
            (with_secret, ErrorType::UserMfaExists),
            (with_codes, ErrorType::UserMfaExists),
        ] {
            let (output, _) = Script::default()
                .run(async |ctx| MfaService::setup(ctx, &user, IP).await)
                .await;
            assert_eq!(output.unwrap_err().error_type, expected);
        }
    }

    #[tokio::test]
    async fn setup_that_loses_a_race_keeps_the_other_enrollment() {
        let (output, _) = Script::default()
            .configure(|server| server.config.recovery_code_count = 1)
            .affected(0)
            .run(set_up)
            .await;
        assert_eq!(output.unwrap_err().error_type, ErrorType::UserMfaExists);
    }

    #[tokio::test]
    async fn resetting_recovery_codes_replaces_them_and_keeps_the_secret() {
        let user = enrolled_user();
        let reset = async |ctx: &ServiceContext<'_>| {
            MfaService::reset_recovery_codes(ctx, &user, IP).await
        };
        let script = Script::default()
            .configure(|server| server.config.recovery_code_count = 1)
            .affected(1)
            .value("event_id", 1i64);
        let (output, sql) = script.run(reset).await;
        let codes = output.unwrap().recovery_codes;
        assert_eq!(codes.len(), 1);
        assert!(!sql.iter().any(|sql| sql.contains(&codes[0])));
        assert!(sql[0].contains(r#""multi_factor_recovery_codes" = ARRAY ['$argon2id$"#));
        assert!(!sql[0].contains("multi_factor_secret"));
        assert!(!sql[0].contains(OTHER_HASH));
        assert!(sql[0].contains(r#""user"."user_id" = 42"#));
        assert!(sql[1].contains("'reset_recovery_codes'"));

        script
            .assert_failures_surface(ErrorType::UserMfa, reset)
            .await;
    }

    #[tokio::test]
    async fn resetting_recovery_codes_requires_complete_enrollment() {
        for user in [
            UserModel {
                multi_factor_secret: None,
                ..enrolled_user()
            },
            UserModel {
                multi_factor_recovery_codes: None,
                ..enrolled_user()
            },
        ] {
            let (output, _) = Script::default()
                .run(async |ctx| MfaService::reset_recovery_codes(ctx, &user, IP).await)
                .await;
            assert_eq!(output.unwrap_err().error_type, ErrorType::BadRequest);
        }
    }

    #[tokio::test]
    async fn only_live_role_assignments_require_mfa() {
        let script = Script::default().rows([admin_role()]);
        for (site_id, restricts_site) in [(Some(3), true), (None, false)] {
            let (roles, sql) = script
                .run(async |ctx| {
                    MfaService::roles_requiring_mfa_for_user(ctx, 42, site_id).await
                })
                .await;
            assert_eq!(roles.unwrap(), [required_admin_role()]);
            for predicate in [
                r#""role"."require_mfa" = TRUE"#,
                r#""role"."deleted_at" IS NULL"#,
                r#""user_role"."user_id" = 42"#,
                r#""user_role"."deleted_at" IS NULL"#,
                r#""user_role"."expires_at" IS NULL OR "user_role"."expires_at" > "#,
            ] {
                assert!(sql[0].contains(predicate), "{predicate}");
            }
            assert_eq!(sql[0].contains(r#""role"."site_id" = 3"#), restricts_site);
        }
    }

    #[tokio::test]
    async fn compliance_depends_on_the_role_and_the_enrollment() {
        let script = Script::default().rows([admin_role()]);
        for (user, enabled) in [(sample_user(42), false), (enrolled_user(), true)] {
            let check = async |ctx: &ServiceContext<'_>| {
                MfaService::user_mfa_compliance(ctx, &user, Some(3)).await
            };
            let (compliance, _) = script.run(check).await;
            assert_eq!(
                compliance.unwrap(),
                UserMfaCompliance {
                    user_id: 42,
                    mfa_enabled: enabled,
                    mfa_required: true,
                    compliant: enabled,
                    required_by_roles: vec![required_admin_role()],
                }
            );
            script
                .assert_failures_surface(ErrorType::UserMfa, check)
                .await;
        }
    }

    async fn verify(ctx: &ServiceContext<'_>) -> Result<()> {
        MfaService::verify(ctx, &enrolled_user(), current_code()).await
    }

    #[tokio::test]
    async fn accepted_totp_code_advances_the_last_used_step() {
        let script = Script::default().configure(freeze_totp).affected(1);
        let (verified, sql) = script.run(verify).await;
        verified.unwrap();
        let (assignments, condition) = sql[0].split_once(" WHERE ").unwrap();
        assert!(assignments.contains(r#""multi_factor_last_totp_step" = 0"#));
        assert!(condition.contains(r#""user"."user_id" = 42"#));
        assert!(condition.contains(
            r#""user"."multi_factor_last_totp_step" IS NULL OR "user"."multi_factor_last_totp_step" < 0"#
        ));
        script
            .assert_failures_surface(ErrorType::UserMfa, verify)
            .await;
    }

    #[tokio::test]
    async fn replayed_totp_step_is_rejected() {
        let (verified, _) = Script::default()
            .configure(freeze_totp)
            .affected(0)
            .run(verify)
            .await;
        assert_eq!(
            verified.unwrap_err().error_type,
            ErrorType::InvalidAuthentication
        );
    }

    #[tokio::test]
    async fn invalid_totp_attempts_never_touch_the_user() {
        let without_secret = UserModel {
            multi_factor_secret: None,
            ..enrolled_user()
        };
        let corrupt_secret = UserModel {
            multi_factor_secret: Some(str!("not base32")),
            ..enrolled_user()
        };
        let frozen = Script::default().configure(freeze_totp);
        let too_many_digits =
            Script::default().configure(|server| server.config.totp_digits = 10);
        // Codes of no digits always match, which leaves only the step to refuse.
        let unstorable_step = Script::default().configure(|server| {
            server.config.totp_digits = 0;
            server.config.totp_time_step = 1;
            server.config.totp_time_skew = i64::MAX;
        });
        for (script, user, code, expected) in [
            (
                &frozen,
                enrolled_user(),
                wrong_code(),
                ErrorType::InvalidAuthentication,
            ),
            (
                &frozen,
                without_secret,
                current_code(),
                ErrorType::InvalidAuthentication,
            ),
            (&frozen, corrupt_secret, current_code(), ErrorType::UserMfa),
            (
                &too_many_digits,
                enrolled_user(),
                current_code(),
                ErrorType::UserMfa,
            ),
            (
                &unstorable_step,
                enrolled_user(),
                0,
                ErrorType::InvalidAuthentication,
            ),
        ] {
            let (verified, _) = script
                .run(async |ctx| MfaService::verify(ctx, &user, code).await)
                .await;
            assert_eq!(verified.unwrap_err().error_type, expected);
        }
    }

    #[tokio::test]
    async fn recovery_code_is_consumed_by_its_first_use() {
        let recover = async |ctx: &ServiceContext<'_>| {
            MfaService::verify_recovery(ctx, &enrolled_user(), RECOVERY_CODE).await
        };
        let script = Script::default().rows([enrolled_user()]);
        let (verified, sql) = script.run(recover).await;
        verified.unwrap();
        assert!(sql[0].contains(&format!(
            r#""multi_factor_recovery_codes" = ARRAY ['{OTHER_HASH}']"#
        )));
        assert!(!sql[0].contains(RECOVERY_HASH.as_str()));
        assert!(sql[0].contains(r#""user"."user_id" = 42"#));
        script
            .assert_failures_surface(ErrorType::UserMfa, recover)
            .await;
    }

    #[tokio::test]
    async fn used_wrong_and_missing_recovery_codes_are_rejected_without_any_statement() {
        let after_first_use = UserModel {
            multi_factor_recovery_codes: Some(vec![OTHER_HASH.to_owned()]),
            ..enrolled_user()
        };
        let without_codes = UserModel {
            multi_factor_recovery_codes: None,
            ..enrolled_user()
        };
        for (user, code) in [
            (after_first_use, RECOVERY_CODE),
            (enrolled_user(), "abcd-efgi"),
            (without_codes, RECOVERY_CODE),
        ] {
            let (verified, _) = Script::default()
                .run(async |ctx| MfaService::verify_recovery(ctx, &user, code).await)
                .await;
            assert_eq!(
                verified.unwrap_err().error_type,
                ErrorType::InvalidAuthentication
            );
        }
    }

    fn password_attempt(number: i64) -> Script {
        Script::default()
            .configure(freeze_totp)
            .no_rows()
            .affected(0)
            .value("attempts", number)
    }

    fn attempt(number: i64) -> Script {
        password_attempt(1)
            .affected(1)
            .affected(0)
            .affected(0)
            .value("attempts", number)
    }

    fn removal(script: Script) -> Script {
        script.affected(1).affected(1).value("event_id", 1i64)
    }

    /// Also returns whether the rejection must be committed to keep the attempt counted.
    async fn disable(
        ctx: &ServiceContext<'_>,
        user: &UserModel,
        password: &str,
        code: &str,
    ) -> (Result<()>, bool) {
        let disabled = MfaService::disable(ctx, user, password, code, IP).await;
        (disabled, ctx.should_commit_authentication_rejection())
    }

    #[tokio::test]
    async fn disabling_mfa_works_with_a_totp_code_up_to_the_attempt_limit() {
        let user = enrolled_user();
        let code = format!("{:06}", current_code());
        let script = removal(attempt(5).affected(1).affected(1));
        let ((disabled, commits), sql) = script
            .run(async |ctx| disable(ctx, &user, PASSWORD, &code).await)
            .await;
        disabled.unwrap();
        assert!(!commits);
        assert!(sql[2].contains("VALUES ('login:user:42', NOW(), 1)"));
        assert_eq!(
            sql[3],
            "DELETE FROM authentication_attempt WHERE bucket_key = 'login:user:42' AND attempts = 1"
        );
        assert!(sql[6].contains("VALUES ('mfa:user:42', NOW(), 1)"));
        assert_eq!(
            sql[8],
            "DELETE FROM authentication_attempt WHERE bucket_key = 'mfa:user:42'"
        );
        assert!(sql[9].contains(r#""multi_factor_secret" = NULL"#));
        assert!(sql[9].contains(r#""multi_factor_recovery_codes" = NULL"#));
        assert!(sql[9].contains(r#""user"."user_id" = 42"#));
        assert!(sql[10].contains(r#""multi_factor_last_totp_step" = NULL"#));
        assert!(sql[11].contains("'user.update_mfa'"));
        assert!(sql[11].contains("'disable'"));

        script
            .assert_failures_surface(ErrorType::UserMfa, async |ctx| {
                MfaService::disable(ctx, &user, PASSWORD, &code, IP).await
            })
            .await;
    }

    #[tokio::test]
    async fn disabling_mfa_works_with_a_recovery_code() {
        let user = enrolled_user();
        let script = removal(attempt(1).rows([enrolled_user()]).affected(1));
        let ((disabled, _), sql) = script
            .run(async |ctx| disable(ctx, &user, PASSWORD, RECOVERY_CODE).await)
            .await;
        disabled.unwrap();
        assert!(sql[7].contains(r#""multi_factor_recovery_codes" = ARRAY ["#));
        assert!(sql[9].contains(r#""multi_factor_secret" = NULL"#));
    }

    #[tokio::test]
    async fn disabling_mfa_without_a_secret_needs_only_the_password() {
        let user = UserModel {
            multi_factor_secret: None,
            ..enrolled_user()
        };
        let ((disabled, _), sql) = removal(password_attempt(1).affected(1).affected(0))
            .run(async |ctx| disable(ctx, &user, PASSWORD, "").await)
            .await;
        disabled.unwrap();
        assert!(sql[5].contains(r#""multi_factor_recovery_codes" = NULL"#));
    }

    #[tokio::test]
    async fn disabling_mfa_is_refused_without_removing_it() {
        let user = enrolled_user();
        let code = format!("{:06}", current_code());
        let wrong = format!("{:06}", wrong_code());
        let holding_role = Script::default().rows([admin_role()]);
        for (script, password, code, expected, committed) in [
            (
                holding_role,
                PASSWORD,
                &code,
                ErrorType::PermissionDenied,
                false,
            ),
            (
                password_attempt(PASSWORD_MAX_ATTEMPTS + 1),
                PASSWORD,
                &code,
                ErrorType::InvalidAuthentication,
                true,
            ),
            (
                password_attempt(1),
                "wrong password",
                &code,
                ErrorType::InvalidAuthentication,
                true,
            ),
            (
                attempt(6),
                PASSWORD,
                &code,
                ErrorType::InvalidAuthentication,
                true,
            ),
            (
                attempt(1),
                PASSWORD,
                &wrong,
                ErrorType::InvalidAuthentication,
                true,
            ),
            (
                attempt(1).affected(1).failing_at(7),
                PASSWORD,
                &code,
                ErrorType::UserMfa,
                false,
            ),
        ] {
            let ((disabled, commits), sql) = script
                .run(async |ctx| disable(ctx, &user, password, code).await)
                .await;
            assert_eq!(disabled.unwrap_err().error_type, expected);
            assert_eq!(commits, committed);
            assert!(!sql.iter().any(|sql| sql.contains("multi_factor_secret")));
        }
    }

    #[tokio::test]
    async fn refusal_to_disable_mfa_names_the_requiring_roles() {
        let editor = RoleModel {
            name: str!("editor"),
            ..admin_role()
        };
        let user = enrolled_user();
        let ((disabled, _), _) = Script::default()
            .rows([admin_role(), editor])
            .run(async |ctx| disable(ctx, &user, PASSWORD, "").await)
            .await;
        assert!(disabled.unwrap_err().message.ends_with(": admin, editor"));
    }
}
