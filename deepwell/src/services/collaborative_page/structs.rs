use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CollaborativeOrder {
    /// Most recent entry last (default per WJ-131).
    #[default]
    Asc,
    /// Most recent entry first.
    Desc,
}

impl CollaborativeOrder {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Desc => "desc",
        }
    }

    pub fn parse(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("desc") {
            Self::Desc
        } else {
            Self::Asc
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CollaborativeModerationStatus {
    Approved,
    Pending,
    Rejected,
}

impl CollaborativeModerationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::Pending => "pending",
            Self::Rejected => "rejected",
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
pub struct ConfigureCollaborativePageInput {
    pub site_id: i64,
    pub page_id: i64,
    #[serde(default)]
    pub entry_template: Option<String>,
    #[serde(default)]
    pub default_order: Option<CollaborativeOrder>,
    #[serde(default)]
    pub allow_member_add: Option<bool>,
    #[serde(default)]
    pub allow_edit_others: Option<bool>,
    #[serde(default)]
    pub require_moderation: Option<bool>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetCollaborativeConfigInput {
    pub page_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct AddCollaborativeEntryInput {
    pub site_id: i64,
    pub page_id: i64,
    pub author_id: i64,
    pub wikitext: String,
    #[serde(default)]
    pub is_member: bool,
    #[serde(default)]
    pub is_staff: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct EditCollaborativeEntryInput {
    pub entry_id: i64,
    pub actor_user_id: i64,
    pub wikitext: String,
    #[serde(default)]
    pub is_staff: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RemoveCollaborativeEntryInput {
    pub entry_id: i64,
    pub actor_user_id: i64,
    #[serde(default)]
    pub is_staff: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ModerateCollaborativeEntryInput {
    pub entry_id: i64,
    pub moderator_user_id: i64,
    pub status: CollaborativeModerationStatus,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ListCollaborativeEntriesInput {
    pub page_id: i64,
    #[serde(default)]
    pub order: Option<CollaborativeOrder>,
    #[serde(default)]
    pub include_unapproved: bool,
}
