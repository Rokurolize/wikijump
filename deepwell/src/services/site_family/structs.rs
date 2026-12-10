use crate::models::site_family::Model as SiteFamilyModel;
use crate::models::site_family_member::Model as SiteFamilyMemberModel;
use crate::types::SiteFamilyRole;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteFamilyMirrorConfig {
    pub mirror_staff_roles: bool,
    pub mirror_page_permissions: bool,
    pub mirror_categories: bool,
}

impl Default for SiteFamilyMirrorConfig {
    fn default() -> Self {
        Self {
            mirror_staff_roles: true,
            mirror_page_permissions: false,
            mirror_categories: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SiteFamilyMirrorScope {
    StaffRoles,
    PagePermissions,
    Categories,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SiteFamilyView {
    pub family: SiteFamilyModel,
    pub members: Vec<SiteFamilyMemberModel>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateSiteFamilyInput {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_true")]
    pub mirror_staff_roles: bool,
    #[serde(default)]
    pub mirror_page_permissions: bool,
    #[serde(default)]
    pub mirror_categories: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct GetSiteFamilyInput {
    pub site_family_id: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GetSiteFamilyBySiteInput {
    pub site_id: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateSiteFamilyInput {
    pub site_family_id: i64,
    pub name: Option<String>,
    pub description: Option<String>,
    pub mirror_staff_roles: Option<bool>,
    pub mirror_page_permissions: Option<bool>,
    pub mirror_categories: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AddSiteFamilyMemberInput {
    pub site_family_id: i64,
    pub site_id: i64,
    pub role: SiteFamilyRole,
    #[serde(default)]
    pub role_label: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdateSiteFamilyMemberRoleInput {
    pub site_family_id: i64,
    pub site_id: i64,
    pub role: SiteFamilyRole,
    #[serde(default)]
    pub role_label: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct RemoveSiteFamilyMemberInput {
    pub site_family_id: i64,
    pub site_id: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FindSiteByRoleInput {
    pub site_family_id: i64,
    pub role: SiteFamilyRole,
}
