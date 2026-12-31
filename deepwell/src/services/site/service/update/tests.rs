/*
 * services/site/service/update/tests.rs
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

use super::*;
use crate::error::{ExnError, exn_any_error};
use crate::models::{alias, relation, user, user_username_history};
use crate::services::context::test_state::{sample_page, sample_site, sample_user};
use crate::services::settings::{
    EditorLayoutConfig, EditorLayoutPreset, ToolbarSettings,
    UpdateGoogleAnalyticsSettings, UpdateMembershipSettings,
};
use crate::services::site::EducationalUpgrade;
use crate::services::user::test_support::Script;
use crate::types::{AccessPolicy, License, RelationObjectType, RelationType, UserType};
use sea_orm::sea_query::prelude::serde_json::json;
use std::net::Ipv4Addr;
use time::OffsetDateTime;

const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const MASTER_ADMIN: i64 = 7;
const OFFSITE_ICON: &str = "https://example.com/icon.png";

fn site_user(slug: &str) -> user::Model {
    user::Model {
        user_type: UserType::Site,
        name: format!("site:{slug}"),
        slug: format!("site:{slug}"),
        ..sample_user(77)
    }
}

fn site_user_relation() -> relation::Model {
    relation::Model {
        relation_id: 3,
        relation_type: RelationType::SiteUser,
        dest_type: RelationObjectType::Site,
        dest_id: 1,
        from_type: RelationObjectType::User,
        from_id: 77,
        metadata: json!({}),
        created_by: 42,
        created_at: OffsetDateTime::UNIX_EPOCH,
        overwritten_by: None,
        overwritten_at: None,
        deleted_by: None,
        deleted_at: None,
    }
}

fn site_alias(slug: &str, target_id: i64) -> alias::Model {
    alias::Model {
        alias_id: 5,
        alias_type: AliasType::Site,
        created_at: OffsetDateTime::UNIX_EPOCH,
        created_by: 42,
        target_id,
        slug: str!(slug),
    }
}

fn renamed_site() -> SiteModel {
    SiteModel {
        slug: str!("new-site"),
        ..sample_site()
    }
}

fn locked(site: &SiteModel) -> Script {
    Script::default().redis(&[b":1\r\n"]).rows([site.clone()])
}

/// Up to the point where the site row is about to be written.
fn audited(site: &SiteModel) -> Script {
    locked(site)
        .value("event_id", 1i64)
        .rows([site_user_relation()])
}

fn with_site_user_update(script: Script, slug: &str) -> Script {
    script
        .rows([site_user(slug)])
        .rows([site_user(slug)])
        .value("event_id", 2i64)
        .rows([site_user(slug)])
}

async fn update(
    ctx: &ServiceContext<'_>,
    input: UpdateSiteBody,
    expected_settings_revision: Option<i64>,
) -> Result<SiteModel> {
    SiteService::update(
        ctx,
        Reference::Id(1),
        input,
        expected_settings_revision,
        MASTER_ADMIN,
        IP,
    )
    .await
}

async fn accepted(script: &Script, input: UpdateSiteBody) -> (SiteModel, Vec<String>) {
    let (site, sql) = script
        .run(async |ctx| update(ctx, input, Some(1)).await)
        .await;
    (site.unwrap(), sql)
}

/// Runs an update that must fail, and checks that it never writes the site row.
async fn refusal(script: Script, input: UpdateSiteBody) -> (ExnError, Vec<String>) {
    let (site, sql) = script
        .run(async |ctx| update(ctx, input, Some(1)).await)
        .await;
    assert!(!sql.iter().any(|sql| sql.starts_with(r#"UPDATE "site""#)));
    (site.unwrap_err(), sql)
}

fn caused_by(error: &ExnError, expected: &ErrorType) -> bool {
    exn_any_error(error, |cause| cause.error_type == *expected)
}

fn local_icon(name: &str) -> Maybe<Option<String>> {
    Maybe::Set(Some(format!("/local--files/start/{name}.png")))
}

fn every_setting() -> UpdateSiteBody {
    UpdateSiteBody {
        name: Maybe::Set(str!("New Name")),
        slug: Maybe::Set(str!("Test Site")),
        tagline: Maybe::Set(str!("Fresh tagline")),
        description: Maybe::Set(str!("About us")),
        locale: Maybe::Set(str!("de")),
        access_policy: Maybe::Set(AccessPolicy::Closed),
        default_page: Maybe::Set(str!("home")),
        welcome_page: Maybe::Set(str!("hello")),
        top_bar_page: Maybe::Set(str!("nav:top")),
        side_bar_page: Maybe::Set(str!("nav:side")),
        preferred_domain: Maybe::Unset,
        layout: Maybe::Set(Some(Layout::Wikidot)),
        license: Maybe::Set(License::CcBy40),
        forum_max_nest_level: Maybe::Set(10),
        favicon_source: local_icon("favicon"),
        ios_icon_source: local_icon("ios"),
        windows_tile_source: local_icon("tile"),
        google_analytics: Maybe::Set(UpdateGoogleAnalyticsSettings {
            enabled: true,
            profile: str!("UA-12-3"),
        }),
        toolbars: Maybe::Set(ToolbarSettings {
            top: false,
            bottom: false,
            promote: true,
        }),
        membership: Maybe::Set(UpdateMembershipSettings {
            application_enabled: true,
            password_enabled: true,
            password: Some(str!("join password")),
            application_passcode: Maybe::Set(Some(str!(" open sesame "))),
            application_decline_message: Maybe::Set(Some(str!("Not yet"))),
            minimum_age: Maybe::Set(Some(18)),
            application_cooldown_days: Maybe::Set(Some(7)),
            application_instructions: Maybe::Set(Some(str!("Say hello"))),
            required_read_page: Maybe::Set(Some(str!("System:Rules"))),
        }),
        ban_search_enabled: Maybe::Set(true),
        forum_enabled: Maybe::Set(false),
        mailto_enabled: Maybe::Set(true),
        forum_signatures_enabled: Maybe::Set(true),
        forum_allow_self_delete: Maybe::Set(true),
        forum_necropost_threshold_days: Maybe::Set(Some(1)),
        forum_necropost_block: Maybe::Set(true),
        forum_collapsible_word_limit: Maybe::Set(Some(1)),
        block_cross_site_includes: Maybe::Set(true),
        enable_legacy_includes: Maybe::Set(false),
        allow_ad_hoc_tags: Maybe::Set(false),
        enable_section_editing: Maybe::Set(false),
        enable_append_editing: Maybe::Set(true),
        enable_data_forms: Maybe::Set(false),
        page_tags_help_copy: Maybe::Set(Some(str!(" Use lowercase tags "))),
        initial_score: Maybe::Set(5),
        require_deletion_message: Maybe::Set(true),
        restrict_new_category_creation: Maybe::Set(true),
        exclude_deleted_user_votes: Maybe::Set(true),
        exclude_banned_user_votes: Maybe::Set(true),
        exclude_departed_user_votes: Maybe::Set(true),
        nice_score_easter_egg: Maybe::Set(true),
        custom_js_enabled: Maybe::Set(true),
        custom_js: Maybe::Set(Some(str!("console.log(1)"))),
        delete_fragments_with_parent: Maybe::Set(true),
        hide_individual_votes: Maybe::Set(true),
        karma_enabled: Maybe::Set(true),
        max_image_file_size_bytes: Maybe::Set(Some(1_048_576)),
        max_image_width: Maybe::Set(Some(800)),
        max_image_height: Maybe::Set(Some(600)),
        forum_summary_wrap_length: Maybe::Set(Some(500)),
        forum_post_wrap_length: Maybe::Set(Some(50)),
        hide_score_before_vote: Maybe::Set(true),
        self_vote_blocked_values: Maybe::Set(vec![1, -1, 1]),
        editor_layout: Maybe::Set(Some(EditorLayoutConfig {
            preset: EditorLayoutPreset::Compact,
            ..Default::default()
        })),
        deny_empty_pages: Maybe::Set(true),
        drafts_enabled: Maybe::Set(false),
        draft_expiry_days: Maybe::Set(Some(1)),
        draft_require_discard_confirm: Maybe::Set(true),
        educational_upgrade: Maybe::Unset,
    }
}

#[tokio::test]
async fn every_setting_is_stored_and_audited_with_its_previous_value() {
    let site = SiteModel {
        layout: Some(str!("wikijump")),
        ..sample_site()
    };
    let script = locked(&site)
        .rows([sample_page()])
        .rows([sample_page()])
        .value("event_id", 1i64)
        .rows([site_user_relation()])
        .rows([site.clone()]);
    let script = with_site_user_update(script, "test-site");
    let (_, sql) = accepted(&script, every_setting()).await;

    assert!(sql[1].contains(r#""page"."slug" = 'home' AND "page"."site_id" = 1"#));
    assert!(sql[2].contains(r#""page"."slug" = 'hello' AND "page"."site_id" = 1"#));

    let audit = &sql[3];
    let written = &sql[5];
    assert!(audit.contains("'site.update'"));
    let (previous, changed) = audit.split_once("}', '{").unwrap();
    for (field, old, new, stored) in [
        ("name", r#""Test Site""#, r#""New Name""#, "'New Name'"),
        ("tagline", r#""""#, r#""Fresh tagline""#, "'Fresh tagline'"),
        ("description", r#""""#, r#""About us""#, "'About us'"),
        (
            "license",
            r#""cc-by-sa-4.0""#,
            r#""cc-by-4.0""#,
            "'cc-by-4.0'",
        ),
        ("locale", r#""en""#, r#""de""#, "'de'"),
        ("access_policy", r#""open""#, r#""closed""#, "'closed'"),
        ("default_page", r#""start""#, r#""home""#, "'home'"),
        (
            "welcome_page",
            r#""system:welcome""#,
            r#""hello""#,
            "'hello'",
        ),
        ("top_bar_page", r#""nav:top""#, r#""nav:top""#, "'nav:top'"),
        (
            "side_bar_page",
            r#""nav:side""#,
            r#""nav:side""#,
            "'nav:side'",
        ),
        (
            "favicon_source",
            "null",
            r#""/local--files/start/favicon.png""#,
            "'/local--files/start/favicon.png'",
        ),
        (
            "ios_icon_source",
            "null",
            r#""/local--files/start/ios.png""#,
            "'/local--files/start/ios.png'",
        ),
        (
            "windows_tile_source",
            "null",
            r#""/local--files/start/tile.png""#,
            "'/local--files/start/tile.png'",
        ),
        ("layout", r#""wikijump""#, r#""wikidot""#, "'wikidot'"),
        ("forum_max_nest_level", "3", "10", "10"),
        ("google_analytics_enabled", "false", "true", "TRUE"),
        (
            "google_analytics_profile",
            "null",
            r#""UA-12-3""#,
            "'UA-12-3'",
        ),
        ("show_top_toolbar", "true", "false", "FALSE"),
        ("show_bottom_toolbar", "true", "false", "FALSE"),
        ("promote_on_other_sites", "false", "true", "TRUE"),
        ("membership_by_application", "false", "true", "TRUE"),
        ("membership_by_password", "false", "true", "TRUE"),
        (
            "membership_application_decline_message",
            "null",
            r#""Not yet""#,
            "'Not yet'",
        ),
        ("membership_minimum_age", "null", "18", "18"),
        ("membership_application_cooldown_days", "null", "7", "7"),
        (
            "membership_application_instructions",
            "null",
            r#""Say hello""#,
            "'Say hello'",
        ),
        (
            "membership_required_read_page",
            "null",
            r#""system:rules""#,
            "'system:rules'",
        ),
        ("ban_search_enabled", "false", "true", "TRUE"),
        ("block_cross_site_includes", "false", "true", "TRUE"),
        ("enable_legacy_includes", "true", "false", "FALSE"),
        ("allow_ad_hoc_tags", "true", "false", "FALSE"),
        ("require_deletion_message", "false", "true", "TRUE"),
        ("restrict_new_category_creation", "false", "true", "TRUE"),
        ("enable_section_editing", "true", "false", "FALSE"),
        ("enable_append_editing", "false", "true", "TRUE"),
        ("enable_data_forms", "true", "false", "FALSE"),
        ("custom_js_enabled", "false", "true", "TRUE"),
        (
            "custom_js",
            "null",
            r#""console.log(1)""#,
            "'console.log(1)'",
        ),
        (
            "page_tags_help_copy",
            "null",
            r#""Use lowercase tags""#,
            "'Use lowercase tags'",
        ),
        ("hide_individual_votes", "false", "true", "TRUE"),
        ("karma_enabled", "false", "true", "TRUE"),
        ("max_image_file_size_bytes", "null", "1048576", "1048576"),
        ("max_image_width", "null", "800", "800"),
        ("max_image_height", "null", "600", "600"),
        ("forum_summary_wrap_length", "null", "500", "500"),
        ("forum_post_wrap_length", "null", "50", "50"),
        ("hide_score_before_vote", "false", "true", "TRUE"),
        ("self_vote_blocked_values", "[]", "[-1,1]", "ARRAY [-1,1]"),
        ("forum_enabled", "true", "false", "FALSE"),
        ("mailto_enabled", "false", "true", "TRUE"),
        ("forum_signatures_enabled", "false", "true", "TRUE"),
        ("forum_allow_self_delete", "false", "true", "TRUE"),
        ("forum_necropost_threshold_days", "null", "1", "1"),
        ("forum_necropost_block", "false", "true", "TRUE"),
        ("forum_collapsible_word_limit", "null", "1", "1"),
        ("initial_score", "0", "5", "5"),
        ("exclude_deleted_user_votes", "false", "true", "TRUE"),
        ("exclude_banned_user_votes", "false", "true", "TRUE"),
        ("exclude_departed_user_votes", "false", "true", "TRUE"),
        ("nice_score_easter_egg", "false", "true", "TRUE"),
        ("delete_fragments_with_parent", "false", "true", "TRUE"),
        ("deny_empty_pages", "false", "true", "TRUE"),
        ("drafts_enabled", "true", "false", "FALSE"),
        ("draft_expiry_days", "null", "1", "1"),
        ("draft_require_discard_confirm", "false", "true", "TRUE"),
    ] {
        assert!(previous.contains(&format!(r#""{field}":{old}"#)), "{field}");
        assert!(changed.contains(&format!(r#""{field}":{new}"#)), "{field}");
        assert!(
            written.contains(&format!(r#""{field}" = {stored}"#)),
            "{field}",
        );
    }

    for field in [
        "membership_password_configured",
        "membership_application_passcode_configured",
        "editor_layout_configured",
    ] {
        assert!(previous.contains(&format!(r#""{field}":false"#)), "{field}");
        assert!(changed.contains(&format!(r#""{field}":true"#)), "{field}");
    }
    assert!(written.contains(r#""membership_password_hash" = '$argon2id$"#));
    assert!(written.contains(r#""membership_application_passcode" = 'open sesame'"#));
    assert!(written.contains(r#""editor_layout" = '{"#));
    assert!(written.contains(r#""preset":"compact""#));
    for secret in ["open sesame", "join password", "argon2id"] {
        assert!(!audit.contains(secret), "{secret}");
    }
    assert!(!written.contains("join password"));

    assert!(written.contains(r#""settings_revision" = 2"#));
    assert!(!written.contains(r#""slug" = "#));
    assert!(written.contains(r#"WHERE "site"."site_id" = 1"#));
    assert!(sql[9].contains(r#""biography" = 'About us'"#));
    assert!(sql[9].contains(r#""locales" = ARRAY ['de']"#));
    assert!(script.redis_commands().is_empty());
}

#[tokio::test]
async fn optional_settings_can_be_cleared() {
    let site = SiteModel {
        layout: Some(str!("wikidot")),
        preferred_domain: Some(str!("example.com")),
        google_analytics_enabled: true,
        google_analytics_profile: Some(str!("UA-12-3")),
        membership_password_hash: Some(str!("stored-hash")),
        custom_js: Some(str!("console.log(1)")),
        editor_layout: Some(json!({})),
        ..sample_site()
    };
    let input = UpdateSiteBody {
        forum_max_nest_level: Maybe::Set(0),
        layout: Maybe::Set(None),
        preferred_domain: Maybe::Set(None),
        favicon_source: Maybe::Set(None),
        ios_icon_source: Maybe::Set(None),
        windows_tile_source: Maybe::Set(None),
        google_analytics: Maybe::Set(UpdateGoogleAnalyticsSettings::default()),
        membership: Maybe::Set(UpdateMembershipSettings {
            password_enabled: true,
            application_passcode: Maybe::Set(None),
            application_decline_message: Maybe::Set(Some(str!("  "))),
            minimum_age: Maybe::Set(None),
            application_cooldown_days: Maybe::Set(None),
            application_instructions: Maybe::Set(None),
            required_read_page: Maybe::Set(None),
            ..Default::default()
        }),
        page_tags_help_copy: Maybe::Set(Some(str!("  "))),
        custom_js: Maybe::Set(None),
        editor_layout: Maybe::Set(None),
        forum_summary_wrap_length: Maybe::Set(Some(0)),
        forum_post_wrap_length: Maybe::Set(None),
        forum_necropost_threshold_days: Maybe::Set(None),
        forum_collapsible_word_limit: Maybe::Set(None),
        draft_expiry_days: Maybe::Set(None),
        ..Default::default()
    };
    let script = audited(&site).rows([site.clone()]);
    let script = with_site_user_update(script, "test-site");
    let (_, sql) = accepted(&script, input).await;

    let (previous, changed) = sql[1].split_once("}', '{").unwrap();
    for (field, old) in [
        ("layout", r#""wikidot""#),
        ("preferred_domain", r#""example.com""#),
        ("google_analytics_profile", r#""UA-12-3""#),
        ("custom_js", r#""console.log(1)""#),
    ] {
        assert!(previous.contains(&format!(r#""{field}":{old}"#)), "{field}");
        assert!(changed.contains(&format!(r#""{field}":null"#)), "{field}");
    }
    assert!(previous.contains(r#""membership_password_configured":true"#));
    assert!(changed.contains(r#""membership_password_configured":true"#));
    assert!(previous.contains(r#""editor_layout_configured":true"#));
    assert!(changed.contains(r#""editor_layout_configured":false"#));

    for column in [
        "layout",
        "preferred_domain",
        "favicon_source",
        "ios_icon_source",
        "windows_tile_source",
        "google_analytics_profile",
        "membership_application_passcode",
        "membership_application_decline_message",
        "membership_minimum_age",
        "membership_application_cooldown_days",
        "membership_application_instructions",
        "membership_required_read_page",
        "page_tags_help_copy",
        "custom_js",
        "editor_layout",
        "forum_summary_wrap_length",
        "forum_post_wrap_length",
        "forum_necropost_threshold_days",
        "forum_collapsible_word_limit",
        "draft_expiry_days",
    ] {
        assert!(
            sql[3].contains(&format!(r#""{column}" = NULL"#)),
            "{column}"
        );
    }
    assert!(sql[3].contains(r#""membership_by_password" = TRUE"#));
    assert!(sql[3].contains(r#""forum_max_nest_level" = 0"#));
    assert!(!sql[3].contains("membership_password_hash\" ="));
    assert_eq!(script.redis_commands(), ["DEL site_domain:1"]);
}

#[tokio::test]
async fn stale_revision_is_refused_before_anything_is_written() {
    let input = UpdateSiteBody {
        name: Maybe::Set(str!("New Name")),
        ..Default::default()
    };
    let (site, sql) = locked(&sample_site())
        .run(async |ctx| update(ctx, input, Some(0)).await)
        .await;
    let error = site.unwrap_err();
    assert_eq!(error.error_type, ErrorType::BadRequest);
    assert!(error.message.contains("current revision is 1"));
    assert!(sql[0].ends_with("FOR UPDATE"));
}

#[tokio::test]
async fn missing_site_is_reported() {
    let (error, _) =
        refusal(Script::default().no_rows(), UpdateSiteBody::default()).await;
    assert_eq!(error.error_type, ErrorType::Site);
    assert!(caused_by(&error, &ErrorType::SiteNotFound));
}

fn upgrade(organization: &str, purpose: &str) -> UpdateSiteBody {
    UpdateSiteBody {
        educational_upgrade: Maybe::Set(EducationalUpgrade {
            organization: str!(organization),
            purpose: str!(purpose),
        }),
        ..Default::default()
    }
}

fn site_of_master_admin() -> SiteModel {
    SiteModel {
        master_admin_user_id: Some(MASTER_ADMIN),
        ..sample_site()
    }
}

#[tokio::test]
async fn master_administrator_makes_a_site_educational() {
    let site = site_of_master_admin();
    let script = audited(&site).rows([site.clone()]);
    let script = with_site_user_update(script, "test-site");
    let (_, sql) = accepted(&script, upgrade("School", "Lessons")).await;
    assert!(sql[1].contains(r#"'{"educational":false}', '{"educational":true}'"#));
    for column in [
        r#""educational" = TRUE"#,
        r#""educational_organization" = 'School'"#,
        r#""educational_purpose" = 'Lessons'"#,
    ] {
        assert!(sql[3].contains(column), "{column}");
    }
}

#[tokio::test]
async fn educational_upgrade_is_refused_without_writing() {
    let educational = SiteModel {
        educational: true,
        ..site_of_master_admin()
    };
    let site_of_another_admin = SiteModel {
        master_admin_user_id: Some(MASTER_ADMIN + 1),
        ..sample_site()
    };
    for (site, organization, purpose, expected) in [
        (
            sample_site(),
            "School",
            "Lessons",
            ErrorType::PermissionDenied,
        ),
        (
            site_of_another_admin,
            "School",
            "Lessons",
            ErrorType::PermissionDenied,
        ),
        (educational, "School", "Lessons", ErrorType::BadRequest),
        (
            site_of_master_admin(),
            " ",
            "Lessons",
            ErrorType::BadRequest,
        ),
        (site_of_master_admin(), "School", "", ErrorType::BadRequest),
    ] {
        let (error, _) = refusal(locked(&site), upgrade(organization, purpose)).await;
        assert_eq!(error.error_type, expected);
    }
}

fn membership(settings: UpdateMembershipSettings) -> UpdateSiteBody {
    UpdateSiteBody {
        membership: Maybe::Set(settings),
        ..Default::default()
    }
}

#[tokio::test]
async fn invalid_membership_settings_are_refused_before_the_audit_event() {
    for settings in [
        UpdateMembershipSettings {
            password_enabled: true,
            ..Default::default()
        },
        UpdateMembershipSettings {
            application_passcode: Maybe::Set(Some("x".repeat(201))),
            ..Default::default()
        },
        UpdateMembershipSettings {
            application_decline_message: Maybe::Set(Some("x".repeat(100_000))),
            ..Default::default()
        },
        UpdateMembershipSettings {
            minimum_age: Maybe::Set(Some(0)),
            ..Default::default()
        },
        UpdateMembershipSettings {
            application_cooldown_days: Maybe::Set(Some(0)),
            ..Default::default()
        },
        UpdateMembershipSettings {
            application_instructions: Maybe::Set(Some("x".repeat(4_001))),
            ..Default::default()
        },
        UpdateMembershipSettings {
            required_read_page: Maybe::Set(Some(str!("***"))),
            ..Default::default()
        },
    ] {
        let (error, _) = refusal(locked(&sample_site()), membership(settings)).await;
        assert_eq!(error.error_type, ErrorType::BadRequest);
    }
}

#[tokio::test]
async fn invalid_settings_are_refused_before_the_audit_event() {
    let offsite = || Maybe::Set(Some(str!(OFFSITE_ICON)));
    for (input, reason) in [
        (
            UpdateSiteBody {
                google_analytics: Maybe::Set(UpdateGoogleAnalyticsSettings {
                    enabled: true,
                    profile: String::new(),
                }),
                ..Default::default()
            },
            "Google Analytics profile",
        ),
        (
            UpdateSiteBody {
                favicon_source: offsite(),
                ..Default::default()
            },
            "favicon source",
        ),
        (
            UpdateSiteBody {
                ios_icon_source: offsite(),
                ..Default::default()
            },
            "iOS icon source",
        ),
        (
            UpdateSiteBody {
                windows_tile_source: offsite(),
                ..Default::default()
            },
            "Windows tile source",
        ),
        (
            UpdateSiteBody {
                forum_max_nest_level: Maybe::Set(-1),
                ..Default::default()
            },
            "forum max_nest_level",
        ),
        (
            UpdateSiteBody {
                forum_max_nest_level: Maybe::Set(11),
                ..Default::default()
            },
            "forum max_nest_level",
        ),
        (
            UpdateSiteBody {
                default_page: Maybe::Set(String::new()),
                ..Default::default()
            },
            "default page",
        ),
        (
            UpdateSiteBody {
                page_tags_help_copy: Maybe::Set(Some("x".repeat(4_001))),
                ..Default::default()
            },
            "page tags help copy",
        ),
        (
            UpdateSiteBody {
                forum_summary_wrap_length: Maybe::Set(Some(49)),
                ..Default::default()
            },
            "forum_summary_wrap_length",
        ),
        (
            UpdateSiteBody {
                forum_post_wrap_length: Maybe::Set(Some(100_001)),
                ..Default::default()
            },
            "forum_post_wrap_length",
        ),
        (
            UpdateSiteBody {
                self_vote_blocked_values: Maybe::Set(vec![0]),
                ..Default::default()
            },
            "invalid self-vote",
        ),
        (
            UpdateSiteBody {
                editor_layout: Maybe::Set(Some(EditorLayoutConfig {
                    toolbar_operations: Some(vec![str!("launch-rocket")]),
                    ..Default::default()
                })),
                ..Default::default()
            },
            "unknown editor toolbar operation",
        ),
    ] {
        let (error, _) = refusal(locked(&sample_site()), input).await;
        assert_eq!(error.error_type, ErrorType::BadRequest, "{reason}");
        assert!(error.message.contains(reason), "{}", error.message);
    }

    let (error, _) = refusal(
        locked(&sample_site()),
        UpdateSiteBody {
            custom_js: Maybe::Set(Some(str!("</script>"))),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(error.error_type, ErrorType::Site);
    assert!(caused_by(&error, &ErrorType::BadRequest));
}

#[tokio::test]
async fn default_and_welcome_pages_must_exist() {
    for input in [
        UpdateSiteBody {
            default_page: Maybe::Set(str!("missing")),
            ..Default::default()
        },
        UpdateSiteBody {
            welcome_page: Maybe::Set(str!("missing")),
            ..Default::default()
        },
    ] {
        let script = locked(&sample_site()).no_rows();
        let (error, sql) = refusal(script, input).await;
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(sql[1].contains(r#""page"."slug" = 'missing'"#));
    }
}

#[tokio::test]
async fn values_out_of_range_never_reach_the_site_row() {
    for (input, reason) in [
        (
            UpdateSiteBody {
                forum_necropost_threshold_days: Maybe::Set(Some(0)),
                ..Default::default()
            },
            "forum_necropost_threshold_days must be greater than zero",
        ),
        (
            UpdateSiteBody {
                forum_collapsible_word_limit: Maybe::Set(Some(0)),
                ..Default::default()
            },
            "forum_collapsible_word_limit must be greater than zero",
        ),
        (
            UpdateSiteBody {
                draft_expiry_days: Maybe::Set(Some(0)),
                ..Default::default()
            },
            "draft_expiry_days must be greater than zero",
        ),
    ] {
        let (error, _) = refusal(audited(&sample_site()), input).await;
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert_eq!(error.message, reason);
    }

    let (error, _) = refusal(
        audited(&sample_site()),
        UpdateSiteBody {
            locale: Maybe::Set(str!("tlh")),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        error.error_type,
        ErrorType::LocaleInvalid {
            locale: str!("tlh"),
        },
    );
}

fn preferring(domain: &str) -> UpdateSiteBody {
    UpdateSiteBody {
        preferred_domain: Maybe::Set(Some(str!(domain))),
        ..Default::default()
    }
}

#[tokio::test]
async fn preferred_domain_must_be_a_custom_domain_of_the_site() {
    let site = sample_site();
    let script = audited(&site).rows([site.clone()]).rows([site.clone()]);
    let script = with_site_user_update(script, "test-site");
    let (_, sql) = accepted(&script, preferring("Example.COM.")).await;
    assert!(sql[3].contains(r#""site_domain"."domain" = 'example.com'"#));
    assert!(sql[4].contains(r#""preferred_domain" = 'example.com'"#));
    assert_eq!(script.redis_commands(), ["DEL site_domain:1"]);

    let other_site = SiteModel {
        site_id: 2,
        ..sample_site()
    };
    for (script, expected) in [
        (
            audited(&site).rows([other_site]),
            ErrorType::CustomDomainWrongSite,
        ),
        (audited(&site).no_rows(), ErrorType::CustomDomainNotFound),
    ] {
        let (error, _) = refusal(script, preferring("example.com")).await;
        assert_eq!(error.error_type, expected);
    }

    let default_site = SiteModel {
        slug: str!("www"),
        ..sample_site()
    };
    let (error, _) = refusal(audited(&default_site), preferring("example.com")).await;
    assert_eq!(error.error_type, ErrorType::BadRequest);
}

#[tokio::test]
async fn domain_cache_failure_is_reported() {
    let site = sample_site();
    let (updated, _) = audited(&site)
        .rows([site.clone()])
        .rows([site.clone()])
        .redis(&[b"-ERR offline\r\n"])
        .run(async |ctx| update(ctx, preferring("example.com"), None).await)
        .await;
    let error = updated.unwrap_err();
    assert_eq!(error.error_type, ErrorType::Site);
    assert!(caused_by(&error, &ErrorType::RedisQuery));
}

fn renaming_to(slug: &str) -> UpdateSiteBody {
    UpdateSiteBody {
        slug: Maybe::Set(str!(slug)),
        ..Default::default()
    }
}

fn user_rename(script: Script) -> Script {
    script
        .rows([site_user("test-site")])
        .rows([site_user("test-site")])
        .value("event_id", 2i64)
        .no_rows()
        .value("slug", "somebody-else")
        .no_rows()
        .no_rows()
        .rows([user_username_history::Model {
            history_id: 1,
            user_id: 77,
            previous_name: str!("site:test-site"),
            previous_slug: str!("site:test-site"),
            new_name: str!("site:new-site"),
            new_slug: str!("site:new-site"),
            changed_by: 77,
            changed_at: OffsetDateTime::UNIX_EPOCH,
        }])
        .no_rows()
        .rows([site_user("test-site")])
        .value("alias_id", 6i64)
        .rows([site_user("test-site")])
}

fn rename() -> Script {
    let site_rename = audited(&sample_site())
        .no_rows()
        .no_rows()
        .value("expr", 1i32)
        .value("alias_id", 5i64)
        .rows([renamed_site()]);
    user_rename(site_rename)
        .rows([site_alias("test-site", 1)])
        .no_rows()
        .no_rows()
        .rows([renamed_site()])
}

#[tokio::test]
async fn rename_keeps_the_old_slug_as_an_alias_and_renames_the_site_user() {
    let script = rename();
    let (site, sql) = accepted(&script, renaming_to("New Site")).await;
    assert_eq!(site.slug, "new-site");
    assert!(sql[3].contains(
        r#""site"."slug" = 'new-site' AND "site"."deleted_at" IS NULL AND "site"."site_id" <> 1"#
    ));
    assert!(sql[4].contains(r#""alias"."slug" = 'new-site'"#));
    assert!(sql[6].starts_with(r#"INSERT INTO "alias""#));
    assert!(sql[6].contains("7, 1, 'test-site'"), "{}", sql[6]);
    assert!(sql[7].contains(r#""slug" = 'new-site'"#));
    assert!(sql[19].starts_with(r#"UPDATE "user""#));
    assert!(sql[19].contains(r#""name" = 'site:new-site'"#));
    assert_eq!(script.redis_commands(), ["DEL site_domain:1"]);
}

#[tokio::test]
async fn rename_reports_database_failures() {
    const AUDIT: usize = 1;
    const OLD_SLUG_CHECK: [usize; 2] = [20, 21];

    let script = rename();
    for index in 0..24 {
        let mut failing = script.failing_at(index);
        // Both slugs are checked together, so a failure of the first lets the second one through.
        if OLD_SLUG_CHECK.contains(&index) {
            failing = failing.no_rows().no_rows();
        }
        let (site, _) = failing
            .run(async |ctx| update(ctx, renaming_to("new-site"), None).await)
            .await;
        let expected = if index == AUDIT {
            ErrorType::AuditLog
        } else {
            ErrorType::Site
        };
        assert_eq!(site.unwrap_err().error_type, expected, "{index}");
    }
}

#[tokio::test]
async fn unusable_slugs_are_refused_without_touching_aliases() {
    for (slug, expected) in [
        ("!!!", ErrorType::SiteSlugEmpty),
        ("pentest:x", ErrorType::BadRequest),
        ("dns", ErrorType::BadRequest),
        ("support", ErrorType::BadRequest),
    ] {
        let (error, sql) = refusal(audited(&sample_site()), renaming_to(slug)).await;
        assert_eq!(error.error_type, ErrorType::Site, "{slug}");
        assert!(caused_by(&error, &expected), "{slug}");
        assert!(!sql.iter().any(|sql| sql.contains(r#""alias""#)));
    }
}

#[tokio::test]
async fn slug_held_by_another_site_is_refused_without_touching_aliases() {
    let other_site = SiteModel {
        site_id: 2,
        ..renamed_site()
    };
    let reserved_site = SiteModel {
        slug: str!("acme"),
        ..sample_site()
    };
    for script in [
        audited(&sample_site()).rows([other_site]),
        audited(&sample_site())
            .no_rows()
            .rows([site_alias("new-site", 2)]),
        audited(&reserved_site)
            .no_rows()
            .rows([site_alias("new-site", 1)]),
    ] {
        let (error, sql) = refusal(script, renaming_to("new-site")).await;
        assert_eq!(error.error_type, ErrorType::Site);
        assert!(caused_by(&error, &ErrorType::SiteExists));
        assert!(sql[3..].iter().all(|sql| sql.starts_with("SELECT")));
    }
}

#[tokio::test]
async fn returning_to_an_old_slug_swaps_it_with_the_current_one() {
    let script = audited(&sample_site())
        .no_rows()
        .rows([site_alias("new-site", 1)])
        .affected(1)
        .value("alias_id", 6i64)
        .rows([sample_site()]);
    let script = with_site_user_update(script, "new-site");
    let (_, sql) = accepted(&script, renaming_to("new-site")).await;
    assert!(sql[5].starts_with(r#"DELETE FROM "alias" WHERE "alias"."alias_id" = 5"#));
    assert!(sql[6].starts_with(r#"INSERT INTO "alias""#));
    assert!(sql[6].contains("7, 1, 'test-site'"), "{}", sql[6]);
    assert!(sql[7].contains(r#""slug" = 'new-site'"#));
}

#[tokio::test]
async fn reserved_slug_is_released_without_leaving_an_alias() {
    let reserved_site = SiteModel {
        slug: str!("acme"),
        ..sample_site()
    };
    let script = audited(&reserved_site)
        .no_rows()
        .no_rows()
        .rows([reserved_site.clone()]);
    let script = with_site_user_update(script, "new-site");
    let (_, sql) = accepted(&script, renaming_to("new-site")).await;
    assert!(sql[5].starts_with(r#"UPDATE "site""#));
    assert!(sql[5].contains(r#""slug" = 'new-site'"#));
    assert!(
        !sql.iter()
            .any(|sql| sql.starts_with("INSERT INTO \"alias\""))
    );
}

fn wider_effects() -> Script {
    let updated = SiteModel {
        membership_minimum_age: Some(18),
        block_cross_site_includes: true,
        ..sample_site()
    };
    let script = audited(&sample_site())
        .rows([updated])
        .no_rows()
        .no_rows()
        .no_rows();
    with_site_user_update(script, "test-site")
}

fn wider_change() -> UpdateSiteBody {
    UpdateSiteBody {
        block_cross_site_includes: Maybe::Set(true),
        top_bar_page: Maybe::Set(str!("nav:other")),
        ..membership(UpdateMembershipSettings {
            minimum_age: Maybe::Set(Some(18)),
            ..Default::default()
        })
    }
}

#[tokio::test]
async fn bans_includes_and_navigation_follow_the_changed_settings() {
    let (_, sql) = accepted(&wider_effects(), wider_change()).await;
    assert!(sql[4].contains(r#"FROM "relation""#));
    assert!(sql[4].contains(r#""relation"."relation_type" IN ('ban', 'site-ban')"#));
    assert!(sql[4].contains(r#""relation"."dest_id" = 1"#));
    assert!(sql[5].contains(r#""page"."site_id" <> 1"#));
    assert!(sql[5].contains(r#""page_connection""#));
    assert!(sql[6].contains(r#""page_category"."top_bar_page" IS NULL"#));
    assert!(!sql[6].contains("side_bar_page"));
}

#[tokio::test]
async fn failures_while_applying_wider_effects_are_reported() {
    let script = wider_effects();
    for (index, expected) in [
        ErrorType::Site,
        ErrorType::AuditLog,
        ErrorType::Site,
        ErrorType::Site,
        ErrorType::Site,
        ErrorType::PageOutdater,
        ErrorType::Site,
        ErrorType::Site,
        ErrorType::Site,
        ErrorType::Site,
        ErrorType::Site,
    ]
    .into_iter()
    .enumerate()
    {
        let (site, _) = script
            .failing_at(index)
            .run(async |ctx| update(ctx, wider_change(), None).await)
            .await;
        assert_eq!(site.unwrap_err().error_type, expected, "{index}");
    }
}
