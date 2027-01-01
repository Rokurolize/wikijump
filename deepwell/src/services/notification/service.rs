use super::structs::{
    CreateNotification, ListNotifications, MarkAllReadOutput, NotificationCategory,
    NotificationKind, NotificationListView, NotifyForumReply, NotifyPageWatchers,
    PageWatchEventKind, PendingSiteApplicationSummary, UnreadCountOutput,
};
use crate::constants::ANONYMOUS_USER_ID;
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::notification::{
    self, Entity as Notification, Model as NotificationModel,
};
use crate::models::user::{self, Entity as User};
use crate::services::PermissionService;
use crate::services::permission::CheckPermissionContext;
use crate::services::{RelationService, ServiceContext};
use crate::types::{Action, Permission, Resource};
use crate::utils::now;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, EntityTrait,
    FromQueryResult, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Set,
    Statement, Value,
};
use sea_query::Expr;
use std::collections::BTreeSet;
use time::OffsetDateTime;

#[derive(Debug, FromQueryResult)]
struct PendingApplicationCandidateRow {
    site_id: i64,
    site_name: String,
    site_slug: String,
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
const NOTIFICATION_INSERT_CHUNK: usize = 1_000;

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

fn notification_row(
    input: CreateNotification,
    created_at: OffsetDateTime,
) -> notification::ActiveModel {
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
        created_at: Set(created_at),
        read_at: Set(None),
        deleted_at: Set(None),
        ..Default::default()
    }
}

/// Filters and deduplicates page watcher user IDs so the actor who triggered
/// the event, anonymous users, and non-positive system IDs are never notified.
pub fn eligible_page_watch_recipients(
    watcher_ids: &[i64],
    actor_user_id: i64,
) -> Vec<i64> {
    watcher_ids
        .iter()
        .copied()
        .filter(|&uid| uid > 0 && uid != ANONYMOUS_USER_ID && uid != actor_user_id)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// Formats the notification kind, title, body, URL, and optional forum IDs for
/// a watched-page event.
pub fn format_page_watch_notification(
    page_slug: &str,
    page_title: &str,
    event: PageWatchEventKind<'_>,
) -> (
    NotificationKind,
    String,
    String,
    Option<String>,
    Option<i64>,
    Option<i64>,
) {
    let display_name = if page_title.trim().is_empty() {
        page_slug
    } else {
        page_title.trim()
    };
    match event {
        PageWatchEventKind::Edited => (
            NotificationKind::PageWatchEdit,
            format!("Watched page edited: {display_name}"),
            format!("A new revision was saved on /{page_slug}."),
            Some(format!("/{page_slug}")),
            None,
            None,
        ),
        PageWatchEventKind::Moved { old_slug } => (
            NotificationKind::PageWatchMove,
            format!("Watched page moved: {display_name}"),
            format!("Moved from /{old_slug} to /{page_slug}."),
            Some(format!("/{page_slug}")),
            None,
            None,
        ),
        PageWatchEventKind::Deleted => (
            NotificationKind::PageWatchDelete,
            format!("Watched page deleted: {display_name}"),
            format!("The watched page /{page_slug} was deleted."),
            None,
            None,
            None,
        ),
        PageWatchEventKind::DiscussionPost {
            forum_thread_id,
            forum_post_id,
        } => (
            NotificationKind::PageWatchDiscussion,
            format!("New discussion post on watched page: {display_name}"),
            format!("A new reply was posted in the discussion for /{page_slug}."),
            Some(format!("/forum/t-{forum_thread_id}#post-{forum_post_id}")),
            Some(forum_thread_id),
            Some(forum_post_id),
        ),
    }
}

#[derive(Debug)]
pub struct NotificationService;

impl NotificationService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        input: CreateNotification,
    ) -> Result<NotificationModel> {
        let user_id = input.user_id;
        let make_error = || {
            Error::new(
                format!("failed to create notification for user ID {user_id}"),
                ErrorType::Notification,
            )
        };

        if input.title.trim().is_empty() {
            bail!(Error::new(
                "notification title cannot be empty",
                ErrorType::BadRequest,
            ));
        }

        notification_row(input, now())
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

    pub async fn notify_page_watchers(
        ctx: &ServiceContext<'_>,
        input: NotifyPageWatchers<'_>,
    ) -> Result<u64> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to notify page watchers for page ID {}",
                    input.page_id
                ),
                ErrorType::Notification,
            )
        };

        let watcher_ids =
            RelationService::get_all_active_page_watcher_ids(ctx, input.page_id)
                .await
                .or_raise(make_error)?;
        let candidates =
            eligible_page_watch_recipients(&watcher_ids, input.actor_user_id);
        if candidates.is_empty() {
            return Ok(0);
        }

        let active_users = User::find()
            .filter(user::Column::UserId.is_in(candidates))
            .filter(user::Column::DeletedAt.is_null())
            .filter(user::Column::PlatformBannedAt.is_null())
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let (kind, title, body, url, forum_thread_id, forum_post_id) =
            format_page_watch_notification(
                input.page_slug,
                input.page_title,
                input.event,
            );
        let actor = (input.actor_user_id != ANONYMOUS_USER_ID && input.actor_user_id > 0)
            .then_some(input.actor_user_id);

        let created_at = now();
        let rows = active_users
            .into_iter()
            .map(|recipient| {
                notification_row(
                    CreateNotification {
                        user_id: recipient.user_id,
                        site_id: Some(input.site_id),
                        kind,
                        title: title.clone(),
                        body: body.clone(),
                        url: url.clone(),
                        actor_user_id: actor,
                        forum_thread_id,
                        forum_post_id,
                    },
                    created_at,
                )
            })
            .collect::<Vec<_>>();
        for chunk in rows.chunks(NOTIFICATION_INSERT_CHUNK) {
            Notification::insert_many(chunk.iter().cloned())
                .exec_without_returning(ctx.transaction())
                .await
                .or_raise(make_error)?;
        }

        Ok(rows.len() as u64)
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
        // Only a role that grants the permission outright can make the check below
        // succeed, so sites without such a role for this user are left out here.
        let rows = PendingApplicationCandidateRow::find_by_statement(
            Statement::from_sql_and_values(
                txn.get_database_backend(),
                r#"
SELECT
    site.site_id,
    site.name AS site_name,
    site.slug AS site_slug,
    pending.pending_count
FROM (
    SELECT dest_id AS site_id, COUNT(*)::BIGINT AS pending_count
    FROM relation
    WHERE relation_type IN ('application', 'site-application')
      AND dest_type = 'site'
      AND from_type = 'user'
      AND overwritten_at IS NULL
      AND deleted_at IS NULL
      AND metadata->>'status' = 'pending'
    GROUP BY dest_id
) pending
JOIN site ON site.site_id = pending.site_id AND site.deleted_at IS NULL
WHERE EXISTS (
    SELECT 1
    FROM role
    JOIN role_permission ON role_permission.role_id = role.role_id
    WHERE role.site_id = pending.site_id
      AND role_permission.resource_type = $1
      AND role_permission.resource_category_id IS NULL
      AND role_permission.action = $2
      AND (
        role.is_virtual
        OR EXISTS (
            SELECT 1
            FROM user_role
            WHERE user_role.role_id = role.role_id
              AND user_role.user_id = $3
              AND user_role.deleted_at IS NULL
        )
      )
)
ORDER BY site.site_id ASC
                "#,
                [
                    Value::from(Resource::Role),
                    Value::from(Action::Assign),
                    Value::from(user_id),
                ],
            ),
        )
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
            let message =
                format_pending_applications_summary(&row.site_name, pending_count);
            summaries.push(PendingSiteApplicationSummary {
                site_id: row.site_id,
                site_name: row.site_name,
                site_slug: row.site_slug,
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
    use crate::models::{relation, role, role_permission};
    use crate::services::context::test_state::{sample_user, state_with_database};
    use crate::services::render::wikidot_site;
    use crate::services::user::test_support::Script;
    use crate::types::{RelationObjectType, RelationType};
    use sea_orm::{DbBackend, DbErr, MockDatabase, MockExecResult, TransactionTrait};
    use std::collections::BTreeMap;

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
        assert_eq!(NotificationKind::PageWatchEdit.as_str(), "page_watch_edit");
        assert_eq!(NotificationKind::PageWatchMove.as_str(), "page_watch_move");
        assert_eq!(
            NotificationKind::PageWatchDelete.as_str(),
            "page_watch_delete"
        );
        assert_eq!(
            NotificationKind::PageWatchDiscussion.as_str(),
            "page_watch_discussion"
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

    #[test]
    fn page_watch_recipients_exclude_actor_system_and_duplicates() {
        let watchers = [5, 10, 5, 20, ANONYMOUS_USER_ID, 0, -1, 10];
        assert_eq!(eligible_page_watch_recipients(&watchers, 10), vec![5, 20]);
        assert_eq!(eligible_page_watch_recipients(&[10], 10), Vec::<i64>::new());
    }

    #[test]
    fn page_watch_notification_formats_each_watched_event() {
        let (kind, title, body, url, thread_id, post_id) = format_page_watch_notification(
            "scp-173",
            "SCP-173",
            PageWatchEventKind::Edited,
        );
        assert_eq!(kind, NotificationKind::PageWatchEdit);
        assert!(title.contains("SCP-173"));
        assert!(body.contains("/scp-173"));
        assert_eq!(url.as_deref(), Some("/scp-173"));
        assert_eq!(thread_id, None);
        assert_eq!(post_id, None);

        let (kind, _, body, url, _, _) = format_page_watch_notification(
            "new-slug",
            "",
            PageWatchEventKind::Moved {
                old_slug: "old-slug",
            },
        );
        assert_eq!(kind, NotificationKind::PageWatchMove);
        assert!(body.contains("/old-slug"));
        assert!(body.contains("/new-slug"));
        assert_eq!(url.as_deref(), Some("/new-slug"));

        let (kind, _, _, url, _, _) = format_page_watch_notification(
            "deleted-page",
            "Gone",
            PageWatchEventKind::Deleted,
        );
        assert_eq!(kind, NotificationKind::PageWatchDelete);
        assert_eq!(url, None);

        let (kind, _, _, url, thread_id, post_id) = format_page_watch_notification(
            "scp-173",
            "SCP-173",
            PageWatchEventKind::DiscussionPost {
                forum_thread_id: 77,
                forum_post_id: 88,
            },
        );
        assert_eq!(kind, NotificationKind::PageWatchDiscussion);
        assert_eq!(url.as_deref(), Some("/forum/t-77#post-88"));
        assert_eq!(thread_id, Some(77));
        assert_eq!(post_id, Some(88));
    }

    const SITE_ID: i64 = 1;
    const PAGE_ID: i64 = 10;
    const ACTOR: i64 = 9;

    fn watch_row(user_id: i64) -> relation::Model {
        relation::Model {
            relation_id: user_id,
            relation_type: RelationType::PageWatch,
            dest_type: RelationObjectType::Page,
            dest_id: PAGE_ID,
            from_type: RelationObjectType::User,
            from_id: user_id,
            metadata: serde_json::json!({}),
            created_by: user_id,
            created_at: OffsetDateTime::UNIX_EPOCH,
            overwritten_by: None,
            overwritten_at: None,
            deleted_by: None,
            deleted_at: None,
        }
    }

    fn page_edited() -> NotifyPageWatchers<'static> {
        NotifyPageWatchers {
            site_id: SITE_ID,
            page_id: PAGE_ID,
            page_slug: "scp-173",
            page_title: "SCP-173",
            actor_user_id: ACTOR,
            event: PageWatchEventKind::Edited,
        }
    }

    fn candidate_row(site_id: i64, pending_count: i64) -> BTreeMap<String, Value> {
        BTreeMap::from([
            ("site_id".to_owned(), Value::from(site_id)),
            (
                "site_name".to_owned(),
                Value::from(format!("Site {site_id}")),
            ),
            (
                "site_slug".to_owned(),
                Value::from(format!("site-{site_id}")),
            ),
            ("pending_count".to_owned(), Value::from(pending_count)),
        ])
    }

    /// Runs `call` and returns its result with the statements it sent, less the
    /// transaction's own.
    async fn run<T>(
        db: MockDatabase,
        call: impl AsyncFnOnce(&ServiceContext<'_>) -> Result<T>,
    ) -> (Result<T>, Vec<String>) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx = ServiceContext::new(&state, &transaction);
        let result = call(&ctx).await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let statements = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .map(ToString::to_string)
            .filter(|sql| !matches!(sql.as_str(), "BEGIN" | "COMMIT"))
            .collect();
        (result, statements)
    }

    fn watched_by(watchers: std::ops::RangeInclusive<i64>) -> MockDatabase {
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([watchers.clone().map(watch_row).collect::<Vec<_>>()])
            .append_query_results([watchers.map(sample_user).collect::<Vec<_>>()])
    }

    fn inserted(rows_affected: u64) -> MockExecResult {
        MockExecResult {
            last_insert_id: 0,
            rows_affected,
        }
    }

    #[tokio::test]
    async fn page_watchers_are_notified_with_one_insert() {
        let db = watched_by(101..=150).append_exec_results([inserted(50)]);
        let (delivered, statements) = run(db, async |ctx| {
            NotificationService::notify_page_watchers(ctx, page_edited()).await
        })
        .await;

        assert_eq!(delivered.unwrap(), 50);
        assert_eq!(statements.len(), 3, "{statements:#?}");
        let insert = &statements[2];
        assert!(insert.starts_with(r#"INSERT INTO "notification""#));
        assert_eq!(insert.matches("'Watched page edited: SCP-173'").count(), 50);
        assert!(insert.find("(101, 1, 'page_watch_edit'") < insert.find("(150, 1,"));
    }

    #[tokio::test]
    async fn page_watcher_inserts_are_split_below_the_parameter_limit() {
        let count = i64::try_from(NOTIFICATION_INSERT_CHUNK).unwrap() + 1;
        let db = watched_by(101..=100 + count)
            .append_exec_results([inserted(1_000), inserted(1)]);
        let (delivered, statements) = run(db, async |ctx| {
            NotificationService::notify_page_watchers(ctx, page_edited()).await
        })
        .await;

        assert_eq!(delivered.unwrap(), 1_001);
        assert_eq!(statements.len(), 4);
    }

    #[tokio::test]
    async fn page_watch_notifications_skip_the_insert_without_active_recipients() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[watch_row(101)]])
            .append_query_results([Vec::<user::Model>::new()]);
        let (delivered, statements) = run(db, async |ctx| {
            NotificationService::notify_page_watchers(ctx, page_edited()).await
        })
        .await;
        assert_eq!(delivered.unwrap(), 0);
        assert_eq!(statements.len(), 2);
    }

    #[tokio::test]
    async fn page_watch_notification_insert_failures_are_reported() {
        let db = watched_by(101..=102)
            .append_exec_errors([DbErr::Custom("offline".to_owned())]);
        let (delivered, _) = run(db, async |ctx| {
            NotificationService::notify_page_watchers(ctx, page_edited()).await
        })
        .await;
        assert_eq!(delivered.unwrap_err().error_type, ErrorType::Notification);
    }

    fn stored_notification() -> NotificationModel {
        NotificationModel {
            notification_id: 5,
            user_id: 101,
            site_id: Some(SITE_ID),
            kind: "system".to_owned(),
            title: "Hello".to_owned(),
            body: String::new(),
            url: None,
            actor_user_id: None,
            forum_thread_id: None,
            forum_post_id: None,
            created_at: OffsetDateTime::UNIX_EPOCH,
            read_at: None,
            deleted_at: None,
        }
    }

    #[tokio::test]
    async fn create_inserts_one_notification() {
        let stored = stored_notification();
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[stored.clone()]]);
        let create = async |ctx: &ServiceContext<'_>| {
            NotificationService::create(
                ctx,
                CreateNotification {
                    user_id: 101,
                    site_id: Some(SITE_ID),
                    kind: NotificationKind::System,
                    title: "Hello".to_owned(),
                    body: String::new(),
                    url: None,
                    actor_user_id: None,
                    forum_thread_id: None,
                    forum_post_id: None,
                },
            )
            .await
        };
        let (created, statements) = run(db, create).await;
        assert_eq!(created.unwrap(), stored);
        assert!(statements[0].contains("VALUES (101, 1, 'system', 'Hello', ''"));

        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (failed, _) = run(db, create).await;
        assert_eq!(failed.unwrap_err().error_type, ErrorType::Notification);
    }

    #[tokio::test]
    async fn pending_summaries_send_one_query_when_no_site_is_manageable() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([Vec::<BTreeMap<String, Value>>::new()]);
        let (summaries, statements) = run(db, async |ctx| {
            NotificationService::pending_application_summaries_for_user(ctx, 42).await
        })
        .await;

        assert!(summaries.unwrap().is_empty());
        assert_eq!(statements.len(), 1, "{statements:#?}");
        assert!(statements[0].contains("role_permission.resource_type = 'role'"));
        assert!(statements[0].contains("role_permission.action = 'assign'"));
        assert!(statements[0].contains("user_role.user_id = 42"));
    }

    #[tokio::test]
    async fn pending_summaries_still_ask_the_permission_service() {
        let role = role::Model {
            role_id: 7,
            site_id: SITE_ID,
            name: "Admin".to_owned(),
            description: String::new(),
            from_wikidot: false,
            is_virtual: false,
            require_mfa: false,
            parent_role_id: None,
            revision: 1,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            deleted_at: None,
        };
        let grant = role_permission::Model {
            permission_id: 1,
            role_id: 7,
            site_id: SITE_ID,
            resource_type: Resource::Role,
            resource_category_id: None,
            action: Action::Assign,
        };
        let no_relation = Vec::<relation::Model>::new();
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[
                candidate_row(1, 2),
                candidate_row(2, 0),
                candidate_row(3, 5),
            ]])
            .append_query_results([no_relation.clone()])
            .append_query_results([[role]])
            .append_query_results([Vec::<role::Model>::new()])
            .append_query_results([no_relation.clone()])
            .append_query_results([[grant]])
            .append_query_results([[wikidot_site("site-1", None)]])
            .append_query_results([no_relation.clone()])
            .append_query_results([Vec::<role::Model>::new()])
            .append_query_results([Vec::<role::Model>::new()])
            .append_query_results([no_relation])
            .append_query_results([Vec::<role_permission::Model>::new()]);
        let (summaries, _) = run(db, async |ctx| {
            NotificationService::pending_application_summaries_for_user(ctx, 42).await
        })
        .await;

        let summaries = summaries.unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].site_id, 1);
        assert_eq!(summaries[0].site_slug, "site-1");
        assert_eq!(
            summaries[0].message,
            "There are 2 pending applications for your site Site 1"
        );
    }

    #[test]
    fn every_kind_has_its_stored_name_and_category() {
        for (kind, name, category) in [
            (
                NotificationKind::ForumReply,
                "forum_reply",
                NotificationCategory::Forum,
            ),
            (
                NotificationKind::ForumMention,
                "forum_mention",
                NotificationCategory::Forum,
            ),
            (
                NotificationKind::SiteInvitation,
                "site_invitation",
                NotificationCategory::System,
            ),
            (
                NotificationKind::TranslationSourceChanged,
                "translation_source_changed",
                NotificationCategory::System,
            ),
            (
                NotificationKind::PageWatchDiscussion,
                "page_watch_discussion",
                NotificationCategory::System,
            ),
            (
                NotificationKind::System,
                "system",
                NotificationCategory::System,
            ),
        ] {
            assert_eq!(kind.as_str(), name);
            assert_eq!(serde_json::to_value(kind).unwrap(), name);
            assert_eq!(kind.category(), category, "{name}");
        }
    }

    #[tokio::test]
    async fn blank_title_is_refused_before_any_write() {
        let blank = CreateNotification {
            user_id: 101,
            site_id: None,
            kind: NotificationKind::System,
            title: " \n".to_owned(),
            body: "Body".to_owned(),
            url: None,
            actor_user_id: None,
            forum_thread_id: None,
            forum_post_id: None,
        };
        let (created, _) = Script::default()
            .run(async |ctx| NotificationService::create(ctx, blank).await)
            .await;
        assert_eq!(created.unwrap_err().error_type, ErrorType::BadRequest);
    }

    fn reply(
        recipient_user_id: i64,
        actor_user_id: i64,
        post_title: &str,
    ) -> NotifyForumReply<'_> {
        NotifyForumReply {
            recipient_user_id,
            actor_user_id,
            site_id: SITE_ID,
            forum_thread_id: 77,
            forum_post_id: 88,
            thread_title: "Thread",
            post_title,
        }
    }

    fn reply_delivery() -> Script {
        Script::default()
            .rows([sample_user(101)])
            .no_rows()
            .rows([stored_notification()])
    }

    #[tokio::test]
    async fn forum_reply_is_delivered_with_a_link_to_the_post() {
        for (actor, post_title, values) in [
            (
                ACTOR,
                " Re: hello ",
                "'New reply: Re: hello', 'Thread', '/forum/t-77#post-88', 9, 77, 88, ",
            ),
            (
                ANONYMOUS_USER_ID,
                " ",
                "'New reply in \"Thread\"', 'Thread', '/forum/t-77#post-88', NULL, 77, 88, ",
            ),
        ] {
            let (created, sql) = reply_delivery()
                .run(async |ctx| {
                    let reply = reply(101, actor, post_title);
                    NotificationService::notify_forum_reply(ctx, reply).await
                })
                .await;
            assert_eq!(created.unwrap(), Some(stored_notification()));
            assert!(sql[0].contains(r#""user"."user_id" = 101"#));
            assert!(sql[0].contains(r#""user"."deleted_at" IS NULL"#));
            for predicate in [
                "'site-block'",
                r#""relation"."dest_id" = 1"#,
                r#""relation"."from_id" = 101"#,
                r#""relation"."deleted_at" IS NULL"#,
            ] {
                assert!(sql[1].contains(predicate), "{predicate}");
            }
            assert!(sql[2].starts_with(r#"INSERT INTO "notification""#));
            assert!(sql[2].contains("VALUES (101, 1, 'forum_reply', "));
            assert!(sql[2].contains(values), "{}", sql[2]);
        }
    }

    #[tokio::test]
    async fn forum_reply_to_oneself_or_a_system_account_is_not_looked_up() {
        for recipient in [ACTOR, ANONYMOUS_USER_ID, 0, -5] {
            let (created, _) = Script::default()
                .run(async |ctx| {
                    let reply = reply(recipient, ACTOR, "Re");
                    NotificationService::notify_forum_reply(ctx, reply).await
                })
                .await;
            assert_eq!(created.unwrap(), None, "{recipient}");
        }
    }

    #[tokio::test]
    async fn forum_reply_is_withheld_from_deleted_or_unwilling_recipients() {
        let opted_out = user::Model {
            notify_forum_replies: false,
            ..sample_user(101)
        };
        let site_block = relation::Model {
            relation_type: RelationType::SiteBlock,
            dest_type: RelationObjectType::Site,
            dest_id: SITE_ID,
            ..watch_row(101)
        };
        for (case, script) in [
            ("deleted", Script::default().no_rows()),
            ("opted out", Script::default().rows([opted_out])),
            (
                "blocks the site",
                Script::default()
                    .rows([sample_user(101)])
                    .rows([site_block]),
            ),
        ] {
            let (created, sql) = script
                .run(async |ctx| {
                    let reply = reply(101, ACTOR, "Re");
                    NotificationService::notify_forum_reply(ctx, reply).await
                })
                .await;
            assert_eq!(created.unwrap(), None, "{case}");
            assert!(!sql.iter().any(|sql| sql.starts_with("INSERT")), "{case}");
        }
    }

    #[tokio::test]
    async fn forum_reply_reports_database_failures() {
        reply_delivery()
            .assert_failures_surface(ErrorType::Notification, async |ctx| {
                let reply = reply(101, ACTOR, "Re");
                NotificationService::notify_forum_reply(ctx, reply).await
            })
            .await;
    }

    fn listing() -> Script {
        Script::default()
            .value("num_items", 3i64)
            .value("num_items", 2i64)
            .rows([stored_notification()])
    }

    #[tokio::test]
    async fn filtered_list_counts_and_pages_only_matching_notifications() {
        let (list, sql) = listing()
            .run(async |ctx| {
                NotificationService::list_for_user(
                    ctx,
                    ListNotifications {
                        user_id: 101,
                        unread_only: true,
                        kind: Some(NotificationKind::ForumMention),
                        limit: Some(500),
                        offset: Some(40),
                    },
                )
                .await
            })
            .await;
        assert_eq!(
            list.unwrap(),
            NotificationListView {
                notifications: vec![stored_notification()],
                total_count: 3,
                unread_count: 2,
            }
        );
        for statement in [&sql[0], &sql[2]] {
            for predicate in [
                r#""notification"."user_id" = 101"#,
                r#""notification"."deleted_at" IS NULL"#,
                r#""notification"."read_at" IS NULL"#,
                r#""notification"."kind" = 'forum_mention'"#,
            ] {
                assert!(statement.contains(predicate), "{predicate}");
            }
        }
        assert!(sql[2].contains(
            r#"ORDER BY "notification"."created_at" DESC, "notification"."notification_id" DESC"#
        ));
        assert!(sql[2].contains("LIMIT 100 OFFSET 40"));
    }

    async fn list_everything(ctx: &ServiceContext<'_>) -> Result<NotificationListView> {
        let input = ListNotifications {
            user_id: 101,
            ..Default::default()
        };
        NotificationService::list_for_user(ctx, input).await
    }

    #[tokio::test]
    async fn default_list_includes_read_notifications_of_every_kind() {
        let (list, sql) = listing().run(list_everything).await;
        assert_eq!(list.unwrap().total_count, 3);
        for statement in [&sql[0], &sql[2]] {
            assert!(statement.contains(r#""notification"."user_id" = 101"#));
            assert!(statement.contains(r#""notification"."deleted_at" IS NULL"#));
            assert!(!statement.contains(r#""notification"."read_at" IS"#));
            assert!(!statement.contains(r#""notification"."kind" ="#));
        }
        assert!(sql[2].contains("LIMIT 25 OFFSET 0"));
    }

    #[tokio::test]
    async fn unread_count_leaves_out_site_applications() {
        let (count, sql) = Script::default()
            .value("num_items", 6i64)
            .run(async |ctx| NotificationService::unread_count(ctx, 101).await)
            .await;
        assert_eq!(count.unwrap().unread_count, 6);
        for predicate in [
            r#""notification"."user_id" = 101"#,
            r#""notification"."deleted_at" IS NULL"#,
            r#""notification"."read_at" IS NULL"#,
            r#""notification"."kind" <> 'site_application'"#,
        ] {
            assert!(sql[0].contains(predicate), "{predicate}");
        }
    }

    #[tokio::test]
    async fn listing_reports_database_failures() {
        listing()
            .assert_failures_surface(ErrorType::Notification, list_everything)
            .await;
    }

    #[tokio::test]
    async fn pending_summaries_report_query_and_permission_failures() {
        Script::default()
            .rows([candidate_row(1, 2)])
            .no_rows()
            .assert_failures_surface(ErrorType::Notification, async |ctx| {
                NotificationService::pending_application_summaries_for_user(ctx, 42).await
            })
            .await;
    }

    async fn mark_read(ctx: &ServiceContext<'_>) -> Result<NotificationModel> {
        NotificationService::mark_read(ctx, 101, 5).await
    }

    async fn mark_unread(ctx: &ServiceContext<'_>) -> Result<NotificationModel> {
        NotificationService::mark_unread(ctx, 101, 5).await
    }

    async fn delete(ctx: &ServiceContext<'_>) -> Result<()> {
        NotificationService::delete(ctx, 101, 5).await
    }

    fn read_notification() -> NotificationModel {
        NotificationModel {
            read_at: Some(OffsetDateTime::UNIX_EPOCH),
            ..stored_notification()
        }
    }

    #[tokio::test]
    async fn read_state_changes_once_and_only_for_the_owner() {
        let unread = stored_notification();
        let read = read_notification();

        let script = Script::default()
            .rows([unread.clone()])
            .rows([read.clone()]);
        let (marked, sql) = script.run(mark_read).await;
        assert_eq!(marked.unwrap(), read);
        assert!(sql[0].contains(r#""notification"."notification_id" = 5"#));
        assert!(sql[0].contains(r#""notification"."user_id" = 101"#));
        assert!(sql[0].contains(r#""notification"."deleted_at" IS NULL"#));
        assert!(sql[1].starts_with(r#"UPDATE "notification" SET "read_at" = '"#));
        assert!(sql[1].contains(r#"WHERE "notification"."notification_id" = 5"#));
        script
            .assert_failures_surface(ErrorType::Notification, mark_read)
            .await;

        let script = Script::default()
            .rows([read.clone()])
            .rows([unread.clone()]);
        let (marked, sql) = script.run(mark_unread).await;
        assert_eq!(marked.unwrap(), unread);
        assert!(sql[1].starts_with(
            r#"UPDATE "notification" SET "read_at" = NULL WHERE "notification"."notification_id" = 5"#
        ));
        script
            .assert_failures_surface(ErrorType::Notification, mark_unread)
            .await;

        let (marked, _) = Script::default().rows([read.clone()]).run(mark_read).await;
        assert_eq!(marked.unwrap(), read);
        let (marked, _) = Script::default()
            .rows([unread.clone()])
            .run(mark_unread)
            .await;
        assert_eq!(marked.unwrap(), unread);
    }

    #[tokio::test]
    async fn deleting_hides_the_notification_instead_of_removing_it() {
        let script = Script::default()
            .rows([stored_notification()])
            .rows([stored_notification()]);
        let (deleted, sql) = script.run(delete).await;
        deleted.unwrap();
        assert!(sql[0].contains(r#""notification"."user_id" = 101"#));
        assert!(sql[1].starts_with(r#"UPDATE "notification" SET "deleted_at" = '"#));
        assert!(sql[1].contains(r#"WHERE "notification"."notification_id" = 5"#));
        script
            .assert_failures_surface(ErrorType::Notification, delete)
            .await;
    }

    #[tokio::test]
    async fn notification_of_another_user_is_reported_missing_and_left_alone() {
        let missing = Script::default().no_rows();
        let (found, sql) = missing
            .run(async |ctx| NotificationService::get_for_user(ctx, 42, 5).await)
            .await;
        assert_eq!(
            found.unwrap_err().error_type,
            ErrorType::NotificationNotFound
        );
        assert!(sql[0].contains(r#""notification"."user_id" = 42"#));

        let (read, _) = missing.run(mark_read).await;
        let (unread, _) = missing.run(mark_unread).await;
        let (deleted, _) = missing.run(delete).await;
        for error in [read.unwrap_err(), unread.unwrap_err(), deleted.unwrap_err()] {
            assert_eq!(error.error_type, ErrorType::NotificationNotFound);
        }
    }

    #[tokio::test]
    async fn marking_all_read_touches_only_unread_notifications_of_the_user() {
        let script = Script::default().affected(4);
        let (marked, sql) = script
            .run(async |ctx| NotificationService::mark_all_read(ctx, 101).await)
            .await;
        assert_eq!(marked.unwrap().updated_count, 4);
        assert!(sql[0].starts_with(r#"UPDATE "notification" SET "read_at" = '"#));
        for predicate in [
            r#""notification"."user_id" = 101"#,
            r#""notification"."deleted_at" IS NULL"#,
            r#""notification"."read_at" IS NULL"#,
        ] {
            assert!(sql[0].contains(predicate), "{predicate}");
        }
        script
            .assert_failures_surface(ErrorType::Notification, async |ctx| {
                NotificationService::mark_all_read(ctx, 101).await
            })
            .await;
    }
}
