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
use crate::services::{SessionService, UserService};
use crate::types::{Reference, RelationObjectType, UserType};
use crate::utils::now;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set,
};
use std::collections::{HashMap, HashSet};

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

        let mut relations_transferred = 0u64;
        let mut duplicate_relations_skipped = 0u64;
        for rel in source_relations {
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

        // Transfer non-duplicate user roles
        let target_roles: HashSet<i64> = UserRole::find()
            .filter(
                Condition::all()
                    .add(user_role::Column::UserId.eq(input.target_user_id))
                    .add(user_role::Column::DeletedAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|r| r.role_id)
            .collect();

        let source_roles = UserRole::find()
            .filter(
                Condition::all()
                    .add(user_role::Column::UserId.eq(input.source_user_id))
                    .add(user_role::Column::DeletedAt.is_null()),
            )
            .all(txn)
            .await
            .or_raise(make_error)?;

        let mut roles_transferred = 0u64;
        for role in source_roles {
            if !target_roles.contains(&role.role_id) {
                user_role::ActiveModel {
                    user_id: Set(input.target_user_id),
                    role_id: Set(role.role_id),
                    site_id: Set(role.site_id),
                    assigned_at: Set(role.assigned_at),
                    assigned_by: Set(role.assigned_by),
                    expires_at: Set(role.expires_at),
                    deleted_at: Set(None),
                }
                .insert(txn)
                .await
                .or_raise(make_error)?;
                roles_transferred += 1;
            }
            UserRole::update_many()
                .col_expr(user_role::Column::DeletedAt, Expr::value(Some(ts)))
                .filter(
                    Condition::all()
                        .add(user_role::Column::UserId.eq(input.source_user_id))
                        .add(user_role::Column::RoleId.eq(role.role_id)),
                )
                .exec(txn)
                .await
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
    use crate::constants::{ADMIN_USER_ID, SYSTEM_USER_ID};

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
}
