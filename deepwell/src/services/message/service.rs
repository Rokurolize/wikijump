/*
 * services/message/service.rs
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
    CreateMessageDraft, DraftRecipients, FirstContactContext, GetMessageNotifications,
    ListUserMessages, MessageDraftListView, MessageDraftView, MessageListView,
    MessageNotificationItem, MessageNotificationSummary, MessageRecipientView,
    MessageSummaryView, MessageUserView, MessageView, MutualSiteContext,
    SendMessageDraft, SendMessageOutput, UpdateMessageDraft,
};
use crate::constants::{
    ADMIN_USER_ID, WIKIDOT_ANONYMOUS_USER_SENTINEL_ID, WIKIDOT_DELETED_USER_SENTINEL_ID,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::message::{self, Entity as Message, Model as MessageModel};
use crate::models::message_draft::{
    self, Entity as MessageDraft, Model as MessageDraftModel,
};
use crate::models::message_recipient::{self, Entity as MessageRecipient};
use crate::models::message_record::{
    self, Entity as MessageRecord, Model as MessageRecordModel,
};
use crate::models::relation::{self, Entity as Relation};
use crate::models::site::{self, Entity as Site};
use crate::services::ServiceContext;
use crate::services::email::{EmailSender, EmailService, SendEmail};
use crate::services::filter::{
    FilterClass, FilterFlag, FilterService, FilterSummary, FilterType,
    normalize_substring_text,
};
use crate::services::media_proxy::MediaProxyService;
use crate::services::moderation_review::ModerationReviewService;
use crate::services::relation::{GetUserBlock, RelationDirection, RelationObject};
use crate::services::render::{RenderOutput, RenderService};
use crate::services::role::{
    GetUserRolesInput, RoleService, normalize_role_name_for_reservation,
};
use crate::services::user::MessageEmailForwarding;
use crate::services::user::User;
use crate::services::{
    AuthenticationAttemptService, RelationService, TextService, UserService,
};
use crate::types::{FilterMatchKind, Maybe, Reference};
use crate::types::{MessageRecipientType, RelationObjectType, RelationType, UserType};
use crate::utils::now;
use crate::utils::validate_locale;
use cuid2::cuid;
use ftml::data::{PageInfo, ScoreValue, UserInfo};
use ftml::layout::Layout;
use ftml::settings::{WikitextMode, WikitextSettings};
use pastey::paste;
use regex::Regex;
use sea_orm::DatabaseTransaction;
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set,
};
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::str::FromStr;

const MESSAGE_REVIEW_EXCERPT_CHARS: usize = 240;
// Live Wikidot send caps were not measured; these house fallback values mirror contact requests.
const MESSAGE_SEND_SENDER_RATE_LIMIT: i64 = 20;
const MESSAGE_SEND_RECIPIENT_RATE_LIMIT: i64 = 50;
const MESSAGE_SEND_RATE_WINDOW_SECONDS: i64 = 3600;

fn is_wikidot_sentinel_user_id(user_id: i64) -> bool {
    matches!(
        user_id,
        WIKIDOT_DELETED_USER_SENTINEL_ID | WIKIDOT_ANONYMOUS_USER_SENTINEL_ID
    )
}

fn byte_index_at_char(value: &str, char_index: usize) -> usize {
    value
        .char_indices()
        .nth(char_index)
        .map(|(index, _)| index)
        .unwrap_or(value.len())
}

fn excerpt_window(value: &str, match_start: usize, match_end: usize) -> String {
    let total_chars = value.chars().count();
    if total_chars <= MESSAGE_REVIEW_EXCERPT_CHARS {
        return value.to_owned();
    }

    let match_start_char = value[..match_start].chars().count();
    let match_end_char = value[..match_end].chars().count();
    let match_chars = match_end_char.saturating_sub(match_start_char);
    let context_chars = MESSAGE_REVIEW_EXCERPT_CHARS.saturating_sub(match_chars) / 2;
    let mut start_char = match_start_char.saturating_sub(context_chars);
    let mut end_char = start_char + MESSAGE_REVIEW_EXCERPT_CHARS;
    if end_char > total_chars {
        end_char = total_chars;
        start_char = end_char.saturating_sub(MESSAGE_REVIEW_EXCERPT_CHARS);
    }

    let byte_start = byte_index_at_char(value, start_char);
    let byte_end = byte_index_at_char(value, end_char);
    let mut excerpt = String::new();
    if start_char > 0 {
        excerpt.push('…');
    }
    excerpt.push_str(&value[byte_start..byte_end]);
    if end_char < total_chars {
        excerpt.push('…');
    }
    excerpt
}

fn message_review_excerpt(info: &FilterSummary, value: &str) -> String {
    let (source, matched_range) = match info.match_kind {
        FilterMatchKind::Regex => {
            let range = Regex::new(&info.regex)
                .ok()
                .and_then(|regex| regex.find(value))
                .map(|found| (found.start(), found.end()));
            (Cow::Borrowed(value), range)
        }
        FilterMatchKind::Substring => {
            let normalized = normalize_substring_text(value);
            let range = normalized
                .find(&info.regex)
                .map(|start| (start, start + info.regex.len()));
            (Cow::Owned(normalized), range)
        }
    };
    let (start, end) = matched_range.unwrap_or((0, 0));
    excerpt_window(&source, start, end)
}

fn narrow_message_review_flag(flag: FilterFlag) -> FilterFlag {
    if flag.field != "wikitext" {
        return flag;
    }

    FilterFlag {
        value: message_review_excerpt(&flag.info, &flag.value),
        ..flag
    }
}

#[derive(Debug)]
pub struct MessageService;

impl MessageService {
    pub async fn create_draft(
        ctx: &ServiceContext<'_>,
        CreateMessageDraft {
            user_id,
            recipients,
            carbon_copy,
            blind_carbon_copy,
            locale,
            subject,
            wikitext,
            reply_to,
            forwarded_from,
            compose_key,
        }: CreateMessageDraft,
    ) -> Result<MessageDraftModel> {
        info!("Creating message draft for user ID {user_id}");

        let wikitext_len = wikitext.len();
        let recipients_len = recipients.len();
        let is_reply = reply_to.is_some();
        let is_forward = forwarded_from.is_some();
        let make_error = || {
            Error::new(
                format!(
                    "failed to create message draft for user ID {} to {} recipients, wikitext {} bytes, reply {}, forward {}",
                    user_id, recipients_len, wikitext_len, is_reply, is_forward,
                ),
                ErrorType::MessageDraft,
            )
        };

        validate_locale(&locale).or_raise(make_error)?;
        let compose_key =
            Self::normalize_compose_key(compose_key).or_raise(make_error)?;

        if let Some(record_id) = &reply_to {
            Self::check_message_access(ctx, record_id, user_id, "reply")
                .await
                .or_raise(make_error)?;
        }

        if let Some(record_id) = &forwarded_from {
            Self::check_message_access(ctx, record_id, user_id, "forward")
                .await
                .or_raise(make_error)?;
        }

        if let Some(compose_key) = compose_key.as_deref() {
            if let Some(record) =
                Self::get_sent_record_by_compose_key(ctx, user_id, compose_key)
                    .await
                    .or_raise(make_error)?
            {
                bail!(Error::new(
                    "message draft was already sent",
                    ErrorType::MessageDraftAlreadySent {
                        record_id: record.external_id.clone(),
                    },
                ));
            }
            if let Some(draft) = Self::get_draft_by_compose_key(ctx, user_id, compose_key)
                .await
                .or_raise(make_error)?
            {
                return Ok(draft);
            }
        }

        let txn = ctx.transaction();
        let draft_model = Self::draft_process(
            ctx,
            DraftProcess {
                is_update: false,
                user_id,
                draft_id: cuid(),
                recipients,
                carbon_copy,
                blind_carbon_copy,
                locale,
                subject,
                wikitext,
                reply_to: Maybe::Set(reply_to),
                forwarded_from: Maybe::Set(forwarded_from),
                compose_key: Maybe::Set(compose_key.clone()),
            },
        )
        .await
        .or_raise(make_error)?;

        if compose_key.is_some() {
            use sea_orm::TransactionTrait;
            let save = txn.begin().await.or_raise(make_error)?;
            match draft_model.insert(&save).await {
                Ok(draft) => {
                    save.commit().await.or_raise(make_error)?;
                    Ok(draft)
                }
                Err(_) => {
                    drop(save);
                    if let Some(compose_key) = compose_key.as_deref() {
                        if let Some(record) = Self::get_sent_record_by_compose_key(
                            ctx,
                            user_id,
                            compose_key,
                        )
                        .await?
                        {
                            bail!(Error::new(
                                "message draft was already sent",
                                ErrorType::MessageDraftAlreadySent {
                                    record_id: record.external_id.clone(),
                                },
                            ));
                        }
                        if let Some(existing) =
                            Self::get_draft_by_compose_key(ctx, user_id, compose_key)
                                .await?
                        {
                            return Ok(existing);
                        }
                    }
                    Err(Error::new(
                        format!("failed to create message draft for user ID {user_id}"),
                        ErrorType::MessageDraft,
                    )
                    .into())
                }
            }
        } else {
            let draft = draft_model.insert(txn).await.or_raise(make_error)?;
            Ok(draft)
        }
    }

    pub async fn update_draft(
        ctx: &ServiceContext<'_>,
        UpdateMessageDraft {
            message_draft_id: draft_id,
            recipients,
            carbon_copy,
            blind_carbon_copy,
            locale,
            subject,
            wikitext,
        }: UpdateMessageDraft,
    ) -> Result<MessageDraftModel> {
        info!("Updating message draft {draft_id}");

        let draft_id_2 = draft_id.clone();
        let wikitext_len = wikitext.len();
        let recipients_len = recipients.len();
        let make_error = || {
            Error::new(
                format!(
                    "failed to update message draft for draft ID {} to {} recipients, wikitext {} bytes",
                    draft_id_2, recipients_len, wikitext_len,
                ),
                ErrorType::MessageDraft,
            )
        };

        validate_locale(&locale)?;

        let current_draft = Self::get_draft(ctx, &draft_id).await.or_raise(make_error)?;

        let txn = ctx.transaction();
        let draft = Self::draft_process(
            ctx,
            DraftProcess {
                is_update: true,
                user_id: current_draft.user_id,
                draft_id,
                recipients,
                carbon_copy,
                blind_carbon_copy,
                locale,
                subject,
                wikitext,
                reply_to: Maybe::Unset,
                forwarded_from: Maybe::Unset,
                compose_key: Maybe::Unset,
            },
        )
        .await
        .or_raise(make_error)?
        .update(txn)
        .await
        .or_raise(make_error)?;

        Ok(draft)
    }

    async fn draft_process(
        ctx: &ServiceContext<'_>,
        DraftProcess {
            is_update,
            user_id,
            draft_id,
            recipients,
            carbon_copy,
            blind_carbon_copy,
            locale,
            subject,
            wikitext,
            reply_to,
            forwarded_from,
            compose_key,
        }: DraftProcess,
    ) -> Result<message_draft::ActiveModel> {
        let make_error = || {
            Error::new(
                format!("failed to process message draft ID {}", draft_id),
                ErrorType::MessageDraft,
            )
        };

        let recipients = DraftRecipients {
            regular: recipients,
            carbon_copy,
            blind_carbon_copy,
        };

        for recipient_id in recipients.iter() {
            Self::get_addressable_recipient(ctx, recipient_id)
                .await
                .or_raise(make_error)?;
        }

        let recipients = serde_json::to_value(&recipients).or_raise(make_error)?;

        let config = ctx.config();
        let wikitext_hash = TextService::create(ctx, wikitext.clone())
            .await
            .or_raise(make_error)?;

        let RenderOutput {
            html_output: _,
            errors: _,
            compiled_hash,
            compiled_at,
            compiled_generator,
        } = Self::render(ctx, wikitext, &locale, config.message_layout)
            .await
            .or_raise(make_error)?;
        TextService::flush_deferred(ctx)
            .await
            .or_raise(make_error)?;

        Ok(message_draft::ActiveModel {
            updated_at: Set(if is_update { Some(now()) } else { None }),
            external_id: Set(draft_id),
            user_id: Set(user_id),
            recipients: Set(recipients),
            subject: Set(subject),
            wikitext_hash: Set(wikitext_hash.to_vec()),
            compiled_hash: Set(compiled_hash.to_vec()),
            compiled_at: Set(compiled_at),
            compiled_generator: Set(compiled_generator),
            reply_to: reply_to.into_active_value(),
            forwarded_from: forwarded_from.into_active_value(),
            compose_key: compose_key.into_active_value(),
            ..Default::default()
        })
    }

    async fn get_addressable_recipient(
        ctx: &ServiceContext<'_>,
        recipient_user_id: i64,
    ) -> Result<User> {
        if is_wikidot_sentinel_user_id(recipient_user_id) {
            error!(
                "Recipient user ID {recipient_user_id} is a reserved Wikidot sentinel identity"
            );
            bail!(Error::new(
                format!("recipient user ID {recipient_user_id} does not exist"),
                ErrorType::UserNotFound,
            ));
        }

        let user =
            UserService::get_optional(ctx, Reference::Id(recipient_user_id)).await?;
        match user {
            Some(User::Wikijump(user)) if user.deleted_at.is_none() => {
                Ok(User::Wikijump(user))
            }
            Some(User::Wikidot(user)) if !user.is_deleted => Ok(User::Wikidot(user)),
            _ => {
                error!(
                    "Recipient user ID {recipient_user_id} is missing, deleted, or unavailable"
                );
                bail!(Error::new(
                    format!("recipient user ID {recipient_user_id} does not exist"),
                    ErrorType::UserNotFound,
                ));
            }
        }
    }

    async fn check_user_block_for_direct_message(
        ctx: &ServiceContext<'_>,
        sender_user_id: i64,
        recipient_user_id: i64,
    ) -> Result<()> {
        if sender_user_id == recipient_user_id {
            return Ok(());
        }

        let block_exists = RelationService::user_block_exists(
            ctx,
            GetUserBlock {
                blocked_user: sender_user_id,
                blocking_user: recipient_user_id,
            },
        )
        .await?
            || RelationService::user_block_exists(
                ctx,
                GetUserBlock {
                    blocked_user: recipient_user_id,
                    blocking_user: sender_user_id,
                },
            )
            .await?;
        if !block_exists {
            return Ok(());
        }

        if Self::sender_can_override_direct_message_block(
            ctx,
            sender_user_id,
            recipient_user_id,
        )
        .await?
        {
            return Ok(());
        }

        error!(
            "User ID {sender_user_id} cannot send a direct message to user ID {recipient_user_id} because there is a block"
        );
        bail!(Error::new(
            format!(
                "cannot send a direct message to because there is a block between user ID {} ↔ user ID {}",
                sender_user_id, recipient_user_id,
            ),
            ErrorType::UserBlockedUser,
        ));
    }

    async fn sender_can_override_direct_message_block(
        ctx: &ServiceContext<'_>,
        sender_user_id: i64,
        recipient_user_id: i64,
    ) -> Result<bool> {
        if sender_user_id == ADMIN_USER_ID {
            return Ok(true);
        }

        let sender_memberships = RelationService::get_site_member_entries(
            ctx,
            RelationObject::User(sender_user_id),
            RelationDirection::From,
        )
        .await?;
        if sender_memberships.is_empty() {
            return Ok(false);
        }

        let recipient_site_ids = RelationService::get_site_member_entries(
            ctx,
            RelationObject::User(recipient_user_id),
            RelationDirection::From,
        )
        .await?
        .into_iter()
        .map(|relation| relation.dest_id)
        .collect::<BTreeSet<_>>();

        for membership in sender_memberships {
            let site_id = membership.dest_id;
            if !recipient_site_ids.contains(&site_id) {
                continue;
            }

            let roles = RoleService::get_all_roles_for_user_and_site(
                ctx,
                GetUserRolesInput {
                    site_id,
                    user_id: Some(sender_user_id),
                    page_reference: None,
                },
            )
            .await?;
            if roles.iter().any(|role| {
                !role.is_virtual
                    && matches!(
                        normalize_role_name_for_reservation(&role.name).as_str(),
                        "admin" | "moderator",
                    )
            }) {
                return Ok(true);
            }
        }

        Ok(false)
    }

    async fn check_send_rate_limit(
        ctx: &ServiceContext<'_>,
        draft_id: &str,
        sender_user_id: i64,
        recipient_user_ids: impl Iterator<Item = i64>,
    ) -> Result<()> {
        let recipient_user_ids = recipient_user_ids.collect::<BTreeSet<_>>();
        let sender_bucket =
            AuthenticationAttemptService::message_send_user_bucket(sender_user_id);
        for _ in 0..recipient_user_ids.len() {
            let sender_allowed = AuthenticationAttemptService::reserve(
                ctx,
                &sender_bucket,
                MESSAGE_SEND_SENDER_RATE_LIMIT,
                MESSAGE_SEND_RATE_WINDOW_SECONDS,
            )
            .await?;
            if !sender_allowed {
                bail!(Error::new(
                    format!(
                        "cannot send message from draft ID {draft_id}, sender user ID {sender_user_id} has reached the direct message send rate limit"
                    ),
                    ErrorType::RateLimited,
                ));
            }
        }

        for recipient_user_id in recipient_user_ids {
            let recipient_allowed = AuthenticationAttemptService::reserve(
                ctx,
                &AuthenticationAttemptService::message_send_target_bucket(
                    recipient_user_id,
                ),
                MESSAGE_SEND_RECIPIENT_RATE_LIMIT,
                MESSAGE_SEND_RATE_WINDOW_SECONDS,
            )
            .await?;
            if !recipient_allowed {
                bail!(Error::new(
                    format!(
                        "cannot send message from draft ID {draft_id}, recipient user ID {recipient_user_id} has reached the direct message send rate limit"
                    ),
                    ErrorType::RateLimited,
                ));
            }
        }

        Ok(())
    }

    pub async fn delete_draft(ctx: &ServiceContext<'_>, draft_id: String) -> Result<()> {
        let make_error = || {
            Error::new(
                format!("failed to delete message draft ID {}", draft_id),
                ErrorType::MessageDraft,
            )
        };

        let txn = ctx.transaction();

        MessageDraft::delete_by_id(draft_id.clone())
            .exec(txn)
            .await
            .or_raise(make_error)?;

        Ok(())
    }

    pub async fn send(
        ctx: &ServiceContext<'_>,
        input: &SendMessageDraft,
    ) -> Result<SendMessageOutput> {
        let draft_id = input.message_draft_id.as_str();
        info!("Sending draft ID {draft_id} as message");

        let make_error = || {
            Error::new(
                format!("failed to send message draft ID {}", draft_id),
                ErrorType::MessageDraft,
            )
        };

        let config = ctx.config();
        let draft = Self::get_draft(ctx, draft_id).await.or_raise(make_error)?;
        if let Some(compose_key) = draft.compose_key.as_deref()
            && let Some(record) =
                Self::get_sent_record_by_compose_key(ctx, draft.user_id, compose_key)
                    .await
                    .or_raise(make_error)?
        {
            return Ok(SendMessageOutput {
                message: record,
                content_flags: Vec::new(),
            });
        }
        let wikitext = TextService::get(ctx, &draft.wikitext_hash)
            .await
            .or_raise(make_error)?;

        let mut recipients: DraftRecipients =
            serde_json::from_value(draft.recipients).or_raise(make_error)?;

        if draft.subject.is_empty() {
            error!("Subject line cannot be empty");
            bail!(Error::new(
                format!(
                    "cannot send message from draft ID {}, subject line is empty",
                    draft_id,
                ),
                ErrorType::MessageSubjectEmpty
            ));
        }

        if draft.subject.len() > config.maximum_message_subject_bytes {
            error!(
                "Subject line is too long (is {}, max {})",
                draft.subject.len(),
                config.maximum_message_subject_bytes,
            );
            bail!(Error::new(
                format!(
                    "cannot send message from draft ID {}, subject line is too long ({} > {} bytes)",
                    draft_id,
                    draft.subject.len(),
                    config.maximum_message_subject_bytes,
                ),
                ErrorType::MessageSubjectTooLong,
            ));
        }

        if wikitext.is_empty() {
            error!("Wikitext body cannot be empty");
            bail!(Error::new(
                format!(
                    "cannot send message from draft ID {}, message body is empty",
                    draft_id,
                ),
                ErrorType::MessageBodyEmpty
            ));
        }

        if wikitext.len() > config.maximum_message_body_bytes {
            error!(
                "Wikitext body is too long (is {}, max {})",
                wikitext.len(),
                config.maximum_message_body_bytes,
            );
            bail!(Error::new(
                format!(
                    "cannot send message from draft ID {}, message body is too long ({} > {} bytes)",
                    draft_id,
                    wikitext.len(),
                    config.maximum_message_body_bytes,
                ),
                ErrorType::MessageBodyTooLong,
            ));
        }

        if recipients.is_empty() {
            error!("Must have at least one message recipient");
            bail!(Error::new(
                format!(
                    "cannot send message from draft ID {}, must have at least one recipient",
                    draft_id,
                ),
                ErrorType::MessageNoRecipients,
            ));
        }

        if recipients.len() > config.maximum_message_recipients {
            error!(
                "Too many message recipients (is {}, max {})",
                recipients.len(),
                config.maximum_message_recipients,
            );
            bail!(Error::new(
                format!(
                    "cannot send message from draft ID {}, recipient list is too long ({} > {})",
                    draft_id,
                    recipients.len(),
                    config.maximum_message_recipients,
                ),
                ErrorType::MessageTooManyRecipients,
            ));
        }

        let mut recipients_to_add = Vec::new();
        for recipient_user_id in recipients.iter() {
            let user = Self::get_addressable_recipient(ctx, recipient_user_id)
                .await
                .or_raise(make_error)?;

            Self::check_user_block_for_direct_message(
                ctx,
                draft.user_id,
                recipient_user_id,
            )
            .await
            .or_raise(make_error)?;

            if let User::Wikijump(user) = user
                && user.user_type == UserType::Site
            {
                let _site_id =
                    RelationService::get_site_id_for_site_user(ctx, user.user_id)
                        .await
                        .or_raise(make_error)?;

                let _ = &recipients_to_add;
            }
        }

        Self::check_send_rate_limit(ctx, draft_id, draft.user_id, recipients.iter())
            .await
            .or_raise(make_error)?;

        recipients.carbon_copy.append(&mut recipients_to_add);

        let txn = ctx.transaction();

        let record_id = draft.external_id.clone();
        let wikitext = TextService::get(ctx, &draft.wikitext_hash)
            .await
            .or_raise(make_error)?;
        let matcher =
            FilterService::get_matcher(ctx, FilterClass::Platform, FilterType::Message)
                .await
                .or_raise(make_error)?;
        let (result1, result2) = join!(
            matcher.verify_or_override(
                ctx,
                "subject",
                &draft.subject,
                crate::services::audit::ObjectScope::Other,
                None,
                input.ip_address,
                input.bypass_filter,
            ),
            matcher.verify_or_override(
                ctx,
                "wikitext",
                &wikitext,
                crate::services::audit::ObjectScope::Other,
                None,
                input.ip_address,
                input.bypass_filter,
            ),
        );
        let (subject_flags, wikitext_flags) =
            raise_multiple!(result1, result2; make_error);
        let filter_flags = [subject_flags, wikitext_flags]
            .concat()
            .into_iter()
            .map(narrow_message_review_flag)
            .collect();
        let sender_id = draft.user_id;
        let sender_user = UserService::get_real(ctx, Reference::Id(sender_id))
            .await
            .or_raise(make_error)?;
        let sender_site_id = if sender_user.user_type == UserType::Site {
            Some(
                RelationService::get_site_id_for_site_user(ctx, sender_id)
                    .await
                    .or_raise(make_error)?,
            )
        } else {
            None
        };
        let site_blocked_recipients = match sender_site_id {
            Some(site_id) => RelationService::site_blocked_recipient_ids(
                ctx,
                site_id,
                recipients.iter(),
            )
            .await
            .or_raise(make_error)?,
            None => Default::default(),
        };

        let model = message_record::ActiveModel {
            external_id: Set(draft.external_id.clone()),
            drafted_at: Set(draft.created_at),
            sender_id: Set(sender_id),
            subject: Set(draft.subject.clone()),
            wikitext_hash: Set(draft.wikitext_hash.clone()),
            compiled_hash: Set(draft.compiled_hash.clone()),
            compiled_at: Set(draft.compiled_at),
            compiled_generator: Set(draft.compiled_generator.clone()),
            reply_to: Set(draft.reply_to.clone()),
            forwarded_from: Set(draft.forwarded_from.clone()),
            compose_key: Set(draft.compose_key.clone()),
            sender_site_id: Set(sender_site_id),
            delivered_by_user_id: Set(None),
            is_official_staff_notice: Set(false),
            ..Default::default()
        };
        let record_model = if draft.compose_key.is_some() {
            use sea_orm::TransactionTrait;
            let save = txn.begin().await.or_raise(make_error)?;
            match model.insert(&save).await {
                Ok(record) => {
                    save.commit().await.or_raise(make_error)?;
                    record
                }
                Err(_) => {
                    drop(save);
                    if let Some(compose_key) = draft.compose_key.as_deref()
                        && let Some(record) = Self::get_sent_record_by_compose_key(
                            ctx,
                            sender_id,
                            compose_key,
                        )
                        .await?
                    {
                        return Ok(SendMessageOutput {
                            message: record,
                            content_flags: Vec::new(),
                        });
                    }
                    bail!(Error::new(
                        format!("failed to send message draft ID {draft_id}"),
                        ErrorType::MessageDraft,
                    ));
                }
            }
        } else {
            model.insert(txn).await.or_raise(make_error)?
        };

        Self::delete_draft(ctx, record_id.clone())
            .await
            .or_raise(make_error)?;

        let (result1, result2, result3) = join!(
            Self::add_recipients(
                txn,
                &record_id,
                &recipients.regular,
                MessageRecipientType::Regular,
            ),
            Self::add_recipients(
                txn,
                &record_id,
                &recipients.carbon_copy,
                MessageRecipientType::Cc,
            ),
            Self::add_recipients(
                txn,
                &record_id,
                &recipients.blind_carbon_copy,
                MessageRecipientType::Bcc,
            ),
        );
        raise_multiple!(result1, result2, result3; make_error);

        let mut has_self = false;
        let mut added_user_ids = Vec::new();
        for user_id in recipients.iter() {
            if added_user_ids.contains(&user_id) {
                continue;
            }

            if sender_id == user_id {
                has_self = true;
                continue;
            }

            if site_blocked_recipients.contains(&user_id) {
                continue;
            }

            let model = message::ActiveModel {
                record_id: Set(record_id.clone()),
                user_id: Set(user_id),
                flag_inbox: Set(true),
                flag_outbox: Set(false),
                flag_self: Set(false),
                ..Default::default()
            };
            model.insert(txn).await.or_raise(make_error)?;
            added_user_ids.push(user_id);
        }

        let model = message::ActiveModel {
            record_id: Set(record_id.clone()),
            user_id: Set(sender_id),
            flag_inbox: Set(has_self),
            flag_outbox: Set(true),
            flag_self: Set(has_self),
            ..Default::default()
        };
        model.insert(txn).await.or_raise(make_error)?;

        let content_flags = ModerationReviewService::commit_filter_flags(
            ctx,
            filter_flags,
            None,
            "message",
            &record_id,
            input.ip_address,
        )
        .await
        .or_raise(make_error)?;

        Self::forward_messages_to_email(
            ctx,
            &sender_user.name,
            &record_model,
            &wikitext,
            &recipients,
            &added_user_ids,
        )
        .await;

        Ok(SendMessageOutput {
            message: record_model,
            content_flags,
        })
    }

    async fn forward_messages_to_email(
        ctx: &ServiceContext<'_>,
        sender_name: &str,
        record: &MessageRecordModel,
        wikitext: &str,
        recipients: &DraftRecipients,
        delivered_user_ids: &[i64],
    ) {
        let compiled_html = TextService::get(ctx, &record.compiled_hash).await.ok();
        let email_subject = format!(
            "[Wikijump] Direct message from {}: {}",
            sender_name, record.subject
        );
        let email_text = format!(
            "You received a direct message from {sender_name}.\n\nSubject: {}\n\n{wikitext}",
            record.subject
        );

        for &recipient_user_id in delivered_user_ids {
            let recipient_type = if recipients.regular.contains(&recipient_user_id) {
                MessageRecipientType::Regular
            } else if recipients.carbon_copy.contains(&recipient_user_id) {
                MessageRecipientType::Cc
            } else {
                MessageRecipientType::Bcc
            };

            let Ok(Some(User::Wikijump(recipient))) =
                UserService::get_optional(ctx, Reference::Id(recipient_user_id)).await
            else {
                continue;
            };
            if recipient.deleted_at.is_some() || recipient.email.trim().is_empty() {
                continue;
            }
            let forwarding =
                MessageEmailForwarding::from_str(&recipient.message_email_forwarding)
                    .unwrap_or_default();
            if !forwarding.should_forward_message(recipient_type) {
                continue;
            }

            if let Err(err) = EmailService::send(
                ctx,
                SendEmail {
                    sender: EmailSender::Notification,
                    recipient: &recipient.email,
                    subject: &email_subject,
                    text_body: &email_text,
                    html_body: compiled_html.as_deref(),
                },
            )
            .await
            {
                warn!(
                    "Failed to forward direct message {} to email for user ID {}: {:?}",
                    record.external_id, recipient_user_id, err
                );
            }
        }
    }

    pub async fn get_message_optional(
        ctx: &ServiceContext<'_>,
        record_id: &str,
        user_id: i64,
    ) -> Result<Option<MessageModel>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get message ID {} from user ID {}",
                    record_id, user_id,
                ),
                ErrorType::Message,
            )
        };

        let txn = ctx.transaction();
        let message = Message::find()
            .filter(
                Condition::all()
                    .add(message::Column::RecordId.eq(record_id))
                    .add(message::Column::UserId.eq(user_id)),
            )
            .one(txn)
            .await
            .or_raise(make_error)?;

        Ok(message)
    }

    pub async fn get_message(
        ctx: &ServiceContext<'_>,
        record_id: &str,
        user_id: i64,
    ) -> Result<MessageModel> {
        find_or_error!(
            Self::get_message_optional(ctx, record_id, user_id),
            "message",
            Message,
        )
    }

    pub async fn get_record_optional(
        ctx: &ServiceContext<'_>,
        record_id: &str,
    ) -> Result<Option<MessageRecordModel>> {
        let make_error = || {
            Error::new(
                format!("failed to get message record ID {}", record_id),
                ErrorType::MessageRecord,
            )
        };

        let txn = ctx.transaction();
        let record = MessageRecord::find()
            .filter(message_record::Column::ExternalId.eq(record_id))
            .one(txn)
            .await
            .or_raise(make_error)?;

        Ok(record)
    }

    fn normalize_compose_key(compose_key: Option<String>) -> Result<Option<String>> {
        let Some(compose_key) = compose_key else {
            return Ok(None);
        };
        let is_valid = (8..=128).contains(&compose_key.len())
            && compose_key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
        if !is_valid {
            bail!(Error::new(
                "message compose key is invalid",
                ErrorType::BadRequest,
            ));
        }
        Ok(Some(compose_key))
    }

    pub async fn get_draft_by_compose_key(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        compose_key: &str,
    ) -> Result<Option<MessageDraftModel>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get message draft for user ID {} and compose key",
                    user_id
                ),
                ErrorType::MessageDraft,
            )
        };

        let txn = ctx.transaction();
        let draft = MessageDraft::find()
            .filter(
                Condition::all()
                    .add(message_draft::Column::UserId.eq(user_id))
                    .add(message_draft::Column::ComposeKey.eq(compose_key)),
            )
            .one(txn)
            .await
            .or_raise(make_error)?;

        Ok(draft)
    }

    pub async fn get_sent_record_by_compose_key(
        ctx: &ServiceContext<'_>,
        sender_id: i64,
        compose_key: &str,
    ) -> Result<Option<MessageRecordModel>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to get sent message record for user ID {} and compose key",
                    sender_id
                ),
                ErrorType::MessageRecord,
            )
        };

        let txn = ctx.transaction();
        let record = MessageRecord::find()
            .filter(
                Condition::all()
                    .add(message_record::Column::SenderId.eq(sender_id))
                    .add(message_record::Column::ComposeKey.eq(compose_key)),
            )
            .one(txn)
            .await
            .or_raise(make_error)?;

        Ok(record)
    }

    pub async fn get_draft_optional(
        ctx: &ServiceContext<'_>,
        draft_id: &str,
    ) -> Result<Option<MessageDraftModel>> {
        let make_error = || {
            Error::new(
                format!("failed to get message draft ID {}", draft_id),
                ErrorType::MessageDraft,
            )
        };

        let txn = ctx.transaction();
        let draft = MessageDraft::find()
            .filter(message_draft::Column::ExternalId.eq(draft_id))
            .one(txn)
            .await
            .or_raise(make_error)?;

        Ok(draft)
    }

    pub async fn get_draft(
        ctx: &ServiceContext<'_>,
        draft_id: &str,
    ) -> Result<MessageDraftModel> {
        find_or_error!(
            Self::get_draft_optional(ctx, draft_id),
            "message draft",
            MessageDraft,
        )
    }

    async fn add_recipients(
        txn: &DatabaseTransaction,
        record_id: &str,
        user_ids: &[i64],
        recipient_type: MessageRecipientType,
    ) -> Result<()> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to add recipients to database for message record ID {}: user IDs {:?}",
                    record_id, user_ids,
                ),
                ErrorType::MessageRecord,
            )
        };

        let mut added_user_ids = Vec::new();
        for user_id in user_ids.iter().copied() {
            if added_user_ids.contains(&user_id) {
                debug!("Skipping message recipient (already added)");
                continue;
            }

            debug!("Adding message recipient {recipient_type:?} with ID {user_id}");

            let model = message_recipient::ActiveModel {
                record_id: Set(str!(record_id)),
                recipient_type: Set(recipient_type),
                recipient_id: Set(user_id),
            };
            model.insert(txn).await.or_raise(make_error)?;
            added_user_ids.push(user_id);
        }

        Ok(())
    }

    fn message_not_found(purpose: &'static str, record_id: &str) -> Error {
        Error::new(
            format!("the {purpose} message record with ID {record_id} does not exist"),
            ErrorType::MessageNotFound,
        )
    }

    pub fn message_deleted(record_id: &str) -> Error {
        Error::new(
            format!("private message record {record_id} has been deleted"),
            ErrorType::MessageDeleted,
        )
    }

    pub fn age_days_between(
        earlier: time::OffsetDateTime,
        later: time::OffsetDateTime,
    ) -> i64 {
        (later - earlier).whole_days().max(0)
    }

    async fn check_message_access(
        ctx: &ServiceContext<'_>,
        record_id: &str,
        user_id: i64,
        purpose: &'static str,
    ) -> Result<()> {
        let record = match Self::get_record_optional(ctx, record_id)
            .await
            .or_raise(|| Self::message_not_found(purpose, record_id))?
        {
            Some(record) => record,
            None => {
                error!("The {purpose} message record does not exist: {record_id}");
                bail!(Self::message_not_found(purpose, record_id));
            }
        };

        if record.sender_id != user_id
            && !Self::any_recipient_exists(ctx, record_id, user_id)
                .await
                .or_raise(|| Self::message_not_found(purpose, record_id))?
        {
            error!("User ID {user_id} is not a sender or recipient of the {purpose}");
            bail!(Self::message_not_found(purpose, record_id));
        }

        Ok(())
    }

    async fn any_recipient_exists(
        ctx: &ServiceContext<'_>,
        record_id: &str,
        user_id: i64,
    ) -> Result<bool> {
        info!("Checking if user ID {user_id} is a recipient of record ID {record_id}");

        let make_error = || {
            Error::new(
                format!(
                    "failed checking if user ID {} is a recipient of record ID {}",
                    user_id, record_id,
                ),
                ErrorType::MessageRecord,
            )
        };

        let txn = ctx.transaction();
        let model = MessageRecipient::find()
            .filter(
                Condition::all()
                    .add(message_recipient::Column::RecordId.eq(record_id))
                    .add(message_recipient::Column::RecipientId.eq(user_id)),
            )
            .one(txn)
            .await
            .or_raise(make_error)?;

        Ok(model.is_some())
    }

    pub async fn list_inbox(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        input: ListUserMessages,
    ) -> Result<MessageListView> {
        Self::list_messages(ctx, user_id, input, MessageListKind::Inbox).await
    }

    pub async fn list_sent(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        input: ListUserMessages,
    ) -> Result<MessageListView> {
        Self::list_messages(ctx, user_id, input, MessageListKind::Sent).await
    }

    async fn list_messages(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        input: ListUserMessages,
        kind: MessageListKind,
    ) -> Result<MessageListView> {
        let make_error = || {
            Error::new(
                format!("failed to list messages for user ID {user_id}"),
                ErrorType::Message,
            )
        };
        let limit = input.limit.unwrap_or(50).clamp(1, 200);
        let offset = input.offset.unwrap_or(0);
        let txn = ctx.transaction();
        let filter = || {
            let mut condition = Condition::all()
                .add(message::Column::UserId.eq(user_id))
                .add(message::Column::FlagTrash.eq(false));
            match kind {
                MessageListKind::Inbox => {
                    condition = condition.add(message::Column::FlagInbox.eq(true));
                }
                MessageListKind::Sent => {
                    condition = condition.add(message::Column::FlagOutbox.eq(true));
                }
            }
            condition
        };
        let total = Message::find()
            .filter(filter())
            .count(txn)
            .await
            .or_raise(make_error)?;
        let rows = Message::find()
            .filter(filter())
            .order_by_desc(message::Column::InternalId)
            .offset(offset)
            .limit(limit)
            .all(txn)
            .await
            .or_raise(make_error)?;

        let record_ids = rows
            .iter()
            .map(|row| row.record_id.clone())
            .collect::<Vec<_>>();
        let records = if record_ids.is_empty() {
            Vec::new()
        } else {
            MessageRecord::find()
                .filter(message_record::Column::ExternalId.is_in(record_ids))
                .all(txn)
                .await
                .or_raise(make_error)?
        };
        let mut records = records
            .into_iter()
            .map(|record| (record.external_id.clone(), record))
            .collect::<std::collections::BTreeMap<_, _>>();

        let mut messages = Vec::with_capacity(rows.len());
        for row in rows {
            let Some(record) = records.remove(&row.record_id) else {
                return Err(make_error().into());
            };
            messages.push((row, record));
        }
        let messages = Self::message_summaries(ctx, user_id, messages)
            .await
            .or_raise(make_error)?;

        Ok(MessageListView {
            messages,
            total,
            offset,
            limit,
        })
    }

    async fn write_inbox_read_state(
        ctx: &ServiceContext<'_>,
        row: &MessageModel,
        read: bool,
    ) -> Result<()> {
        let result = Message::update_many()
            .col_expr(message::Column::FlagRead, Expr::value(read))
            .filter(message::Column::InternalId.eq(row.internal_id))
            .filter(message::Column::UserId.eq(row.user_id))
            .filter(message::Column::FlagInbox.eq(true))
            .exec(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "failed to update read state for message record ID {}",
                        row.record_id,
                    ),
                    ErrorType::Message,
                )
            })?;

        if result.rows_affected != 1 {
            bail!(Self::message_not_found("requested", &row.record_id));
        }

        Ok(())
    }

    pub async fn set_message_read_state(
        ctx: &ServiceContext<'_>,
        record_id: &str,
        user_id: i64,
        read: bool,
    ) -> Result<()> {
        let row = Self::get_message_optional(ctx, record_id, user_id)
            .await
            .or_raise(|| Self::message_not_found("requested", record_id))?
            .ok_or_else(|| Self::message_not_found("requested", record_id))?;

        if !row.flag_inbox {
            error!("User ID {user_id} cannot change read state for a non-inbox message");
            bail!(Self::message_not_found("requested", record_id));
        }

        Self::write_inbox_read_state(ctx, &row, read).await
    }

    pub async fn get_message_view(
        ctx: &ServiceContext<'_>,
        record_id: &str,
        user_id: i64,
    ) -> Result<MessageView> {
        let maybe_row = Self::get_message_optional(ctx, record_id, user_id)
            .await
            .or_raise(|| Self::message_not_found("requested", record_id))?;
        let Some(mut row) = maybe_row else {
            if let Some(record) = Self::get_record_optional(ctx, record_id)
                .await
                .or_raise(|| Self::message_not_found("requested", record_id))?
            {
                let is_participant = record.sender_id == user_id
                    || Self::any_recipient_exists(ctx, record_id, user_id)
                        .await
                        .or_raise(|| Self::message_not_found("requested", record_id))?;
                if is_participant {
                    bail!(Self::message_deleted(record_id));
                }
            }
            bail!(Self::message_not_found("requested", record_id));
        };
        if row.flag_trash {
            bail!(Self::message_deleted(record_id));
        }
        let record = Self::get_record_optional(ctx, record_id)
            .await
            .or_raise(|| Self::message_not_found("requested", record_id))?
            .ok_or_else(|| Self::message_not_found("requested", record_id))?;
        if record.retracted_at.is_some() {
            bail!(Self::message_deleted(record_id));
        }
        if row.flag_inbox && !row.flag_read {
            Self::write_inbox_read_state(ctx, &row, true).await?;
            row.flag_read = true;
        }
        let first_contact_context = if row.flag_inbox && record.sender_id != user_id {
            Self::build_first_contact_context(ctx, user_id, record.sender_id, record_id)
                .await?
        } else {
            None
        };
        let raw_body_html = TextService::get(ctx, &record.compiled_hash)
            .await
            .or_raise(|| Self::message_not_found("requested", record_id))?;
        let summary = Self::message_summaries(ctx, user_id, vec![(row, record)])
            .await
            .or_raise(|| Self::message_not_found("requested", record_id))?
            .remove(0);
        let body_html = MediaProxyService::rewrite_message_html(ctx, &raw_body_html);

        Ok(MessageView {
            summary,
            body_html,
            first_contact_context,
        })
    }

    async fn build_first_contact_context(
        ctx: &ServiceContext<'_>,
        recipient_user_id: i64,
        sender_user_id: i64,
        current_record_id: &str,
    ) -> Result<Option<FirstContactContext>> {
        let make_error = || {
            Error::new(
                format!(
                    "failed to build first-contact context for sender ID {sender_user_id} and recipient ID {recipient_user_id}"
                ),
                ErrorType::Message,
            )
        };
        let txn = ctx.transaction();

        let prior_from_sender = Message::find()
            .inner_join(MessageRecord)
            .filter(
                Condition::all()
                    .add(message::Column::UserId.eq(recipient_user_id))
                    .add(message::Column::RecordId.ne(current_record_id))
                    .add(message_record::Column::SenderId.eq(sender_user_id)),
            )
            .count(txn)
            .await
            .or_raise(make_error)?;
        if prior_from_sender > 0 {
            return Ok(None);
        }

        let prior_to_sender = Message::find()
            .inner_join(MessageRecord)
            .filter(
                Condition::all()
                    .add(message::Column::UserId.eq(sender_user_id))
                    .add(message::Column::RecordId.ne(current_record_id))
                    .add(message_record::Column::SenderId.eq(recipient_user_id)),
            )
            .count(txn)
            .await
            .or_raise(make_error)?;
        if prior_to_sender > 0 {
            return Ok(None);
        }

        let current_time = now();
        let account_created_at =
            match UserService::get_optional(ctx, Reference::Id(sender_user_id))
                .await
                .or_raise(make_error)?
            {
                Some(User::Wikijump(user)) => Some(user.created_at),
                Some(User::Wikidot(user)) => Some(user.created_at),
                None => None,
            };
        let account_age_days = account_created_at
            .map(|created| Self::age_days_between(created, current_time));

        let one_hour_ago = current_time - time::Duration::hours(1);
        let messages_sent_last_hour = MessageRecord::find()
            .filter(
                Condition::all()
                    .add(message_record::Column::SenderId.eq(sender_user_id))
                    .add(message_record::Column::CreatedAt.gte(one_hour_ago)),
            )
            .count(txn)
            .await
            .or_raise(make_error)?;

        let active_member_condition = |uid: i64| {
            Condition::all()
                .add(relation::Column::RelationType.eq(RelationType::SiteMember))
                .add(relation::Column::DestType.eq(RelationObjectType::Site))
                .add(relation::Column::FromType.eq(RelationObjectType::User))
                .add(relation::Column::FromId.eq(uid))
                .add(relation::Column::DeletedAt.is_null())
                .add(relation::Column::OverwrittenAt.is_null())
        };
        let recipient_site_ids: BTreeSet<i64> = Relation::find()
            .select_only()
            .column(relation::Column::DestId)
            .filter(active_member_condition(recipient_user_id))
            .into_tuple()
            .all(txn)
            .await
            .or_raise(make_error)?
            .into_iter()
            .collect();

        let mut mutual_sites = Vec::new();
        if !recipient_site_ids.is_empty() {
            let sender_memberships = Relation::find()
                .filter(
                    active_member_condition(sender_user_id)
                        .add(relation::Column::DestId.is_in(recipient_site_ids)),
                )
                .all(txn)
                .await
                .or_raise(make_error)?;
            if !sender_memberships.is_empty() {
                let mutual_site_ids: Vec<i64> =
                    sender_memberships.iter().map(|rel| rel.dest_id).collect();
                let sites: std::collections::BTreeMap<i64, site::Model> = Site::find()
                    .filter(
                        Condition::all()
                            .add(site::Column::SiteId.is_in(mutual_site_ids))
                            .add(site::Column::DeletedAt.is_null()),
                    )
                    .all(txn)
                    .await
                    .or_raise(make_error)?
                    .into_iter()
                    .map(|site| (site.site_id, site))
                    .collect();
                for membership in sender_memberships {
                    if let Some(site) = sites.get(&membership.dest_id) {
                        mutual_sites.push(MutualSiteContext {
                            site_id: site.site_id,
                            site_slug: site.slug.clone(),
                            site_name: site.name.clone(),
                            sender_joined_at: membership.created_at,
                            sender_membership_age_days: Self::age_days_between(
                                membership.created_at,
                                current_time,
                            ),
                        });
                    }
                }
                mutual_sites.sort_by(|a, b| a.site_slug.cmp(&b.site_slug));
            }
        }

        Ok(Some(FirstContactContext {
            account_created_at,
            account_age_days,
            mutual_sites,
            messages_sent_last_hour,
        }))
    }

    pub async fn get_notification_summary(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        input: GetMessageNotifications,
    ) -> Result<MessageNotificationSummary> {
        let make_error = || {
            Error::new(
                format!("failed to load message notifications for user ID {user_id}"),
                ErrorType::Message,
            )
        };
        let limit = input.limit.unwrap_or(10).clamp(1, 50);
        let txn = ctx.transaction();
        let unread_filter = || {
            Condition::all()
                .add(message::Column::UserId.eq(user_id))
                .add(message::Column::FlagInbox.eq(true))
                .add(message::Column::FlagTrash.eq(false))
                .add(message::Column::FlagRead.eq(false))
        };
        let unread_count = Message::find()
            .filter(unread_filter())
            .count(txn)
            .await
            .or_raise(make_error)?;
        if unread_count == 0 {
            return Ok(MessageNotificationSummary {
                unread_count: 0,
                recent_unread: Vec::new(),
            });
        }

        let rows = Message::find()
            .filter(unread_filter())
            .order_by_desc(message::Column::InternalId)
            .limit(limit)
            .all(txn)
            .await
            .or_raise(make_error)?;
        let record_ids = rows
            .iter()
            .map(|row| row.record_id.clone())
            .collect::<Vec<_>>();
        let records = MessageRecord::find()
            .filter(message_record::Column::ExternalId.is_in(record_ids))
            .all(txn)
            .await
            .or_raise(make_error)?;
        let mut records = records
            .into_iter()
            .map(|record| (record.external_id.clone(), record))
            .collect::<std::collections::BTreeMap<_, _>>();
        let sender_ids = records
            .values()
            .map(|record| record.sender_id)
            .collect::<BTreeSet<_>>();
        let identities =
            UserService::get_public_identities_or_tombstones(ctx, &sender_ids)
                .await
                .or_raise(make_error)?;

        let mut recent_unread = Vec::with_capacity(rows.len());
        for row in rows {
            let Some(record) = records.remove(&row.record_id) else {
                continue;
            };
            let identity = identities.get(&record.sender_id).and_then(|v| v.as_ref());
            recent_unread.push(MessageNotificationItem {
                record_id: row.record_id,
                sender: MessageUserView {
                    user_id: record.sender_id,
                    user_name: identity.map(|id| id.user_name.to_string()),
                    user_slug: identity.map(|id| id.user_slug.to_string()),
                },
                subject: record.subject,
                created_at: record.created_at,
            });
        }

        Ok(MessageNotificationSummary {
            unread_count,
            recent_unread,
        })
    }

    async fn message_summaries(
        ctx: &ServiceContext<'_>,
        viewer_user_id: i64,
        messages: Vec<(MessageModel, MessageRecordModel)>,
    ) -> Result<Vec<MessageSummaryView>> {
        let mut recipients = Self::recipients_by_record(
            ctx,
            messages
                .iter()
                .map(|(row, _)| row.record_id.clone())
                .collect(),
        )
        .await?;
        let messages = messages
            .into_iter()
            .map(|(row, record)| {
                let mut recipients =
                    recipients.remove(&row.record_id).unwrap_or_default();
                recipients.retain(|&(user_id, recipient_type)| {
                    recipient_type != MessageRecipientType::Bcc
                        || record.sender_id == viewer_user_id
                        || user_id == viewer_user_id
                });
                (row, record, recipients)
            })
            .collect::<Vec<_>>();

        let user_ids = messages
            .iter()
            .flat_map(|(_, record, recipients)| {
                recipients
                    .iter()
                    .map(|&(user_id, _)| user_id)
                    .chain([record.sender_id])
            })
            .collect::<BTreeSet<_>>();
        let identities =
            UserService::get_public_identities_or_tombstones(ctx, &user_ids).await?;
        Ok(messages
            .into_iter()
            .map(|(row, record, recipients)| {
                let (user_name, user_slug) =
                    Self::identity_names(&identities, record.sender_id);
                MessageSummaryView {
                    record_id: row.record_id,
                    sender: MessageUserView {
                        user_id: record.sender_id,
                        user_name,
                        user_slug,
                    },
                    recipients: Self::recipient_views(recipients, &identities),
                    subject: record.subject,
                    created_at: record.created_at,
                    drafted_at: record.drafted_at,
                    flag_read: row.flag_read,
                    flag_inbox: row.flag_inbox,
                    flag_outbox: row.flag_outbox,
                    flag_self: row.flag_self,
                    flag_trash: row.flag_trash,
                    flag_star: row.flag_star,
                    tags: row.tags,
                    reply_to: record.reply_to,
                    forwarded_from: record.forwarded_from,
                }
            })
            .collect())
    }

    pub(super) async fn recipients_by_record(
        ctx: &ServiceContext<'_>,
        record_ids: Vec<String>,
    ) -> Result<HashMap<String, Vec<(i64, MessageRecipientType)>>> {
        let mut recipients = HashMap::<_, Vec<_>>::new();
        if record_ids.is_empty() {
            return Ok(recipients);
        }
        let rows = MessageRecipient::find()
            .filter(message_recipient::Column::RecordId.eq_any(record_ids))
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new(
                    "failed to get recipients for message records",
                    ErrorType::MessageRecord,
                )
            })?;
        for row in rows {
            recipients
                .entry(row.record_id)
                .or_default()
                .push((row.recipient_id, row.recipient_type));
        }
        Ok(recipients)
    }

    fn identity_names(
        identities: &BTreeMap<i64, Option<UserInfo<'static>>>,
        user_id: i64,
    ) -> (Option<String>, Option<String>) {
        identities
            .get(&user_id)
            .and_then(Option::as_ref)
            .map(|identity| {
                (
                    identity.user_name.to_string(),
                    identity.user_slug.to_string(),
                )
            })
            .unzip()
    }

    fn recipient_views(
        recipients: Vec<(i64, MessageRecipientType)>,
        identities: &BTreeMap<i64, Option<UserInfo<'static>>>,
    ) -> Vec<MessageRecipientView> {
        recipients
            .into_iter()
            .map(|(user_id, recipient_type)| {
                let (user_name, user_slug) = Self::identity_names(identities, user_id);
                MessageRecipientView {
                    user_id,
                    user_name,
                    user_slug,
                    recipient_type,
                }
            })
            .collect()
    }

    pub async fn list_drafts(
        ctx: &ServiceContext<'_>,
        user_id: i64,
        input: ListUserMessages,
    ) -> Result<MessageDraftListView> {
        let make_error = || {
            Error::new(
                format!("failed to list message drafts for user ID {user_id}"),
                ErrorType::MessageDraft,
            )
        };
        let limit = input.limit.unwrap_or(50).clamp(1, 200);
        let offset = input.offset.unwrap_or(0);
        let txn = ctx.transaction();
        let filter = || Condition::all().add(message_draft::Column::UserId.eq(user_id));
        let total = MessageDraft::find()
            .filter(filter())
            .count(txn)
            .await
            .or_raise(make_error)?;
        let drafts = MessageDraft::find()
            .filter(filter())
            .order_by_desc(message_draft::Column::CreatedAt)
            .offset(offset)
            .limit(limit)
            .all(txn)
            .await
            .or_raise(make_error)?;

        let drafts = Self::draft_views(ctx, drafts).await.or_raise(make_error)?;

        Ok(MessageDraftListView {
            drafts,
            total,
            offset,
            limit,
        })
    }

    pub async fn get_draft_view(
        ctx: &ServiceContext<'_>,
        draft_id: &str,
        user_id: i64,
    ) -> Result<MessageDraftView> {
        let draft = Self::get_draft_optional(ctx, draft_id)
            .await
            .or_raise(|| {
                Error::new(
                    format!(
                        "the requested message draft with ID {draft_id} does not exist"
                    ),
                    ErrorType::MessageDraftNotFound,
                )
            })?
            .filter(|draft| draft.user_id == user_id)
            .ok_or_else(|| {
                Error::new(
                    format!(
                        "the requested message draft with ID {draft_id} does not exist"
                    ),
                    ErrorType::MessageDraftNotFound,
                )
            })?;
        let mut views = Self::draft_views(ctx, vec![draft]).await.or_raise(|| {
            Error::new(
                format!("the requested message draft with ID {draft_id} does not exist"),
                ErrorType::MessageDraftNotFound,
            )
        })?;
        Ok(views.remove(0))
    }

    async fn draft_views(
        ctx: &ServiceContext<'_>,
        drafts: Vec<MessageDraftModel>,
    ) -> Result<Vec<MessageDraftView>> {
        let mut recipients = Vec::with_capacity(drafts.len());
        for draft in &drafts {
            let DraftRecipients {
                regular,
                carbon_copy,
                blind_carbon_copy,
            } = DraftRecipients::deserialize(&draft.recipients).or_raise(|| {
                Error::new(
                    "failed to decode message draft recipients",
                    ErrorType::MessageDraft,
                )
            })?;
            let typed = |user_ids: Vec<i64>, recipient_type| {
                user_ids
                    .into_iter()
                    .map(move |user_id| (user_id, recipient_type))
            };
            recipients.push(
                typed(regular, MessageRecipientType::Regular)
                    .chain(typed(carbon_copy, MessageRecipientType::Cc))
                    .chain(typed(blind_carbon_copy, MessageRecipientType::Bcc))
                    .collect::<Vec<_>>(),
            );
        }
        let user_ids = recipients
            .iter()
            .flatten()
            .map(|&(user_id, _)| user_id)
            .collect::<BTreeSet<_>>();
        let identities =
            UserService::get_public_identities_or_tombstones(ctx, &user_ids).await?;
        let wikitexts = TextService::get_all(
            ctx,
            drafts.iter().map(|draft| draft.wikitext_hash.as_slice()),
        )
        .await?;
        Ok(drafts
            .into_iter()
            .zip(recipients)
            .zip(wikitexts)
            .map(|((draft, recipients), wikitext)| MessageDraftView {
                message_draft_id: draft.external_id,
                created_at: draft.created_at,
                updated_at: draft.updated_at,
                recipients: Self::recipient_views(recipients, &identities),
                subject: draft.subject,
                wikitext,
                reply_to: draft.reply_to,
                forwarded_from: draft.forwarded_from,
            })
            .collect())
    }

    async fn render(
        ctx: &ServiceContext<'_>,
        wikitext: String,
        locale: &str,
        layout: Layout,
    ) -> Result<RenderOutput> {
        info!("Rendering message wikitext ({} bytes)", wikitext.len());

        let settings = WikitextSettings::from_mode(WikitextMode::DirectMessage, layout);
        let page_info = PageInfo {
            page: cow!(""),
            category: None,
            site: cow!(""),
            title: cow!(""),
            alt_title: None,
            score: ScoreValue::Integer(0),
            tags: vec![],
            language: cow!(locale),
        };

        let output = RenderService::render(ctx, wikitext, &page_info, &settings)
            .await
            .or_raise(|| {
                Error::new("failed to render message contents", ErrorType::Message)
            })?;

        Ok(output)
    }

    /// Resolves a private message recipient by current username/slug or
    /// historical username alias, rejecting deleted or Wikidot sentinel users.
    pub async fn resolve_recipient_by_username(
        ctx: &ServiceContext<'_>,
        username: &str,
    ) -> Result<Option<super::structs::ResolvedMessageRecipient>> {
        const WIKIDOT_SENTINEL_USER_IDS: [i64; 2] = [2_147_483_647, 2_147_483_646];
        let resolution = crate::services::user::UsernameHistoryService::resolve_username(
            ctx, username,
        )
        .await?;
        let resolved = match resolution {
            crate::services::user::UsernameResolution::Current {
                user_id,
                name,
                slug,
            } => Some(super::structs::ResolvedMessageRecipient {
                user_id,
                name,
                slug,
                resolved_via_previous_name: false,
            }),
            crate::services::user::UsernameResolution::Renamed {
                user_id,
                current_name,
                current_slug,
                ..
            } => Some(super::structs::ResolvedMessageRecipient {
                user_id,
                name: current_name,
                slug: current_slug,
                resolved_via_previous_name: true,
            }),
            crate::services::user::UsernameResolution::Deleted { .. }
            | crate::services::user::UsernameResolution::NotFound { .. } => None,
        };
        Ok(resolved.filter(|r| !WIKIDOT_SENTINEL_USER_IDS.contains(&r.user_id)))
    }
}

#[derive(Debug, Copy, Clone)]
enum MessageListKind {
    Inbox,
    Sent,
}

#[derive(Debug)]
struct DraftProcess {
    is_update: bool,
    user_id: i64,
    draft_id: String,
    recipients: Vec<i64>,
    carbon_copy: Vec<i64>,
    blind_carbon_copy: Vec<i64>,
    locale: String,
    subject: String,
    wikitext: String,
    reply_to: Maybe<Option<String>>,
    forwarded_from: Maybe<Option<String>>,
    compose_key: Maybe<Option<String>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::RequestContext;
    use crate::services::context::test_state::{
        sample_message_recipient, sample_message_record, sample_text, sample_user,
        state_with_database,
    };
    use sea_orm::{DbBackend, DbErr, MockDatabase, TransactionTrait, Value};
    use time::OffsetDateTime;

    #[test]
    fn message_not_found_is_the_single_access_failure_shape() {
        for purpose in ["reply", "forward"] {
            let error = MessageService::message_not_found(purpose, "record-1");
            assert_eq!(error.error_type, ErrorType::MessageNotFound);
            assert_eq!(
                error.message,
                format!("the {purpose} message record with ID record-1 does not exist"),
            );
        }
    }

    #[test]
    fn message_deleted_returns_distinct_deleted_error_type() {
        let error = MessageService::message_deleted("record-deleted-1");
        assert_eq!(error.error_type, ErrorType::MessageDeleted);
        assert!(error.message.contains("deleted"));
    }

    #[test]
    fn age_days_between_clamps_negative_deltas_to_zero() {
        let later = time::OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap();
        let earlier = later - time::Duration::days(45);
        assert_eq!(MessageService::age_days_between(earlier, later), 45);
        assert_eq!(MessageService::age_days_between(later, earlier), 0);
    }

    #[test]
    fn message_review_excerpt_keeps_regex_match_context_bounded() {
        let info = FilterSummary {
            filter_id: 1,
            site_id: None,
            match_kind: FilterMatchKind::Regex,
            severity: crate::types::FilterSeverity::Flag,
            public_reason: None,
            regex: "needle-[0-9]+".to_owned(),
            description: "unit test filter".to_owned(),
        };
        let body = format!(
            "start-marker-{} needle-123 {}-end-marker",
            "a".repeat(320),
            "z".repeat(320),
        );
        let excerpt = message_review_excerpt(&info, &body);
        assert!(excerpt.contains("needle-123"));
        assert!(!excerpt.contains("start-marker"));
        assert!(!excerpt.contains("end-marker"));
        assert!(excerpt.starts_with('…'));
        assert!(excerpt.ends_with('…'));
        assert!(excerpt.chars().count() <= MESSAGE_REVIEW_EXCERPT_CHARS + 2);
    }

    #[test]
    fn message_review_excerpt_uses_normalized_substring_context() {
        let info = FilterSummary {
            filter_id: 2,
            site_id: None,
            match_kind: FilterMatchKind::Substring,
            severity: crate::types::FilterSeverity::Flag,
            public_reason: None,
            regex: "needle".to_owned(),
            description: "unit test filter".to_owned(),
        };
        let body = format!(
            "start-marker-{} NEEDLE {}-end-marker",
            "a".repeat(320),
            "z".repeat(320),
        );
        let excerpt = message_review_excerpt(&info, &body);
        assert!(excerpt.contains("needle"));
        assert!(!excerpt.contains("start-marker"));
        assert!(!excerpt.contains("end-marker"));
    }

    #[test]
    fn message_review_excerpt_keeps_short_body_intact() {
        let info = FilterSummary {
            filter_id: 3,
            site_id: None,
            match_kind: FilterMatchKind::Regex,
            severity: crate::types::FilterSeverity::Flag,
            public_reason: None,
            regex: "needle".to_owned(),
            description: "unit test filter".to_owned(),
        };
        assert_eq!(
            message_review_excerpt(&info, "short body with needle"),
            "short body with needle",
        );
    }

    async fn with_mock_context<T>(
        db: MockDatabase,
        user_id: i64,
        call: impl AsyncFnOnce(&ServiceContext<'_>) -> T,
    ) -> (T, usize) {
        let database = db.into_connection();
        let state = state_with_database(database.clone()).await;
        let transaction = database.begin().await.unwrap();
        let ctx =
            ServiceContext::new(&state, &transaction).with_request(RequestContext {
                user_id: Some(user_id),
                ..Default::default()
            });
        let output = call(&ctx).await;
        drop(ctx);
        transaction.commit().await.unwrap();
        let queries = database
            .into_transaction_log()
            .iter()
            .flat_map(|transaction| transaction.statements())
            .filter(|statement| statement.sql.starts_with("SELECT"))
            .count();
        (output, queries)
    }

    fn count_row(total: i64) -> BTreeMap<&'static str, Value> {
        BTreeMap::from([("num_items", total.into())])
    }

    const FIRST_PAGE: ListUserMessages = ListUserMessages {
        offset: None,
        limit: None,
    };

    fn message_row(internal_id: i64, record_id: &str) -> MessageModel {
        MessageModel {
            internal_id,
            record_id: record_id.to_owned(),
            user_id: 7,
            flag_read: true,
            flag_inbox: false,
            flag_outbox: true,
            flag_self: false,
            flag_trash: false,
            flag_star: false,
            tags: Vec::new(),
        }
    }

    fn draft(external_id: &str, recipients: serde_json::Value) -> MessageDraftModel {
        MessageDraftModel {
            external_id: external_id.to_owned(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            user_id: 7,
            recipients,
            subject: format!("subject {external_id}"),
            wikitext_hash: sample_text(external_id).hash,
            compiled_hash: sample_text(external_id).hash,
            compiled_at: OffsetDateTime::UNIX_EPOCH,
            compiled_generator: String::new(),
            reply_to: None,
            forwarded_from: None,
            compose_key: None,
        }
    }

    fn draft_recipients(
        regular: &[i64],
        carbon_copy: &[i64],
        blind_carbon_copy: &[i64],
    ) -> serde_json::Value {
        serde_json::json!({
            "r": regular,
            "cc": carbon_copy,
            "bcc": blind_carbon_copy,
        })
    }

    fn recipients_of(views: &[MessageRecipientView]) -> Vec<(i64, bool)> {
        views
            .iter()
            .map(|view| (view.user_id, view.user_name.is_some()))
            .collect()
    }

    #[tokio::test]
    async fn message_list_loads_recipients_and_names_once() {
        use MessageRecipientType::{Bcc, Cc, Regular};
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[count_row(2)]])
            .append_query_results([[message_row(2, "b"), message_row(1, "a")]])
            .append_query_results([[
                sample_message_record("a", 7),
                sample_message_record("b", 8),
            ]])
            .append_query_results([[
                sample_message_recipient("a", 8, Regular),
                sample_message_recipient("a", 9, Bcc),
                sample_message_recipient("b", 7, Bcc),
                sample_message_recipient("b", 8, Cc),
                sample_message_recipient("b", 9, Bcc),
            ]])
            .append_query_results([[7, 8, 9].map(sample_user)]);
        let (list, queries) = with_mock_context(db, 7, async |ctx| {
            MessageService::list_sent(ctx, 7, FIRST_PAGE).await
        })
        .await;
        let messages = list.unwrap().messages;
        assert_eq!(queries, 5);
        assert_eq!(messages[0].record_id, "b");
        assert_eq!(
            recipients_of(&messages[0].recipients),
            [(7, true), (8, true)]
        );
        assert_eq!(
            messages[1].sender.user_slug.as_deref(),
            Some("example-user")
        );
        assert_eq!(
            recipients_of(&messages[1].recipients),
            [(8, true), (9, true)]
        );
    }

    #[tokio::test]
    async fn empty_message_list_skips_recipient_and_name_queries() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[count_row(0)]])
            .append_query_results([Vec::<MessageModel>::new()]);
        let (list, queries) = with_mock_context(db, 7, async |ctx| {
            MessageService::list_sent(ctx, 7, FIRST_PAGE).await
        })
        .await;
        assert!(list.unwrap().messages.is_empty());
        assert_eq!(queries, 2);
    }

    #[tokio::test]
    async fn message_view_names_a_recipient_listed_twice() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[message_row(1, "a")]])
            .append_query_results([[sample_message_record("a", 7)]])
            .append_query_results([[sample_text("a")]])
            .append_query_results([[
                sample_message_recipient("a", 8, MessageRecipientType::Regular),
                sample_message_recipient("a", 8, MessageRecipientType::Cc),
            ]])
            .append_query_results([[7, 8].map(sample_user)]);
        let (view, _) = with_mock_context(db, 7, async |ctx| {
            MessageService::get_message_view(ctx, "a", 7).await
        })
        .await;
        let view = view.unwrap();
        assert_eq!(view.body_html, "a");
        assert_eq!(
            recipients_of(&view.summary.recipients),
            [(8, true), (8, true)]
        );
    }

    #[tokio::test]
    async fn message_view_without_readable_recipients_is_not_found() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[message_row(1, "a")]])
            .append_query_results([[sample_message_record("a", 7)]])
            .append_query_results([[sample_text("a")]])
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (view, _) = with_mock_context(db, 7, async |ctx| {
            MessageService::get_message_view(ctx, "a", 7).await
        })
        .await;
        assert_eq!(view.unwrap_err().error_type, ErrorType::MessageNotFound);
    }

    #[tokio::test]
    async fn recipient_database_errors_are_reported() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_errors([DbErr::Custom("offline".to_owned())]);
        let (recipients, _) = with_mock_context(db, 7, async |ctx| {
            MessageService::recipients_by_record(ctx, vec!["a".to_owned()]).await
        })
        .await;
        let error = recipients.unwrap_err();
        assert!(error.to_string().contains("recipients for message records"));
    }

    #[tokio::test]
    async fn draft_list_loads_names_and_bodies_once() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[count_row(2)]])
            .append_query_results([[
                draft("b", draft_recipients(&[8], &[9], &[7])),
                draft("a", draft_recipients(&[9], &[], &[])),
            ]])
            .append_query_results([[7, 8, 9].map(sample_user)])
            .append_query_results([["a", "b"].map(sample_text)]);
        let (list, queries) = with_mock_context(db, 7, async |ctx| {
            MessageService::list_drafts(ctx, 7, FIRST_PAGE).await
        })
        .await;
        let drafts = list.unwrap().drafts;
        assert_eq!(queries, 4);
        assert_eq!(drafts[0].wikitext, "b");
        assert_eq!(
            recipients_of(&drafts[0].recipients),
            [(8, true), (9, true), (7, true)]
        );
        assert_eq!(drafts[1].wikitext, "a");
        assert_eq!(recipients_of(&drafts[1].recipients), [(9, true)]);
    }

    #[tokio::test]
    async fn draft_view_reports_undecodable_recipients_as_missing() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[draft("a", draft_recipients(&[8], &[], &[]))]])
            .append_query_results([[sample_user(8)]])
            .append_query_results([[sample_text("a")]])
            .append_query_results([[draft("a", serde_json::json!("nobody"))]]);
        let ((view, broken), _) = with_mock_context(db, 7, async |ctx| {
            (
                MessageService::get_draft_view(ctx, "a", 7).await,
                MessageService::get_draft_view(ctx, "a", 7).await,
            )
        })
        .await;
        assert_eq!(view.unwrap().message_draft_id, "a");
        assert_eq!(
            broken.unwrap_err().error_type,
            ErrorType::MessageDraftNotFound
        );
    }
}
