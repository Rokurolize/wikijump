/*
 * services/message/structs.rs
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

use crate::services::moderation_review::ContentFlagWarning;
use std::net::IpAddr;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct CreateMessageDraft {
    pub user_id: i64,
    pub recipients: Vec<i64>,
    pub carbon_copy: Vec<i64>,
    pub blind_carbon_copy: Vec<i64>,
    pub locale: String,
    pub subject: String,
    pub wikitext: String,
    pub reply_to: Option<String>,
    pub forwarded_from: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct UpdateMessageDraft {
    pub message_draft_id: String,
    pub recipients: Vec<i64>,
    pub carbon_copy: Vec<i64>,
    pub blind_carbon_copy: Vec<i64>,
    pub locale: String,
    pub subject: String,
    pub wikitext: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct SendMessageDraft {
    pub message_draft_id: String,
    pub ip_address: IpAddr,
    #[serde(default)]
    pub bypass_filter: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct DeleteMessageDraft {
    pub message_draft_id: String,
}

#[derive(Serialize, Debug, Clone)]
pub struct SendMessageOutput {
    #[serde(flatten)]
    pub message: crate::models::message_record::Model,
    pub content_flags: Vec<ContentFlagWarning>,
}

impl std::ops::Deref for SendMessageOutput {
    type Target = crate::models::message_record::Model;

    fn deref(&self) -> &Self::Target {
        &self.message
    }
}

#[derive(Deserialize, Debug, Clone, Copy)]
pub struct ListUserMessages {
    pub offset: Option<u64>,
    pub limit: Option<u64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetUserMessage {
    pub record_id: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetUserMessageDraft {
    pub message_draft_id: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MessageUserView {
    pub user_id: i64,
    pub user_name: Option<String>,
    pub user_slug: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MessageRecipientView {
    pub user_id: i64,
    pub user_name: Option<String>,
    pub user_slug: Option<String>,
    pub recipient_type: crate::types::MessageRecipientType,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MessageSummaryView {
    pub record_id: String,
    pub sender: MessageUserView,
    pub recipients: Vec<MessageRecipientView>,
    pub subject: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: time::OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub drafted_at: time::OffsetDateTime,
    pub flag_read: bool,
    pub flag_inbox: bool,
    pub flag_outbox: bool,
    pub flag_self: bool,
    pub flag_trash: bool,
    pub flag_star: bool,
    pub tags: Vec<String>,
    pub reply_to: Option<String>,
    pub forwarded_from: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MessageListView {
    pub messages: Vec<MessageSummaryView>,
    pub total: u64,
    pub offset: u64,
    pub limit: u64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MessageView {
    #[serde(flatten)]
    pub summary: MessageSummaryView,
    pub body_html: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MessageDraftView {
    pub message_draft_id: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: time::OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<time::OffsetDateTime>,
    pub recipients: Vec<MessageRecipientView>,
    pub subject: String,
    pub wikitext: String,
    pub reply_to: Option<String>,
    pub forwarded_from: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MessageDraftListView {
    pub drafts: Vec<MessageDraftView>,
    pub total: u64,
    pub offset: u64,
    pub limit: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct DraftRecipients {
    #[serde(rename = "r")]
    pub regular: Vec<i64>,

    #[serde(rename = "cc")]
    pub carbon_copy: Vec<i64>,

    #[serde(rename = "bcc")]
    pub blind_carbon_copy: Vec<i64>,
}

impl DraftRecipients {
    pub fn iter(&self) -> impl Iterator<Item = i64> + '_ {
        let i1 = self.regular.iter().copied();
        let i2 = self.carbon_copy.iter().copied();
        let i3 = self.blind_carbon_copy.iter().copied();
        i1.chain(i2).chain(i3)
    }

    pub fn len(&self) -> usize {
        self.regular.len() + self.carbon_copy.len() + self.blind_carbon_copy.len()
    }

    pub fn is_empty(&self) -> bool {
        self.regular.is_empty()
            && self.carbon_copy.is_empty()
            && self.blind_carbon_copy.is_empty()
    }

    pub fn only_has(&self, user_id: i64) -> bool {
        self.iter().filter(|id| *id != user_id).count() == 0
    }
}

#[test]
fn recipients() {
    let recipients = DraftRecipients {
        regular: vec![10, 20, 30],
        carbon_copy: vec![20, 80],
        blind_carbon_copy: vec![70],
    };

    assert_eq!(
        recipients.iter().collect::<Vec<_>>(),
        vec![10, 20, 30, 20, 80, 70],
        "Recipient iterator does not match expected",
    );
    assert_eq!(
        recipients.len(),
        6,
        "Recipient length does not match expected",
    );
    assert!(!recipients.is_empty(), "Recipient is_empty reports true");
    assert!(!recipients.only_has(10), "Recipient only_has reports true");
}

#[test]
fn recipients_empty() {
    let recipients = DraftRecipients {
        regular: vec![],
        carbon_copy: vec![],
        blind_carbon_copy: vec![],
    };

    assert_eq!(
        recipients.iter().collect::<Vec<_>>(),
        Vec::<i64>::new(),
        "Recipient iterator does not match expected",
    );
    assert_eq!(
        recipients.len(),
        0,
        "Recipient length does not match expected",
    );
    assert!(recipients.is_empty(), "Recipient is_empty reports false");
}

#[test]
fn recipients_only() {
    let recipients = DraftRecipients {
        regular: vec![],
        carbon_copy: vec![1],
        blind_carbon_copy: vec![1],
    };

    assert_eq!(
        recipients.iter().collect::<Vec<_>>(),
        vec![1, 1],
        "Recipient iterator does not match expected",
    );
    assert_eq!(
        recipients.len(),
        2,
        "Recipient length does not match expected",
    );
    assert!(!recipients.is_empty(), "Recipient is_empty reports true");
    assert!(recipients.only_has(1), "Recipient only_has reports false");
}
