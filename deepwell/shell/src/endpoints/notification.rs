use super::prelude::*;
use crate::models::notification::Model as NotificationModel;
use crate::services::MutationAuthorization;
use crate::services::notification::{
    ListNotifications, MarkAllReadOutput, NotificationKind, NotificationListView,
    NotificationService, PendingSiteApplicationSummary, UnreadCountOutput,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NotificationListInput {
    #[serde(default)]
    unread_only: bool,
    #[serde(default)]
    kind: Option<NotificationKind>,
    #[serde(default)]
    limit: Option<u64>,
    #[serde(default)]
    offset: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NotificationIdInput {
    notification_id: i64,
}

pub async fn notification_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<NotificationListView> {
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "list notifications")?;
    let input: NotificationListInput = parse!(params, Notification);

    NotificationService::list_for_user(
        ctx,
        ListNotifications {
            user_id: actor_user_id,
            unread_only: input.unread_only,
            kind: input.kind,
            limit: input.limit,
            offset: input.offset,
        },
    )
    .await
}

pub async fn notification_unread_count(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<UnreadCountOutput> {
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "count unread notifications")?;
    NotificationService::unread_count(ctx, actor_user_id).await
}

pub async fn notification_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<NotificationModel> {
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "read a notification")?;
    let input: NotificationIdInput = parse!(params, Notification);
    NotificationService::get_for_user(ctx, actor_user_id, input.notification_id).await
}

pub async fn notification_mark_read(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<NotificationModel> {
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "mark a notification as read")?;
    let input: NotificationIdInput = parse!(params, Notification);
    NotificationService::mark_read(ctx, actor_user_id, input.notification_id).await
}

pub async fn notification_mark_unread(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<NotificationModel> {
    let actor_user_id = MutationAuthorization::require_authenticated(
        ctx,
        "mark a notification as unread",
    )?;
    let input: NotificationIdInput = parse!(params, Notification);
    NotificationService::mark_unread(ctx, actor_user_id, input.notification_id).await
}

pub async fn notification_mark_all_read(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<MarkAllReadOutput> {
    let actor_user_id = MutationAuthorization::require_authenticated(
        ctx,
        "mark all notifications as read",
    )?;
    NotificationService::mark_all_read(ctx, actor_user_id).await
}

pub async fn notification_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "delete a notification")?;
    let input: NotificationIdInput = parse!(params, Notification);
    NotificationService::delete(ctx, actor_user_id, input.notification_id).await
}

pub async fn notification_pending_applications(
    ctx: &ServiceContext<'_>,
    _params: Params<'static>,
) -> Result<Vec<PendingSiteApplicationSummary>> {
    let actor_user_id = MutationAuthorization::require_authenticated(
        ctx,
        "list pending site application notifications",
    )?;
    NotificationService::pending_application_summaries_for_user(ctx, actor_user_id).await
}
