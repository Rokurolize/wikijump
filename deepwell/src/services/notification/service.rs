use super::structs::{
    CreateNotification, ListNotifications, MarkAllReadOutput, NotificationCategory,
    NotificationKind, NotificationListView, NotifyForumReply,
    PendingSiteApplicationSummary, UnreadCountOutput,
};
use crate::constants::ANONYMOUS_USER_ID;
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::notification::{
    self, Entity as Notification, Model as NotificationModel,
};
use crate::models::site::{self, Entity as Site};
use crate::models::user::{self, Entity as User};
use crate::services::PermissionService;
use crate::services::permission::CheckPermissionContext;
use crate::services::{RelationService, ServiceContext};
use crate::types::{Action, Permission, Resource};
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, EntityTrait,
    FromQueryResult, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Set,
    Statement,
};
use sea_query::Expr;

#[derive(Debug, FromQueryResult)]
struct PendingApplicationCountRow {
    site_id: i64,
    pending_count: i64,
}

pub fn format_pending_applications_summary(site_name: &str, count: u64) -> String {
    if count == 1 {
        format!("There is 1 pending application for your site {site_name}")
    } else {
        format!("There are {count} pending applications for your site {site_name}")
    }
}

const DEFAULT_NOTIFICATION_LIMIT: u64 = 25;
const MAX_NOTIFICATION_LIMIT: u64 = 100;

pub fn normalize_notification_pagination(
    limit: Option<u64>,
    offset: Option<u64>,
) -> (u64, u64) {
    let limit = limit
        .unwrap_or(DEFAULT_NOTIFICATION_LIMIT)
        .clamp(1, MAX_NOTIFICATION_LIMIT);
    let offset = offset.unwrap_or(0);
    (limit, offset)
}

pub fn should_notify_forum_reply(
    recipient_user_id: i64,
    actor_user_id: i64,
    notify_forum_replies: bool,
) -> bool {
    notify_forum_replies
        && recipient_user_id != actor_user_id
        && recipient_user_id != ANONYMOUS_USER_ID
        && recipient_user_id > 0
}

pub fn should_deliver_site_notification(site_is_blocked: bool) -> bool {
    !site_is_blocked
}

#[derive(Debug)]
pub struct NotificationService;

impl NotificationService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        input: CreateNotification,
    ) -> Result<NotificationModel> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to create notification for user ID {}",
                    input.user_id
                ),
                ErrorType::Notification,
            )
        };

        if input.title.trim().is_empty() {
            bail!(Error::new(
                "notification title cannot be empty",
                ErrorType::BadRequest,
            ));
        }

        notification::ActiveModel {
            user_id: Set(input.user_id),
            site_id: Set(input.site_id),
            kind: Set(input.kind.as_str().to_owned()),
            title: Set(input.title),
            body: Set(input.body),
            url: Set(input.url),
            actor_user_id: Set(input.actor_user_id),
            forum_thread_id: Set(input.forum_thread_id),
            forum_post_id: Set(input.forum_post_id),
            created_at: Set(now()),
            read_at: Set(None),
            deleted_at: Set(None),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(make_error)
    }

    pub async fn notify_forum_reply(
        ctx: &ServiceContext<'_>,
        NotifyForumReply {
            recipient_user_id,
            actor_user_id,
            site_id,
            forum_thread_id,
            forum_post_id,
            thread_title,
            post_title,
        }: NotifyForumReply<'_>,
    ) -> Result<Option<NotificationModel>> {
        if recipient_user_id == actor_user_id
            || recipient_user_id == ANONYMOUS_USER_ID
            || recipient_user_id <= 0
        {
            return Ok(None);
        }

        let make_error = || {
            Error::new(
                format!(
                    "failed to evaluate forum reply notification for user ID {recipient_user_id}"
                ),
                ErrorType::Notification,
            )
        };

        let Some(recipient) = User::find_by_id(recipient_user_id)
            .filter(user::Column::DeletedAt.is_null())
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
        else {
            return Ok(None);
        };

        if !should_notify_forum_reply(
            recipient.user_id,
            actor_user_id,
            recipient.notify_forum_replies,
        ) {
            return Ok(None);
        }

        let site_is_blocked =
            RelationService::recipient_blocks_site(ctx, site_id, recipient.user_id)
                .await
                .or_raise(make_error)?;
        if !should_deliver_site_notification(site_is_blocked) {
            return Ok(None);
        }

        let title = if post_title.trim().is_empty() {
            format!("New reply in \"{thread_title}\"")
        } else {
            format!("New reply: {}", post_title.trim())
        };
        let url = Some(format!("/forum/t-{forum_thread_id}#post-{forum_post_id}"));
        let actor = (actor_user_id != ANONYMOUS_USER_ID).then_some(actor_user_id);

        let created = Self::create(
            ctx,
            CreateNotification {
                user_id: recipient.user_id,
                site_id: Some(site_id),
                kind: NotificationKind::ForumReply,
                title,
                body: thread_title.to_owned(),
                url,
                actor_user_id: actor,
                forum_thread_id: Some(forum_thread_id),
                forum_post_id: Some(forum_post_id),
            },
        )
        .await?;

        Ok(Some(created))
    }

    pub async fn list_for_user(
        ctx: &ServiceContext<'_>,
        input: ListNotifications,
    ) -> Result<NotificationListView> {
        let make_error = || {
            Error::new(
                format!("failed to list notifications for user ID {}", input.user_id),
                ErrorType::Notification,
            )
        };
        let txn = ctx.transaction();
        let (limit, offset) =
            normalize_notification_pagination(input.limit, input.offset);

        let mut condition = Condition::all()
            .add(notification::Column::UserId.eq(input.user_id))
            .add(notification::Column::DeletedAt.is_null());

        if input.unread_only {
            condition = condition.add(notification::Column::ReadAt.is_null());
        }
        if let Some(kind) = input.kind {
            condition = condition.add(notification::Column::Kind.eq(kind.as_str()));
        }

        let total_count = Notification::find()
            .filter(condition.clone())
            .count(txn)
            .await
            .or_raise(make_error)?;

        let unread_count = Self::unread_count(ctx, input.user_id).await?.unread_count;

        let notifications = Notification::find()
            .filter(condition)
            .order_by_desc(notification::Column::CreatedAt)
            .order_by_desc(notification::Column::NotificationId)
            .limit(limit)
            .offset(offset)
            .all(txn)
            .await
            .or_raise(make_error)?;

        Ok(NotificationListView {
            notifications,
            total_count,
            unread_count,
        })
    }

    pub async fn unread_count(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<UnreadCountOutput> {
        let make_error = || {
            Error::new(
                format!("failed to count unread notifications for user ID {user_id}"),
                ErrorType::Notification,
            )
        };
        let unread_count = Notification::find()
            .filter(
                Condition::all()
                    .add(notification::Column::UserId.eq(user_id))
                    .add(notification::Column::DeletedAt.is_null())
                    .add(notification::Column::ReadAt.is_null())
                    .add(
                        notification::Column::Kind
                            .ne(NotificationKind::SiteApplication.as_str()),
                    ),
            )
            .count(ctx.transaction())
            .await
            .or_raise(make_error)?;

        Ok(UnreadCountOutput { unread_count })
    }

    pub async fn pending_application_summaries_for_user(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<Vec<PendingSiteApplicationSummary>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to build pending site application summaries for user ID {user_id}"
                ),
                ErrorType::Notification,
            )
        };
        let txn = ctx.transaction();
        let rows = PendingApplicationCountRow::find_by_statement(Statement::from_string(
            txn.get_database_backend(),
            r#"
SELECT dest_id AS site_id, COUNT(*)::BIGINT AS pending_count
FROM relation
WHERE relation_type IN ('application', 'site-application')
  AND dest_type = 'site'
  AND from_type = 'user'
  AND overwritten_at IS NULL
  AND deleted_at IS NULL
  AND metadata->>'status' = 'pending'
GROUP BY dest_id
ORDER BY dest_id ASC
                "#
            .to_owned(),
        ))
        .all(txn)
        .await
        .or_raise(make_error)?;

        let mut summaries = Vec::new();
        for row in rows {
            let pending_count = u64::try_from(row.pending_count).unwrap_or(0);
            if pending_count == 0 {
                continue;
            }
            let can_manage = PermissionService::check_user_can(
                ctx,
                &CheckPermissionContext {
                    user_id: Some(user_id),
                    site_id: row.site_id,
                    page_reference: None,
                },
                Permission {
                    resource_type: Resource::Role,
                    resource_category: None,
                    action: Action::Assign,
                },
            )
            .await
            .or_raise(make_error)?;
            if !can_manage {
                continue;
            }
            let Some(site) = Site::find_by_id(row.site_id)
                .filter(site::Column::DeletedAt.is_null())
                .one(txn)
                .await
                .or_raise(make_error)?
            else {
                continue;
            };
            let message = format_pending_applications_summary(&site.name, pending_count);
            summaries.push(PendingSiteApplicationSummary {
                site_id: site.site_id,
                site_name: site.name,
                site_slug: site.slug,
                pending_count,
                category: NotificationCategory::SiteApplication,
                message,
            });
        }

        Ok(summaries)
    }

    pub async fn get_for_user(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        notification_id: i64,
    ) -> Result<NotificationModel> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get notification ID {notification_id} for user ID {user_id}"
                ),
                ErrorType::Notification,
            )
        };
        Notification::find_by_id(notification_id)
            .filter(
                Condition::all()
                    .add(notification::Column::UserId.eq(user_id))
                    .add(notification::Column::DeletedAt.is_null()),
            )
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .ok_or_raise(|| {
                Error::new(
                    format!("notification ID {notification_id} does not exist"),
                    ErrorType::NotificationNotFound,
                )
            })
    }

    pub async fn mark_read(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        notification_id: i64,
    ) -> Result<NotificationModel> {
        let existing = Self::get_for_user(ctx, user_id, notification_id).await?;
        if existing.read_at.is_some() {
            return Ok(existing);
        }
        let make_error = || {
            Error::new(
                format!("failed to mark notification ID {notification_id} as read"),
                ErrorType::Notification,
            )
        };
        notification::ActiveModel {
            notification_id: Set(existing.notification_id),
            read_at: Set(Some(now())),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(make_error)
    }

    pub async fn mark_unread(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        notification_id: i64,
    ) -> Result<NotificationModel> {
        let existing = Self::get_for_user(ctx, user_id, notification_id).await?;
        if existing.read_at.is_none() {
            return Ok(existing);
        }
        let make_error = || {
            Error::new(
                format!("failed to mark notification ID {notification_id} as unread"),
                ErrorType::Notification,
            )
        };
        notification::ActiveModel {
            notification_id: Set(existing.notification_id),
            read_at: Set(None),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(make_error)
    }

    pub async fn mark_all_read(
        ctx: &ServiceContext<'_>,
        user_id: i64,
    ) -> Result<MarkAllReadOutput> {
        let make_error = || {
            Error::new(
                format!("failed to mark all notifications read for user ID {user_id}"),
                ErrorType::Notification,
            )
        };
        let result = Notification::update_many()
            .col_expr(notification::Column::ReadAt, Expr::value(now()))
            .filter(
                Condition::all()
                    .add(notification::Column::UserId.eq(user_id))
                    .add(notification::Column::DeletedAt.is_null())
                    .add(notification::Column::ReadAt.is_null()),
            )
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;

        Ok(MarkAllReadOutput {
            updated_count: result.rows_affected,
        })
    }

    pub async fn delete(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        notification_id: i64,
    ) -> Result<()> {
        let existing = Self::get_for_user(ctx, user_id, notification_id).await?;
        let make_error = || {
            Error::new(
                format!("failed to delete notification ID {notification_id}"),
                ErrorType::Notification,
            )
        };
        notification::ActiveModel {
            notification_id: Set(existing.notification_id),
            deleted_at: Set(Some(now())),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(make_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pagination_clamps_limit_and_defaults_offset() {
        assert_eq!(normalize_notification_pagination(None, None), (25, 0));
        assert_eq!(
            normalize_notification_pagination(Some(0), Some(10)),
            (1, 10)
        );
        assert_eq!(
            normalize_notification_pagination(Some(500), Some(4)),
            (100, 4)
        );
        assert_eq!(normalize_notification_pagination(Some(15), None), (15, 0));
    }

    #[test]
    fn forum_reply_notification_respects_user_preference_and_self_replies() {
        assert!(should_notify_forum_reply(10, 20, true));
        assert!(!should_notify_forum_reply(10, 20, false));
        assert!(!should_notify_forum_reply(10, 10, true));
        assert!(!should_notify_forum_reply(ANONYMOUS_USER_ID, 20, true));
        assert!(!should_notify_forum_reply(0, 20, true));
        assert!(!should_notify_forum_reply(-5, 20, true));
    }

    #[test]
    fn site_notification_delivery_is_suppressed_when_site_is_blocked() {
        assert!(should_deliver_site_notification(false));
        assert!(!should_deliver_site_notification(true));
    }

    #[test]
    fn notification_kind_serializes_as_snake_case() {
        assert_eq!(NotificationKind::ForumReply.as_str(), "forum_reply");
        assert_eq!(NotificationKind::ForumMention.as_str(), "forum_mention");
        assert_eq!(NotificationKind::PrivateMessage.as_str(), "private_message");
        assert_eq!(NotificationKind::SiteInvitation.as_str(), "site_invitation");
        assert_eq!(
            NotificationKind::SiteApplication.as_str(),
            "site_application"
        );
        assert_eq!(NotificationKind::System.as_str(), "system");
        assert_eq!(
            serde_json::to_string(&NotificationKind::ForumReply).unwrap(),
            "\"forum_reply\""
        );
    }

    #[test]
    fn site_application_notifications_are_categorized_separately_and_excluded_from_indicator()
     {
        assert_eq!(
            NotificationKind::PrivateMessage.category(),
            NotificationCategory::PrivateMessage
        );
        assert_eq!(
            NotificationKind::SiteApplication.category(),
            NotificationCategory::SiteApplication
        );
        assert!(NotificationKind::PrivateMessage.counts_toward_indicator());
        assert!(NotificationKind::ForumReply.counts_toward_indicator());
        assert!(!NotificationKind::SiteApplication.counts_toward_indicator());
    }

    #[test]
    fn pending_applications_summary_formats_singular_and_plural_per_site() {
        assert_eq!(
            format_pending_applications_summary("SCP Wiki", 1),
            "There is 1 pending application for your site SCP Wiki"
        );
        assert_eq!(
            format_pending_applications_summary("SCP Wiki", 14),
            "There are 14 pending applications for your site SCP Wiki"
        );
    }
}
