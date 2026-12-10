use serde::{Deserialize, Serialize};

#[derive(Deserialize, Debug, Clone)]
pub struct CreateSiteAliasInput {
    pub alias_slug: String,
    pub target_site_id: i64,
    pub created_by_id: Option<i64>,
    pub note: Option<String>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct DeleteSiteAliasInput {
    pub site_alias_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ListSiteAliasesInput {
    pub target_site_id: Option<i64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ResolveSiteAliasInput {
    pub alias_slug: String,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct SiteAliasResolution {
    pub site_alias_id: i64,
    pub alias_slug: String,
    pub target_site_id: i64,
    pub target_site_slug: String,
    pub target_site_name: String,
    pub redirect_path: String,
}
