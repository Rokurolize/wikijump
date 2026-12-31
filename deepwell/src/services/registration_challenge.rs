use std::net::IpAddr;

use rand::RngExt;
use rand::distr::{Alphanumeric, SampleString};
use sea_orm::prelude::IpNetwork;
use sea_orm::{
    ActiveModelTrait, ConnectionTrait, FromQueryResult, Set, Statement, Value,
};
use serde::Serialize;
use time::{Duration, OffsetDateTime};

use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::hash::{TextHexHash, k12_hash, text_hash_to_hex};
use crate::models::registration_challenge;
use crate::services::{
    AuthenticationAttemptService, PlatformSettingsService, ServiceContext,
};
use crate::utils::{assert_is_csprng, now};

pub const REGISTRATION_CHALLENGE_TTL: Duration = Duration::minutes(10);
pub const REGISTRATION_PROOF_TTL: Duration = Duration::minutes(2);
pub const REGISTRATION_CHALLENGE_MAX_FAILED_ATTEMPTS: i32 = 5;

const ISSUE_MAX_PER_IP: i64 = 30;
const ISSUE_WINDOW_SECONDS: i64 = 3600;
const TOKEN_LENGTH: usize = 48;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RegistrationChallengeOperation {
    Add,
    Subtract,
    Multiply,
}

#[derive(Serialize, Clone)]
pub struct IssuedRegistrationChallenge {
    pub token: String,
    pub operation: RegistrationChallengeOperation,
    pub left_operand: i32,
    pub right_operand: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

impl std::fmt::Debug for IssuedRegistrationChallenge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedRegistrationChallenge")
            .field("token", &"..")
            .field("operation", &self.operation)
            .field("left_operand", &self.left_operand)
            .field("right_operand", &self.right_operand)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Serialize, Clone)]
pub struct VerifiedRegistrationChallenge {
    pub proof_token: String,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

impl std::fmt::Debug for VerifiedRegistrationChallenge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VerifiedRegistrationChallenge")
            .field("proof_token", &"..")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Debug)]
pub struct RegistrationChallengeService;

impl RegistrationChallengeService {
    pub async fn issue(
        ctx: &ServiceContext<'_>,
        ip_address: IpAddr,
    ) -> Result<IssuedRegistrationChallenge> {
        if !PlatformSettingsService::effective_registration_challenge_required(ctx)
            .await?
        {
            return Err(Error::new(
                "registration challenge issuance is disabled by platform policy",
                ErrorType::BadRequest,
            )
            .into());
        }

        let allowed = AuthenticationAttemptService::reserve(
            ctx,
            &AuthenticationAttemptService::register_challenge_ip_bucket(
                &ip_address.to_string(),
            ),
            ISSUE_MAX_PER_IP,
            ISSUE_WINDOW_SECONDS,
        )
        .await
        .or_raise(|| {
            Error::new(
                "failed to check registration challenge issue rate limit",
                ErrorType::DatabaseQuery,
            )
        })?;
        if !allowed {
            ctx.commit_expected_authentication_rejection();
            return Err(Error::new(
                "too many registration challenges, try again later",
                ErrorType::RateLimited,
            )
            .into());
        }

        ctx.transaction()
            .execute_unprepared(
                "DELETE FROM registration_challenge WHERE expires_at < NOW() - INTERVAL '1 day'",
            )
            .await
            .or_raise(|| {
                Error::new(
                    "failed to prune expired registration challenges",
                    ErrorType::DatabaseQuery,
                )
            })?;

        let token = Self::generate_token();
        let challenge = Self::generate_question();
        let expires_at = now() + REGISTRATION_CHALLENGE_TTL;
        let answer_hash = Self::hash_answer(&token, &challenge.answer);

        registration_challenge::ActiveModel {
            challenge_hash: Set(Self::hash_token(&token).to_string()),
            answer_hash: Set(answer_hash.to_string()),
            proof_hash: Set(None),
            failed_attempts: Set(0),
            expires_at: Set(expires_at),
            consumed_at: Set(None),
            proof_expires_at: Set(None),
            proof_consumed_at: Set(None),
            created_ip: Set(IpNetwork::from(ip_address)),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                "failed to issue registration challenge",
                ErrorType::DatabaseQuery,
            )
        })?;

        Ok(IssuedRegistrationChallenge {
            token,
            operation: challenge.operation,
            left_operand: challenge.left_operand,
            right_operand: challenge.right_operand,
            expires_at,
        })
    }

    pub async fn verify(
        ctx: &ServiceContext<'_>,
        token: &str,
        response: &str,
        ip_address: IpAddr,
    ) -> Result<VerifiedRegistrationChallenge> {
        let make_error = || {
            Error::new(
                "invalid or expired registration challenge",
                ErrorType::InvalidRegistrationChallenge,
            )
        };
        let Some(answer) = normalize_answer(response) else {
            return Err(make_error().into());
        };

        let proof_token = Self::generate_token();
        let proof_hash = Self::hash_proof(&proof_token);
        let proof_expires_at = now() + REGISTRATION_PROOF_TTL;
        let answer_hash = Self::hash_answer(token, &answer);
        let transaction = ctx.transaction();

        #[derive(Debug, FromQueryResult)]
        struct ConsumedRow {
            #[allow(dead_code)]
            registration_challenge_id: i64,
        }

        let consume_statement = Statement::from_sql_and_values(
            transaction.get_database_backend(),
            r#"
UPDATE registration_challenge
SET consumed_at = NOW(),
    proof_hash = $3,
    proof_expires_at = $4
WHERE challenge_hash = $1
  AND created_ip = $2::inet
  AND answer_hash = $5
  AND consumed_at IS NULL
  AND expires_at > NOW()
  AND failed_attempts < $6::integer
RETURNING registration_challenge_id
            "#,
            [
                Value::from(Self::hash_token(token).to_string()),
                Value::from(ip_address.to_string()),
                Value::from(proof_hash.to_string()),
                Value::from(proof_expires_at),
                Value::from(answer_hash.to_string()),
                Value::from(REGISTRATION_CHALLENGE_MAX_FAILED_ATTEMPTS),
            ],
        );
        let consumed = ConsumedRow::find_by_statement(consume_statement)
            .one(transaction)
            .await
            .or_raise(make_error)?;
        if consumed.is_some() {
            return Ok(VerifiedRegistrationChallenge {
                proof_token,
                expires_at: proof_expires_at,
            });
        }

        let failed_statement = Statement::from_sql_and_values(
            transaction.get_database_backend(),
            r#"
UPDATE registration_challenge
SET failed_attempts = failed_attempts + 1,
    consumed_at = CASE
        WHEN failed_attempts + 1 >= $3::integer THEN NOW()
        ELSE consumed_at
    END
WHERE challenge_hash = $1
  AND created_ip = $2::inet
  AND answer_hash <> $4
  AND consumed_at IS NULL
  AND expires_at > NOW()
            "#,
            [
                Value::from(Self::hash_token(token).to_string()),
                Value::from(ip_address.to_string()),
                Value::from(REGISTRATION_CHALLENGE_MAX_FAILED_ATTEMPTS),
                Value::from(answer_hash.to_string()),
            ],
        );
        transaction
            .execute_raw(failed_statement)
            .await
            .or_raise(|| {
                Error::new(
                    "failed to record registration challenge failure",
                    ErrorType::DatabaseQuery,
                )
            })?;
        ctx.commit_expected_authentication_rejection();

        Err(make_error().into())
    }

    pub async fn consume_proof(
        ctx: &ServiceContext<'_>,
        proof_token: Option<&str>,
        ip_address: IpAddr,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                "invalid or expired registration challenge",
                ErrorType::InvalidRegistrationChallenge,
            )
        };
        let Some(proof_token) = proof_token.map(str::trim).filter(|s| !s.is_empty())
        else {
            return Err(make_error().into());
        };

        #[derive(Debug, FromQueryResult)]
        struct ConsumedRow {
            #[allow(dead_code)]
            registration_challenge_id: i64,
        }

        let transaction = ctx.transaction();
        let statement = Statement::from_sql_and_values(
            transaction.get_database_backend(),
            r#"
UPDATE registration_challenge
SET proof_consumed_at = NOW()
WHERE proof_hash = $1
  AND created_ip = $2::inet
  AND consumed_at IS NOT NULL
  AND proof_expires_at > NOW()
  AND proof_consumed_at IS NULL
RETURNING registration_challenge_id
            "#,
            [
                Value::from(Self::hash_proof(proof_token).to_string()),
                Value::from(ip_address.to_string()),
            ],
        );
        let consumed = ConsumedRow::find_by_statement(statement)
            .one(transaction)
            .await
            .or_raise(make_error)?;
        if consumed.is_none() {
            return Err(make_error().into());
        }

        Ok(())
    }

    fn generate_token() -> String {
        let mut rng = rand::rng();
        assert_is_csprng(&rng);
        Alphanumeric.sample_string(&mut rng, TOKEN_LENGTH)
    }

    fn generate_question() -> ChallengeQuestion {
        let mut rng = rand::rng();
        assert_is_csprng(&rng);
        match rng.random_range(0..3) {
            0 => {
                let left_operand = rng.random_range(12..99);
                let right_operand = rng.random_range(11..99);
                ChallengeQuestion {
                    operation: RegistrationChallengeOperation::Add,
                    left_operand,
                    right_operand,
                    answer: (left_operand + right_operand).to_string(),
                }
            }
            1 => {
                let left_operand = rng.random_range(25..100);
                let right_operand = rng.random_range(10..left_operand);
                ChallengeQuestion {
                    operation: RegistrationChallengeOperation::Subtract,
                    left_operand,
                    right_operand,
                    answer: (left_operand - right_operand).to_string(),
                }
            }
            _ => {
                let left_operand = rng.random_range(6..16);
                let right_operand = rng.random_range(6..16);
                ChallengeQuestion {
                    operation: RegistrationChallengeOperation::Multiply,
                    left_operand,
                    right_operand,
                    answer: (left_operand * right_operand).to_string(),
                }
            }
        }
    }

    fn hash_token(token: &str) -> TextHexHash {
        text_hash_to_hex(&k12_hash(
            format!("registration_challenge:token:{token}").as_bytes(),
        ))
    }

    fn hash_answer(token: &str, answer: &str) -> TextHexHash {
        text_hash_to_hex(&k12_hash(
            format!("registration_challenge:answer:{token}:{answer}").as_bytes(),
        ))
    }

    fn hash_proof(proof_token: &str) -> TextHexHash {
        text_hash_to_hex(&k12_hash(
            format!("registration_challenge:proof:{proof_token}").as_bytes(),
        ))
    }
}

struct ChallengeQuestion {
    operation: RegistrationChallengeOperation,
    left_operand: i32,
    right_operand: i32,
    answer: String,
}

fn normalize_answer(response: &str) -> Option<String> {
    let trimmed = response.trim();
    if trimmed.is_empty() || trimmed.len() > 16 {
        return None;
    }
    let value: i32 = trimmed.parse().ok()?;
    Some(value.to_string())
}

#[cfg(test)]
mod tests;
