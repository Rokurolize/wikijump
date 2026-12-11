use serde::{Deserialize, Serialize};
use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PseudonymTargetType {
    PageRevision,
    ForumPost,
    ForumThread,
}

impl PseudonymTargetType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PageRevision => "page_revision",
            Self::ForumPost => "forum_post",
            Self::ForumThread => "forum_thread",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "page_revision" => Some(Self::PageRevision),
            "forum_post" => Some(Self::ForumPost),
            "forum_thread" => Some(Self::ForumThread),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterPseudonymInput {
    pub site_id: i64,
    #[serde(default)]
    pub user_id: i64,
    pub is_anonymous: bool,
    #[serde(default)]
    pub alias_name: Option<String>,
    pub target_type: PseudonymTargetType,
    pub target_id: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PseudonymPublicView {
    pub pseudonym_id: i64,
    pub site_id: i64,
    pub is_anonymous: bool,
    pub display_name: String,
    pub target_type: PseudonymTargetType,
    pub target_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PseudonymResolveInput {
    pub target_type: PseudonymTargetType,
    pub target_id: i64,
    pub reason: String,
    #[serde(default)]
    pub actor_user_id: i64,
    #[serde(default = "default_loopback")]
    pub ip_address: IpAddr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PseudonymResolvedView {
    pub pseudonym_id: i64,
    pub site_id: i64,
    pub target_type: PseudonymTargetType,
    pub target_id: i64,
    pub is_anonymous: bool,
    pub display_name: String,
    pub real_user_id: i64,
    pub reveal_id: i64,
    pub reason: String,
    #[serde(with = "time::serde::rfc3339")]
    pub revealed_at: OffsetDateTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListPseudonymRevealsInput {
    pub site_id: i64,
    #[serde(default)]
    pub limit: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PseudonymRevealLogEntry {
    pub reveal_id: i64,
    pub pseudonym_id: i64,
    pub site_id: i64,
    pub revealed_by: i64,
    pub reason: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

fn default_loopback() -> IpAddr {
    IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
}
