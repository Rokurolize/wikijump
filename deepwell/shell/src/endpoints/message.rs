/*
 * endpoints/message.rs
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

use super::prelude::*;
use crate::error::exn_any_error;
use crate::models::message_draft::Model as MessageDraftModel;
use crate::services::MutationAuthorization;
use crate::services::media_proxy::{
    MediaProxyService, MediaProxySignInput, MediaProxySignedUrl, MediaProxyVerifyInput,
    MediaProxyVerifyOutput,
};
use crate::services::message::{
    CreateMessageDraft, DeleteMessageDraft, GetMessageNotifications, GetUserMessage,
    GetUserMessageDraft, ListUserMessages, MessageDraftListView, MessageDraftView,
    MessageListView, MessageNotificationSummary, MessageView, SendMessageDraft,
    SendMessageOutput, UpdateMessageDraft,
};
use jsonrpsee::types::error::ErrorObjectOwned;

async fn require_draft_owner(
    ctx: &ServiceContext<'_>,
    message_draft_id: &str,
    action: &str,
) -> Result<()> {
    let actor_user_id = MutationAuthorization::require_authenticated(ctx, action)?;
    let draft = MessageService::get_draft_optional(ctx, message_draft_id)
        .await
        .or_raise(|| {
            Error::new("failed to authorize message draft", ErrorType::MessageDraft)
        })?;

    match draft {
        Some(draft) if draft.user_id == actor_user_id => Ok(()),
        _ => Err(Error::new(
            "message draft is unavailable to the request actor",
            ErrorType::MessageDraftNotFound,
        )
        .into()),
    }
}

pub async fn message_draft_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MessageDraftModel> {
    let input: CreateMessageDraft = parse!(params, MessageDraft);
    MutationAuthorization::require_matching_actor(
        ctx,
        input.user_id,
        "create a message draft",
    )?;
    info!("Creating new message draft for user ID {}", input.user_id);

    MessageService::create_draft(ctx, input).await.or_raise(|| {
        Error::new("failed to create message draft", ErrorType::MessageDraft)
    })
}

pub async fn message_draft_edit(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MessageDraftModel> {
    let input: UpdateMessageDraft = parse!(params, MessageDraft);
    require_draft_owner(ctx, &input.message_draft_id, "edit a message draft").await?;
    info!(
        "Updating message draft for draft ID {}",
        input.message_draft_id,
    );

    MessageService::update_draft(ctx, input)
        .await
        .or_raise(|| Error::new("failed to edit message draft", ErrorType::MessageDraft))
}

pub async fn message_draft_delete(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let DeleteMessageDraft { message_draft_id } = parse!(params, MessageDraft);
    require_draft_owner(ctx, &message_draft_id, "delete a message draft").await?;
    info!("Deleting message draft with ID {message_draft_id}");

    MessageService::delete_draft(ctx, message_draft_id)
        .await
        .or_raise(|| {
            Error::new("failed to delete message draft", ErrorType::MessageDraft)
        })
}

pub async fn message_draft_send(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<SendMessageOutput> {
    let input: SendMessageDraft = parse!(params, Message);
    let message_draft_id = input.message_draft_id.clone();
    let actor_user_id =
        MutationAuthorization::require_authenticated(ctx, "send a message draft")?;
    let draft = MessageService::get_draft_optional(ctx, &message_draft_id)
        .await
        .or_raise(|| {
            Error::new("failed to authorize message draft", ErrorType::MessageDraft)
        })?;
    match draft {
        Some(draft) if draft.user_id == actor_user_id => {}
        Some(_) => {
            return Err(Error::new(
                "message draft is unavailable to the request actor",
                ErrorType::MessageDraftNotFound,
            )
            .into());
        }
        None => {
            if let Some(compose_key) = input.compose_key.as_deref()
                && let Some(record) = MessageService::get_sent_record_by_compose_key(
                    ctx,
                    actor_user_id,
                    compose_key,
                )
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to resolve sent message by compose key",
                        ErrorType::Message,
                    )
                })?
            {
                return Ok(SendMessageOutput {
                    message: record,
                    content_flags: Vec::new(),
                });
            }
            return Err(Error::new(
                "message draft is unavailable to the request actor",
                ErrorType::MessageDraftNotFound,
            )
            .into());
        }
    }
    info!("Sending message draft with ID {message_draft_id}");

    match MessageService::send(ctx, &input).await {
        Ok(output) => Ok(output),
        Err(error) => {
            if exn_any_error(&error, |error| {
                matches!(error.error_type, ErrorType::RateLimited)
            }) {
                let message = format!(
                    "cannot send message from draft ID {message_draft_id}, direct message send rate limit reached"
                );
                let rpc_error = ErrorObjectOwned::owned(
                    ErrorType::RateLimited.code(),
                    message.clone(),
                    None::<serde_json::Value>,
                );
                return Err(error
                    .raise(rpc_error)
                    .raise(Error::new(message, ErrorType::RateLimited)));
            }

            Err(error)
                .or_raise(|| Error::new("failed to send message", ErrorType::Message))
        }
    }
}

pub async fn message_inbox_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MessageListView> {
    let input: ListUserMessages = parse!(params, Message);
    let user_id =
        MutationAuthorization::require_authenticated(ctx, "list inbox messages")?;
    MessageService::list_inbox(ctx, user_id, input)
        .await
        .or_raise(|| Error::new("failed to list inbox messages", ErrorType::Message))
}

pub async fn message_sent_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MessageListView> {
    let input: ListUserMessages = parse!(params, Message);
    let user_id =
        MutationAuthorization::require_authenticated(ctx, "list sent messages")?;
    MessageService::list_sent(ctx, user_id, input)
        .await
        .or_raise(|| Error::new("failed to list sent messages", ErrorType::Message))
}

pub async fn message_draft_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MessageDraftListView> {
    let input: ListUserMessages = parse!(params, MessageDraft);
    let user_id =
        MutationAuthorization::require_authenticated(ctx, "list message drafts")?;
    MessageService::list_drafts(ctx, user_id, input)
        .await
        .or_raise(|| Error::new("failed to list message drafts", ErrorType::MessageDraft))
}

pub async fn message_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MessageView> {
    let GetUserMessage { record_id } = parse!(params, Message);
    let user_id = MutationAuthorization::require_authenticated(ctx, "read a message")?;
    MessageService::get_message_view(ctx, &record_id, user_id)
        .await
        .or_raise(|| Error::new("failed to read message", ErrorType::Message))
}

pub async fn message_mark_read(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let GetUserMessage { record_id } = parse!(params, Message);
    let user_id =
        MutationAuthorization::require_authenticated(ctx, "mark a message read")?;
    MessageService::set_message_read_state(ctx, &record_id, user_id, true)
        .await
        .or_raise(|| Error::new("failed to mark message read", ErrorType::Message))
}

pub async fn message_mark_unread(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<()> {
    let GetUserMessage { record_id } = parse!(params, Message);
    let user_id =
        MutationAuthorization::require_authenticated(ctx, "mark a message unread")?;
    MessageService::set_message_read_state(ctx, &record_id, user_id, false)
        .await
        .or_raise(|| Error::new("failed to mark message unread", ErrorType::Message))
}

pub async fn message_draft_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MessageDraftView> {
    let GetUserMessageDraft { message_draft_id } = parse!(params, MessageDraft);
    let user_id =
        MutationAuthorization::require_authenticated(ctx, "read a message draft")?;
    MessageService::get_draft_view(ctx, &message_draft_id, user_id)
        .await
        .or_raise(|| Error::new("failed to read message draft", ErrorType::MessageDraft))
}

pub async fn message_warrant_create(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<crate::models::message_warrant::Model> {
    let input: crate::services::message::CreateMessageWarrant = parse!(params, Message);
    crate::services::message::MessageWarrantService::create(ctx, input).await
}

pub async fn message_warrant_execute(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<crate::services::message::ExecuteMessageWarrantOutput> {
    let input: crate::services::message::ExecuteMessageWarrant = parse!(params, Message);
    crate::services::message::MessageWarrantService::execute(ctx, input).await
}

pub async fn message_warrant_revoke(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<crate::models::message_warrant::Model> {
    let input: crate::services::message::RevokeMessageWarrant = parse!(params, Message);
    crate::services::message::MessageWarrantService::revoke(ctx, input).await
}

pub async fn message_warrant_log_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<crate::services::message::MessageWarrantLogListView> {
    let input: crate::services::message::ListMessageWarrantLog = parse!(params, Message);
    crate::services::message::MessageWarrantService::list_public_log(ctx, input).await
}

pub async fn message_notification_summary(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MessageNotificationSummary> {
    let input: GetMessageNotifications = parse!(params, Message);
    let user_id =
        MutationAuthorization::require_authenticated(ctx, "read message notifications")?;
    MessageService::get_notification_summary(ctx, user_id, input)
        .await
        .or_raise(|| {
            Error::new("failed to read message notifications", ErrorType::Message)
        })
}

pub async fn message_media_proxy_sign(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MediaProxySignedUrl> {
    let MediaProxySignInput { url } = parse!(params, Message);
    let _user_id =
        MutationAuthorization::require_authenticated(ctx, "sign a media proxy URL")?;
    MediaProxyService::sign_url(ctx, &url)
        .or_raise(|| Error::new("failed to sign media proxy URL", ErrorType::Message))
}

pub async fn message_media_proxy_verify(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<MediaProxyVerifyOutput> {
    let MediaProxyVerifyInput { url, signature } = parse!(params, Message);
    MediaProxyService::verify_url(ctx, &url, &signature)
        .or_raise(|| Error::new("failed to verify media proxy URL", ErrorType::Message))
}

#[derive(Debug, Deserialize)]
struct ResolveMessageRecipientParam {
    username: String,
}

pub async fn message_recipient_resolve(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<Option<crate::services::message::ResolvedMessageRecipient>> {
    let ResolveMessageRecipientParam { username } = parse!(params, Message);
    MutationAuthorization::require_authenticated(
        ctx,
        "resolve a private message recipient by username",
    )?;
    MessageService::resolve_recipient_by_username(ctx, &username)
        .await
        .or_raise(|| {
            Error::new(
                "failed to resolve private message recipient by username",
                ErrorType::Message,
            )
        })
}

pub async fn message_staff_notice_send(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<crate::services::message::StaffNoticeView> {
    let input: crate::services::message::SendStaffNotice = parse!(params, Message);
    crate::services::message::StaffNoticeService::send(ctx, input).await
}

pub async fn message_staff_notice_list(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<crate::services::message::StaffNoticeListView> {
    let input: crate::services::message::ListStaffNotices = parse!(params, Message);
    crate::services::message::StaffNoticeService::list(ctx, input).await
}

pub async fn message_staff_notice_get(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<crate::services::message::StaffNoticeView> {
    let input: crate::services::message::GetStaffNotice = parse!(params, Message);
    crate::services::message::StaffNoticeService::get(ctx, input).await
}
