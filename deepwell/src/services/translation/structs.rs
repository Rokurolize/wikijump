use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslationChangeKind {
    Edited,
    Moved,
    Deleted,
}

impl TranslationChangeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Edited => "edited",
            Self::Moved => "moved",
            Self::Deleted => "deleted",
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct LinkTranslationInput {
    pub source_site_id: i64,
    pub source_page_id: i64,
    pub target_site_id: i64,
    pub target_page_id: i64,
    #[serde(default)]
    pub synced_source_revision_id: Option<i64>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct UnlinkTranslationInput {
    pub source_page_id: i64,
    pub target_page_id: i64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ListTranslationsForSourceInput {
    pub source_page_id: i64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ListOutdatedTranslationsInput {
    pub target_site_id: i64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MarkTranslationSyncedInput {
    pub translation_link_id: i64,
    pub synced_source_revision_id: i64,
}

#[derive(Clone, Debug)]
pub struct NotifyTranslationChangeInput {
    pub actor_user_id: Option<i64>,
    pub source_site_id: i64,
    pub source_page_id: i64,
    pub source_page_slug: String,
    pub source_revision_id: Option<i64>,
    pub change_kind: TranslationChangeKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TranslationLinkSummary {
    pub translation_link_id: i64,
    pub source_site_id: i64,
    pub source_page_id: i64,
    pub target_site_id: i64,
    pub target_page_id: i64,
    pub synced_source_revision_id: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_source_change_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_notified_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct OutdatedTranslationSummary {
    pub translation_link_id: i64,
    pub source_site_id: i64,
    pub source_page_id: i64,
    pub source_page_slug: String,
    pub target_site_id: i64,
    pub target_page_id: i64,
    pub target_page_slug: String,
    pub synced_source_revision_id: Option<i64>,
    pub current_source_revision_id: Option<i64>,
    pub is_outdated: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_source_change_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_notified_at: Option<OffsetDateTime>,
}
