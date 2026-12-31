/*
 * services/message/staff_notice.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::service::MessageService;
use super::structs::{CreateMessageDraft, SendMessageDraft};
use crate::constants::ADMIN_USER_ID;
use crate::error::prelude::{Error, ErrorType, OptionExt, Result, ResultExt};
use crate::models::message_recipient::{self, Entity as MessageRecipient};
use crate::models::message_record::{
    self, Entity as MessageRecord, Model as MessageRecordModel,
};
use crate::services::permission::{CheckPermissionContext, PermissionService};
use crate::services::{
    MutationAuthorization, RelationService, ServiceContext, SiteService, TextService,
};
use crate::types::{Action, Permission, Reference, Resource};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::net::IpAddr;
use time::OffsetDateTime;

const DEFAULT_STAFF_NOTICE_LIMIT: u64 = 25;
const MAX_STAFF_NOTICE_LIMIT: u64 = 100;

#[derive(Deserialize, Debug, Clone)]
pub struct SendStaffNotice {
    pub site_id: i64,
    pub recipients: Vec<i64>,
    pub subject: String,
    pub wikitext: String,
    #[serde(default)]
    pub locale: Option<String>,
    pub ip_address: IpAddr,
    #[serde(default)]
    pub bypass_filter: bool,
}

#[derive(Deserialize, Debug, Clone, Copy)]
pub struct ListStaffNotices {
    pub site_id: i64,
    #[serde(default)]
    pub recipient_user_id: Option<i64>,
    #[serde(default)]
    pub delivered_by_user_id: Option<i64>,
    #[serde(default)]
    pub offset: Option<u64>,
    #[serde(default)]
    pub limit: Option<u64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetStaffNotice {
    pub site_id: i64,
    pub record_id: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct StaffNoticeView {
    pub record_id: String,
    pub site_id: i64,
    pub sender_user_id: i64,
    pub delivered_by_user_id: Option<i64>,
    pub subject: String,
    pub wikitext: String,
    pub recipient_user_ids: Vec<i64>,
    pub is_official_staff_notice: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct StaffNoticeListView {
    pub site_id: i64,
    pub notices: Vec<StaffNoticeView>,
    pub total: u64,
    pub offset: u64,
    pub limit: u64,
}

pub fn format_official_staff_notice_subject(site_name: &str, subject: &str) -> String {
    let trimmed_subject = subject.trim();
    let prefix = format!("[Official Notice — {}]", site_name.trim());
    if trimmed_subject.starts_with(&prefix) {
        trimmed_subject.to_owned()
    } else {
        format!("{prefix} {trimmed_subject}")
    }
}

pub fn format_official_staff_notice_wikitext(
    site_name: &str,
    site_slug: &str,
    body_wikitext: &str,
) -> String {
    let body = body_wikitext.trim();
    format!(
        "[[div class=\"official-staff-notice\" data-official-site=\"{site_slug}\"]]\n**Official Notice from {site_name} Staff**\n----\n{body}\n[[/div]]"
    )
}

pub fn normalize_staff_notice_pagination(
    limit: Option<u64>,
    offset: Option<u64>,
) -> (u64, u64) {
    let limit = limit
        .unwrap_or(DEFAULT_STAFF_NOTICE_LIMIT)
        .clamp(1, MAX_STAFF_NOTICE_LIMIT);
    let offset = offset.unwrap_or(0);
    (limit, offset)
}

#[derive(Debug)]
pub struct StaffNoticeService;

impl StaffNoticeService {
    async fn require_staff_notice_authority(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        action: &str,
    ) -> Result<i64> {
        let actor_user_id = MutationAuthorization::require_authenticated(ctx, action)?;
        if actor_user_id == ADMIN_USER_ID {
            return Ok(actor_user_id);
        }
        let permitted = PermissionService::check_user_can(
            ctx,
            &CheckPermissionContext {
                user_id: Some(actor_user_id),
                site_id,
                page_reference: None,
            },
            Permission {
                resource_type: Resource::Site,
                resource_category: None,
                action: Action::Edit,
            },
        )
        .await?;
        if !permitted {
            bail!(Error::new(
                format!("user does not have staff notice authority to {action}"),
                ErrorType::PermissionDenied,
            ));
        }
        Ok(actor_user_id)
    }

    pub async fn send(
        ctx: &ServiceContext<'_>,
        input: SendStaffNotice,
    ) -> Result<StaffNoticeView> {
        let actor_user_id = Self::require_staff_notice_authority(
            ctx,
            input.site_id,
            "send an official staff notice",
        )
        .await?;
        if input.recipients.is_empty() {
            bail!(Error::new(
                "an official staff notice requires at least one recipient",
                ErrorType::BadRequest,
            ));
        }
        if input.subject.trim().is_empty() {
            bail!(Error::new(
                "official staff notice subject cannot be empty",
                ErrorType::BadRequest,
            ));
        }
        if input.wikitext.trim().is_empty() {
            bail!(Error::new(
                "official staff notice body cannot be empty",
                ErrorType::BadRequest,
            ));
        }

        let site = SiteService::get(ctx, Reference::Id(input.site_id)).await?;
        let site_user_id =
            RelationService::get_site_user_id_for_site(ctx, site.site_id).await?;
        let formatted_subject =
            format_official_staff_notice_subject(&site.name, &input.subject);
        let formatted_wikitext = format_official_staff_notice_wikitext(
            &site.name,
            &site.slug,
            &input.wikitext,
        );
        let locale = input.locale.unwrap_or_else(|| site.locale.clone());

        let draft = MessageService::create_draft(
            ctx,
            CreateMessageDraft {
                user_id: site_user_id,
                recipients: input.recipients.clone(),
                carbon_copy: Vec::new(),
                blind_carbon_copy: Vec::new(),
                locale,
                subject: formatted_subject,
                wikitext: formatted_wikitext,
                reply_to: None,
                forwarded_from: None,
                compose_key: None,
            },
        )
        .await?;

        let sent = MessageService::send(
            ctx,
            &SendMessageDraft {
                message_draft_id: draft.external_id,
                ip_address: input.ip_address,
                bypass_filter: input.bypass_filter,
                compose_key: None,
            },
        )
        .await?;

        let updated = message_record::ActiveModel {
            external_id: Set(sent.message.external_id.clone()),
            sender_site_id: Set(Some(site.site_id)),
            delivered_by_user_id: Set(Some(actor_user_id)),
            is_official_staff_notice: Set(true),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(|| {
            Error::new(
                "failed to record staff notice metadata on sent message",
                ErrorType::Message,
            )
        })?;

        Self::hydrate_view(ctx, updated).await
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        input: ListStaffNotices,
    ) -> Result<StaffNoticeListView> {
        Self::require_staff_notice_authority(
            ctx,
            input.site_id,
            "list official staff notices",
        )
        .await?;
        let (limit, offset) =
            normalize_staff_notice_pagination(input.limit, input.offset);

        let mut condition = Condition::all()
            .add(message_record::Column::SenderSiteId.eq(input.site_id))
            .add(message_record::Column::IsOfficialStaffNotice.eq(true));

        if let Some(delivered_by) = input.delivered_by_user_id {
            condition =
                condition.add(message_record::Column::DeliveredByUserId.eq(delivered_by));
        }
        if let Some(recipient_user_id) = input.recipient_user_id {
            let recipient_rows = MessageRecipient::find()
                .filter(message_recipient::Column::RecipientId.eq(recipient_user_id))
                .all(ctx.transaction())
                .await
                .or_raise(|| {
                    Error::new(
                        "failed to filter staff notices by recipient",
                        ErrorType::Message,
                    )
                })?;
            let record_ids: Vec<String> = recipient_rows
                .into_iter()
                .map(|row| row.record_id)
                .collect();
            if record_ids.is_empty() {
                return Ok(StaffNoticeListView {
                    site_id: input.site_id,
                    notices: Vec::new(),
                    total: 0,
                    offset,
                    limit,
                });
            }
            condition =
                condition.add(message_record::Column::ExternalId.is_in(record_ids));
        }

        let total = MessageRecord::find()
            .filter(condition.clone())
            .count(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to count official staff notices", ErrorType::Message)
            })?;

        let records = MessageRecord::find()
            .filter(condition)
            .order_by_desc(message_record::Column::CreatedAt)
            .limit(limit)
            .offset(offset)
            .all(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to list official staff notices", ErrorType::Message)
            })?;

        let notices = Self::hydrate_views(ctx, records).await?;

        Ok(StaffNoticeListView {
            site_id: input.site_id,
            notices,
            total,
            offset,
            limit,
        })
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        input: GetStaffNotice,
    ) -> Result<StaffNoticeView> {
        Self::require_staff_notice_authority(
            ctx,
            input.site_id,
            "read an official staff notice",
        )
        .await?;
        let record = MessageRecord::find_by_id(input.record_id.clone())
            .filter(
                Condition::all()
                    .add(message_record::Column::SenderSiteId.eq(input.site_id))
                    .add(message_record::Column::IsOfficialStaffNotice.eq(true)),
            )
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to load official staff notice", ErrorType::Message)
            })?
            .ok_or_raise(|| {
                Error::new(
                    format!("official staff notice '{}' does not exist", input.record_id),
                    ErrorType::MessageNotFound,
                )
            })?;

        Self::hydrate_view(ctx, record).await
    }

    async fn hydrate_view(
        ctx: &ServiceContext<'_>,
        record: MessageRecordModel,
    ) -> Result<StaffNoticeView> {
        Ok(Self::hydrate_views(ctx, vec![record]).await?.remove(0))
    }

    async fn hydrate_views(
        ctx: &ServiceContext<'_>,
        records: Vec<MessageRecordModel>,
    ) -> Result<Vec<StaffNoticeView>> {
        let wikitexts = TextService::get_all(
            ctx,
            records.iter().map(|record| record.wikitext_hash.as_slice()),
        )
        .await
        .or_raise(|| {
            Error::new("failed to load staff notice bodies", ErrorType::Message)
        })?;
        let mut recipients = MessageService::recipients_by_record(
            ctx,
            records
                .iter()
                .map(|record| record.external_id.clone())
                .collect(),
        )
        .await
        .or_raise(|| {
            Error::new("failed to load staff notice recipients", ErrorType::Message)
        })?;

        Ok(records
            .into_iter()
            .zip(wikitexts)
            .map(|(record, wikitext)| {
                let recipient_user_ids = recipients
                    .remove(&record.external_id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(user_id, _)| user_id)
                    .collect::<BTreeSet<_>>();
                StaffNoticeView {
                    record_id: record.external_id,
                    site_id: record.sender_site_id.unwrap_or_default(),
                    sender_user_id: record.sender_id,
                    delivered_by_user_id: record.delivered_by_user_id,
                    subject: record.subject,
                    wikitext,
                    recipient_user_ids: recipient_user_ids.into_iter().collect(),
                    is_official_staff_notice: record.is_official_staff_notice,
                    created_at: record.created_at,
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::RequestContext;
    use crate::services::context::test_state::{
        sample_message_recipient, sample_message_record, sample_text, state_with_database,
    };
    use crate::types::MessageRecipientType::{Cc, Regular};
    use sea_orm::{DbBackend, DbErr, MockDatabase, TransactionTrait, Value};
    use std::collections::BTreeMap;

    #[test]
    fn official_staff_notice_subject_prefixes_once() {
        assert_eq!(
            format_official_staff_notice_subject("SCP Wiki", "Rule Reminder"),
            "[Official Notice — SCP Wiki] Rule Reminder"
        );
        assert_eq!(
            format_official_staff_notice_subject(
                "SCP Wiki",
                "[Official Notice — SCP Wiki] Rule Reminder"
            ),
            "[Official Notice — SCP Wiki] Rule Reminder"
        );
    }

    #[test]
    fn official_staff_notice_wikitext_wraps_with_official_banner() {
        let rendered = format_official_staff_notice_wikitext(
            "SCP Wiki",
            "scp-wiki",
            "Please review section 3.",
        );
        assert!(rendered.contains("official-staff-notice"));
        assert!(rendered.contains("data-official-site=\"scp-wiki\""));
        assert!(rendered.contains("Official Notice from SCP Wiki Staff"));
        assert!(rendered.contains("Please review section 3."));
    }

    #[test]
    fn staff_notice_pagination_clamps_bounds() {
        assert_eq!(normalize_staff_notice_pagination(None, None), (25, 0));
        assert_eq!(normalize_staff_notice_pagination(Some(0), Some(5)), (1, 5));
        assert_eq!(
            normalize_staff_notice_pagination(Some(500), Some(10)),
            (100, 10)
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

    fn list_input() -> ListStaffNotices {
        ListStaffNotices {
            site_id: 1,
            recipient_user_id: None,
            delivered_by_user_id: None,
            offset: None,
            limit: None,
        }
    }

    fn listed_notices() -> MockDatabase {
        MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[count_row(2)]])
            .append_query_results([[
                sample_message_record("b", 7),
                sample_message_record("a", 7),
            ]])
    }

    #[tokio::test]
    async fn notice_list_loads_bodies_and_recipients_once() {
        let db = listed_notices()
            .append_query_results([["a", "b"].map(sample_text)])
            .append_query_results([[
                sample_message_recipient("b", 9, Regular),
                sample_message_recipient("b", 8, Regular),
                sample_message_recipient("b", 9, Cc),
            ]]);
        let (list, queries) = with_mock_context(db, ADMIN_USER_ID, async |ctx| {
            StaffNoticeService::list(ctx, list_input()).await
        })
        .await;
        let notices = list.unwrap().notices;
        assert_eq!(queries, 4);
        assert_eq!(notices[0].wikitext, "b");
        assert_eq!(notices[0].recipient_user_ids, [8, 9]);
        assert_eq!(notices[1].wikitext, "a");
        assert!(notices[1].recipient_user_ids.is_empty());
    }

    #[tokio::test]
    async fn single_notice_is_hydrated() {
        let db = MockDatabase::new(DbBackend::Postgres)
            .append_query_results([[sample_message_record("a", 7)]])
            .append_query_results([[sample_text("a")]])
            .append_query_results([[sample_message_recipient("a", 8, Regular)]]);
        let (notice, _) = with_mock_context(db, ADMIN_USER_ID, async |ctx| {
            StaffNoticeService::get(
                ctx,
                GetStaffNotice {
                    site_id: 1,
                    record_id: "a".to_owned(),
                },
            )
            .await
        })
        .await;
        assert_eq!(notice.unwrap().recipient_user_ids, [8]);
    }

    #[tokio::test]
    async fn notice_hydration_errors_name_the_missing_part() {
        let offline = || DbErr::Custom("offline".to_owned());
        let cases = [
            (listed_notices().append_query_errors([offline()]), "bodies"),
            (
                listed_notices()
                    .append_query_results([["a", "b"].map(sample_text)])
                    .append_query_errors([offline()]),
                "recipients",
            ),
        ];
        for (db, part) in cases {
            let (list, _) = with_mock_context(db, ADMIN_USER_ID, async |ctx| {
                StaffNoticeService::list(ctx, list_input()).await
            })
            .await;
            let error = list.unwrap_err().to_string();
            assert!(error.contains(part), "{error}");
        }
    }
}
