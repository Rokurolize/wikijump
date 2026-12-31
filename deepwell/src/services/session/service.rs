/*
 * services/session/service.rs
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

use super::structs::{CreateSession, RenewSession};
use crate::config::Config;
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::session::{self, Entity as Session, Model as SessionModel};
use crate::models::user::{Entity as User, Model as UserModel};
use crate::services::ServiceContext;
use crate::services::user::UserService;
use crate::utils::assert_is_csprng;
use crate::utils::now;
use rand::distr::{Alphanumeric, SampleString};
use sea_orm::prelude::IpNetwork;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DatabaseBackend,
    DatabaseTransaction, DeleteResult, EntityTrait, ExprTrait, QueryFilter, QueryOrder,
    QuerySelect, Set, Statement, Value,
};
use time::{Duration as TimeDuration, OffsetDateTime};

#[derive(Debug)]
pub struct SessionService;
#[derive(Debug)]
pub struct LockedMfaAttempt {
    user: UserModel,
}

impl LockedMfaAttempt {
    pub async fn lock(
        ctx: &ServiceContext<'_>,
        session_token: &str,
    ) -> Result<Option<Self>> {
        info!("Locking restricted session for MFA verification");

        let make_error = || {
            Error::new(
                "failed to lock restricted session for MFA verification",
                ErrorType::Session,
            )
        };
        let session = SessionService::mfa_attempt_session_query(session_token)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;
        let Some(session) = session else {
            return Ok(None);
        };

        let user = SessionService::mfa_attempt_user_query(session.user_id)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .ok_or_raise(|| {
                Error::new(
                    "restricted session refers to a user that does not exist",
                    ErrorType::UserNotFound,
                )
            })?;

        Ok(Some(Self { user }))
    }

    pub fn user(&self) -> &UserModel {
        &self.user
    }

    pub fn into_user(self) -> UserModel {
        self.user
    }
}

impl SessionService {
    pub const MAX_MFA_FAILED_ATTEMPTS: i32 = 5;

    /// Maximum live (unexpired) sessions per account, enforced with
    /// oldest-first eviction on creation. 10 covers many distinct device
    /// logins at once (legitimate use is low single digits; tabs share one
    /// session) while bounding per-account live
    /// credential stock and table growth. It matches the existing
    /// per-account/per-IP ceilings of 10 (login account-IP attempts, e-mail
    /// issuance per IP).
    ///
    /// Creation is serialized per account (see
    /// [`Self::lock_session_creation`]), and a restricted session, which
    /// belongs to an MFA flow still in progress, is evicted only once every
    /// unrestricted session is gone (see [`Self::cap_eviction_candidates`]).
    pub const MAX_LIVE_SESSIONS_PER_USER: u64 = 10;

    fn mfa_attempt_session_query(session_token: &str) -> sea_orm::Select<Session> {
        Session::find()
            .filter(
                Condition::all()
                    .add(session::Column::SessionToken.eq(session_token))
                    .add(session::Column::ExpiresAt.gt(now()))
                    .add(session::Column::Restricted.eq(true))
                    .add(
                        session::Column::MfaFailedAttempts
                            .lt(Self::MAX_MFA_FAILED_ATTEMPTS),
                    ),
            )
            .lock_exclusive()
    }

    fn mfa_attempt_user_query(user_id: i64) -> sea_orm::Select<User> {
        User::find_by_id(user_id).lock_exclusive()
    }

    pub async fn create(
        ctx: &ServiceContext<'_>,
        CreateSession {
            user_id,
            ip_address,
            user_agent,
            restricted,
        }: CreateSession,
    ) -> Result<String> {
        info!("Creating new session for user ID {user_id} (restricted: {restricted})");

        let txn = ctx.transaction();
        let config = ctx.config();
        let make_error = || {
            Error::new(
                format!(
                    "failed to create a user session for user ID {} (restricted {})",
                    user_id, restricted,
                ),
                ErrorType::CreateSession,
            )
        };

        Self::lock_session_creation(user_id, txn)
            .await
            .or_raise(make_error)?;

        let user = User::find_by_id(user_id)
            .one(txn)
            .await
            .or_raise(make_error)?
            .ok_or_raise(|| {
                Error::new(
                    format!("cannot create session for missing user ID {user_id}"),
                    ErrorType::UserNotFound,
                )
            })?;
        UserService::ensure_verified_for_authenticated_session(&user)?;

        let token = Self::new_token(config);
        let now = now();
        let expiry = if restricted {
            now + config.restricted_session_duration
        } else {
            now + config.normal_session_duration
        };

        let model = session::ActiveModel {
            session_token: Set(token),
            user_id: Set(user_id),
            created_at: Set(now),
            expires_at: Set(expiry),
            ip_address: Set(IpNetwork::from(ip_address)),
            user_agent: Set(user_agent),
            restricted: Set(restricted),
            mfa_failed_attempts: Set(0),
        };

        let SessionModel { session_token, .. } =
            model.insert(txn).await.or_raise(make_error)?;

        Self::enforce_live_session_cap(ctx, user_id, &session_token)
            .await
            .or_raise(make_error)?;

        info!("Created new session token");
        Ok(session_token)
    }

    /// Serializes session creation for one account inside the request
    /// transaction, so the insert and the cap enforcement that follows it
    /// observe every other creator's work. Without it, two concurrent
    /// logins in separate transactions can each count a live set that
    /// excludes the other's uncommitted insert and both keep their new
    /// session, leaving the account over the cap. The advisory lock is
    /// transaction-scoped, so it ends with the request transaction, and it
    /// is re-entrant within one transaction, which the renewal path relies
    /// on when it creates the replacement session.
    async fn lock_session_creation(
        user_id: i64,
        txn: &DatabaseTransaction,
    ) -> Result<()> {
        txn.execute_raw(Statement::from_sql_and_values(
            DatabaseBackend::Postgres,
            "SELECT pg_advisory_xact_lock(hashtextextended('wikijump-session-cap:' || $1::TEXT, 0))",
            [Value::from(user_id)],
        ))
        .await
        .or_raise(|| {
            Error::new(
                format!("failed to lock session creation for user ID {user_id}"),
                ErrorType::Session,
            )
        })?;
        Ok(())
    }

    /// The account's live sessions in cap-eviction order: oldest first,
    /// with the session token breaking creation-time ties so the order is
    /// total and two enforcers facing the same rows choose the same
    /// victims.
    fn live_sessions_for_cap_query(user_id: i64) -> sea_orm::Select<Session> {
        Session::find()
            .filter(
                Condition::all()
                    .add(session::Column::UserId.eq(user_id))
                    .add(session::Column::ExpiresAt.gt(now())),
            )
            .order_by_asc(session::Column::CreatedAt)
            .order_by_asc(session::Column::SessionToken)
    }

    /// Chooses which live sessions cap enforcement evicts. The
    /// just-created session is never a candidate, so a legitimate login
    /// always succeeds and can never lock the caller out of their current
    /// session. Unrestricted sessions go first, in the query's
    /// (created_at, session_token) order; a restricted session belongs to
    /// an MFA flow still in progress, so it is evicted only once every
    /// unrestricted session is gone.
    fn cap_eviction_candidates(
        live: &[SessionModel],
        new_session_token: &str,
    ) -> Vec<String> {
        if live.len() as u64 <= Self::MAX_LIVE_SESSIONS_PER_USER {
            return Vec::new();
        }

        let excess = (live.len() as u64 - Self::MAX_LIVE_SESSIONS_PER_USER) as usize;
        live.iter()
            .filter(|session| !session.restricted)
            .chain(live.iter().filter(|session| session.restricted))
            .filter(|session| session.session_token != new_session_token)
            .take(excess)
            .map(|session| session.session_token.clone())
            .collect()
    }

    /// Evicts the account's oldest live sessions down to the per-account cap.
    async fn enforce_live_session_cap(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        new_session_token: &str,
    ) -> Result<()> {
        let txn = ctx.transaction();
        let live = Self::live_sessions_for_cap_query(user_id)
            .all(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to list live sessions for user ID {user_id} for cap enforcement",
                    ),
                    ErrorType::Session,
                )
            })?;

        let evict = Self::cap_eviction_candidates(&live, new_session_token);

        if evict.is_empty() {
            return Ok(());
        }

        Session::delete_many()
            .filter(session::Column::SessionToken.is_in(evict))
            .exec(txn)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to evict oldest live sessions for user ID {user_id}",
                    ),
                    ErrorType::Session,
                )
            })?;

        Ok(())
    }

    fn new_token(config: &Config) -> String {
        debug!("Generating a new session token");
        let mut rng = rand::rng();
        assert_is_csprng(&rng);

        let mut token = Alphanumeric.sample_string(&mut rng, config.session_token_length);
        token.insert_str(0, &config.session_token_prefix);

        token
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        session_token: &str,
    ) -> Result<SessionModel> {
        info!("Looking up session by token");

        let make_error =
            |error_type| Error::new("failed to look up session by token", error_type);

        let session = Self::get_optional(ctx, session_token)
            .await
            .or_raise(|| make_error(ErrorType::Session))?
            .ok_or_else(|| make_error(ErrorType::InvalidSessionToken))?;

        Ok(session)
    }

    pub async fn get_optional(
        ctx: &ServiceContext<'_>,
        session_token: &str,
    ) -> Result<Option<SessionModel>> {
        Self::get_optional_matching_restricted(ctx, session_token, false).await
    }

    async fn get_optional_matching_restricted(
        ctx: &ServiceContext<'_>,
        session_token: &str,
        restricted: bool,
    ) -> Result<Option<SessionModel>> {
        let txn = ctx.transaction();
        let mut condition = Condition::all()
            .add(session::Column::SessionToken.eq(session_token))
            .add(session::Column::ExpiresAt.gt(now()))
            .add(session::Column::Restricted.eq(restricted));
        if restricted {
            condition = condition.add(
                session::Column::MfaFailedAttempts.lt(Self::MAX_MFA_FAILED_ATTEMPTS),
            );
        }

        let session =
            Session::find()
                .filter(condition)
                .one(txn)
                .await
                .or_raise(|| {
                    Error::new("failed to look up session by token", ErrorType::Session)
                })?;

        let Some(session) = session else {
            return Ok(None);
        };

        let user = User::find_by_id(session.user_id)
            .one(txn)
            .await
            .or_raise(|| {
                Error::new("failed to look up session owner", ErrorType::Session)
            })?;
        let Some(user) = user else {
            return Ok(None);
        };
        if UserService::ensure_verified_for_authenticated_session(&user).is_err() {
            return Ok(None);
        }

        if !restricted
            && let Some(expires_at) = sliding_session_expiry(
                now(),
                session.expires_at,
                ctx.config().normal_session_duration,
            )
        {
            return Self::extend_expiry(ctx, session_token, expires_at).await;
        }

        Ok(Some(session))
    }

    /// Returns `None` if the session was invalidated since it was looked up.
    async fn extend_expiry(
        ctx: &ServiceContext<'_>,
        session_token: &str,
        expires_at: OffsetDateTime,
    ) -> Result<Option<SessionModel>> {
        let sessions = Session::update_many()
            .col_expr(
                session::Column::ExpiresAt,
                Expr::FunctionCall(
                    sea_orm::sea_query::Func::cust("GREATEST")
                        .arg(Expr::col((Session, session::Column::ExpiresAt)))
                        .arg(Expr::value(expires_at)),
                ),
            )
            .filter(
                Condition::all()
                    .add(session::Column::SessionToken.eq(session_token))
                    .add(session::Column::ExpiresAt.gt(now()))
                    .add(session::Column::Restricted.eq(false)),
            )
            .exec_with_returning(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to extend session expiry", ErrorType::Session)
            })?;

        Ok(sessions.into_iter().next())
    }

    pub async fn get_user_for_mfa_attempt(
        ctx: &ServiceContext<'_>,
        session_token: &str,
    ) -> Result<Option<UserModel>> {
        let locked = LockedMfaAttempt::lock(ctx, session_token).await?;
        let Some(locked) = locked else {
            return Ok(None);
        };

        UserService::ensure_verified_for_authenticated_session(locked.user())?;
        Ok(Some(locked.into_user()))
    }

    pub async fn record_failed_mfa_attempt(
        ctx: &ServiceContext<'_>,
        session_token: &str,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                "failed to record restricted-session MFA rejection",
                ErrorType::Session,
            )
        };
        let result = Session::update_many()
            .col_expr(
                session::Column::MfaFailedAttempts,
                Expr::col(session::Column::MfaFailedAttempts).add(1),
            )
            .filter(
                Condition::all()
                    .add(session::Column::SessionToken.eq(session_token))
                    .add(session::Column::ExpiresAt.gt(now()))
                    .add(session::Column::Restricted.eq(true))
                    .add(
                        session::Column::MfaFailedAttempts
                            .lt(Self::MAX_MFA_FAILED_ATTEMPTS),
                    ),
            )
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;

        if result.rows_affected != 1 {
            bail!(make_error());
        }

        Ok(())
    }

    pub async fn get_user(
        ctx: &ServiceContext<'_>,
        session_token: &str,
        restricted: bool,
    ) -> Result<UserModel> {
        info!("Looking up user for session token");

        let make_error = || {
            Error::new(
                "failed to get user associated with session token",
                ErrorType::Session,
            )
        };

        let session =
            Self::get_optional_matching_restricted(ctx, session_token, restricted)
                .await
                .or_raise(make_error)?;
        let session = match session {
            Some(session) => session,
            None => {
                bail!(Error::new(
                    "cannot get user associated with session token, session does not exist",
                    ErrorType::InvalidSessionToken,
                ));
            }
        };

        let user_opt = User::find_by_id(session.user_id)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;

        match user_opt {
            Some(user) => {
                UserService::ensure_verified_for_authenticated_session(&user)?;
                Ok(user)
            }
            None => bail!(Error::new(
                "cannot get user associated with session token, user does not exist",
                ErrorType::UserNotFound
            )),
        }
    }

    pub async fn get_user_with_id(
        ctx: &ServiceContext<'_>,
        session_token: &str,
        restricted: bool,
        user_id: i64,
    ) -> Result<UserModel> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to check that user associated with a session matches user ID {} (restricted {})",
                    user_id, restricted,
                ),
                ErrorType::Session,
            )
        };

        let user = Self::get_user(ctx, session_token, restricted)
            .await
            .or_raise(make_error)?;

        if user.user_id != user_id {
            error!(
                "Passed user ID ({}) does not match session token ({})",
                user_id, user.user_id,
            );
            bail!(Error::new(
                format!(
                    "user associated with session (ID {}) does not match expected user ID {}",
                    user.user_id, user_id,
                ),
                ErrorType::SessionUserId {
                    active_user_id: user_id,
                    session_user_id: user.user_id,
                }
            ));
        }

        Ok(user)
    }

    pub async fn get_all(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<Vec<SessionModel>> {
        info!("Getting all sessions for user ID {user_id}");

        let make_error = || {
            Error::new(
                format!("failed to get all sessions for user ID {}", user_id),
                ErrorType::Session,
            )
        };

        let txn = ctx.transaction();
        let sessions = Session::find()
            .filter(
                Condition::all()
                    .add(session::Column::UserId.eq(user_id))
                    .add(session::Column::ExpiresAt.gt(now())),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        Ok(sessions)
    }

    pub async fn renew(ctx: &ServiceContext<'_>, input: RenewSession) -> Result<String> {
        Self::renew_matching_restricted(ctx, input, false).await
    }

    pub async fn renew_restricted(
        ctx: &ServiceContext<'_>,
        input: RenewSession,
    ) -> Result<String> {
        Self::renew_matching_restricted(ctx, input, true).await
    }

    async fn renew_matching_restricted(
        ctx: &ServiceContext<'_>,
        RenewSession {
            old_session_token,
            user_id,
            ip_address,
            user_agent,
        }: RenewSession,
        restricted: bool,
    ) -> Result<String> {
        info!("Renewing session");

        let make_error = || {
            Error::new(
                format!("failed to renew session for user ID {}", user_id),
                ErrorType::Session,
            )
        };

        let old_session =
            Self::get_optional_matching_restricted(ctx, &old_session_token, restricted)
                .await
                .or_raise(make_error)?
                .ok_or_else(|| {
                    Error::new(
                        "failed to look up session by token",
                        ErrorType::InvalidSessionToken,
                    )
                })?;

        if old_session.user_id != user_id {
            error!(
                "Requested session renewal, user IDs do not match! (current: {}, request: {})",
                old_session.user_id, user_id,
            );
            bail!(Error::new(
                format!(
                    "cannot renew session for user ID {}, this session is for user ID {}",
                    user_id, old_session.user_id
                ),
                ErrorType::SessionUserId {
                    active_user_id: user_id,
                    session_user_id: old_session.user_id,
                }
            ));
        }

        let user = User::find_by_id(user_id)
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .ok_or_raise(|| {
                Error::new(
                    format!("cannot renew session for missing user ID {user_id}"),
                    ErrorType::UserNotFound,
                )
            })?;
        UserService::ensure_verified_for_authenticated_session(&user)?;

        let (result1, session_token_result) = join!(
            Self::invalidate(ctx, old_session_token),
            Self::create(
                ctx,
                CreateSession {
                    user_id,
                    ip_address,
                    user_agent,
                    restricted: false,
                }
            ),
        );
        let (_, session_token) =
            raise_multiple!(result1, session_token_result; make_error);

        Ok(session_token)
    }

    pub async fn invalidate(
        ctx: &ServiceContext<'_>,
        session_token: String,
    ) -> Result<()> {
        info!("Invalidating session");

        let make_error =
            || Error::new("failed to invalidate session", ErrorType::Session);

        let txn = ctx.transaction();
        let DeleteResult { rows_affected, .. } = Session::delete_by_id(session_token)
            .exec(txn)
            .await
            .or_raise(make_error)?;

        if rows_affected != 1 {
            error!("This session was already deleted or does not exist");
            bail!(Error::new(
                "cannot invalidate session, already deleted or does not exist",
                ErrorType::InvalidSessionToken
            ));
        }

        Ok(())
    }

    pub async fn invalidate_others(
        ctx: &ServiceContext<'_>,
        session_token: &str,
        user_id: i64,
    ) -> Result<u64> {
        info!("Invalidation all other session IDs for user ID {user_id}");

        let make_error = || {
            Error::new(
                format!(
                    "failed to invalidate all other sessions for user ID {}",
                    user_id,
                ),
                ErrorType::Session,
            )
        };

        let txn = ctx.transaction();
        let session = Self::get(ctx, session_token).await.or_raise(make_error)?;

        if session.user_id != user_id {
            error!(
                "Requested invalidation of other sessions, user IDs do not match! (current: {}, request: {})",
                session.user_id, user_id,
            );
            bail!(Error::new(
                format!(
                    "cannot invalidate all other sessions for user ID {}, but this session is for user ID {}",
                    user_id, session.user_id
                ),
                ErrorType::SessionUserId {
                    active_user_id: user_id,
                    session_user_id: session.user_id,
                }
            ));
        }

        let DeleteResult { rows_affected, .. } = Session::delete_many()
            .filter(
                Condition::all()
                    .add(session::Column::SessionToken.ne(session_token))
                    .add(session::Column::UserId.eq(user_id)),
            )
            .exec(txn)
            .await
            .or_raise(make_error)?;

        debug!("User ID {user_id}: {rows_affected} other sessions were invalidated");
        Ok(rows_affected)
    }

    pub async fn invalidate_all(ctx: &ServiceContext<'_>, user_id: i64) -> Result<u64> {
        info!("Invalidating all session IDs for user ID {user_id}");

        let make_error = || {
            Error::new(
                format!("failed to invalidate all sessions for user ID {user_id}"),
                ErrorType::Session,
            )
        };

        let DeleteResult { rows_affected, .. } = Session::delete_many()
            .filter(session::Column::UserId.eq(user_id))
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;

        debug!("User ID {user_id}: {rows_affected} sessions were invalidated");
        Ok(rows_affected)
    }

    pub async fn prune(ctx: &ServiceContext<'_>) -> Result<u64> {
        info!("Pruning all expired sessions");

        let make_error =
            || Error::new("failed to prune all expired sessions", ErrorType::Session);

        let txn = ctx.transaction();
        let DeleteResult { rows_affected, .. } = Session::delete_many()
            .filter(session::Column::ExpiresAt.lte(now()))
            .exec(txn)
            .await
            .or_raise(make_error)?;

        debug!("{rows_affected} expired sessions were pruned");
        Ok(rows_affected)
    }
}

/// Extends only once half the lifetime is used up, bounding how often lookups write.
fn sliding_session_expiry(
    now: OffsetDateTime,
    expires_at: OffsetDateTime,
    normal_session_duration: TimeDuration,
) -> Option<OffsetDateTime> {
    let remaining = expires_at - now;
    (remaining.is_positive() && remaining <= normal_session_duration / 2)
        .then(|| now + normal_session_duration)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::context::test_state::state_with_database;
    use crate::services::user::test_support::Script;
    use crate::types::{
        UserColorScheme, UserFontPreference, UserNotificationDisplayMode, UserType,
    };
    use sea_orm::{
        DbBackend, DbErr, MockDatabase, MockExecResult, QueryTrait, TransactionTrait,
    };
    use std::net::{IpAddr, Ipv4Addr};

    /// Runs one lookup of `stored`, answering an expiry update with `updated`, and returns the result with the update's SQL.
    async fn look_up(
        stored: &SessionModel,
        updated: std::result::Result<Vec<SessionModel>, DbErr>,
    ) -> (Result<Option<SessionModel>>, Option<String>) {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([vec![stored.clone()]])
            .append_query_results([vec![verified_user()]]);
        let database = match updated {
            Ok(updated) => database.append_query_results([updated]),
            Err(error) => database.append_query_errors([error]),
        }
        .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let session = SessionService::get_optional_matching_restricted(
            &ctx,
            &stored.session_token,
            stored.restricted,
        )
        .await;
        drop(ctx);
        transaction.commit().await.unwrap();

        let update = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .find(|sql| sql.starts_with("UPDATE"));
        (session, update)
    }

    fn verified_user() -> UserModel {
        UserModel {
            user_id: 123,
            user_type: UserType::Regular,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            revision: 0,
            deleted_at: None,
            platform_banned_at: None,
            platform_ban_reason: None,
            platform_banned_by: None,
            name: "Example User".to_owned(),
            slug: "example-user".to_owned(),
            name_changes_left: 2,
            last_name_change_added_at: OffsetDateTime::UNIX_EPOCH,
            last_renamed_at: None,
            email: "user@example.com".to_owned(),
            email_verified_at: Some(OffsetDateTime::UNIX_EPOCH),
            email_validation_info: None,
            email_validation_at: None,
            password: "stored-password-hash".to_owned(),
            multi_factor_secret: Some("mfa-secret".to_owned()),
            multi_factor_recovery_codes: None,
            multi_factor_last_totp_step: None,
            locales: vec!["en".to_owned()],
            color_scheme: UserColorScheme::System,
            font_preference: UserFontPreference::Default,
            no_redirect: false,
            desktop_notifications_enabled: false,
            notify_forum_replies: true,
            message_email_forwarding: "disabled".to_owned(),
            notification_display_mode: UserNotificationDisplayMode::Standard,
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

    fn stored_session(remaining: TimeDuration, restricted: bool) -> SessionModel {
        SessionModel {
            session_token: "wj:session".to_owned(),
            user_id: 123,
            created_at: OffsetDateTime::UNIX_EPOCH,
            expires_at: now() + remaining,
            ip_address: IpNetwork::from(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            user_agent: "session-test".to_owned(),
            restricted,
            mfa_failed_attempts: 0,
        }
    }

    #[tokio::test]
    async fn aging_session_lookup_extends_the_same_token() {
        let stored = stored_session(TimeDuration::minutes(1), false);
        let extended = SessionModel {
            expires_at: now() + TimeDuration::days(30),
            ..stored.clone()
        };

        let (session, update) = look_up(&stored, Ok(vec![extended.clone()])).await;
        assert_eq!(session.unwrap(), Some(extended));
        let update = update.expect("an aging session should be extended");
        let (assignments, condition) = update.split_once(" WHERE ").unwrap();
        assert!(assignments.starts_with(r#"UPDATE "session" SET "expires_at" = "#));
        assert!(!assignments.contains("session_token"));
        assert!(condition.contains(r#""session"."session_token" = 'wj:session'"#));
        assert!(condition.contains(r#""session"."expires_at" > "#));
        assert!(condition.contains(r#""session"."restricted" = FALSE"#));

        let (session, _) = look_up(&stored, Ok(Vec::new())).await;
        assert_eq!(
            session.unwrap(),
            None,
            "a session invalidated meanwhile must not resolve"
        );

        let (session, _) =
            look_up(&stored, Err(DbErr::Custom("write failed".to_owned()))).await;
        assert!(session.is_err());
    }

    #[tokio::test]
    async fn sliding_extension_update_cannot_move_expiry_backward() {
        let stored = stored_session(TimeDuration::minutes(1), false);
        let extended = SessionModel {
            expires_at: now() + TimeDuration::days(30),
            ..stored.clone()
        };

        let (session, update) = look_up(&stored, Ok(vec![extended.clone()])).await;
        assert_eq!(session.unwrap(), Some(extended));
        let update = update.expect("an aging session should be extended");
        let (assignments, _) = update.split_once(" WHERE ").unwrap();
        assert!(
            assignments.contains(r#"GREATEST("session"."expires_at","#),
            "the extension must keep the later of the stored and candidate expiries, got: {assignments}"
        );
    }

    #[tokio::test]
    async fn fresh_and_restricted_session_lookups_do_not_write() {
        for stored in [
            stored_session(TimeDuration::days(30), false),
            stored_session(TimeDuration::minutes(1), true),
        ] {
            let (session, update) = look_up(&stored, Ok(Vec::new())).await;
            assert_eq!(session.unwrap(), Some(stored));
            assert_eq!(update, None);
        }
    }

    #[test]
    fn session_expiry_slides_only_in_the_second_half_of_its_lifetime() {
        let now = OffsetDateTime::UNIX_EPOCH;
        let lifetime = TimeDuration::days(30);
        let half = TimeDuration::days(15);
        let second = TimeDuration::SECOND;
        let slide = |remaining| sliding_session_expiry(now, now + remaining, lifetime);

        assert_eq!(slide(lifetime), None);
        assert_eq!(slide(half + second), None);
        assert_eq!(slide(half), Some(now + lifetime));
        assert_eq!(slide(second), Some(now + lifetime));
        assert_eq!(slide(TimeDuration::ZERO), None);
        assert_eq!(slide(-second), None);
    }

    #[test]
    fn mfa_attempt_lookup_is_bounded_and_row_locked() {
        let statement = SessionService::mfa_attempt_session_query("restricted-token")
            .build(DbBackend::Postgres)
            .to_string();

        assert!(statement.contains("mfa_failed_attempts"));
        assert!(statement.contains("< 5"));
        assert!(statement.ends_with("FOR UPDATE"));
    }

    #[test]
    fn mfa_attempt_user_lookup_is_row_locked_across_sessions() {
        let statement = SessionService::mfa_attempt_user_query(42)
            .build(DbBackend::Postgres)
            .to_string();

        assert!(statement.contains("user_id"));
        assert!(statement.ends_with("FOR UPDATE"));
    }

    #[test]
    fn cap_listing_orders_by_creation_then_token() {
        let statement = SessionService::live_sessions_for_cap_query(42)
            .build(DbBackend::Postgres)
            .to_string();

        assert!(
            statement.contains(
                "ORDER BY \"session\".\"created_at\" ASC, \"session\".\"session_token\" ASC",
            ),
            "the cap listing must order deterministically, got: {statement}",
        );
    }

    fn cap_session(
        token: &str,
        created_at: OffsetDateTime,
        restricted: bool,
    ) -> SessionModel {
        SessionModel {
            session_token: token.to_owned(),
            created_at,
            ..stored_session(TimeDuration::days(1), restricted)
        }
    }

    #[test]
    fn cap_eviction_never_selects_the_new_session() {
        let epoch = OffsetDateTime::UNIX_EPOCH;
        let live: Vec<SessionModel> = (0..11)
            .map(|index| {
                cap_session(
                    &format!("token-{index:02}"),
                    epoch + TimeDuration::seconds(i64::from(index)),
                    false,
                )
            })
            .collect();

        // The new session is the oldest of the eleven; the cap still
        // evicts the next-oldest session instead of it.
        assert_eq!(
            SessionService::cap_eviction_candidates(&live, "token-00"),
            ["token-01"],
        );
        // At the cap exactly, nothing is evicted.
        assert!(
            SessionService::cap_eviction_candidates(&live[..10], "token-00").is_empty()
        );
    }

    #[test]
    fn cap_eviction_is_deterministic_for_equal_timestamps() {
        let epoch = OffsetDateTime::UNIX_EPOCH;
        let live: Vec<SessionModel> = (0..12)
            .map(|index| cap_session(&format!("token-{index:02}"), epoch, false))
            .collect();

        assert_eq!(
            SessionService::cap_eviction_candidates(&live, "token-11"),
            ["token-00", "token-01"],
        );
    }

    #[test]
    fn cap_eviction_spares_restricted_sessions_until_last() {
        let epoch = OffsetDateTime::UNIX_EPOCH;
        let mut live = vec![cap_session("token-mfa", epoch, true)];
        live.extend((0..10).map(|index| {
            cap_session(
                &format!("token-{index:02}"),
                epoch + TimeDuration::seconds(60 + i64::from(index)),
                false,
            )
        }));

        // The restricted session is the oldest, but the excess is taken
        // from the unrestricted sessions.
        assert_eq!(
            SessionService::cap_eviction_candidates(&live, "token-09"),
            ["token-00"],
        );

        // With only restricted sessions left, the oldest restricted
        // session other than the new one is evicted.
        let restricted: Vec<SessionModel> = (0..11)
            .map(|index| {
                cap_session(
                    &format!("token-r{index:02}"),
                    epoch + TimeDuration::seconds(i64::from(index)),
                    true,
                )
            })
            .collect();
        assert_eq!(
            SessionService::cap_eviction_candidates(&restricted, "token-r10"),
            ["token-r00"],
        );
    }

    #[tokio::test]
    async fn session_creation_takes_the_cap_lock_before_inserting() {
        let created = SessionModel {
            session_token: "wj:session-new".to_owned(),
            ..stored_session(TimeDuration::days(30), false)
        };
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_exec_results([MockExecResult {
                last_insert_id: 0,
                rows_affected: 1,
            }])
            .append_query_results([vec![verified_user()]])
            .append_query_results([vec![created.clone()]])
            .append_query_results([vec![created]])
            .into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let token = SessionService::create(
            &ctx,
            CreateSession {
                user_id: 123,
                ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                user_agent: "session-test".to_owned(),
                restricted: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(token, "wj:session-new");
        drop(ctx);
        transaction.commit().await.unwrap();

        let statements: Vec<String> = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .collect();
        let lock_at = statements
            .iter()
            .position(|sql| sql.contains("pg_advisory_xact_lock"))
            .expect("creation must take the per-account cap lock");
        let insert_at = statements
            .iter()
            .position(|sql| sql.starts_with("INSERT INTO"))
            .expect("creation must insert the session");
        assert!(
            lock_at < insert_at,
            "the cap lock must precede the insert: {statements:?}",
        );
    }

    fn cap_lock_exec() -> MockExecResult {
        MockExecResult {
            last_insert_id: 0,
            rows_affected: 1,
        }
    }

    async fn create_with_database(
        database: sea_orm::DatabaseConnection,
    ) -> (Result<String>, Vec<String>) {
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let result = SessionService::create(
            &ctx,
            CreateSession {
                user_id: 123,
                ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                user_agent: "session-test".to_owned(),
                restricted: false,
            },
        )
        .await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .collect();
        (result, statements)
    }

    #[tokio::test]
    async fn session_creation_fails_when_the_cap_lock_cannot_be_taken() {
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_exec_errors([DbErr::Custom("lock failed".to_owned())])
            .into_connection();
        let (result, _) = create_with_database(database).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn session_creation_fails_when_the_cap_listing_fails() {
        let created = SessionModel {
            session_token: "wj:session-new".to_owned(),
            ..stored_session(TimeDuration::days(30), false)
        };
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_exec_results([cap_lock_exec()])
            .append_query_results([vec![verified_user()]])
            .append_query_results([vec![created.clone()]])
            .append_query_errors([DbErr::Custom("listing failed".to_owned())])
            .into_connection();
        let (result, _) = create_with_database(database).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn session_creation_evicts_down_to_the_cap() {
        let created = SessionModel {
            session_token: "wj:session-new".to_owned(),
            ..stored_session(TimeDuration::days(30), false)
        };
        let mut live: Vec<SessionModel> = (0..11)
            .map(|index| {
                cap_session(
                    &format!("token-{index:02}"),
                    OffsetDateTime::UNIX_EPOCH + TimeDuration::seconds(i64::from(index)),
                    false,
                )
            })
            .collect();
        live.push(created.clone());
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_exec_results([cap_lock_exec(), cap_lock_exec()])
            .append_query_results([vec![verified_user()]])
            .append_query_results([vec![created]])
            .append_query_results([live])
            .into_connection();
        let (result, statements) = create_with_database(database).await;
        assert_eq!(result.unwrap(), "wj:session-new");
        let delete = statements
            .iter()
            .find(|sql| sql.starts_with("DELETE"))
            .expect("an over-cap creation must evict");
        assert!(delete.contains("token-00"), "got: {delete}");
        assert!(delete.contains("token-01"), "got: {delete}");
        assert!(!delete.contains("wj:session-new"), "got: {delete}");
    }

    const TOKEN: &str = "wj:session";

    fn unverified_user() -> UserModel {
        UserModel {
            email_verified_at: None,
            ..verified_user()
        }
    }

    fn fresh_session() -> SessionModel {
        stored_session(TimeDuration::days(30), false)
    }

    fn assert_no_writes(sql: &[String]) {
        assert!(sql.iter().all(|sql| sql.starts_with("SELECT")), "{sql:#?}");
    }

    async fn mfa_user(ctx: &ServiceContext<'_>) -> Result<Option<UserModel>> {
        SessionService::get_user_for_mfa_attempt(ctx, TOKEN).await
    }

    #[tokio::test]
    async fn mfa_attempt_locks_the_live_restricted_session_and_its_owner() {
        let script = Script::default()
            .rows([stored_session(TimeDuration::minutes(1), true)])
            .rows([verified_user()]);
        let (user, sql) = script.run(mfa_user).await;
        assert_eq!(user.unwrap(), Some(verified_user()));
        for predicate in [
            r#""session"."session_token" = 'wj:session'"#,
            r#""session"."expires_at" > "#,
            r#""session"."restricted" = TRUE"#,
            r#""session"."mfa_failed_attempts" < 5"#,
        ] {
            assert!(sql[0].contains(predicate), "{predicate}");
        }
        assert!(sql[0].ends_with("FOR UPDATE"));
        assert!(sql[1].contains(r#""user"."user_id" = 123"#));
        assert!(sql[1].ends_with("FOR UPDATE"));

        script
            .assert_failures_surface(ErrorType::Session, mfa_user)
            .await;
    }

    #[tokio::test]
    async fn mfa_attempt_is_refused_without_a_usable_session_and_owner() {
        let (user, _) = Script::default().no_rows().run(mfa_user).await;
        assert_eq!(user.unwrap(), None);

        let found =
            Script::default().rows([stored_session(TimeDuration::minutes(1), true)]);
        for (script, expected) in [
            (found.clone().no_rows(), ErrorType::UserNotFound),
            (
                found.rows([unverified_user()]),
                ErrorType::InvalidAuthentication,
            ),
        ] {
            let (user, _) = script.run(mfa_user).await;
            assert_eq!(user.unwrap_err().error_type, expected);
        }
    }

    async fn record_failure(ctx: &ServiceContext<'_>) -> Result<()> {
        SessionService::record_failed_mfa_attempt(ctx, TOKEN).await
    }

    #[tokio::test]
    async fn failed_mfa_attempt_is_counted_only_below_the_limit() {
        let script = Script::default().affected(1);
        let (recorded, sql) = script.run(record_failure).await;
        recorded.unwrap();
        let (assignment, condition) = sql[0].split_once(" WHERE ").unwrap();
        assert!(
            assignment.starts_with(r#"UPDATE "session" SET "mfa_failed_attempts" ="#)
        );
        assert!(assignment.contains(r#""mfa_failed_attempts" + 1"#));
        for predicate in [
            r#""session"."session_token" = 'wj:session'"#,
            r#""session"."expires_at" > "#,
            r#""session"."restricted" = TRUE"#,
            r#""session"."mfa_failed_attempts" < 5"#,
        ] {
            assert!(condition.contains(predicate), "{predicate}");
        }
        script
            .assert_failures_surface(ErrorType::Session, record_failure)
            .await;

        let (recorded, _) = Script::default().affected(0).run(record_failure).await;
        assert_eq!(recorded.unwrap_err().error_type, ErrorType::Session);
    }

    #[tokio::test]
    async fn session_lookup_distinguishes_missing_sessions_from_missing_owners() {
        for script in [
            Script::default().no_rows(),
            Script::default().rows([fresh_session()]).no_rows(),
            Script::default()
                .rows([fresh_session()])
                .rows([unverified_user()]),
        ] {
            let (session, sql) = script
                .run(async |ctx| SessionService::get(ctx, TOKEN).await)
                .await;
            assert_eq!(
                session.unwrap_err().error_type,
                ErrorType::InvalidSessionToken
            );
            assert_no_writes(&sql);
        }
    }

    #[tokio::test]
    async fn session_user_is_found_only_for_the_requested_kind_of_session() {
        for (restricted, kind) in [(false, "FALSE"), (true, "TRUE")] {
            let get_user = async |ctx: &ServiceContext<'_>| {
                SessionService::get_user(ctx, TOKEN, restricted).await
            };
            let script = Script::default()
                .rows([stored_session(TimeDuration::days(30), restricted)])
                .rows([verified_user()])
                .rows([verified_user()]);
            let (user, sql) = script.run(get_user).await;
            assert_eq!(user.unwrap(), verified_user());
            assert!(sql[0].contains(r#""session"."expires_at" > "#));
            assert!(sql[0].contains(&format!(r#""session"."restricted" = {kind}"#)));
            assert_eq!(
                sql[0].contains(r#""session"."mfa_failed_attempts" < 5"#),
                restricted
            );
            script
                .assert_failures_surface(ErrorType::Session, get_user)
                .await;
        }
    }

    #[tokio::test]
    async fn session_user_is_refused_when_the_session_or_owner_is_unusable() {
        let found = Script::default()
            .rows([fresh_session()])
            .rows([verified_user()]);
        for (script, expected) in [
            (Script::default().no_rows(), ErrorType::InvalidSessionToken),
            (found.clone().no_rows(), ErrorType::UserNotFound),
            (
                found.rows([unverified_user()]),
                ErrorType::InvalidAuthentication,
            ),
        ] {
            let (user, sql) = script
                .run(async |ctx| SessionService::get_user(ctx, TOKEN, false).await)
                .await;
            assert_eq!(user.unwrap_err().error_type, expected);
            assert_no_writes(&sql);
        }
    }

    #[tokio::test]
    async fn session_user_must_match_the_expected_user() {
        log::set_max_level(log::LevelFilter::Trace);
        let script = Script::default()
            .rows([fresh_session()])
            .rows([verified_user()])
            .rows([verified_user()]);
        let as_owner = async |ctx: &ServiceContext<'_>| {
            SessionService::get_user_with_id(ctx, TOKEN, false, 123).await
        };
        let (user, _) = script.run(as_owner).await;
        assert_eq!(user.unwrap().user_id, 123);
        script
            .assert_failures_surface(ErrorType::Session, as_owner)
            .await;

        let (user, _) = script
            .run(async |ctx| SessionService::get_user_with_id(ctx, TOKEN, false, 7).await)
            .await;
        assert_eq!(
            user.unwrap_err().error_type,
            ErrorType::SessionUserId {
                active_user_id: 7,
                session_user_id: 123,
            }
        );
    }

    #[tokio::test]
    async fn all_sessions_lists_only_live_sessions_of_the_user() {
        let list =
            async |ctx: &ServiceContext<'_>| SessionService::get_all(ctx, 123).await;
        let stored = [
            fresh_session(),
            stored_session(TimeDuration::minutes(1), true),
        ];
        let script = Script::default().rows(stored.clone());
        let (sessions, sql) = script.run(list).await;
        assert_eq!(sessions.unwrap(), stored);
        assert!(sql[0].contains(r#""session"."user_id" = 123"#));
        assert!(sql[0].contains(r#""session"."expires_at" > "#));
        script
            .assert_failures_surface(ErrorType::Session, list)
            .await;
    }

    fn renewal_for(user_id: i64) -> RenewSession {
        RenewSession {
            old_session_token: TOKEN.to_owned(),
            user_id,
            ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
            user_agent: "session-test".to_owned(),
        }
    }

    fn renewing(old_session: SessionModel) -> Script {
        creating(
            Script::default()
                .rows([old_session])
                .rows([verified_user()])
                .rows([verified_user()])
                .affected(1),
        )
    }

    fn creating(script: Script) -> Script {
        let created = SessionModel {
            session_token: "wj:session-new".to_owned(),
            ..fresh_session()
        };
        script
            .affected(1)
            .rows([verified_user()])
            .rows([created.clone()])
            .rows([created])
    }

    #[tokio::test]
    async fn renewal_replaces_the_old_session_with_an_unrestricted_one() {
        let renew = async |ctx: &ServiceContext<'_>| {
            SessionService::renew(ctx, renewal_for(123)).await
        };
        let (token, sql) = renewing(fresh_session()).run(renew).await;
        assert_eq!(token.unwrap(), "wj:session-new");
        assert!(sql[0].contains(r#""session"."restricted" = FALSE"#));
        assert!(sql[3].starts_with(r#"DELETE FROM "session""#));
        assert!(sql[3].contains(r#""session"."session_token" = 'wj:session'"#));
        assert!(sql[6].starts_with(r#"INSERT INTO "session""#));
        assert!(sql[6].contains("'session-test', FALSE, 0)"));

        let restricted = stored_session(TimeDuration::minutes(1), true);
        let (token, sql) = renewing(restricted)
            .run(async |ctx| {
                SessionService::renew_restricted(ctx, renewal_for(123)).await
            })
            .await;
        assert_eq!(token.unwrap(), "wj:session-new");
        assert!(sql[0].contains(r#""session"."restricted" = TRUE"#));
        assert!(sql[0].contains(r#""session"."mfa_failed_attempts" < 5"#));
        assert!(sql[3].contains(r#""session"."session_token" = 'wj:session'"#));
        assert!(sql[6].contains("'session-test', FALSE, 0)"));
    }

    #[tokio::test]
    async fn renewal_reports_database_failures() {
        let renew = async |ctx: &ServiceContext<'_>| {
            SessionService::renew(ctx, renewal_for(123)).await
        };
        let script = renewing(fresh_session());
        for index in [0, 1, 2, 4, 5, 6, 7] {
            let (token, _) = script.failing_at(index).run(renew).await;
            assert_eq!(token.unwrap_err().error_type, ErrorType::Session, "{index}");
        }

        // The replacement is created alongside the deletion, so its statements still follow.
        let (token, _) = creating(script.failing_at(3)).run(renew).await;
        assert_eq!(token.unwrap_err().error_type, ErrorType::Session);
    }

    #[tokio::test]
    async fn renewal_of_a_concurrently_invalidated_session_yields_no_token() {
        let deletion_lost = Script::default()
            .rows([fresh_session()])
            .rows([verified_user()])
            .rows([verified_user()])
            .affected(0);
        let (token, _) = creating(deletion_lost)
            .run(async |ctx| SessionService::renew(ctx, renewal_for(123)).await)
            .await;
        assert_eq!(token.unwrap_err().error_type, ErrorType::Session);
    }

    #[tokio::test]
    async fn renewal_is_refused_before_any_write() {
        log::set_max_level(log::LevelFilter::Trace);
        let found = Script::default()
            .rows([fresh_session()])
            .rows([verified_user()]);
        let wrong_user = ErrorType::SessionUserId {
            active_user_id: 7,
            session_user_id: 123,
        };
        for (user_id, script, expected) in [
            (
                123,
                Script::default().no_rows(),
                ErrorType::InvalidSessionToken,
            ),
            (7, found.clone(), wrong_user),
            (123, found.clone().no_rows(), ErrorType::UserNotFound),
            (
                123,
                found.rows([unverified_user()]),
                ErrorType::InvalidAuthentication,
            ),
        ] {
            let (token, sql) = script
                .run(async |ctx| SessionService::renew(ctx, renewal_for(user_id)).await)
                .await;
            assert_eq!(token.unwrap_err().error_type, expected);
            assert_no_writes(&sql);
        }
    }

    #[tokio::test]
    async fn invalidation_deletes_exactly_the_given_session() {
        let invalidate = async |ctx: &ServiceContext<'_>| {
            SessionService::invalidate(ctx, TOKEN.to_owned()).await
        };
        let script = Script::default().affected(1);
        let (invalidated, sql) = script.run(invalidate).await;
        invalidated.unwrap();
        assert_eq!(
            sql,
            [r#"DELETE FROM "session" WHERE "session"."session_token" = 'wj:session'"#]
        );
        script
            .assert_failures_surface(ErrorType::Session, invalidate)
            .await;

        let (invalidated, _) = Script::default().affected(0).run(invalidate).await;
        assert_eq!(
            invalidated.unwrap_err().error_type,
            ErrorType::InvalidSessionToken
        );
    }

    #[tokio::test]
    async fn invalidating_other_sessions_spares_the_current_one() {
        let invalidate = async |ctx: &ServiceContext<'_>| {
            SessionService::invalidate_others(ctx, TOKEN, 123).await
        };
        let script = Script::default()
            .rows([fresh_session()])
            .rows([verified_user()])
            .affected(2);
        let (count, sql) = script.run(invalidate).await;
        assert_eq!(count.unwrap(), 2);
        assert!(sql[2].starts_with(r#"DELETE FROM "session" WHERE "#));
        assert!(sql[2].contains(r#""session"."session_token" <> 'wj:session'"#));
        assert!(sql[2].contains(r#""session"."user_id" = 123"#));
        script
            .assert_failures_surface(ErrorType::Session, invalidate)
            .await;
    }

    #[tokio::test]
    async fn invalidating_other_sessions_requires_a_live_session_of_the_same_user() {
        log::set_max_level(log::LevelFilter::Trace);
        let (count, sql) = Script::default()
            .rows([fresh_session()])
            .rows([verified_user()])
            .run(async |ctx| SessionService::invalidate_others(ctx, TOKEN, 7).await)
            .await;
        assert_eq!(
            count.unwrap_err().error_type,
            ErrorType::SessionUserId {
                active_user_id: 7,
                session_user_id: 123,
            }
        );
        assert_no_writes(&sql);

        let (count, sql) = Script::default()
            .no_rows()
            .run(async |ctx| SessionService::invalidate_others(ctx, TOKEN, 123).await)
            .await;
        assert_eq!(count.unwrap_err().error_type, ErrorType::Session);
        assert_no_writes(&sql);
    }

    #[tokio::test]
    async fn invalidating_all_sessions_is_scoped_to_the_user() {
        let invalidate = async |ctx: &ServiceContext<'_>| {
            SessionService::invalidate_all(ctx, 123).await
        };
        let script = Script::default().affected(3);
        let (count, sql) = script.run(invalidate).await;
        assert_eq!(count.unwrap(), 3);
        assert_eq!(
            sql,
            [r#"DELETE FROM "session" WHERE "session"."user_id" = 123"#]
        );
        script
            .assert_failures_surface(ErrorType::Session, invalidate)
            .await;
    }

    #[tokio::test]
    async fn pruning_deletes_only_expired_sessions() {
        let script = Script::default().affected(4);
        let (count, sql) = script.run(SessionService::prune).await;
        assert_eq!(count.unwrap(), 4);
        assert!(
            sql[0]
                .starts_with(r#"DELETE FROM "session" WHERE "session"."expires_at" <= "#)
        );
        script
            .assert_failures_surface(ErrorType::Session, SessionService::prune)
            .await;
    }

    fn new_session(restricted: bool) -> CreateSession {
        CreateSession {
            user_id: 123,
            ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
            user_agent: "session-test".to_owned(),
            restricted,
        }
    }

    #[tokio::test]
    async fn restricted_sessions_expire_after_their_own_duration() {
        for restricted in [false, true] {
            let (token, sql) = creating(Script::default())
                .configure(|server| {
                    server.config.restricted_session_duration = TimeDuration::ZERO;
                })
                .run(async |ctx| {
                    SessionService::create(ctx, new_session(restricted)).await
                })
                .await;
            token.unwrap();
            let quoted: Vec<&str> = sql[2].split('\'').skip(1).step_by(2).collect();
            let [token, created_at, expires_at] = [quoted[0], quoted[1], quoted[2]];
            assert!(token.starts_with("wj:"));
            assert_eq!(created_at == expires_at, restricted, "{}", sql[2]);
        }
    }

    #[tokio::test]
    async fn session_creation_is_refused_for_missing_and_unverified_users() {
        for (script, expected) in [
            (
                Script::default().affected(1).no_rows(),
                ErrorType::UserNotFound,
            ),
            (
                Script::default().affected(1).rows([unverified_user()]),
                ErrorType::InvalidAuthentication,
            ),
        ] {
            let (token, sql) = script
                .run(async |ctx| SessionService::create(ctx, new_session(false)).await)
                .await;
            assert_eq!(token.unwrap_err().error_type, expected);
            assert_no_writes(&sql);
        }
    }

    #[tokio::test]
    async fn session_creation_reports_database_failures_including_eviction() {
        let created = SessionModel {
            session_token: "wj:session-new".to_owned(),
            ..fresh_session()
        };
        let live = vec![fresh_session(); 11];
        Script::default()
            .affected(1)
            .rows([verified_user()])
            .rows([created])
            .rows(live)
            .affected(1)
            .assert_failures_surface(ErrorType::CreateSession, async |ctx| {
                SessionService::create(ctx, new_session(false)).await
            })
            .await;
    }
}
