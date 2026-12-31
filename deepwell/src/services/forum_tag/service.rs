/*
 * services/forum_tag/service.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::structs::{
    ForumPostTagsView, ForumThreadTagsView, SetForumPostTags, SetForumThreadTags,
};
use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::forum_post::{self, Entity as ForumPost};
use crate::models::forum_post_tag::{self, Entity as ForumPostTag};
use crate::models::forum_thread::{self, Entity as ForumThread};
use crate::models::forum_thread_tag::{self, Entity as ForumThreadTag};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::{MutationAuthorization, ServiceContext};
use crate::types::{Action, Permission, Resource};
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, Set};
use std::collections::BTreeSet;

pub const MAX_FORUM_TAG_LENGTH: usize = 64;
pub const MAX_FORUM_TAGS_PER_ITEM: usize = 32;

pub fn is_hidden_forum_tag(tag: &str) -> bool {
    tag.starts_with('_')
}

pub fn normalize_forum_tag(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!(Error::new(
            "forum tag cannot be empty",
            ErrorType::BadRequest
        ));
    }
    if trimmed.chars().any(char::is_control) {
        bail!(Error::new(
            "forum tag cannot contain control characters",
            ErrorType::BadRequest,
        ));
    }
    let normalized = trimmed
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase();
    if normalized.is_empty() || normalized == "_" || normalized == "-" {
        bail!(Error::new(
            format!("forum tag '{raw}' is invalid"),
            ErrorType::BadRequest,
        ));
    }
    if normalized.chars().count() > MAX_FORUM_TAG_LENGTH {
        bail!(Error::new(
            format!(
                "forum tag '{normalized}' exceeds the maximum of {MAX_FORUM_TAG_LENGTH} characters"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(normalized)
}

pub fn normalize_forum_tag_list(tags: &[String]) -> Result<Vec<String>> {
    let mut unique = BTreeSet::new();
    for raw in tags {
        unique.insert(normalize_forum_tag(raw)?);
    }
    if unique.len() > MAX_FORUM_TAGS_PER_ITEM {
        bail!(Error::new(
            format!(
                "at most {MAX_FORUM_TAGS_PER_ITEM} tags may be applied to a single forum thread or post"
            ),
            ErrorType::BadRequest,
        ));
    }
    Ok(unique.into_iter().collect())
}

pub fn diff_forum_tags(
    existing: &[String],
    desired: &[String],
) -> (Vec<String>, Vec<String>) {
    let existing_set: BTreeSet<&str> = existing.iter().map(String::as_str).collect();
    let desired_set: BTreeSet<&str> = desired.iter().map(String::as_str).collect();
    let to_add = desired_set
        .difference(&existing_set)
        .map(|tag| (*tag).to_owned())
        .collect();
    let to_remove = existing_set
        .difference(&desired_set)
        .map(|tag| (*tag).to_owned())
        .collect();
    (to_add, to_remove)
}

#[derive(Debug)]
pub struct ForumTagService;

impl ForumTagService {
    async fn is_forum_moderator(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        actor_user_id: i64,
    ) -> Result<bool> {
        if actor_user_id == ADMIN_USER_ID {
            return Ok(true);
        }
        let perm_ctx = CheckPermissionContext {
            user_id: Some(actor_user_id),
            site_id,
            page_reference: None,
        };
        if PermissionService::check_user_can(
            ctx,
            &perm_ctx,
            Permission {
                resource_type: Resource::Site,
                resource_category: None,
                action: Action::Edit,
            },
        )
        .await?
        {
            return Ok(true);
        }
        PermissionService::check_user_can(
            ctx,
            &perm_ctx,
            Permission {
                resource_type: Resource::ForumCategory,
                resource_category: None,
                action: Action::Edit,
            },
        )
        .await
    }

    async fn authorize_tag_mutation(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        owner_user_id: i64,
        touched_tags: &[String],
        action: &str,
    ) -> Result<i64> {
        let actor_user_id = MutationAuthorization::require_authenticated(ctx, action)?;
        let is_mod = Self::is_forum_moderator(ctx, site_id, actor_user_id).await?;
        if !is_mod && actor_user_id != owner_user_id {
            bail!(Error::new(
                format!("user does not have permission to {action}"),
                ErrorType::PermissionDenied,
            ));
        }
        if !is_mod && touched_tags.iter().any(|tag| is_hidden_forum_tag(tag)) {
            bail!(Error::new(
                "only forum moderators or site staff may modify hidden '_' forum tags",
                ErrorType::PermissionDenied,
            ));
        }
        Ok(actor_user_id)
    }

    pub async fn list_thread_tags(
        ctx: &ServiceContext<'_>,
        forum_thread_id: i64,
    ) -> Result<ForumThreadTagsView> {
        let rows = ForumThreadTag::find()
            .filter(forum_thread_tag::Column::ForumThreadId.eq(forum_thread_id))
            .order_by_asc(forum_thread_tag::Column::Tag)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to list tags for forum thread ID {forum_thread_id}"),
                    ErrorType::ForumThread,
                )
            })?;
        Ok(ForumThreadTagsView {
            forum_thread_id,
            tags: rows.into_iter().map(|row| row.tag).collect(),
        })
    }

    pub async fn set_thread_tags(
        ctx: &ServiceContext<'_>,
        input: SetForumThreadTags,
    ) -> Result<ForumThreadTagsView> {
        let thread = ForumThread::find_by_id(input.forum_thread_id)
            .filter(forum_thread::Column::DeletedAt.is_null())
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load forum thread", ErrorType::ForumThread)
            })?
            .ok_or_raise(|| {
                Error::new(
                    format!("forum thread ID {} does not exist", input.forum_thread_id),
                    ErrorType::ForumThreadNotFound,
                )
            })?;

        let desired = normalize_forum_tag_list(&input.tags)?;
        let existing = Self::list_thread_tags(ctx, thread.forum_thread_id)
            .await?
            .tags;
        let (to_add, to_remove) = diff_forum_tags(&existing, &desired);
        let touched: Vec<String> =
            to_add.iter().chain(to_remove.iter()).cloned().collect();
        let actor_user_id = Self::authorize_tag_mutation(
            ctx,
            thread.site_id,
            thread.created_by,
            &touched,
            "update forum thread tags",
        )
        .await?;

        Self::apply_thread_tag_diff(
            ctx,
            thread.site_id,
            thread.forum_thread_id,
            actor_user_id,
            &to_add,
            &to_remove,
        )
        .await?;

        Ok(ForumThreadTagsView {
            forum_thread_id: thread.forum_thread_id,
            tags: desired,
        })
    }

    pub async fn add_thread_tag_unchecked(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        forum_thread_id: i64,
        actor_user_id: i64,
        raw_tag: &str,
    ) -> Result<ForumThreadTagsView> {
        let tag = normalize_forum_tag(raw_tag)?;
        let existing = Self::list_thread_tags(ctx, forum_thread_id).await?.tags;
        if !existing.iter().any(|item| item == &tag) {
            if existing.len() >= MAX_FORUM_TAGS_PER_ITEM {
                bail!(Error::new(
                    format!(
                        "at most {MAX_FORUM_TAGS_PER_ITEM} tags may be applied to a single forum thread"
                    ),
                    ErrorType::BadRequest,
                ));
            }
            Self::apply_thread_tag_diff(
                ctx,
                site_id,
                forum_thread_id,
                actor_user_id,
                &[tag],
                &[],
            )
            .await?;
        }
        Self::list_thread_tags(ctx, forum_thread_id).await
    }

    pub async fn remove_thread_tag_unchecked(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        forum_thread_id: i64,
        actor_user_id: i64,
        raw_tag: &str,
    ) -> Result<ForumThreadTagsView> {
        let tag = normalize_forum_tag(raw_tag)?;
        Self::apply_thread_tag_diff(
            ctx,
            site_id,
            forum_thread_id,
            actor_user_id,
            &[],
            &[tag],
        )
        .await?;
        Self::list_thread_tags(ctx, forum_thread_id).await
    }

    pub async fn add_thread_tag(
        ctx: &ServiceContext<'_>,
        forum_thread_id: i64,
        raw_tag: &str,
    ) -> Result<ForumThreadTagsView> {
        let tag = normalize_forum_tag(raw_tag)?;
        let thread = ForumThread::find_by_id(forum_thread_id)
            .filter(forum_thread::Column::DeletedAt.is_null())
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load forum thread", ErrorType::ForumThread)
            })?
            .ok_or_raise(|| {
                Error::new(
                    format!("forum thread ID {forum_thread_id} does not exist"),
                    ErrorType::ForumThreadNotFound,
                )
            })?;
        let actor_user_id = Self::authorize_tag_mutation(
            ctx,
            thread.site_id,
            thread.created_by,
            std::slice::from_ref(&tag),
            "add forum thread tag",
        )
        .await?;
        Self::add_thread_tag_unchecked(
            ctx,
            thread.site_id,
            thread.forum_thread_id,
            actor_user_id,
            &tag,
        )
        .await
    }

    pub async fn remove_thread_tag(
        ctx: &ServiceContext<'_>,
        forum_thread_id: i64,
        raw_tag: &str,
    ) -> Result<ForumThreadTagsView> {
        let tag = normalize_forum_tag(raw_tag)?;
        let thread = ForumThread::find_by_id(forum_thread_id)
            .filter(forum_thread::Column::DeletedAt.is_null())
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load forum thread", ErrorType::ForumThread)
            })?
            .ok_or_raise(|| {
                Error::new(
                    format!("forum thread ID {forum_thread_id} does not exist"),
                    ErrorType::ForumThreadNotFound,
                )
            })?;
        let actor_user_id = Self::authorize_tag_mutation(
            ctx,
            thread.site_id,
            thread.created_by,
            std::slice::from_ref(&tag),
            "remove forum thread tag",
        )
        .await?;
        Self::remove_thread_tag_unchecked(
            ctx,
            thread.site_id,
            thread.forum_thread_id,
            actor_user_id,
            &tag,
        )
        .await
    }

    pub async fn list_threads_by_tag(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        raw_tag: &str,
    ) -> Result<Vec<i64>> {
        let tag = normalize_forum_tag(raw_tag)?;
        let rows = ForumThreadTag::find()
            .filter(
                Condition::all()
                    .add(forum_thread_tag::Column::SiteId.eq(site_id))
                    .add(forum_thread_tag::Column::Tag.eq(tag)),
            )
            .order_by_desc(forum_thread_tag::Column::ForumThreadId)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to query forum threads by tag",
                    ErrorType::ForumThread,
                )
            })?;
        Ok(rows.into_iter().map(|row| row.forum_thread_id).collect())
    }

    async fn apply_thread_tag_diff(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        forum_thread_id: i64,
        actor_user_id: i64,
        to_add: &[String],
        to_remove: &[String],
    ) -> Result<()> {
        let txn = ctx.transaction();
        if !to_remove.is_empty() {
            ForumThreadTag::delete_many()
                .filter(
                    Condition::all()
                        .add(forum_thread_tag::Column::ForumThreadId.eq(forum_thread_id))
                        .add(
                            forum_thread_tag::Column::Tag
                                .is_in(to_remove.iter().cloned()),
                        ),
                )
                .exec(txn)
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to remove forum thread tags",
                        ErrorType::ForumThread,
                    )
                })?;
        }
        if !to_add.is_empty() {
            ForumThreadTag::insert_many(to_add.iter().map(|tag| {
                forum_thread_tag::ActiveModel {
                    site_id: Set(site_id),
                    forum_thread_id: Set(forum_thread_id),
                    tag: Set(tag.clone()),
                    created_by: Set(actor_user_id),
                    ..Default::default()
                }
            }))
            .exec_with_returning(txn)
            .await
            .or_raise(|| {
                Error::new("failed to add forum thread tag", ErrorType::ForumThread)
            })?;
        }
        Ok(())
    }

    pub async fn list_post_tags(
        ctx: &ServiceContext<'_>,
        forum_post_id: i64,
    ) -> Result<ForumPostTagsView> {
        let rows = ForumPostTag::find()
            .filter(forum_post_tag::Column::ForumPostId.eq(forum_post_id))
            .order_by_asc(forum_post_tag::Column::Tag)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to list tags for forum post ID {forum_post_id}"),
                    ErrorType::ForumPost,
                )
            })?;
        Ok(ForumPostTagsView {
            forum_post_id,
            tags: rows.into_iter().map(|row| row.tag).collect(),
        })
    }

    pub async fn set_post_tags(
        ctx: &ServiceContext<'_>,
        input: SetForumPostTags,
    ) -> Result<ForumPostTagsView> {
        let post = ForumPost::find_by_id(input.forum_post_id)
            .filter(forum_post::Column::DeletedAt.is_null())
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to load forum post", ErrorType::ForumPost))?
            .ok_or_raise(|| {
                Error::new(
                    format!("forum post ID {} does not exist", input.forum_post_id),
                    ErrorType::ForumPostNotFound,
                )
            })?;

        let desired = normalize_forum_tag_list(&input.tags)?;
        let existing = Self::list_post_tags(ctx, post.forum_post_id).await?.tags;
        let (to_add, to_remove) = diff_forum_tags(&existing, &desired);
        let touched: Vec<String> =
            to_add.iter().chain(to_remove.iter()).cloned().collect();
        let actor_user_id = Self::authorize_tag_mutation(
            ctx,
            post.site_id,
            post.user_id,
            &touched,
            "update forum post tags",
        )
        .await?;

        Self::apply_post_tag_diff(
            ctx,
            post.site_id,
            post.forum_post_id,
            actor_user_id,
            &to_add,
            &to_remove,
        )
        .await?;

        Ok(ForumPostTagsView {
            forum_post_id: post.forum_post_id,
            tags: desired,
        })
    }

    pub async fn add_post_tag(
        ctx: &ServiceContext<'_>,
        forum_post_id: i64,
        raw_tag: &str,
    ) -> Result<ForumPostTagsView> {
        let tag = normalize_forum_tag(raw_tag)?;
        let post = ForumPost::find_by_id(forum_post_id)
            .filter(forum_post::Column::DeletedAt.is_null())
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to load forum post", ErrorType::ForumPost))?
            .ok_or_raise(|| {
                Error::new(
                    format!("forum post ID {forum_post_id} does not exist"),
                    ErrorType::ForumPostNotFound,
                )
            })?;
        let actor_user_id = Self::authorize_tag_mutation(
            ctx,
            post.site_id,
            post.user_id,
            std::slice::from_ref(&tag),
            "add forum post tag",
        )
        .await?;
        let existing = Self::list_post_tags(ctx, post.forum_post_id).await?.tags;
        if !existing.iter().any(|item| item == &tag) {
            if existing.len() >= MAX_FORUM_TAGS_PER_ITEM {
                bail!(Error::new(
                    format!(
                        "at most {MAX_FORUM_TAGS_PER_ITEM} tags may be applied to a single forum post"
                    ),
                    ErrorType::BadRequest,
                ));
            }
            Self::apply_post_tag_diff(
                ctx,
                post.site_id,
                post.forum_post_id,
                actor_user_id,
                &[tag],
                &[],
            )
            .await?;
        }
        Self::list_post_tags(ctx, post.forum_post_id).await
    }

    pub async fn remove_post_tag(
        ctx: &ServiceContext<'_>,
        forum_post_id: i64,
        raw_tag: &str,
    ) -> Result<ForumPostTagsView> {
        let tag = normalize_forum_tag(raw_tag)?;
        let post = ForumPost::find_by_id(forum_post_id)
            .filter(forum_post::Column::DeletedAt.is_null())
            .one(ctx.transaction())
            .await
            .or_raise(|| Error::new("failed to load forum post", ErrorType::ForumPost))?
            .ok_or_raise(|| {
                Error::new(
                    format!("forum post ID {forum_post_id} does not exist"),
                    ErrorType::ForumPostNotFound,
                )
            })?;
        let actor_user_id = Self::authorize_tag_mutation(
            ctx,
            post.site_id,
            post.user_id,
            std::slice::from_ref(&tag),
            "remove forum post tag",
        )
        .await?;
        Self::apply_post_tag_diff(
            ctx,
            post.site_id,
            post.forum_post_id,
            actor_user_id,
            &[],
            &[tag],
        )
        .await?;
        Self::list_post_tags(ctx, post.forum_post_id).await
    }

    async fn apply_post_tag_diff(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        forum_post_id: i64,
        actor_user_id: i64,
        to_add: &[String],
        to_remove: &[String],
    ) -> Result<()> {
        let txn = ctx.transaction();
        if !to_remove.is_empty() {
            ForumPostTag::delete_many()
                .filter(
                    Condition::all()
                        .add(forum_post_tag::Column::ForumPostId.eq(forum_post_id))
                        .add(
                            forum_post_tag::Column::Tag.is_in(to_remove.iter().cloned()),
                        ),
                )
                .exec(txn)
                .await
                .or_raise(|| {
                    Error::new("failed to remove forum post tags", ErrorType::ForumPost)
                })?;
        }
        if !to_add.is_empty() {
            ForumPostTag::insert_many(to_add.iter().map(|tag| {
                forum_post_tag::ActiveModel {
                    site_id: Set(site_id),
                    forum_post_id: Set(forum_post_id),
                    tag: Set(tag.clone()),
                    created_by: Set(actor_user_id),
                    ..Default::default()
                }
            }))
            .exec_with_returning(txn)
            .await
            .or_raise(|| {
                Error::new("failed to add forum post tag", ErrorType::ForumPost)
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_forum_tag_lowercases_collapses_whitespace_and_rejects_invalid() {
        assert_eq!(
            normalize_forum_tag("  Greenlighted  ").unwrap(),
            "greenlighted"
        );
        assert_eq!(
            normalize_forum_tag("Needs   Critique").unwrap(),
            "needs-critique"
        );
        assert_eq!(normalize_forum_tag("_staff-only").unwrap(), "_staff-only");
        assert!(is_hidden_forum_tag("_staff-only"));
        assert!(!is_hidden_forum_tag("greenlighted"));
        assert!(normalize_forum_tag("").is_err());
        assert!(normalize_forum_tag("   ").is_err());
        assert!(normalize_forum_tag("_").is_err());
        assert!(normalize_forum_tag("bad\ntag").is_err());
        assert!(normalize_forum_tag(&"a".repeat(MAX_FORUM_TAG_LENGTH + 1)).is_err());
    }

    #[test]
    fn normalize_forum_tag_list_deduplicates_sorts_and_enforces_limit() {
        let tags = vec![
            "Greenlighted".to_owned(),
            "draft".to_owned(),
            "greenlighted".to_owned(),
            "  _archived ".to_owned(),
        ];
        assert_eq!(
            normalize_forum_tag_list(&tags).unwrap(),
            vec!["_archived", "draft", "greenlighted"]
        );

        let too_many: Vec<String> = (0..=MAX_FORUM_TAGS_PER_ITEM)
            .map(|i| format!("tag-{i}"))
            .collect();
        assert!(normalize_forum_tag_list(&too_many).is_err());
    }

    #[test]
    fn diff_forum_tags_computes_additions_and_removals() {
        let existing = vec!["draft".to_owned(), "idea".to_owned()];
        let desired = vec!["draft".to_owned(), "greenlighted".to_owned()];
        let (to_add, to_remove) = diff_forum_tags(&existing, &desired);
        assert_eq!(to_add, vec!["greenlighted"]);
        assert_eq!(to_remove, vec!["idea"]);
    }

    use crate::services::context::test_state::state_with_database;
    use sea_orm::{
        DbBackend, DbErr, IntoMockRow, MockDatabase, MockRow, TransactionTrait,
    };
    use time::OffsetDateTime;

    async fn apply_diff(
        db: MockDatabase,
        to_thread: bool,
        to_add: &[&str],
    ) -> (Result<()>, Vec<String>) {
        let to_add = to_add
            .iter()
            .copied()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let result = if to_thread {
            ForumTagService::apply_thread_tag_diff(&ctx, 1, 7, 9, &to_add, &[]).await
        } else {
            ForumTagService::apply_post_tag_diff(&ctx, 1, 7, 9, &to_add, &[]).await
        };
        drop(ctx);
        transaction.commit().await.unwrap();
        let inserts = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| sql.starts_with("INSERT"))
            .collect();
        (result, inserts)
    }

    fn inserted_rows(to_thread: bool) -> Vec<MockRow> {
        let created_at = OffsetDateTime::UNIX_EPOCH;
        ["draft", "idea", "_staff"]
            .map(|tag| {
                if to_thread {
                    forum_thread_tag::Model {
                        forum_thread_tag_id: 1,
                        site_id: 1,
                        forum_thread_id: 7,
                        tag: tag.to_owned(),
                        created_at,
                        created_by: 9,
                    }
                    .into_mock_row()
                } else {
                    forum_post_tag::Model {
                        forum_post_tag_id: 1,
                        site_id: 1,
                        forum_post_id: 7,
                        tag: tag.to_owned(),
                        created_at,
                        created_by: 9,
                    }
                    .into_mock_row()
                }
            })
            .into()
    }

    #[tokio::test]
    async fn added_tags_are_inserted_together() {
        for (to_thread, column, error_type) in [
            (true, "forum_thread_id", ErrorType::ForumThread),
            (false, "forum_post_id", ErrorType::ForumPost),
        ] {
            let db = MockDatabase::new(DbBackend::Postgres)
                .append_query_results([inserted_rows(to_thread)]);
            let (applied, inserts) =
                apply_diff(db, to_thread, &["draft", "idea", "_staff"]).await;
            applied.unwrap();
            assert_eq!(inserts.len(), 1, "{inserts:#?}");
            assert!(inserts[0].contains(column));
            assert!(inserts[0].contains(
                "VALUES (1, 7, 'draft', 9), (1, 7, 'idea', 9), (1, 7, '_staff', 9)"
            ));

            let db = MockDatabase::new(DbBackend::Postgres);
            let (applied, inserts) = apply_diff(db, to_thread, &[]).await;
            applied.unwrap();
            assert!(inserts.is_empty());

            let db = MockDatabase::new(DbBackend::Postgres)
                .append_query_errors([DbErr::Custom("offline".to_owned())]);
            let (applied, _) = apply_diff(db, to_thread, &["draft"]).await;
            assert_eq!(applied.unwrap_err().error_type, error_type);
        }
    }
}
