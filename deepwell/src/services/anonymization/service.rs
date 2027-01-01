/*
 * services/anonymization/service.rs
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
    AnonymizePagesInput, AnonymizePagesOutput, AnonymizeUserInput, AnonymizeUserOutput,
};
use crate::constants::ANONYMOUS_USER_ID;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::file::{self, Entity as File};
use crate::models::file_revision::{self, Entity as FileRevision};
use crate::models::forum_post_revision::{self, Entity as ForumPostRevision};
use crate::models::page::{self, Entity as Page};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::models::page_vote::{self, Entity as PageVote};
use crate::models::relation::{self, Entity as Relation};
use crate::models::user::{self, Entity as User};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::relation::relation_type_condition;
use crate::services::{SessionService, UserService};
use crate::types::{Reference, RelationObjectType, RelationType, UserType};
use crate::utils::now;
use sea_orm::sea_query::Expr;
use sea_orm::{ColumnTrait, Condition, EntityTrait, ExprTrait, QueryFilter};
use std::collections::HashSet;

pub const MAX_ANONYMIZE_PAGES: usize = 500;

pub fn validate_anonymize_page_ids(page_ids: &[i64]) -> Result<Vec<i64>> {
    if page_ids.is_empty() {
        bail!(Error::new(
            "anonymization requires at least one page ID",
            ErrorType::BadRequest,
        ));
    }
    if page_ids.len() > MAX_ANONYMIZE_PAGES {
        bail!(Error::new(
            format!(
                "cannot anonymize more than {MAX_ANONYMIZE_PAGES} pages in one request",
            ),
            ErrorType::BadRequest,
        ));
    }
    let mut seen = HashSet::with_capacity(page_ids.len());
    let mut unique = Vec::with_capacity(page_ids.len());
    for &page_id in page_ids {
        if page_id <= 0 {
            bail!(Error::new(
                format!("invalid page ID {page_id} in anonymization request"),
                ErrorType::BadRequest,
            ));
        }
        if seen.insert(page_id) {
            unique.push(page_id);
        }
    }
    Ok(unique)
}

pub fn validate_anonymizable_user(user_id: i64, user_type: UserType) -> Result<()> {
    if user_id <= 0 || matches!(user_type, UserType::System | UserType::Site) {
        bail!(Error::new(
            format!("user ID {user_id} cannot be anonymized"),
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

#[derive(Debug)]
pub struct AnonymizationService;

impl AnonymizationService {
    pub async fn anonymize_pages(
        ctx: &ServiceContext<'_>,
        input: AnonymizePagesInput,
    ) -> Result<AnonymizePagesOutput> {
        let unique_page_ids = validate_anonymize_page_ids(&input.page_ids)?;
        let txn = ctx.transaction();
        let make_error = || {
            Error::new(
                format!("failed to anonymize pages on site ID {}", input.site_id),
                ErrorType::Page,
            )
        };

        let pages = Page::find()
            .filter(
                Condition::all()
                    .add(page::Column::SiteId.eq(input.site_id))
                    .add(page::Column::PageId.is_in(unique_page_ids.clone())),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;
        let matched_page_ids: Vec<i64> = pages.into_iter().map(|p| p.page_id).collect();
        if matched_page_ids.is_empty() {
            return Ok(AnonymizePagesOutput {
                site_id: input.site_id,
                pages_processed: 0,
                page_revisions_anonymized: 0,
                file_revisions_anonymized: 0,
                attributions_removed: 0,
            });
        }

        let rev_res = PageRevision::update_many()
            .col_expr(
                page_revision::Column::UserId,
                Expr::value(ANONYMOUS_USER_ID),
            )
            .filter(
                Condition::all()
                    .add(page_revision::Column::PageId.is_in(matched_page_ids.clone()))
                    .add_option(
                        input
                            .target_user_id
                            .map(|uid| page_revision::Column::UserId.eq(uid)),
                    ),
            )
            .exec(txn)
            .await
            .or_raise(make_error)?;

        let file_ids: Vec<i64> = File::find()
            .filter(file::Column::PageId.is_in(matched_page_ids.clone()))
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|f| f.file_id)
            .collect();

        let file_rev_count = if file_ids.is_empty() {
            0
        } else {
            FileRevision::update_many()
                .col_expr(
                    file_revision::Column::UserId,
                    Expr::value(ANONYMOUS_USER_ID),
                )
                .filter(
                    Condition::all()
                        .add(file_revision::Column::FileId.is_in(file_ids))
                        .add_option(
                            input
                                .target_user_id
                                .map(|uid| file_revision::Column::UserId.eq(uid)),
                        ),
                )
                .exec(txn)
                .await
                .or_raise(make_error)?
                .rows_affected
        };

        let ts = now();
        let attr_res = Relation::update_many()
            .col_expr(relation::Column::DeletedAt, Expr::value(Some(ts)))
            .col_expr(
                relation::Column::DeletedBy,
                Expr::value(Some(input.actor_user_id)),
            )
            .filter(
                Condition::all()
                    .add(relation_type_condition(RelationType::PageAttribution))
                    .add(relation::Column::DestType.eq(RelationObjectType::Page))
                    .add(relation::Column::DestId.is_in(matched_page_ids.clone()))
                    .add(relation::Column::DeletedAt.is_null())
                    .add(relation::Column::OverwrittenAt.is_null())
                    .add_option(
                        input
                            .target_user_id
                            .map(|uid| relation::Column::FromId.eq(uid)),
                    ),
            )
            .exec(txn)
            .await
            .or_raise(make_error)?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::PagesAnonymize {
                site_id: input.site_id,
                actor_user_id: input.actor_user_id,
                target_user_id: input.target_user_id,
                page_count: matched_page_ids.len() as i64,
                reason: &input.reason,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(AnonymizePagesOutput {
            site_id: input.site_id,
            pages_processed: matched_page_ids.len(),
            page_revisions_anonymized: rev_res.rows_affected,
            file_revisions_anonymized: file_rev_count,
            attributions_removed: attr_res.rows_affected,
        })
    }

    pub async fn anonymize_user(
        ctx: &ServiceContext<'_>,
        input: AnonymizeUserInput,
    ) -> Result<AnonymizeUserOutput> {
        let make_error = || {
            Error::new(
                format!("failed to anonymize user ID {}", input.user_id),
                ErrorType::User,
            )
        };
        let target = UserService::get_real(ctx, Reference::Id(input.user_id))
            .await
            .or_raise(make_error)?;
        validate_anonymizable_user(target.user_id, target.user_type)?;

        let txn = ctx.transaction();
        let ts = now();

        let page_revisions_anonymized = PageRevision::update_many()
            .col_expr(
                page_revision::Column::UserId,
                Expr::value(ANONYMOUS_USER_ID),
            )
            .filter(page_revision::Column::UserId.eq(input.user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        let file_revisions_anonymized = FileRevision::update_many()
            .col_expr(
                file_revision::Column::UserId,
                Expr::value(ANONYMOUS_USER_ID),
            )
            .filter(file_revision::Column::UserId.eq(input.user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        let forum_post_revisions_anonymized = ForumPostRevision::update_many()
            .col_expr(
                forum_post_revision::Column::UserId,
                Expr::value(ANONYMOUS_USER_ID),
            )
            .filter(forum_post_revision::Column::UserId.eq(input.user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        let votes_anonymized = PageVote::update_many()
            .col_expr(page_vote::Column::UserId, Expr::value(ANONYMOUS_USER_ID))
            .filter(page_vote::Column::UserId.eq(input.user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        let attributions_removed = Relation::update_many()
            .col_expr(relation::Column::DeletedAt, Expr::value(Some(ts)))
            .col_expr(
                relation::Column::DeletedBy,
                Expr::value(Some(input.actor_user_id)),
            )
            .filter(
                Condition::all()
                    .add(relation_type_condition(RelationType::PageAttribution))
                    .add(relation::Column::FromId.eq(input.user_id))
                    .add(relation::Column::DeletedAt.is_null())
                    .add(relation::Column::OverwrittenAt.is_null()),
            )
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        User::update_many()
            .col_expr(user::Column::RealName, Expr::value(Option::<String>::None))
            .col_expr(user::Column::Pronouns, Expr::value(Option::<String>::None))
            .col_expr(
                user::Column::Birthday,
                Expr::value(Option::<time::Date>::None),
            )
            .col_expr(user::Column::Location, Expr::value(Option::<String>::None))
            .col_expr(user::Column::Biography, Expr::value(Option::<String>::None))
            .col_expr(user::Column::Website, Expr::value(Option::<String>::None))
            .col_expr(user::Column::UserPage, Expr::value(Option::<String>::None))
            .col_expr(
                user::Column::ForumSignature,
                Expr::value(Option::<String>::None),
            )
            .col_expr(
                user::Column::AvatarS3Hash,
                Expr::value(Option::<Vec<u8>>::None),
            )
            .col_expr(
                user::Column::TinyavatarS3Hash,
                Expr::value(Option::<Vec<u8>>::None),
            )
            .col_expr(user::Column::UpdatedAt, Expr::value(Some(ts)))
            .col_expr(
                user::Column::Revision,
                Expr::col(user::Column::Revision).add(1),
            )
            .filter(user::Column::UserId.eq(input.user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?;

        UserService::invalidate_avatar_cache(ctx, input.user_id)
            .await
            .or_raise(make_error)?;

        let mut account_deleted = false;
        if input.delete_user {
            SessionService::invalidate_all(ctx, input.user_id)
                .await
                .or_raise(make_error)?;
            UserService::delete(
                ctx,
                Reference::Id(input.user_id),
                input.actor_user_id,
                input.ip_address,
            )
            .await
            .or_raise(make_error)?;
            account_deleted = true;
        }

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::UserAnonymize {
                user_id: input.user_id,
                actor_user_id: input.actor_user_id,
                account_deleted,
                reason: &input.reason,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(AnonymizeUserOutput {
            user_id: input.user_id,
            page_revisions_anonymized,
            file_revisions_anonymized,
            forum_post_revisions_anonymized,
            votes_anonymized,
            attributions_removed,
            account_deleted,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};
    use crate::services::context::test_state::{
        inserted_id_row, sample_page, sample_user, state_with_redis_reply,
    };
    use crate::services::user::test_support::Script;
    use sea_orm::{DbBackend, MockDatabase, MockExecResult, TransactionTrait};
    use std::net::{IpAddr, Ipv4Addr};
    use time::OffsetDateTime;

    #[test]
    fn validate_anonymize_page_ids_deduplicates_and_rejects_invalid_inputs() {
        assert_eq!(
            validate_anonymize_page_ids(&[5, 2, 5, 9]).unwrap(),
            vec![5, 2, 9]
        );
        assert_eq!(
            validate_anonymize_page_ids(&[]).unwrap_err().error_type,
            ErrorType::BadRequest
        );
        assert_eq!(
            validate_anonymize_page_ids(&[1, 0]).unwrap_err().error_type,
            ErrorType::BadRequest
        );
        let oversized: Vec<i64> = (1..=(MAX_ANONYMIZE_PAGES as i64 + 1)).collect();
        assert_eq!(
            validate_anonymize_page_ids(&oversized)
                .unwrap_err()
                .error_type,
            ErrorType::BadRequest
        );
    }

    #[tokio::test]
    async fn anonymize_user_invalidates_the_cached_avatar() {
        let exec = |rows_affected| MockExecResult {
            last_insert_id: 1,
            rows_affected,
        };
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sample_user(42)]])
            .append_query_results([vec![inserted_id_row("event_id", 1)]])
            .append_exec_results([exec(2), exec(3), exec(4), exec(5), exec(6), exec(1)])
            .into_connection();
        let state = state_with_redis_reply(database.clone(), b":1\r\n").await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let output = AnonymizationService::anonymize_user(
            &ctx,
            AnonymizeUserInput {
                user_id: 42,
                delete_user: false,
                actor_user_id: 7,
                reason: "request".to_owned(),
                ip_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
            },
        )
        .await
        .unwrap();
        assert_eq!(output.page_revisions_anonymized, 2);
        assert_eq!(output.file_revisions_anonymized, 3);
        assert_eq!(output.forum_post_revisions_anonymized, 4);
        assert_eq!(output.votes_anonymized, 5);
        assert_eq!(output.attributions_removed, 6);
        assert!(!output.account_deleted);
    }

    #[test]
    fn validate_anonymizable_user_blocks_system_and_site_accounts() {
        assert!(validate_anonymizable_user(42, UserType::Regular).is_ok());
        assert!(validate_anonymizable_user(42, UserType::Memorial).is_ok());
        assert!(validate_anonymizable_user(42, UserType::Bot).is_ok());
        assert!(validate_anonymizable_user(SYSTEM_USER_ID, UserType::System).is_err());
        assert!(validate_anonymizable_user(ADMIN_USER_ID, UserType::Regular).is_err());
        assert!(validate_anonymizable_user(10, UserType::Site).is_err());
    }

    const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

    fn page_request(target_user_id: Option<i64>) -> AnonymizePagesInput {
        AnonymizePagesInput {
            site_id: 1,
            page_ids: vec![10, 11, 10],
            target_user_id,
            actor_user_id: 7,
            reason: str!("request"),
            ip_address: IP,
        }
    }

    fn attached_file(file_id: i64) -> file::Model {
        file::Model {
            file_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
            from_wikidot: false,
            name: str!("image.png"),
            description: None,
            license: None,
            license_note: None,
            license_other: None,
            author_attribution: None,
            source_url: None,
            alt_text: None,
            custom_metadata: serde_json::json!({}),
            page_id: 10,
            site_id: 1,
        }
    }

    fn page_anonymization() -> Script {
        Script::default()
            .rows([sample_page()])
            .affected(2)
            .rows([attached_file(30), attached_file(31)])
            .affected(3)
            .affected(4)
            .value("event_id", 1i64)
    }

    #[tokio::test]
    async fn page_anonymization_touches_only_the_target_author_on_the_given_site() {
        let (output, sql) = page_anonymization()
            .run(async |ctx| {
                AnonymizationService::anonymize_pages(ctx, page_request(Some(42))).await
            })
            .await;
        assert_eq!(
            output.unwrap(),
            AnonymizePagesOutput {
                site_id: 1,
                pages_processed: 1,
                page_revisions_anonymized: 2,
                file_revisions_anonymized: 3,
                attributions_removed: 4,
            }
        );
        assert!(sql[0].contains(r#""page"."site_id" = 1"#));
        assert!(sql[0].contains(r#""page"."page_id" IN (10, 11)"#));
        assert_eq!(
            sql[1],
            r#"UPDATE "page_revision" SET "user_id" = -3 WHERE "page_revision"."page_id" IN (10) AND "page_revision"."user_id" = 42"#
        );
        assert!(sql[2].contains(r#""file"."page_id" IN (10)"#));
        assert_eq!(
            sql[3],
            r#"UPDATE "file_revision" SET "user_id" = -3 WHERE "file_revision"."file_id" IN (30, 31) AND "file_revision"."user_id" = 42"#
        );
        assert!(sql[4].starts_with(r#"UPDATE "relation" SET "deleted_at" = '"#));
        for part in [
            r#""deleted_by" = 7"#,
            "'page-attribution'",
            r#""relation"."dest_type" = 'page'"#,
            r#""relation"."dest_id" IN (10)"#,
            r#""relation"."deleted_at" IS NULL"#,
            r#""relation"."overwritten_at" IS NULL"#,
            r#""relation"."from_id" = 42"#,
        ] {
            assert!(sql[4].contains(part), "{part}");
        }
        assert!(sql[5].contains(
            "VALUES ('page.anonymize_batch', '127.0.0.1/32', 7, 1, NULL, 42, NULL, 'request', NULL, 1)"
        ));
    }

    #[tokio::test]
    async fn page_anonymization_without_a_target_covers_every_author() {
        let (output, sql) = Script::default()
            .rows([sample_page()])
            .affected(2)
            .no_rows()
            .affected(0)
            .value("event_id", 1i64)
            .run(async |ctx| {
                AnonymizationService::anonymize_pages(ctx, page_request(None)).await
            })
            .await;
        let output = output.unwrap();
        assert_eq!(output.page_revisions_anonymized, 2);
        assert_eq!(output.file_revisions_anonymized, 0);
        assert!(!sql[1].contains(r#""page_revision"."user_id""#));
        assert!(!sql[3].contains(r#""relation"."from_id""#));
    }

    #[tokio::test]
    async fn pages_of_another_site_are_not_anonymized() {
        let (output, _) = Script::default()
            .no_rows()
            .run(async |ctx| {
                AnonymizationService::anonymize_pages(ctx, page_request(None)).await
            })
            .await;
        assert_eq!(
            output.unwrap(),
            AnonymizePagesOutput {
                site_id: 1,
                pages_processed: 0,
                page_revisions_anonymized: 0,
                file_revisions_anonymized: 0,
                attributions_removed: 0,
            }
        );
    }

    #[tokio::test]
    async fn page_anonymization_reports_bad_input_and_database_failures() {
        let nothing = AnonymizePagesInput {
            page_ids: Vec::new(),
            ..page_request(None)
        };
        let (output, _) = Script::default()
            .run(async |ctx| AnonymizationService::anonymize_pages(ctx, nothing).await)
            .await;
        assert_eq!(output.unwrap_err().error_type, ErrorType::BadRequest);

        page_anonymization()
            .assert_failures_surface(ErrorType::Page, async |ctx| {
                AnonymizationService::anonymize_pages(ctx, page_request(Some(42))).await
            })
            .await;
    }

    fn user_request(delete_user: bool) -> AnonymizeUserInput {
        AnonymizeUserInput {
            user_id: 42,
            delete_user,
            actor_user_id: 7,
            reason: str!("request"),
            ip_address: IP,
        }
    }

    /// Finding the user, reassigning the five kinds of contributions, and clearing the profile.
    fn profile_wipe() -> Script {
        Script::default()
            .redis(&[b":1\r\n"])
            .rows([sample_user(42)])
            .affected(2)
            .affected(3)
            .affected(4)
            .affected(5)
            .affected(6)
            .affected(1)
    }

    fn user_deletion() -> Script {
        profile_wipe()
            .affected(1)
            .rows([sample_user(42)])
            .affected(0)
            .affected(1)
            .value("event_id", 1i64)
            .rows([sample_user(42)])
            .value("event_id", 2i64)
    }

    async fn anonymize_and_delete(
        ctx: &ServiceContext<'_>,
    ) -> Result<AnonymizeUserOutput> {
        AnonymizationService::anonymize_user(ctx, user_request(true)).await
    }

    #[tokio::test]
    async fn anonymizing_a_user_clears_every_personal_field_including_both_avatars() {
        let script = profile_wipe().value("event_id", 1i64);
        let (output, sql) = script
            .run(async |ctx| {
                AnonymizationService::anonymize_user(ctx, user_request(false)).await
            })
            .await;
        assert!(!output.unwrap().account_deleted);
        for (statement, table) in sql[1..=4].iter().zip([
            "page_revision",
            "file_revision",
            "forum_post_revision",
            "page_vote",
        ]) {
            assert_eq!(
                *statement,
                format!(
                    r#"UPDATE "{table}" SET "user_id" = -3 WHERE "{table}"."user_id" = 42"#
                )
            );
        }
        for column in [
            "real_name",
            "pronouns",
            "birthday",
            "location",
            "biography",
            "website",
            "user_page",
            "forum_signature",
            "avatar_s3_hash",
            "tinyavatar_s3_hash",
        ] {
            assert!(
                sql[6].contains(&format!(r#""{column}" = NULL"#)),
                "{column}"
            );
        }
        assert!(sql[6].ends_with(r#"WHERE "user"."user_id" = 42"#));
        assert!(sql[7].contains("'user.anonymize', '127.0.0.1/32', 7, NULL, NULL, 42"));
        assert!(sql[7].contains("'request', 'retained'"));
        assert_eq!(script.redis_commands(), ["DEL user_avatar:42"]);
    }

    #[tokio::test]
    async fn anonymizing_with_deletion_ends_sessions_and_deletes_the_account() {
        let (output, sql) = user_deletion().run(anonymize_and_delete).await;
        assert!(output.unwrap().account_deleted);
        assert_eq!(
            sql[7],
            r#"DELETE FROM "session" WHERE "session"."user_id" = 42"#
        );
        assert!(sql[10].starts_with(r#"UPDATE "user" SET "deleted_at" = '"#));
        assert!(sql[10].contains(r#""user"."user_id" = 42"#));
        assert!(sql[11].contains("'user.delete'"));
        assert!(sql[13].contains("'request', 'deleted'"));
    }

    #[tokio::test]
    async fn user_anonymization_reports_database_and_cache_failures() {
        user_deletion()
            .assert_failures_surface(ErrorType::User, anonymize_and_delete)
            .await;

        let (output, _) = profile_wipe()
            .redis(&[b"-ERR offline\r\n"])
            .run(anonymize_and_delete)
            .await;
        assert_eq!(output.unwrap_err().error_type, ErrorType::User);
    }

    #[tokio::test]
    async fn missing_and_system_accounts_are_left_untouched() {
        let system_user = user::Model {
            user_type: UserType::System,
            ..sample_user(42)
        };
        for (script, expected) in [
            (Script::default().no_rows(), ErrorType::User),
            (Script::default().rows([system_user]), ErrorType::BadRequest),
        ] {
            let (output, _) = script.run(anonymize_and_delete).await;
            assert_eq!(output.unwrap_err().error_type, expected);
        }
    }
}
