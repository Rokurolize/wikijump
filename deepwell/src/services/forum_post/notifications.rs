use crate::constants::{
    ANONYMOUS_USER_ID, SYSTEM_USER_ID, WIKIDOT_ANONYMOUS_USER_SENTINEL_ID,
    WIKIDOT_DELETED_USER_SENTINEL_ID,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::forum_reply_notification::{
    self, Entity as ForumReplyNotification, Model as ForumReplyNotificationModel,
};
use crate::models::user::Entity as User;
use crate::services::{RelationService, ServiceContext};
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set,
};
use serde::{Deserialize, Serialize};

const DEFAULT_NOTIFICATION_LIMIT: u64 = 50;
const MAX_NOTIFICATION_LIMIT: u64 = 200;

#[derive(Deserialize, Debug, Clone, Copy, Default)]
pub struct ListForumReplyNotifications {
    #[serde(default)]
    pub unread_only: bool,
    pub offset: Option<u64>,
    pub limit: Option<u64>,
}

#[derive(Deserialize, Debug, Clone, Copy)]
pub struct MarkForumReplyNotificationRead {
    pub forum_reply_notification_id: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ForumReplyNotificationListView {
    pub notifications: Vec<ForumReplyNotificationModel>,
    pub total: u64,
    pub unread_count: u64,
    pub offset: u64,
    pub limit: u64,
}

#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkAllForumReplyNotificationsReadOutput {
    pub updated: u64,
}

pub fn should_notify_reply_author(parent_author_id: i64, replier_user_id: i64) -> bool {
    if parent_author_id == replier_user_id {
        return false;
    }
    if parent_author_id <= 0 {
        return false;
    }
    !matches!(
        parent_author_id,
        SYSTEM_USER_ID
            | ANONYMOUS_USER_ID
            | WIKIDOT_DELETED_USER_SENTINEL_ID
            | WIKIDOT_ANONYMOUS_USER_SENTINEL_ID
    )
}

pub fn should_notify_reply_author_with_preference(
    parent_author_id: i64,
    replier_user_id: i64,
    notify_forum_replies: bool,
) -> bool {
    notify_forum_replies && should_notify_reply_author(parent_author_id, replier_user_id)
}

fn clamp_notification_limit(limit: Option<u64>) -> u64 {
    limit
        .unwrap_or(DEFAULT_NOTIFICATION_LIMIT)
        .clamp(1, MAX_NOTIFICATION_LIMIT)
}

#[derive(Debug, Clone, Copy)]
pub struct RecordReplyNotification<'a> {
    pub site_id: i64,
    pub forum_thread_id: i64,
    pub parent_post_id: i64,
    pub parent_author_id: i64,
    pub reply_post_id: i64,
    pub replier_user_id: i64,
    pub reply_title: &'a str,
}

pub async fn record_reply_notification(
    ctx: &ServiceContext<'_>,
    RecordReplyNotification {
        site_id,
        forum_thread_id,
        parent_post_id,
        parent_author_id,
        reply_post_id,
        replier_user_id,
        reply_title,
    }: RecordReplyNotification<'_>,
) -> Result<Option<ForumReplyNotificationModel>> {
    if !should_notify_reply_author(parent_author_id, replier_user_id) {
        return Ok(None);
    }

    let recipient = User::find_by_id(parent_author_id)
        .one(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to look up forum reply notification preference for user ID {parent_author_id}"
                ),
                ErrorType::ForumPost,
            )
        })?;
    if let Some(recipient) = recipient
        && !should_notify_reply_author_with_preference(
            parent_author_id,
            replier_user_id,
            recipient.notify_forum_replies,
        )
    {
        return Ok(None);
    }

    if RelationService::recipient_blocks_site(ctx, site_id, parent_author_id)
        .await
        .or_raise(|| {
            Error::new(
                format!(
                    "failed to check site block before notifying user ID {parent_author_id}"
                ),
                ErrorType::ForumPost,
            )
        })?
    {
        return Ok(None);
    }

    let model = forum_reply_notification::ActiveModel {
        site_id: Set(site_id),
        forum_thread_id: Set(forum_thread_id),
        parent_post_id: Set(parent_post_id),
        reply_post_id: Set(reply_post_id),
        recipient_user_id: Set(parent_author_id),
        replier_user_id: Set(replier_user_id),
        reply_title: Set(reply_title.to_owned()),
        ..Default::default()
    }
    .insert(ctx.transaction())
    .await
    .or_raise(|| {
        Error::new(
            format!(
                "failed to create forum reply notification for user ID {parent_author_id} on post ID {reply_post_id}"
            ),
            ErrorType::ForumPost,
        )
    })?;

    Ok(Some(model))
}

pub async fn list_reply_notifications(
    ctx: &ServiceContext<'_>,
    user_id: i64,
    input: ListForumReplyNotifications,
) -> Result<ForumReplyNotificationListView> {
    let make_error = || {
        Error::new(
            format!("failed to list forum reply notifications for user ID {user_id}"),
            ErrorType::ForumPost,
        )
    };
    let txn = ctx.transaction();
    let offset = input.offset.unwrap_or(0);
    let limit = clamp_notification_limit(input.limit);

    let mut condition = Condition::all()
        .add(forum_reply_notification::Column::RecipientUserId.eq(user_id));
    if input.unread_only {
        condition = condition.add(forum_reply_notification::Column::ReadAt.is_null());
    }

    let total = ForumReplyNotification::find()
        .filter(condition.clone())
        .count(txn)
        .await
        .or_raise(make_error)?;

    let unread_count = ForumReplyNotification::find()
        .filter(
            Condition::all()
                .add(forum_reply_notification::Column::RecipientUserId.eq(user_id))
                .add(forum_reply_notification::Column::ReadAt.is_null()),
        )
        .count(txn)
        .await
        .or_raise(make_error)?;

    let notifications = ForumReplyNotification::find()
        .filter(condition)
        .order_by_desc(forum_reply_notification::Column::CreatedAt)
        .order_by_desc(forum_reply_notification::Column::ForumReplyNotificationId)
        .offset(offset)
        .limit(limit)
        .all(txn)
        .await
        .or_raise(make_error)?;

    Ok(ForumReplyNotificationListView {
        notifications,
        total,
        unread_count,
        offset,
        limit,
    })
}

pub async fn mark_reply_notification_read(
    ctx: &ServiceContext<'_>,
    user_id: i64,
    notification_id: i64,
) -> Result<Option<ForumReplyNotificationModel>> {
    let make_error = || {
        Error::new(
            format!("failed to mark forum reply notification ID {notification_id} read"),
            ErrorType::ForumPost,
        )
    };
    let txn = ctx.transaction();
    let Some(existing) = ForumReplyNotification::find_by_id(notification_id)
        .filter(forum_reply_notification::Column::RecipientUserId.eq(user_id))
        .one(txn)
        .await
        .or_raise(make_error)?
    else {
        return Ok(None);
    };
    if existing.read_at.is_some() {
        return Ok(Some(existing));
    }
    let mut active: forum_reply_notification::ActiveModel = existing.into();
    active.read_at = Set(Some(now()));
    let updated = active.update(txn).await.or_raise(make_error)?;
    Ok(Some(updated))
}

pub async fn mark_all_reply_notifications_read(
    ctx: &ServiceContext<'_>,
    user_id: i64,
) -> Result<MarkAllForumReplyNotificationsReadOutput> {
    let make_error = || {
        Error::new(
            format!(
                "failed to mark all forum reply notifications read for user ID {user_id}"
            ),
            ErrorType::ForumPost,
        )
    };
    let result = ForumReplyNotification::update_many()
        .col_expr(
            forum_reply_notification::Column::ReadAt,
            sea_orm::sea_query::Expr::value(now()),
        )
        .filter(
            Condition::all()
                .add(forum_reply_notification::Column::RecipientUserId.eq(user_id))
                .add(forum_reply_notification::Column::ReadAt.is_null()),
        )
        .exec(ctx.transaction())
        .await
        .or_raise(make_error)?;
    Ok(MarkAllForumReplyNotificationsReadOutput {
        updated: result.rows_affected,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_NOTIFICATION_LIMIT, MAX_NOTIFICATION_LIMIT, clamp_notification_limit,
        should_notify_reply_author, should_notify_reply_author_with_preference,
    };
    use crate::constants::{
        ANONYMOUS_USER_ID, SYSTEM_USER_ID, WIKIDOT_ANONYMOUS_USER_SENTINEL_ID,
        WIKIDOT_DELETED_USER_SENTINEL_ID,
    };

    #[test]
    fn reply_notification_skips_self_and_sentinel_authors() {
        assert!(should_notify_reply_author(42, 99));
        assert!(!should_notify_reply_author(42, 42));
        assert!(!should_notify_reply_author(0, 99));
        assert!(!should_notify_reply_author(SYSTEM_USER_ID, 99));
        assert!(!should_notify_reply_author(ANONYMOUS_USER_ID, 99));
        assert!(!should_notify_reply_author(
            WIKIDOT_DELETED_USER_SENTINEL_ID,
            99
        ));
        assert!(!should_notify_reply_author(
            WIKIDOT_ANONYMOUS_USER_SENTINEL_ID,
            99
        ));
    }

    #[test]
    fn reply_notification_respects_user_preference() {
        assert!(should_notify_reply_author_with_preference(42, 99, true));
        assert!(!should_notify_reply_author_with_preference(42, 99, false));
        assert!(!should_notify_reply_author_with_preference(42, 42, true));
        assert!(!should_notify_reply_author_with_preference(
            SYSTEM_USER_ID,
            99,
            true
        ));
    }

    #[test]
    fn reply_notification_limit_clamps_bounds() {
        assert_eq!(clamp_notification_limit(None), DEFAULT_NOTIFICATION_LIMIT);
        assert_eq!(clamp_notification_limit(Some(0)), 1);
        assert_eq!(clamp_notification_limit(Some(25)), 25);
        assert_eq!(clamp_notification_limit(Some(999)), MAX_NOTIFICATION_LIMIT);
    }
}
