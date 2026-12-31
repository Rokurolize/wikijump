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
    use crate::services::forum::test_database::{SITE_ID, TestDatabase, USER_ID};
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

    fn thread_tag(forum_thread_id: i64, tag: &str) -> forum_thread_tag::Model {
        forum_thread_tag::Model {
            forum_thread_tag_id: 1,
            site_id: SITE_ID,
            forum_thread_id,
            tag: tag.to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            created_by: 9,
        }
    }

    fn post_tag(tag: &str) -> forum_post_tag::Model {
        forum_post_tag::Model {
            forum_post_tag_id: 1,
            site_id: SITE_ID,
            forum_post_id: 7,
            tag: tag.to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            created_by: 9,
        }
    }

    fn tag_rows(to_thread: bool, tags: &[&str]) -> Vec<MockRow> {
        tags.iter()
            .map(|tag| {
                if to_thread {
                    thread_tag(7, tag).into_mock_row()
                } else {
                    post_tag(tag).into_mock_row()
                }
            })
            .collect()
    }

    #[tokio::test]
    async fn added_tags_are_inserted_together() {
        for (to_thread, column, error_type) in [
            (true, "forum_thread_id", ErrorType::ForumThread),
            (false, "forum_post_id", ErrorType::ForumPost),
        ] {
            let db =
                MockDatabase::new(DbBackend::Postgres).append_query_results([tag_rows(
                    to_thread,
                    &["draft", "idea", "_staff"],
                )]);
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

    const STRANGER: i64 = 61;
    const THREAD: &str = r#"FROM "forum_thread""#;
    const POST: &str = r#"FROM "forum_post""#;
    const THREAD_TAGS: &str = r#"FROM "forum_thread_tag""#;
    const POST_TAGS: &str = r#"FROM "forum_post_tag""#;

    /// Thread 7 and post 7 of `owner`, not saying which tags they have.
    fn untagged(owner: i64) -> TestDatabase {
        let thread = forum_thread::Model {
            forum_thread_id: 7,
            forum_category_id: 1,
            forum_group_id: 1,
            site_id: SITE_ID,
            page_id: None,
            created_by: owner,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_by: None,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            title: String::new(),
            description: String::new(),
            from_wikidot: false,
            sticky: false,
            pinned_author_post_id: None,
        };
        let post = forum_post::Model {
            forum_post_id: 7,
            parent_post_id: None,
            forum_thread_id: 1,
            forum_category_id: 1,
            forum_group_id: 1,
            site_id: SITE_ID,
            user_id: owner,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_by: None,
            deleted_at: None,
            from_wikidot: false,
            latest_revision_id: None,
            guest_name: None,
            guest_email_md5: None,
            is_staff_post: false,
            staff_reply_status: "open".to_owned(),
        };
        TestDatabase::new()
            .on(THREAD, [thread])
            .on(POST, [post])
            .on(
                r#"INSERT INTO "forum_thread_tag""#,
                tag_rows(true, &["new"]),
            )
            .on(r#"INSERT INTO "forum_post_tag""#, tag_rows(false, &["new"]))
    }

    fn tagged(database: TestDatabase, tags: &[&str]) -> TestDatabase {
        database
            .on(THREAD_TAGS, tag_rows(true, tags))
            .on(POST_TAGS, tag_rows(false, tags))
    }

    const CHANGES: [&str; 3] = ["update", "add", "remove"];

    /// Applies one tag change to thread or post 7 and returns the tags it reports.
    async fn change(
        ctx: &ServiceContext<'_>,
        to_thread: bool,
        change: &str,
        tag: &str,
    ) -> Result<(i64, Vec<String>)> {
        let tags = vec![tag.to_owned()];
        if to_thread {
            let view = match change {
                "update" => {
                    let input = SetForumThreadTags {
                        forum_thread_id: 7,
                        tags,
                    };
                    ForumTagService::set_thread_tags(ctx, input).await
                }
                "add" => ForumTagService::add_thread_tag(ctx, 7, tag).await,
                _ => ForumTagService::remove_thread_tag(ctx, 7, tag).await,
            }?;
            Ok((view.forum_thread_id, view.tags))
        } else {
            let view = match change {
                "update" => {
                    let input = SetForumPostTags {
                        forum_post_id: 7,
                        tags,
                    };
                    ForumTagService::set_post_tags(ctx, input).await
                }
                "add" => ForumTagService::add_post_tag(ctx, 7, tag).await,
                _ => ForumTagService::remove_post_tag(ctx, 7, tag).await,
            }?;
            Ok((view.forum_post_id, view.tags))
        }
    }

    async fn refusal(
        database: &TestDatabase,
        to_thread: bool,
        verb: &str,
        tag: &str,
    ) -> (String, ErrorType) {
        let (result, statements) = database
            .run(async |ctx| change(ctx, to_thread, verb, tag).await)
            .await;
        assert!(statements.iter().all(|sql| sql.starts_with("SELECT")));
        let error = result.unwrap_err();
        (error.message.clone(), error.error_type.clone())
    }

    #[tokio::test]
    async fn owners_change_only_the_tags_that_differ() {
        for (to_thread, item) in [(true, "thread"), (false, "post")] {
            let insert = |tag: &str| {
                format!(
                    r#"INSERT INTO "forum_{item}_tag" ("site_id", "forum_{item}_id", "tag", "created_by") VALUES (1, 7, '{tag}', 60) "#
                )
            };
            let delete = |tag: &str| {
                format!(
                    r#"DELETE FROM "forum_{item}_tag" WHERE "forum_{item}_tag"."forum_{item}_id" = 7 AND "forum_{item}_tag"."tag" IN ('{tag}')"#
                )
            };
            for (verb, tag, before, after, writes) in [
                (
                    "update",
                    " New ",
                    "old",
                    "new",
                    vec![delete("old"), insert("new")],
                ),
                ("update", "Draft", "draft", "draft", vec![]),
                ("add", "New", "draft", "new", vec![insert("new")]),
                ("add", "Draft", "draft", "draft", vec![]),
                ("remove", "Draft", "draft", "idea", vec![delete("draft")]),
            ] {
                let mut database = untagged(USER_ID);
                if verb != "remove" {
                    database = database
                        .once(THREAD_TAGS, tag_rows(true, &[before]))
                        .once(POST_TAGS, tag_rows(false, &[before]));
                }
                let (result, mut statements) = tagged(database, &[after])
                    .run(async |ctx| change(ctx, to_thread, verb, tag).await)
                    .await;
                assert_eq!(result.unwrap(), (7, vec![after.to_owned()]));
                statements.retain(|sql| !sql.starts_with("SELECT"));
                assert_eq!(statements.len(), writes.len(), "{statements:#?}");
                for (sql, expected) in statements.iter().zip(&writes) {
                    assert!(sql.starts_with(expected), "{sql}");
                }
            }
        }
    }

    #[tokio::test]
    async fn a_full_item_takes_no_further_tag_but_accepts_one_it_has() {
        let tags = (0..MAX_FORUM_TAGS_PER_ITEM)
            .map(|index| format!("tag-{index}"))
            .collect::<Vec<_>>();
        let names = tags.iter().map(String::as_str).collect::<Vec<_>>();
        let full = tagged(untagged(USER_ID), &names);
        for (to_thread, item) in [(true, "thread"), (false, "post")] {
            assert_eq!(
                refusal(&full, to_thread, "add", "new").await,
                (
                    format!("at most 32 tags may be applied to a single forum {item}"),
                    ErrorType::BadRequest
                )
            );
            let (result, _) = full
                .run(async |ctx| change(ctx, to_thread, "add", "tag-3").await)
                .await;
            assert_eq!(result.unwrap(), (7, tags.clone()));
        }
    }

    #[tokio::test]
    async fn only_owners_and_moderators_change_tags_and_only_moderators_hidden_ones() {
        let owned = tagged(untagged(USER_ID), &["_staff"]);
        let foreign = tagged(untagged(STRANGER), &["_staff"]);
        for (to_thread, item) in [(true, "thread"), (false, "post")] {
            for verb in CHANGES {
                let plural = if verb == "update" { "s" } else { "" };
                let action = format!("{verb} forum {item} tag{plural}");
                assert_eq!(
                    refusal(&owned.clone().user(None), to_thread, verb, "new").await,
                    (
                        format!("{action} requires an authenticated user"),
                        ErrorType::NotAuthenticated
                    )
                );
                assert_eq!(
                    refusal(&foreign, to_thread, verb, "new").await,
                    (
                        format!("user does not have permission to {action}"),
                        ErrorType::PermissionDenied
                    )
                );
                assert_eq!(
                    refusal(&owned, to_thread, verb, "_hidden").await,
                    (
                        "only forum moderators or site staff may modify hidden '_' forum tags"
                            .to_owned(),
                        ErrorType::PermissionDenied
                    )
                );
                for moderator in [
                    foreign.clone().user(Some(ADMIN_USER_ID)),
                    foreign.clone().grant(Resource::Site, Action::Edit),
                    foreign.clone().grant(Resource::ForumCategory, Action::Edit),
                ] {
                    let (result, _) = moderator
                        .run(async |ctx| change(ctx, to_thread, verb, "_staff").await)
                        .await;
                    assert_eq!(result.unwrap(), (7, vec!["_staff".to_owned()]));
                }
            }
            let (message, _) = refusal(&owned, to_thread, "update", "new").await;
            assert!(message.contains("hidden '_' forum tags"), "{message}");
        }
    }

    #[tokio::test]
    async fn missing_items_and_invalid_tags_are_refused() {
        let nothing = TestDatabase::new();
        let owned = untagged(USER_ID);
        for (to_thread, item, missing) in [
            (true, "thread", ErrorType::ForumThreadNotFound),
            (false, "post", ErrorType::ForumPostNotFound),
        ] {
            for verb in CHANGES {
                assert_eq!(
                    refusal(&nothing, to_thread, verb, "new").await,
                    (format!("forum {item} ID 7 does not exist"), missing.clone())
                );
                assert_eq!(
                    refusal(&owned, to_thread, verb, " ").await,
                    (
                        "forum tag cannot be empty".to_owned(),
                        ErrorType::BadRequest
                    )
                );
            }
        }
    }

    #[tokio::test]
    async fn threads_are_found_by_normalized_tag_within_their_site() {
        let database = TestDatabase::new().on(
            THREAD_TAGS,
            [thread_tag(9, "in-use"), thread_tag(7, "in-use")],
        );
        let find = async |ctx: &ServiceContext<'_>| {
            ForumTagService::list_threads_by_tag(ctx, SITE_ID, " In  Use ").await
        };
        let (threads, statements) = database.run(find).await;
        assert_eq!(threads.unwrap(), [9, 7]);
        assert_eq!(statements.len(), 1);
        assert!(
            statements[0].ends_with(
                r#"WHERE "forum_thread_tag"."site_id" = 1 AND "forum_thread_tag"."tag" = 'in-use' ORDER BY "forum_thread_tag"."forum_thread_id" DESC"#
            ),
            "{statements:#?}"
        );
        assert_eq!(
            database.failures(find).await,
            ["failed to query forum threads by tag"]
        );
    }

    #[tokio::test]
    async fn every_failing_query_names_the_step_that_failed() {
        let database = tagged(untagged(STRANGER), &["old"])
            .grant(Resource::ForumCategory, Action::Edit);
        for (to_thread, item) in [(true, "thread"), (false, "post")] {
            let load = format!("failed to load forum {item}");
            let list = format!("failed to list tags for forum {item} ID 7");
            let check = "failed to check permissions".to_owned();
            let add = format!("failed to add forum {item} tag");
            let remove = format!("failed to remove forum {item} tags");
            for (verb, steps) in [
                ("update", vec![&load, &list, &check, &remove, &add]),
                ("add", vec![&load, &check, &list, &add, &list]),
                ("remove", vec![&load, &check, &remove, &list]),
            ] {
                let failures = database
                    .failures(async |ctx| change(ctx, to_thread, verb, "new").await)
                    .await;
                assert_eq!(failures.iter().collect::<Vec<_>>(), steps, "{verb} {item}");
            }
        }
    }
}
