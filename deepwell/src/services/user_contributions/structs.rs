use time::OffsetDateTime;

#[derive(Serialize, Deserialize, Debug, Copy, Clone, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum UserContributionKind {
    PageRevision,
    FileRevision,
    ForumPost,
}

#[derive(Serialize, Deserialize, Debug, Copy, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ContributionSortOrder {
    #[default]
    NewestFirst,
    OldestFirst,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ListUserContributionsInput {
    pub user_id: i64,
    #[serde(default)]
    pub site_id: Option<i64>,
    #[serde(default)]
    pub kinds: Vec<UserContributionKind>,
    #[serde(default)]
    pub page_id: Option<i64>,
    #[serde(default)]
    pub forum_thread_id: Option<i64>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub created_after: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub created_before: Option<OffsetDateTime>,
    #[serde(default)]
    pub sort_order: ContributionSortOrder,
    #[serde(default)]
    pub limit: Option<u64>,
    #[serde(default)]
    pub offset: Option<u64>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct UserContributionItem {
    pub kind: UserContributionKind,
    pub contribution_id: i64,
    pub site_id: i64,
    pub user_id: i64,
    pub page_id: Option<i64>,
    pub page_slug: Option<String>,
    pub file_id: Option<i64>,
    pub file_name: Option<String>,
    pub forum_thread_id: Option<i64>,
    pub forum_post_id: Option<i64>,
    pub revision_number: i32,
    pub title: Option<String>,
    pub comments: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct ListUserContributionsOutput {
    pub items: Vec<UserContributionItem>,
    pub total_count: usize,
    pub has_more: bool,
}
