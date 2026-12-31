use crate::types::{AccessPolicy, License};
use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Eq, Serialize, Deserialize)]
#[sea_orm(table_name = "site")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub site_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: TimeDateTimeWithTimeZone,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<TimeDateTimeWithTimeZone>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub deleted_at: Option<TimeDateTimeWithTimeZone>,
    pub from_wikidot: bool,
    #[sea_orm(column_type = "Text")]
    pub access_policy: AccessPolicy,
    #[sea_orm(column_type = "Text")]
    pub slug: String,
    #[sea_orm(column_type = "Text")]
    pub name: String,
    #[sea_orm(column_type = "Text")]
    pub tagline: String,
    #[sea_orm(column_type = "Text")]
    pub description: String,
    #[sea_orm(column_type = "Text")]
    pub locale: String,
    #[sea_orm(column_type = "Text")]
    pub default_page: String,
    #[sea_orm(column_type = "Text")]
    pub top_bar_page: String,
    #[sea_orm(column_type = "Text")]
    pub side_bar_page: String,
    #[sea_orm(column_type = "Text", nullable)]
    pub preferred_domain: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    pub layout: Option<String>,
    pub license: License,
    pub forum_max_nest_level: i16,
    #[sea_orm(column_type = "Text", nullable)]
    pub favicon_source: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    pub ios_icon_source: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    pub windows_tile_source: Option<String>,
    pub settings_revision: i64,
    #[sea_orm(column_type = "Text")]
    pub welcome_page: String,
    pub google_analytics_enabled: bool,
    #[sea_orm(column_type = "Text", nullable)]
    pub google_analytics_profile: Option<String>,
    pub show_top_toolbar: bool,
    pub show_bottom_toolbar: bool,
    pub promote_on_other_sites: bool,
    pub membership_by_application: bool,
    pub membership_by_password: bool,
    pub ban_search_enabled: bool,
    pub forum_enabled: bool,
    pub mailto_enabled: bool,
    pub forum_signatures_enabled: bool,
    pub forum_allow_self_delete: bool,
    pub forum_necropost_threshold_days: Option<i32>,
    pub forum_necropost_block: bool,
    pub forum_collapsible_word_limit: Option<i32>,
    pub block_cross_site_includes: bool,
    pub enable_legacy_includes: bool,
    pub allow_ad_hoc_tags: bool,
    pub enable_section_editing: bool,
    pub enable_append_editing: bool,
    pub enable_data_forms: bool,
    #[sea_orm(column_type = "Text", nullable)]
    pub page_tags_help_copy: Option<String>,
    pub initial_score: i64,
    pub require_deletion_message: bool,
    pub restrict_new_category_creation: bool,
    pub exclude_deleted_user_votes: bool,
    pub exclude_banned_user_votes: bool,
    pub exclude_departed_user_votes: bool,
    pub nice_score_easter_egg: bool,
    pub custom_js_enabled: bool,
    #[sea_orm(column_type = "Text", nullable)]
    pub custom_js: Option<String>,
    pub delete_fragments_with_parent: bool,
    pub hide_individual_votes: bool,
    pub karma_enabled: bool,
    pub max_image_file_size_bytes: Option<i64>,
    pub max_image_width: Option<i32>,
    pub max_image_height: Option<i32>,
    pub forum_summary_wrap_length: Option<i32>,
    pub forum_post_wrap_length: Option<i32>,
    pub hide_score_before_vote: bool,
    pub self_vote_blocked_values: Vec<i16>,
    pub editor_layout: Option<Json>,
    pub deny_empty_pages: bool,
    pub drafts_enabled: bool,
    pub draft_expiry_days: Option<i32>,
    pub draft_require_discard_confirm: bool,
    #[sea_orm(column_type = "Text", nullable)]
    #[serde(skip_serializing)]
    pub membership_password_hash: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    #[serde(skip_serializing)]
    pub membership_application_passcode: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    pub membership_application_decline_message: Option<String>,
    pub membership_minimum_age: Option<i16>,
    pub membership_application_cooldown_days: Option<i32>,
    #[sea_orm(column_type = "Text", nullable)]
    pub membership_application_instructions: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    pub membership_required_read_page: Option<String>,
    #[serde(skip_serializing)]
    pub master_admin_user_id: Option<i64>,
    pub educational: bool,
    #[sea_orm(column_type = "Text", nullable)]
    #[serde(skip_serializing)]
    pub educational_organization: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    #[serde(skip_serializing)]
    pub educational_purpose: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub watchers_imported_at: Option<TimeDateTimeWithTimeZone>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::site_domain::Entity")]
    SiteDomain,
    #[sea_orm(
        belongs_to = "super::site_domain::Entity",
        from = "Column::PreferredDomain",
        to = "super::site_domain::Column::Domain",
        on_update = "NoAction",
        on_delete = "NoAction"
    )]
    SiteDomainPreferredDomain,
}

impl ActiveModelBehavior for ActiveModel {}

#[test]
fn domains_join_on_their_site_id() {
    use sea_orm::{DbBackend, JoinType, QuerySelect, QueryTrait};

    let statement = Entity::find()
        .select_only()
        .column(Column::SiteId)
        .join(JoinType::InnerJoin, Relation::SiteDomain.def())
        .build(DbBackend::Postgres);

    assert_eq!(
        statement.to_string(),
        r#"SELECT "site"."site_id" FROM "site" INNER JOIN "site_domain" ON "site"."site_id" = "site_domain"."site_id""#,
    );
}
