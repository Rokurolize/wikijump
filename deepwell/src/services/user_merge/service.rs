use super::structs::{
    GetUserMergeHistoryInput, MergeUserAccountsInput, MergeUserAccountsOutput,
    ResolveCanonicalUserInput, ResolveCanonicalUserOutput, UserMergeHistoryOutput,
    UserMergeSummary,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::file_revision::{self, Entity as FileRevision};
use crate::models::forum_post::{self, Entity as ForumPost};
use crate::models::forum_post_revision::{self, Entity as ForumPostRevision};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::models::page_vote::{self, Entity as PageVote};
use crate::models::relation::{self, Entity as Relation};
use crate::models::user_merge::{self, Entity as UserMerge};
use crate::models::user_read_later::{self, Entity as UserReadLater};
use crate::models::user_role::{self, Entity as UserRole};
use crate::services::ServiceContext;
use crate::services::audit::{AuditEvent, AuditService};
use crate::services::permission::PermissionCache;
use crate::services::{RoleService, SessionService, UserService};
use crate::types::{Reference, RelationObjectType, UserType};
use crate::utils::now;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};
use std::collections::{BTreeSet, HashMap, HashSet};

pub const MAX_MERGE_REASON_LENGTH: usize = 500;
pub const MAX_CANONICAL_HOPS: usize = 16;

pub fn validate_merge_request(
    source_user_id: i64,
    source_type: UserType,
    target_user_id: i64,
    target_type: UserType,
    target_deleted: bool,
    reason: &str,
) -> Result<String> {
    if source_user_id <= 0 || matches!(source_type, UserType::System | UserType::Site) {
        bail!(Error::new(
            format!("source user ID {source_user_id} cannot be merged"),
            ErrorType::BadRequest,
        ));
    }
    if target_user_id <= 0 || matches!(target_type, UserType::System | UserType::Site) {
        bail!(Error::new(
            format!("target user ID {target_user_id} cannot receive merged accounts"),
            ErrorType::BadRequest,
        ));
    }
    if source_user_id == target_user_id {
        bail!(Error::new(
            "cannot merge a user account into itself",
            ErrorType::BadRequest,
        ));
    }
    if target_deleted {
        bail!(Error::new(
            format!(
                "target user ID {target_user_id} is deleted and cannot receive merges"
            ),
            ErrorType::BadRequest,
        ));
    }
    let trimmed_reason = reason.trim();
    if trimmed_reason.is_empty() {
        bail!(Error::new(
            "merge reason must not be empty",
            ErrorType::BadRequest,
        ));
    }
    if trimmed_reason.chars().count() > MAX_MERGE_REASON_LENGTH {
        bail!(Error::new(
            format!("merge reason must be at most {MAX_MERGE_REASON_LENGTH} characters"),
            ErrorType::BadRequest,
        ));
    }
    Ok(trimmed_reason.to_owned())
}

pub fn resolve_canonical_from_map(
    start_user_id: i64,
    redirect_map: &HashMap<i64, i64>,
) -> Result<i64> {
    let mut current = start_user_id;
    let mut visited = HashSet::new();
    visited.insert(current);

    for _ in 0..MAX_CANONICAL_HOPS {
        let Some(&next) = redirect_map.get(&current) else {
            return Ok(current);
        };
        if !visited.insert(next) {
            bail!(Error::new(
                format!("cycle detected in user merge chain starting at {start_user_id}"),
                ErrorType::User,
            ));
        }
        current = next;
    }

    bail!(Error::new(
        format!(
            "user merge chain exceeded {MAX_CANONICAL_HOPS} hops for user ID {start_user_id}"
        ),
        ErrorType::User,
    ));
}

#[derive(Debug)]
pub struct UserMergeService;

impl UserMergeService {
    pub async fn merge_accounts(
        ctx: &ServiceContext<'_>,
        input: MergeUserAccountsInput,
    ) -> Result<MergeUserAccountsOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to merge user ID {} into user ID {}",
                    input.source_user_id, input.target_user_id,
                ),
                ErrorType::User,
            )
        };

        let source = UserService::get_real(ctx, Reference::Id(input.source_user_id))
            .await
            .or_raise(make_error)?;
        let target = UserService::get_real(ctx, Reference::Id(input.target_user_id))
            .await
            .or_raise(make_error)?;

        let reason = validate_merge_request(
            source.user_id,
            source.user_type,
            target.user_id,
            target.user_type,
            target.deleted_at.is_some(),
            &input.reason,
        )?;

        let txn = ctx.transaction();
        let existing_merge = UserMerge::find()
            .filter(user_merge::Column::SourceUserId.eq(input.source_user_id))
            .one(txn)
            .await
            .or_raise(make_error)?;
        if existing_merge.is_some() {
            bail!(Error::new(
                format!("user ID {} has already been merged", input.source_user_id),
                ErrorType::BadRequest,
            ));
        }

        let page_revisions_transferred = PageRevision::update_many()
            .col_expr(
                page_revision::Column::UserId,
                Expr::value(input.target_user_id),
            )
            .filter(page_revision::Column::UserId.eq(input.source_user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        let file_revisions_transferred = FileRevision::update_many()
            .col_expr(
                file_revision::Column::UserId,
                Expr::value(input.target_user_id),
            )
            .filter(file_revision::Column::UserId.eq(input.source_user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        let forum_post_revisions_transferred = ForumPostRevision::update_many()
            .col_expr(
                forum_post_revision::Column::UserId,
                Expr::value(input.target_user_id),
            )
            .filter(forum_post_revision::Column::UserId.eq(input.source_user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?
            .rows_affected;

        ForumPost::update_many()
            .col_expr(
                forum_post::Column::UserId,
                Expr::value(input.target_user_id),
            )
            .filter(forum_post::Column::UserId.eq(input.source_user_id))
            .exec(txn)
            .await
            .or_raise(make_error)?;

        // Transfer votes while avoiding duplicate active votes on the same page
        let target_voted_pages: HashSet<i64> = PageVote::find()
            .filter(
                Condition::all()
                    .add(page_vote::Column::UserId.eq(input.target_user_id))
                    .add(page_vote::Column::DeletedAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|v| v.page_id)
            .collect();

        let source_votes = PageVote::find()
            .filter(
                Condition::all()
                    .add(page_vote::Column::UserId.eq(input.source_user_id))
                    .add(page_vote::Column::DeletedAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        let ts = now();
        let mut votes_transferred = 0u64;
        let mut duplicate_votes_dropped = 0u64;
        for vote in source_votes {
            if target_voted_pages.contains(&vote.page_id) {
                PageVote::update_many()
                    .col_expr(page_vote::Column::DeletedAt, Expr::value(Some(ts)))
                    .filter(page_vote::Column::PageVoteId.eq(vote.page_vote_id))
                    .exec(txn)
                    .await
                    .or_raise(make_error)?;
                duplicate_votes_dropped += 1;
            } else {
                PageVote::update_many()
                    .col_expr(
                        page_vote::Column::UserId,
                        Expr::value(input.target_user_id),
                    )
                    .filter(page_vote::Column::PageVoteId.eq(vote.page_vote_id))
                    .exec(txn)
                    .await
                    .or_raise(make_error)?;
                votes_transferred += 1;
            }
        }

        // Transfer active user-originated relations without duplicating existing target relations
        let target_relations: HashSet<_> = Relation::find()
            .filter(
                Condition::all()
                    .add(relation::Column::FromType.eq(RelationObjectType::User))
                    .add(relation::Column::FromId.eq(input.target_user_id))
                    .add(relation::Column::DeletedAt.is_null())
                    .add(relation::Column::OverwrittenAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|r| (r.relation_type, r.dest_type, r.dest_id))
            .collect();

        let source_relations = Relation::find()
            .filter(
                Condition::all()
                    .add(relation::Column::FromType.eq(RelationObjectType::User))
                    .add(relation::Column::FromId.eq(input.source_user_id))
                    .add(relation::Column::DeletedAt.is_null())
                    .add(relation::Column::OverwrittenAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        let mut permission_sites: BTreeSet<i64> = BTreeSet::new();
        let mut relations_transferred = 0u64;
        let mut duplicate_relations_skipped = 0u64;
        for rel in source_relations {
            if rel.dest_type == RelationObjectType::Site {
                permission_sites.insert(rel.dest_id);
            }
            if rel.dest_type == RelationObjectType::User
                && rel.dest_id == input.target_user_id
            {
                Relation::update_many()
                    .col_expr(relation::Column::DeletedAt, Expr::value(Some(ts)))
                    .col_expr(
                        relation::Column::DeletedBy,
                        Expr::value(Some(input.actor_user_id)),
                    )
                    .filter(relation::Column::RelationId.eq(rel.relation_id))
                    .exec(txn)
                    .await
                    .or_raise(make_error)?;
                duplicate_relations_skipped += 1;
                continue;
            }
            if target_relations.contains(&(rel.relation_type, rel.dest_type, rel.dest_id))
            {
                Relation::update_many()
                    .col_expr(relation::Column::DeletedAt, Expr::value(Some(ts)))
                    .col_expr(
                        relation::Column::DeletedBy,
                        Expr::value(Some(input.actor_user_id)),
                    )
                    .filter(relation::Column::RelationId.eq(rel.relation_id))
                    .exec(txn)
                    .await
                    .or_raise(make_error)?;
                duplicate_relations_skipped += 1;
            } else {
                Relation::update_many()
                    .col_expr(relation::Column::FromId, Expr::value(input.target_user_id))
                    .filter(relation::Column::RelationId.eq(rel.relation_id))
                    .exec(txn)
                    .await
                    .or_raise(make_error)?;
                relations_transferred += 1;
            }
        }

        // Transfer read-later entries not already present on target
        let target_read_later = UserReadLater::find()
            .filter(user_read_later::Column::UserId.eq(input.target_user_id))
            .order_by_asc(user_read_later::Column::Position)
            .all(txn)
            .await
            .or_raise(make_error)?;
        let mut next_position = target_read_later
            .iter()
            .map(|r| r.position)
            .max()
            .map_or(0, |m| m.saturating_add(1));
        let target_rl_pages: HashSet<i64> =
            target_read_later.into_iter().map(|r| r.page_id).collect();

        let source_read_later = UserReadLater::find()
            .filter(user_read_later::Column::UserId.eq(input.source_user_id))
            .order_by_asc(user_read_later::Column::Position)
            .all(txn)
            .await
            .or_raise(make_error)?;

        let mut read_later_transferred = 0u64;
        for entry in source_read_later {
            if target_rl_pages.contains(&entry.page_id) {
                UserReadLater::delete_by_id(entry.read_later_id)
                    .exec(txn)
                    .await
                    .or_raise(make_error)?;
            } else {
                UserReadLater::update_many()
                    .col_expr(
                        user_read_later::Column::UserId,
                        Expr::value(input.target_user_id),
                    )
                    .col_expr(
                        user_read_later::Column::Position,
                        Expr::value(next_position),
                    )
                    .col_expr(user_read_later::Column::UpdatedAt, Expr::value(ts))
                    .filter(user_read_later::Column::ReadLaterId.eq(entry.read_later_id))
                    .exec(txn)
                    .await
                    .or_raise(make_error)?;
                next_position = next_position.saturating_add(1);
                read_later_transferred += 1;
            }
        }

        // Transfer the roles the source still holds and the target does not
        let roles_held_by = |user_id: i64| {
            UserRole::find()
                .filter(user_role::Column::UserId.eq(user_id))
                .filter(RoleService::assignment_in_force(ts))
                .all(txn)
        };
        let target_roles: HashSet<i64> = roles_held_by(input.target_user_id)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|r| r.role_id)
            .collect();
        let source_roles = roles_held_by(input.source_user_id)
            .await
            .or_raise(make_error)?;
        permission_sites.extend(source_roles.iter().map(|role| role.site_id));
        let transferred_roles = source_roles
            .into_iter()
            .filter(|role| !target_roles.contains(&role.role_id))
            .map(|role| user_role::ActiveModel {
                user_id: Set(input.target_user_id),
                role_id: Set(role.role_id),
                site_id: Set(role.site_id),
                assigned_at: Set(role.assigned_at),
                assigned_by: Set(role.assigned_by),
                expires_at: Set(role.expires_at),
                deleted_at: Set(None),
            })
            .collect::<Vec<_>>();
        let roles_transferred = transferred_roles.len() as u64;
        if !transferred_roles.is_empty() {
            UserRole::insert_many(transferred_roles)
                .on_conflict(RoleService::replace_lapsed_assignment(ts))
                .exec_without_returning(txn)
                .await
                .or_raise(make_error)?;
        }
        UserRole::update_many()
            .col_expr(user_role::Column::DeletedAt, Expr::value(Some(ts)))
            .filter(user_role::Column::UserId.eq(input.source_user_id))
            .filter(user_role::Column::DeletedAt.is_null())
            .exec(txn)
            .await
            .or_raise(make_error)?;
        for site_id in permission_sites {
            PermissionCache::defer_invalidate_user(ctx, site_id, input.target_user_id)
                .or_raise(make_error)?;
            PermissionCache::defer_invalidate_user(ctx, site_id, input.source_user_id)
                .or_raise(make_error)?;
        }

        SessionService::invalidate_all(ctx, input.source_user_id)
            .await
            .or_raise(make_error)?;

        let mut source_account_deleted = false;
        if input.delete_source_account && source.deleted_at.is_none() {
            UserService::delete(
                ctx,
                Reference::Id(input.source_user_id),
                input.actor_user_id,
                input.ip_address,
            )
            .await
            .or_raise(make_error)?;
            source_account_deleted = true;
        }

        let summary = UserMergeSummary {
            page_revisions_transferred,
            file_revisions_transferred,
            forum_post_revisions_transferred,
            votes_transferred,
            duplicate_votes_dropped,
            relations_transferred,
            duplicate_relations_skipped,
            read_later_transferred,
            roles_transferred,
            source_account_deleted,
        };

        let summary_json = serde_json::to_value(&summary).or_raise(make_error)?;
        let record = user_merge::ActiveModel {
            source_user_id: Set(input.source_user_id),
            target_user_id: Set(input.target_user_id),
            merged_by_user_id: Set(input.actor_user_id),
            reason: Set(reason.clone()),
            summary: Set(summary_json),
            created_at: Set(ts),
            ..Default::default()
        }
        .insert(txn)
        .await
        .or_raise(make_error)?;

        AuditService::log(
            ctx,
            input.ip_address,
            AuditEvent::UserMerge {
                source_user_id: input.source_user_id,
                target_user_id: input.target_user_id,
                actor_user_id: input.actor_user_id,
                reason: &reason,
            },
        )
        .await
        .or_raise(make_error)?;

        Ok(MergeUserAccountsOutput {
            merge_id: record.merge_id,
            source_user_id: record.source_user_id,
            target_user_id: record.target_user_id,
            merged_by_user_id: record.merged_by_user_id,
            reason: record.reason,
            summary,
            created_at: record.created_at,
        })
    }

    pub async fn resolve_canonical(
        ctx: &ServiceContext<'_>,
        input: ResolveCanonicalUserInput,
    ) -> Result<ResolveCanonicalUserOutput> {
        let make_error = || {
            Error::new(
                format!("failed to resolve canonical user for ID {}", input.user_id),
                ErrorType::User,
            )
        };
        let txn = ctx.transaction();
        let mut current = input.user_id;
        let mut visited = HashSet::new();
        visited.insert(current);

        for _ in 0..MAX_CANONICAL_HOPS {
            let next = UserMerge::find()
                .filter(user_merge::Column::SourceUserId.eq(current))
                .one(txn)
                .await
                .or_raise(make_error)?;
            let Some(record) = next else {
                return Ok(ResolveCanonicalUserOutput {
                    requested_user_id: input.user_id,
                    canonical_user_id: current,
                    merged: current != input.user_id,
                });
            };
            if !visited.insert(record.target_user_id) {
                bail!(Error::new(
                    format!(
                        "cycle detected in user merge chain starting at {}",
                        input.user_id,
                    ),
                    ErrorType::User,
                ));
            }
            current = record.target_user_id;
        }

        bail!(Error::new(
            format!(
                "user merge chain exceeded {MAX_CANONICAL_HOPS} hops for user ID {}",
                input.user_id,
            ),
            ErrorType::User,
        ));
    }

    pub async fn get_history(
        ctx: &ServiceContext<'_>,
        input: GetUserMergeHistoryInput,
    ) -> Result<UserMergeHistoryOutput> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to fetch merge history for user ID {}",
                    input.user_id
                ),
                ErrorType::User,
            )
        };
        let resolved = Self::resolve_canonical(
            ctx,
            ResolveCanonicalUserInput {
                user_id: input.user_id,
            },
        )
        .await?;

        let rows = UserMerge::find()
            .filter(
                Condition::any()
                    .add(user_merge::Column::SourceUserId.eq(input.user_id))
                    .add(user_merge::Column::TargetUserId.eq(input.user_id))
                    .add(user_merge::Column::TargetUserId.eq(resolved.canonical_user_id)),
            )
            .order_by_desc(user_merge::Column::CreatedAt)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let merges = rows
            .into_iter()
            .map(|row| {
                let summary = serde_json::from_value(row.summary).unwrap_or_default();
                MergeUserAccountsOutput {
                    merge_id: row.merge_id,
                    source_user_id: row.source_user_id,
                    target_user_id: row.target_user_id,
                    merged_by_user_id: row.merged_by_user_id,
                    reason: row.reason,
                    summary,
                    created_at: row.created_at,
                }
            })
            .collect();

        Ok(UserMergeHistoryOutput {
            user_id: input.user_id,
            canonical_user_id: resolved.canonical_user_id,
            merges,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::constants::{ADMIN_USER_ID, SYSTEM_IP_ADDRESS, SYSTEM_USER_ID};
    use crate::services::context::test_state::{
        REDIS_EMPTY, inserted_id_row, sample_user, state_with_redis_reply,
    };
    use sea_orm::{DbBackend, MockDatabase, MockExecResult, TransactionTrait};
    use time::OffsetDateTime;

    #[test]
    fn validate_merge_request_rejects_self_system_deleted_and_empty_reason() {
        assert!(
            validate_merge_request(
                10,
                UserType::Regular,
                20,
                UserType::Regular,
                false,
                "User locked out of legacy account",
            )
            .is_ok()
        );
        assert_eq!(
            validate_merge_request(
                10,
                UserType::Regular,
                10,
                UserType::Regular,
                false,
                "self"
            )
            .unwrap_err()
            .error_type,
            ErrorType::BadRequest,
        );
        assert_eq!(
            validate_merge_request(
                SYSTEM_USER_ID,
                UserType::System,
                20,
                UserType::Regular,
                false,
                "system",
            )
            .unwrap_err()
            .error_type,
            ErrorType::BadRequest,
        );
        assert_eq!(
            validate_merge_request(
                10,
                UserType::Regular,
                ADMIN_USER_ID,
                UserType::Regular,
                false,
                "admin",
            )
            .unwrap_err()
            .error_type,
            ErrorType::BadRequest,
        );
        assert_eq!(
            validate_merge_request(
                10,
                UserType::Regular,
                20,
                UserType::Regular,
                true,
                "deleted"
            )
            .unwrap_err()
            .error_type,
            ErrorType::BadRequest,
        );
        assert_eq!(
            validate_merge_request(
                10,
                UserType::Regular,
                20,
                UserType::Regular,
                false,
                "   "
            )
            .unwrap_err()
            .error_type,
            ErrorType::BadRequest,
        );
    }

    #[test]
    fn resolve_canonical_from_map_follows_chains_and_detects_cycles() {
        let mut map = HashMap::new();
        map.insert(1, 2);
        map.insert(2, 3);
        assert_eq!(resolve_canonical_from_map(1, &map).unwrap(), 3);
        assert_eq!(resolve_canonical_from_map(3, &map).unwrap(), 3);

        map.insert(3, 1);
        assert_eq!(
            resolve_canonical_from_map(1, &map).unwrap_err().error_type,
            ErrorType::User,
        );
    }

    fn held_role(user_id: i64, role_id: i64) -> user_role::Model {
        user_role::Model {
            user_id,
            role_id,
            site_id: 1,
            assigned_at: OffsetDateTime::UNIX_EPOCH,
            assigned_by: ADMIN_USER_ID,
            expires_at: None,
            deleted_at: None,
        }
    }

    fn site_member_relation(site_id: i64, user_id: i64) -> relation::Model {
        relation::Model {
            relation_id: 9,
            relation_type: crate::types::RelationType::SiteMember,
            dest_type: RelationObjectType::Site,
            dest_id: site_id,
            from_type: RelationObjectType::User,
            from_id: user_id,
            metadata: serde_json::json!({}),
            created_by: ADMIN_USER_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        }
    }

    fn user_follow_relation(dest_id: i64, user_id: i64) -> relation::Model {
        relation::Model {
            relation_id: 10,
            relation_type: crate::types::RelationType::UserFollow,
            dest_type: RelationObjectType::User,
            dest_id,
            from_type: RelationObjectType::User,
            from_id: user_id,
            metadata: serde_json::json!({}),
            created_by: ADMIN_USER_ID,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        }
    }

    async fn merge_accounts(
        target_roles: Vec<user_role::Model>,
        source_roles: Vec<user_role::Model>,
        target_relations: Vec<relation::Model>,
        source_relations: Vec<relation::Model>,
    ) -> (
        MergeUserAccountsOutput,
        Vec<String>,
        Vec<crate::services::context::PostCommitAction>,
        crate::runtime::ServerState,
    ) {
        let record = user_merge::Model {
            merge_id: 1,
            source_user_id: 20,
            target_user_id: 21,
            merged_by_user_id: ADMIN_USER_ID,
            reason: "duplicate".to_owned(),
            summary: serde_json::Value::Null,
            created_at: OffsetDateTime::UNIX_EPOCH,
        };
        let done = MockExecResult {
            last_insert_id: 0,
            rows_affected: 1,
        };
        let relation_writes = source_relations.len();
        let database = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sample_user(20)], [sample_user(21)]])
            .append_query_results([Vec::<user_merge::Model>::new()])
            .append_query_results(vec![Vec::<page_vote::Model>::new(); 2])
            .append_query_results(vec![target_relations, source_relations])
            .append_query_results(vec![Vec::<user_read_later::Model>::new(); 2])
            .append_query_results([target_roles, source_roles])
            .append_query_results([[record]])
            .append_query_results([[inserted_id_row("event_id", 1)]])
            .append_exec_results(vec![done; 7 + relation_writes])
            .into_connection();
        let state = state_with_redis_reply(database.clone(), REDIS_EMPTY).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let output = UserMergeService::merge_accounts(
            &ctx,
            MergeUserAccountsInput {
                source_user_id: 20,
                target_user_id: 21,
                actor_user_id: ADMIN_USER_ID,
                reason: "duplicate".to_owned(),
                ip_address: SYSTEM_IP_ADDRESS,
                delete_source_account: false,
            },
        )
        .await
        .unwrap();
        let actions = ctx.drain_post_commit_actions_vec().unwrap();
        drop(ctx);
        transaction.commit().await.unwrap();
        let writes = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| {
                sql.starts_with("INSERT INTO \"user_role\"")
                    || sql.starts_with("UPDATE \"user_role\"")
            })
            .collect();
        (output, writes, actions, state)
    }

    async fn merge_roles(
        target: Vec<user_role::Model>,
        source: Vec<user_role::Model>,
    ) -> (
        MergeUserAccountsOutput,
        Vec<String>,
        Vec<crate::services::context::PostCommitAction>,
        crate::runtime::ServerState,
    ) {
        merge_accounts(target, source, vec![], vec![]).await
    }

    #[tokio::test]
    async fn a_merge_transfers_the_roles_only_the_source_holds() {
        let (output, writes, actions, state) = merge_roles(
            vec![held_role(21, 5)],
            vec![held_role(20, 5), held_role(20, 6)],
        )
        .await;
        assert_eq!(output.summary.roles_transferred, 1);
        assert_eq!(writes.len(), 2, "{writes:?}");
        assert!(writes[0].contains("VALUES (21, 6, 1,"), "{}", writes[0]);
        assert!(!writes[0].contains("(21, 5,"), "{}", writes[0]);
        assert!(
            writes[0].contains("ON CONFLICT (\"user_id\", \"role_id\") DO UPDATE"),
            "{}",
            writes[0],
        );
        assert!(writes[1].starts_with("UPDATE"), "{}", writes[1]);
        assert!(matches!(
            actions[..],
            [
                crate::services::context::PostCommitAction::PermissionUser {
                    site_id: 1,
                    user_id: 21,
                },
                crate::services::context::PostCommitAction::PermissionUser {
                    site_id: 1,
                    user_id: 20,
                },
            ]
        ));
        ServiceContext::run_post_commit_actions_for_state(
            &state,
            crate::services::context::PostCommitActions(actions),
        )
        .await
        .unwrap();

        let (output, writes, actions, _) =
            merge_roles(vec![held_role(21, 5)], vec![]).await;
        assert_eq!(output.summary.roles_transferred, 0);
        assert_eq!(writes.len(), 1, "{writes:?}");
        assert!(writes[0].starts_with("UPDATE"), "{}", writes[0]);
        assert!(actions.is_empty());
    }

    #[tokio::test]
    async fn a_merge_invalidates_permission_cache_for_roles_and_memberships() {
        let (output, _, actions, state) = merge_accounts(
            vec![held_role(21, 5)],
            vec![held_role(20, 5), held_role(20, 6)],
            vec![],
            vec![site_member_relation(2, 20), user_follow_relation(99, 20)],
        )
        .await;
        assert_eq!(output.summary.roles_transferred, 1);
        assert!(matches!(
            actions[..],
            [
                crate::services::context::PostCommitAction::PermissionUser {
                    site_id: 1,
                    user_id: 21,
                },
                crate::services::context::PostCommitAction::PermissionUser {
                    site_id: 1,
                    user_id: 20,
                },
                crate::services::context::PostCommitAction::PermissionUser {
                    site_id: 2,
                    user_id: 21,
                },
                crate::services::context::PostCommitAction::PermissionUser {
                    site_id: 2,
                    user_id: 20,
                },
            ]
        ));
        ServiceContext::run_post_commit_actions_for_state(
            &state,
            crate::services::context::PostCommitActions(actions),
        )
        .await
        .unwrap();
    }
}
