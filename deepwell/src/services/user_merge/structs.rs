use std::net::IpAddr;
use time::OffsetDateTime;

#[derive(Deserialize, Debug, Clone)]
pub struct MergeUserAccountsInput {
    pub source_user_id: i64,
    pub target_user_id: i64,
    pub actor_user_id: i64,
    pub reason: String,
    pub ip_address: IpAddr,
    #[serde(default = "default_true")]
    pub delete_source_account: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
pub struct UserMergeSummary {
    pub page_revisions_transferred: u64,
    pub file_revisions_transferred: u64,
    pub forum_post_revisions_transferred: u64,
    pub votes_transferred: u64,
    pub duplicate_votes_dropped: u64,
    pub relations_transferred: u64,
    pub duplicate_relations_skipped: u64,
    pub read_later_transferred: u64,
    pub roles_transferred: u64,
    pub source_account_deleted: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct MergeUserAccountsOutput {
    pub merge_id: i64,
    pub source_user_id: i64,
    pub target_user_id: i64,
    pub merged_by_user_id: i64,
    pub reason: String,
    pub summary: UserMergeSummary,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetUserMergeHistoryInput {
    pub user_id: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UserMergeHistoryOutput {
    pub user_id: i64,
    pub canonical_user_id: i64,
    pub merges: Vec<MergeUserAccountsOutput>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ResolveCanonicalUserInput {
    pub user_id: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ResolveCanonicalUserOutput {
    pub requested_user_id: i64,
    pub canonical_user_id: i64,
    pub merged: bool,
}
