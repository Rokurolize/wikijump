/*
 * services/membership/service/tests.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::super::structs::{
    JoinActorState, JoinModuleState, MembershipApplicationData,
    MembershipApplicationOutcome, MembershipApplicationStatus,
    MembershipApplicationUserHistory, MembershipApplicationView, MembershipPolicy,
};
use super::*;
use crate::constants::SYSTEM_IP_ADDRESS;
use crate::models::site::Model as SiteModel;
use crate::models::{audit_log, relation, role, role_permission};
use crate::services::ServiceContext;
use crate::services::context::RequestContext;
use crate::services::context::test_state::{
    sample_page, sample_revision, sample_site, sample_text, sample_user,
    state_with_database,
};
use crate::services::relation::{
    SiteBanData, SiteMemberAccepted, SiteMemberData, SiteMemberRemovalKind,
    SiteMemberStoredMetadata,
};
use crate::services::render::MembershipActionRegistry;
use crate::services::user::test_support::Script;
use crate::types::{Action, Reference, RelationObjectType, RelationType, Resource};
use sea_orm::{DbBackend, MockDatabase, TransactionTrait};
use serde::Serialize;
use std::fmt::Debug;
use std::net::{IpAddr, Ipv4Addr};
use std::ops::Range;
use time::{Date, Duration, Month, OffsetDateTime};

pub(super) const IP: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
pub(super) const USER: i64 = 42;

const CONTROLS_SOURCE: &str = concat!(
    "[[module Join]]\n",
    "[[module MembershipApply]]\n",
    "[[module MembershipByPassword]]\n",
    "[[module MembershipEmailInvitation]]\n",
);
const CONTROLS_HTML: &str = concat!(
    r#"<a onclick="WIKIDOT.page.listeners.join(event, 'unified')">Join</a>"#,
    r#"<input id="mba-apply"><input id="mbp-apply">"#,
    r#"<a onclick="WIKIDOT.modules.MembershipEmailInvitationModule.listeners.accept()">"#,
);

/// The fingerprint a browser receives for the first control of `kind` on the sample page.
pub(super) fn fingerprint(kind: &str) -> String {
    MembershipActionRegistry::from_wikidot_source(CONTROLS_SOURCE)
        .browser_actions_for_saved_wikidot_html(CONTROLS_HTML, 10, 20)
        .iter()
        .map(|action| serde_json::to_value(action).unwrap())
        .find(|action| action["type"] == kind)
        .unwrap()["fingerprint"]
        .as_str()
        .unwrap()
        .to_owned()
}

pub(super) fn renderer_request() -> RequestContext {
    RequestContext {
        user_id: Some(USER),
        site_id: Some(1),
        page_reference: Some(Reference::Id(10)),
        ..Default::default()
    }
}

pub(super) fn site_role(role_id: i64, name: &str) -> role::Model {
    role::Model {
        role_id,
        site_id: 1,
        name: name.to_owned(),
        description: String::new(),
        from_wikidot: false,
        is_virtual: false,
        require_mfa: false,
        parent_role_id: None,
        revision: 0,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: None,
    }
}

pub(super) fn page_grant(action: Action) -> role_permission::Model {
    role_permission::Model {
        permission_id: 1,
        role_id: 2,
        site_id: 1,
        resource_type: Resource::Page,
        resource_category_id: None,
        action,
    }
}

/// The nine statements that let a signed-in visitor through the page's view permission.
pub(super) fn viewer() -> Script {
    Script::default()
        .request(renderer_request())
        .rows([sample_page()])
        .rows([sample_page()])
        .no_rows()
        .no_rows()
        .rows([site_role(2, "registered")])
        .no_rows()
        .rows([page_grant(Action::View)])
        .rows([sample_site()])
        .no_rows()
}

/// The thirteen statements that authorize a membership control on the sample page of `site`.
pub(super) fn renderer_action(site: SiteModel) -> Script {
    viewer()
        .rows([site])
        .rows([sample_page()])
        .rows([sample_revision()])
        .rows([sample_text(CONTROLS_SOURCE)])
}

/// Adds the six statements that make the user a member of a site.
pub(super) fn admitting(script: Script) -> Script {
    script
        .no_rows()
        .rows([sample_user(USER)])
        .no_rows()
        .no_rows()
        .rows([member(3, USER)])
        .value("event_id", 1i64)
}

pub(super) fn active_relation(
    relation_id: i64,
    relation_type: RelationType,
    user_id: i64,
    metadata: &impl Serialize,
) -> relation::Model {
    let metadata = serde_json::to_value(metadata).unwrap();
    relation::Model {
        deleted_by: None,
        deleted_at: None,
        ..site_relation(relation_id, relation_type, user_id, metadata)
    }
}

pub(super) fn member(relation_id: i64, user_id: i64) -> relation::Model {
    let metadata = SiteMemberData {
        accepted: SiteMemberAccepted::SelfJoined,
    };
    active_relation(relation_id, RelationType::SiteMember, user_id, &metadata)
}

pub(super) fn site_ban(user_id: i64, banned_until: Option<Date>) -> relation::Model {
    let metadata = SiteBanData {
        banned_until,
        public_reason: str!("too young"),
        private_reason: str!("age check"),
        age_requirement_ban: true,
    };
    active_relation(5, RelationType::SiteBan, user_id, &metadata)
}

pub(super) fn application_data(
    status: MembershipApplicationStatus,
) -> MembershipApplicationData {
    MembershipApplicationData {
        status,
        comment: str!("first attempt"),
        reply: None,
        submitted_at: Some(OffsetDateTime::UNIX_EPOCH),
        reviewed_at: Some(OffsetDateTime::UNIX_EPOCH),
        reviewed_by: Some(9),
        previously_banned: true,
        prior_ban_count: 2,
    }
}

pub(super) fn active_application(status: MembershipApplicationStatus) -> relation::Model {
    let data = application_data(status);
    active_relation(8, RelationType::SiteApplication, USER, &data)
}

/// The statements that changed stored data, apart from the attempt counter.
pub(super) fn writes(sql: &[String]) -> Vec<&str> {
    sql.iter()
        .map(|sql| sql.trim_start())
        .filter(|sql| !sql.starts_with("SELECT") && !sql.starts_with("WITH"))
        .filter(|sql| !sql.contains("action_throttle"))
        .collect()
}

/// Checks that a database failure at each statement of a range stops the call there and surfaces as the type given for that range.
pub(super) async fn assert_failures<T: Debug>(
    script: &Script,
    expected: impl IntoIterator<Item = (Range<usize>, ErrorType)>,
    call: impl AsyncFn(&ServiceContext<'_>) -> Result<T>,
) {
    for (statements, expected) in expected {
        for index in statements {
            let (output, _) = script.failing_at(index).run(&call).await;
            assert_eq!(output.unwrap_err().error_type, expected, "{index}");
        }
    }
}

#[test]
fn join_visibility_is_table_driven_and_fail_closed() {
    for (actor, expected) in [
        (JoinActorState::Anonymous, JoinModuleState::Show),
        (JoinActorState::Eligible, JoinModuleState::Show),
        (JoinActorState::Invited, JoinModuleState::Show),
        (JoinActorState::Pending, JoinModuleState::Hidden),
        (JoinActorState::Member, JoinModuleState::Hidden),
        (JoinActorState::Banned, JoinModuleState::Hidden),
        (JoinActorState::Admin, JoinModuleState::Hidden),
    ] {
        assert_eq!(MembershipService::join_module_state(actor), expected);
    }
}

fn site_for_policy(
    from_wikidot: bool,
    by_application: bool,
    by_password: bool,
    deleted: bool,
) -> SiteModel {
    SiteModel {
        site_id: 1,
        created_at: time::OffsetDateTime::UNIX_EPOCH,
        updated_at: None,
        deleted_at: deleted.then_some(time::OffsetDateTime::UNIX_EPOCH),
        from_wikidot,
        access_policy: crate::types::AccessPolicy::Open,
        slug: "policy-test".to_owned(),
        name: "policy-test".to_owned(),
        tagline: String::new(),
        description: String::new(),
        locale: "en".to_owned(),
        default_page: "main".to_owned(),
        top_bar_page: "nav:top".to_owned(),
        side_bar_page: "nav:side".to_owned(),
        preferred_domain: None,
        layout: None,
        license: crate::types::License::CcBySa30,
        forum_max_nest_level: 10,
        favicon_source: None,
        ios_icon_source: None,
        windows_tile_source: None,
        settings_revision: 0,
        welcome_page: "system:welcome".to_owned(),
        google_analytics_enabled: false,
        google_analytics_profile: None,
        show_top_toolbar: false,
        show_bottom_toolbar: false,
        master_admin_user_id: None,
        educational: false,
        educational_organization: None,
        educational_purpose: None,
        membership_by_application: by_application,
        ban_search_enabled: true,
        forum_enabled: true,
        mailto_enabled: true,
        forum_signatures_enabled: true,
        forum_allow_self_delete: false,
        forum_necropost_threshold_days: None,
        forum_necropost_block: false,
        forum_collapsible_word_limit: None,
        block_cross_site_includes: false,
        enable_legacy_includes: true,
        allow_ad_hoc_tags: true,
        enable_section_editing: true,
        enable_append_editing: true,
        enable_data_forms: true,
        page_tags_help_copy: None,
        initial_score: 0,
        require_deletion_message: false,
        restrict_new_category_creation: false,
        exclude_deleted_user_votes: false,
        exclude_banned_user_votes: false,
        exclude_departed_user_votes: false,
        nice_score_easter_egg: false,
        custom_js_enabled: false,
        custom_js: None,
        delete_fragments_with_parent: false,
        hide_individual_votes: false,
        karma_enabled: true,
        max_image_file_size_bytes: None,
        max_image_width: None,
        max_image_height: None,
        forum_summary_wrap_length: None,
        forum_post_wrap_length: None,
        hide_score_before_vote: false,
        self_vote_blocked_values: Vec::new(),
        editor_layout: None,
        deny_empty_pages: false,
        drafts_enabled: true,
        draft_expiry_days: None,
        draft_require_discard_confirm: false,
        membership_by_password: by_password,
        membership_password_hash: None,
        membership_application_passcode: None,
        membership_application_decline_message: None,
        membership_minimum_age: None,
        membership_application_cooldown_days: None,
        membership_application_instructions: None,
        membership_required_read_page: None,
        promote_on_other_sites: false,
        watchers_imported_at: None,
    }
}

#[test]
fn membership_policy_follows_site_settings() {
    for (case, site, expected) in [
        (
            "locally created site with no gated route is open",
            site_for_policy(false, false, false, false),
            MembershipPolicy::Open,
        ),
        (
            "imported Wikidot mirror stays closed",
            site_for_policy(true, false, false, false),
            MembershipPolicy::Closed,
        ),
        (
            "application-gated site is closed to direct join",
            site_for_policy(false, true, false, false),
            MembershipPolicy::Closed,
        ),
        (
            "password-gated site is closed to direct join",
            site_for_policy(false, false, true, false),
            MembershipPolicy::Closed,
        ),
        (
            "deleted site is closed",
            site_for_policy(false, false, false, true),
            MembershipPolicy::Closed,
        ),
    ] {
        assert_eq!(MembershipService::policy(&site), expected, "{case}");
    }
}

#[test]
fn join_preview_shows_members_while_saved_states_stay_hidden() {
    for (actor, expected) in [
        (JoinActorState::Anonymous, JoinModuleState::Show),
        (JoinActorState::Eligible, JoinModuleState::Show),
        (JoinActorState::Invited, JoinModuleState::Show),
        (JoinActorState::Pending, JoinModuleState::Hidden),
        (JoinActorState::Member, JoinModuleState::Show),
        (JoinActorState::Banned, JoinModuleState::Hidden),
        (JoinActorState::Admin, JoinModuleState::Hidden),
    ] {
        assert_eq!(
            MembershipService::join_module_preview_state(actor),
            expected,
        );
    }
}

#[test]
fn application_comment_validation_enforces_character_limit() {
    assert_eq!(
        MembershipService::validate_application_comment("")
            .expect("empty comment should return None"),
        None
    );
    assert_eq!(
        MembershipService::validate_application_comment("  \n\t  ")
            .expect("whitespace-only comment should return None"),
        None
    );

    let exact_ascii = "a".repeat(MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS);
    assert_eq!(
        MembershipService::validate_application_comment(&exact_ascii)
            .expect("comment at exact character limit should pass"),
        Some(exact_ascii.as_str())
    );

    let padded_exact = format!("  {exact_ascii}\n");
    assert_eq!(
        MembershipService::validate_application_comment(&padded_exact)
            .expect("trimmed comment at exact character limit should pass"),
        Some(exact_ascii.as_str())
    );

    let exact_multibyte = "\u{3042}".repeat(MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS);
    assert_eq!(
        MembershipService::validate_application_comment(&exact_multibyte)
            .expect("multibyte comment at exact character limit should pass"),
        Some(exact_multibyte.as_str())
    );

    let over_ascii = "a".repeat(MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS + 1);
    let err = MembershipService::validate_application_comment(&over_ascii)
        .expect_err("comment over ASCII character limit should fail");
    assert_eq!(err.error_type, ErrorType::BadRequest);

    let over_multibyte = "\u{3042}".repeat(MAX_MEMBERSHIP_APPLICATION_COMMENT_CHARS + 1);
    let err = MembershipService::validate_application_comment(&over_multibyte)
        .expect_err("comment over multibyte character limit should fail");
    assert_eq!(err.error_type, ErrorType::BadRequest);

    let oversized_300kb = "x".repeat(300 * 1024);
    let err = MembershipService::validate_application_comment(&oversized_300kb)
        .expect_err("300KB application body should be rejected");
    assert_eq!(err.error_type, ErrorType::BadRequest);
}

#[test]
fn application_reply_validation_enforces_character_limit() {
    assert_eq!(
        MembershipService::validate_application_reply("")
            .expect("empty reply should pass"),
        ""
    );

    let exact_ascii = "r".repeat(MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS);
    assert_eq!(
        MembershipService::validate_application_reply(&exact_ascii)
            .expect("reply at exact limit should pass"),
        exact_ascii.as_str()
    );

    let exact_multibyte = "\u{3044}".repeat(MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS);
    assert_eq!(
        MembershipService::validate_application_reply(&exact_multibyte)
            .expect("multibyte reply at exact limit should pass"),
        exact_multibyte.as_str()
    );

    let over_limit = "r".repeat(MAX_MEMBERSHIP_APPLICATION_REPLY_CHARS + 1);
    let err = MembershipService::validate_application_reply(&over_limit)
        .expect_err("reply over limit should fail");
    assert_eq!(err.error_type, ErrorType::BadRequest);
}

#[test]
fn application_passcode_validation_trims_clears_and_enforces_limit() {
    assert_eq!(
        MembershipService::validate_application_passcode(None)
            .expect("None passcode should clear"),
        None
    );
    assert_eq!(
        MembershipService::validate_application_passcode(Some("   \n\t "))
            .expect("whitespace passcode should clear"),
        None
    );
    assert_eq!(
        MembershipService::validate_application_passcode(Some("  pine apple  "))
            .expect("valid passcode should trim"),
        Some("pine apple".to_owned())
    );

    let exact_ascii = "p".repeat(MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS);
    assert_eq!(
        MembershipService::validate_application_passcode(Some(&exact_ascii))
            .expect("passcode at exact ASCII limit should pass"),
        Some(exact_ascii)
    );

    let exact_multibyte = "\u{79d8}".repeat(MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS);
    assert_eq!(
        MembershipService::validate_application_passcode(Some(&exact_multibyte))
            .expect("passcode at exact multibyte limit should pass"),
        Some(exact_multibyte)
    );

    let over_limit = "p".repeat(MAX_MEMBERSHIP_APPLICATION_PASSCODE_CHARS + 1);
    let err = MembershipService::validate_application_passcode(Some(&over_limit))
        .expect_err("passcode over limit should fail");
    assert_eq!(err.error_type, ErrorType::BadRequest);
}

#[test]
fn application_decline_message_validation_trims_clears_and_enforces_limit() {
    assert_eq!(
        MembershipService::validate_application_decline_message(None)
            .expect("None decline message should clear"),
        None
    );
    assert_eq!(
        MembershipService::validate_application_decline_message(Some("  \n\t "))
            .expect("whitespace decline message should clear"),
        None
    );
    assert_eq!(
        MembershipService::validate_application_decline_message(Some(
            "  Please read the rules and include the passcode.  "
        ))
        .expect("valid decline message should trim"),
        Some("Please read the rules and include the passcode.".to_owned())
    );

    let exact_limit = "d".repeat(MAX_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE_CHARS);
    assert_eq!(
        MembershipService::validate_application_decline_message(Some(&exact_limit))
            .expect("decline message at exact limit should pass"),
        Some(exact_limit)
    );

    let over_limit = "d".repeat(MAX_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE_CHARS + 1);
    let err = MembershipService::validate_application_decline_message(Some(&over_limit))
        .expect_err("decline message over limit should fail");
    assert_eq!(err.error_type, ErrorType::BadRequest);
}

#[test]
fn application_passcode_matching_handles_case_whitespace_and_unicode() {
    assert!(MembershipService::application_matches_passcode(
        "Any application text",
        None
    ));
    assert!(MembershipService::application_matches_passcode(
        "Any application text",
        Some("   \t ")
    ));
    assert!(MembershipService::application_matches_passcode(
        "Hello, I read the guide. PINEAPPLE! Thanks.",
        Some("pineapple")
    ));
    assert!(MembershipService::application_matches_passcode(
        "I read the rules:\nthe   blue\towl flies at dawn.",
        Some("The Blue Owl")
    ));
    assert!(MembershipService::application_matches_passcode(
        "規約を読みました。秘密の合言葉です。",
        Some("秘密の合言葉")
    ));
    assert!(!MembershipService::application_matches_passcode(
        "I really want to join this wiki!",
        Some("pineapple")
    ));
    assert!(!MembershipService::application_matches_passcode(
        "pine only without the rest",
        Some("pine apple")
    ));
}

#[test]
fn evaluate_application_passcode_returns_custom_or_default_decline_message() {
    assert_eq!(
        MembershipService::evaluate_application_passcode(
            None,
            Some("Custom decline"),
            "No passcode needed"
        ),
        None
    );
    assert_eq!(
        MembershipService::evaluate_application_passcode(
            Some("amber fox"),
            Some("Custom decline"),
            "My application includes Amber Fox."
        ),
        None
    );
    assert_eq!(
        MembershipService::evaluate_application_passcode(
            Some("amber fox"),
            Some("  Please reread the joining guide for the passcode.  "),
            "Please let me join!"
        ),
        Some("Please reread the joining guide for the passcode.".to_owned())
    );
    assert_eq!(
        MembershipService::evaluate_application_passcode(
            Some("amber fox"),
            None,
            "Please let me join!"
        ),
        Some(DEFAULT_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE.to_owned())
    );
    assert_eq!(
        MembershipService::evaluate_application_passcode(
            Some("amber fox"),
            Some("   "),
            "Please let me join!"
        ),
        Some(DEFAULT_MEMBERSHIP_APPLICATION_DECLINE_MESSAGE.to_owned())
    );
}

#[test]
fn site_model_serialization_omits_application_passcode_and_outcome_serializes_declined() {
    let mut site = site_for_policy(false, true, false, false);
    site.membership_application_passcode = Some("super-secret-passcode".to_owned());
    site.membership_application_decline_message =
        Some("Read the rules first.".to_owned());
    let serialized = serde_json::to_value(&site).expect("site model should serialize");
    assert!(serialized.get("membership_application_passcode").is_none());
    assert_eq!(
        serialized
            .get("membership_application_decline_message")
            .and_then(serde_json::Value::as_str),
        Some("Read the rules first.")
    );

    assert_eq!(
        serde_json::to_value(MembershipApplicationOutcome::Declined)
            .expect("outcome should serialize"),
        serde_json::json!("declined")
    );

    let pending_view = serde_json::to_value(MembershipApplicationView {
        user_id: 42,
        user_name: "applicant".to_owned(),
        status: MembershipApplicationStatus::Pending,
        comment: "hi".to_owned(),
        reply: None,
        submitted_at: None,
        reviewed_at: None,
        reviewed_by: None,
        previously_banned: false,
        prior_ban_count: 0,
        history: MembershipApplicationUserHistory::default(),
    })
    .expect("pending view should serialize");
    assert!(pending_view.get("reply").is_none());

    let declined_view = serde_json::to_value(MembershipApplicationView {
        user_id: 42,
        user_name: "applicant".to_owned(),
        status: MembershipApplicationStatus::Declined,
        comment: "hi".to_owned(),
        reply: Some("Missing passcode".to_owned()),
        submitted_at: None,
        reviewed_at: None,
        reviewed_by: None,
        previously_banned: true,
        prior_ban_count: 2,
        history: MembershipApplicationUserHistory::default(),
    })
    .expect("declined view should serialize");
    assert_eq!(
        declined_view
            .get("reply")
            .and_then(serde_json::Value::as_str),
        Some("Missing passcode")
    );
}

#[test]
fn infer_removal_kind_preserves_explicit_and_infers_legacy_rows() {
    assert_eq!(
        MembershipService::infer_removal_kind(
            Some(SiteMemberRemovalKind::Banned),
            10,
            Some(10),
        ),
        SiteMemberRemovalKind::Banned,
    );
    assert_eq!(
        MembershipService::infer_removal_kind(None, 10, Some(10)),
        SiteMemberRemovalKind::Left,
    );
    assert_eq!(
        MembershipService::infer_removal_kind(None, 10, Some(99)),
        SiteMemberRemovalKind::Revoked,
    );
}

#[test]
fn stored_membership_metadata_backward_compatible_with_legacy_json() {
    let legacy = serde_json::json!({ "accepted": { "cause": "password" } });
    let parsed: SiteMemberStoredMetadata =
        serde_json::from_value(legacy).expect("parse legacy metadata");
    assert_eq!(parsed.accepted, SiteMemberAccepted::Password);
    assert_eq!(parsed.removed_kind, None);
    assert_eq!(parsed.removed_reason, None);

    let updated = parsed.with_removal(SiteMemberRemovalKind::Banned, "  Rule 1  ");
    let serialized = serde_json::to_value(&updated).expect("serialize");
    assert_eq!(serialized["removed_kind"], "banned");
    assert_eq!(serialized["removed_reason"], "Rule 1");
}

#[test]
fn age_requirement_ban_until_handles_underage_eligible_and_leap_day() {
    let today = Date::from_calendar_date(2026, Month::December, 10).unwrap();
    // Born 2012-05-15 -> turns 18 on 2030-05-15
    let underage_dob = Date::from_calendar_date(2012, Month::May, 15).unwrap();
    assert_eq!(
        MembershipService::calculate_age_requirement_ban_until(underage_dob, 18, today),
        Some(Date::from_calendar_date(2030, Month::May, 15).unwrap())
    );

    // Born 2008-12-10 -> turns 18 today -> eligible
    let exact_dob = Date::from_calendar_date(2008, Month::December, 10).unwrap();
    assert_eq!(
        MembershipService::calculate_age_requirement_ban_until(exact_dob, 18, today),
        None
    );

    // Born 2008-12-11 -> turns 18 tomorrow -> banned until tomorrow
    let tomorrow_dob = Date::from_calendar_date(2008, Month::December, 11).unwrap();
    assert_eq!(
        MembershipService::calculate_age_requirement_ban_until(tomorrow_dob, 18, today),
        Some(Date::from_calendar_date(2026, Month::December, 11).unwrap())
    );

    // Leap day birth 2012-02-29 + 18 years = 2030 (non-leap) -> eligible 2030-03-01
    let leap_dob = Date::from_calendar_date(2012, Month::February, 29).unwrap();
    assert_eq!(
        MembershipService::calculate_age_requirement_ban_until(leap_dob, 18, today),
        Some(Date::from_calendar_date(2030, Month::March, 1).unwrap())
    );

    // Leap day birth 2012-02-29 + 16 years = 2028 (leap) -> eligible 2028-02-29
    assert_eq!(
        MembershipService::calculate_age_requirement_ban_until(leap_dob, 16, today),
        Some(Date::from_calendar_date(2028, Month::February, 29).unwrap())
    );
}

#[test]
fn application_cooldown_and_validation_helpers_enforce_bounds() {
    let base = OffsetDateTime::from_unix_timestamp(1_700_000_000).unwrap();
    assert!(MembershipService::is_application_cooldown_active(
        MembershipApplicationStatus::Declined,
        Some(base),
        Some(7),
        base + Duration::days(3),
    ));
    assert!(!MembershipService::is_application_cooldown_active(
        MembershipApplicationStatus::Declined,
        Some(base),
        Some(7),
        base + Duration::days(7),
    ));
    assert!(!MembershipService::is_application_cooldown_active(
        MembershipApplicationStatus::Withdrawn,
        Some(base),
        Some(7),
        base + Duration::days(1),
    ));
    assert!(!MembershipService::is_application_cooldown_active(
        MembershipApplicationStatus::Declined,
        Some(base),
        None,
        base + Duration::days(1),
    ));

    assert_eq!(MembershipService::validate_minimum_age(None).unwrap(), None);
    assert_eq!(
        MembershipService::validate_minimum_age(Some(18)).unwrap(),
        Some(18)
    );
    assert!(MembershipService::validate_minimum_age(Some(0)).is_err());
    assert!(MembershipService::validate_minimum_age(Some(121)).is_err());

    assert_eq!(
        MembershipService::validate_application_cooldown_days(Some(14)).unwrap(),
        Some(14)
    );
    assert!(MembershipService::validate_application_cooldown_days(Some(0)).is_err());
    assert!(MembershipService::validate_application_cooldown_days(Some(4000)).is_err());

    assert_eq!(
        MembershipService::validate_application_instructions(Some("  Read the rules  "))
            .unwrap(),
        Some("Read the rules".to_owned())
    );
    assert_eq!(
        MembershipService::validate_application_instructions(Some("   ")).unwrap(),
        None
    );
    assert_eq!(
        MembershipService::validate_required_read_page(Some("  Guide:Join-Rules  "))
            .unwrap(),
        Some(str!("guide:join-rules"))
    );
    assert_eq!(
        MembershipService::validate_required_read_page(Some("   ")).unwrap(),
        None
    );
    assert!(MembershipService::has_acknowledged_required_read_page(
        None, false
    ));
    assert!(!MembershipService::has_acknowledged_required_read_page(
        Some("guide:join-rules"),
        false
    ));
    assert!(MembershipService::has_acknowledged_required_read_page(
        Some("guide:join-rules"),
        true
    ));
}

#[test]
fn application_data_and_outcomes_are_backward_compatible() {
    let legacy: MembershipApplicationData = serde_json::from_value(serde_json::json!({
        "status": "pending",
        "comment": "Please let me join",
        "reply": null
    }))
    .unwrap();
    assert_eq!(legacy.status, MembershipApplicationStatus::Pending);
    assert!(!legacy.previously_banned);
    assert_eq!(legacy.prior_ban_count, 0);
    assert!(legacy.submitted_at.is_none());

    assert_eq!(
        serde_json::to_value(MembershipApplicationOutcome::UnderageTempBanned).unwrap(),
        serde_json::json!("underage_temp_banned")
    );
    assert_eq!(
        serde_json::to_value(MembershipApplicationOutcome::CooldownActive).unwrap(),
        serde_json::json!("cooldown_active")
    );
    assert_eq!(
        serde_json::to_value(MembershipApplicationStatus::Withdrawn).unwrap(),
        serde_json::json!("withdrawn")
    );
}

#[test]
fn promotion_role_name_normalization_handles_moderator_admin_staff_and_rejects_empty() {
    assert_eq!(
        normalize_promotion_role_name(" Moderator ").unwrap(),
        "moderator"
    );
    assert_eq!(normalize_promotion_role_name("ADMIN").unwrap(), "admin");
    assert_eq!(normalize_promotion_role_name("staff").unwrap(), "staff");
    assert!(normalize_promotion_role_name("   ").is_err());
}

#[test]
fn application_history_extractors_collect_prior_apps_revocations_bans_and_names() {
    use crate::models::{audit_log, relation};
    use crate::types::{RelationObjectType, RelationType};
    use sea_orm::prelude::IpNetwork;
    use std::net::{IpAddr, Ipv4Addr};

    let now_ts = time::OffsetDateTime::UNIX_EPOCH + time::Duration::days(100);
    let make_rel = |id: i64,
                    rel_type: RelationType,
                    metadata: serde_json::Value,
                    deleted_at: Option<time::OffsetDateTime>,
                    deleted_by: Option<i64>| relation::Model {
        relation_id: id,
        relation_type: rel_type,
        dest_type: RelationObjectType::Site,
        dest_id: 1,
        from_type: RelationObjectType::User,
        from_id: 42,
        metadata,
        created_at: time::OffsetDateTime::UNIX_EPOCH + time::Duration::days(id),
        created_by: 42,
        overwritten_at: None,
        overwritten_by: None,
        deleted_at,
        deleted_by,
    };

    let app_rows = vec![
        make_rel(
            10,
            RelationType::SiteApplication,
            serde_json::json!({"status": "declined", "comment": "first try", "reply": "no passcode"}),
            None,
            None,
        ),
        make_rel(
            11,
            RelationType::SiteApplication,
            serde_json::json!({"status": "pending", "comment": "second try", "reply": null}),
            None,
            None,
        ),
    ];
    let prev_apps = MembershipService::extract_previous_applications(&app_rows, Some(11));
    assert_eq!(prev_apps.len(), 1);
    assert_eq!(prev_apps[0].relation_id, 10);
    assert_eq!(prev_apps[0].status, MembershipApplicationStatus::Declined);

    let member_rows = vec![
        make_rel(
            20,
            RelationType::SiteMember,
            serde_json::json!({"accepted": {"cause": "accepted", "user_id": 99}, "removed_kind": "left"}),
            Some(now_ts),
            Some(42),
        ),
        make_rel(
            21,
            RelationType::SiteMember,
            serde_json::json!({"accepted": {"cause": "accepted", "user_id": 99}, "removed_kind": "revoked", "removed_reason": "Rule violation"}),
            Some(now_ts),
            Some(99),
        ),
    ];
    let revocations = MembershipService::extract_previous_revocations(&member_rows, 42);
    assert_eq!(revocations.len(), 1);
    assert_eq!(revocations[0].relation_id, 21);
    assert_eq!(revocations[0].revoked_by_user_id, Some(99));
    assert_eq!(revocations[0].reason.as_deref(), Some("Rule violation"));

    let ban_rows = vec![make_rel(
        30,
        RelationType::SiteBan,
        serde_json::json!({
            "public_reason": "Spam",
            "private_reason": "Repeat offense",
            "banned_until": null
        }),
        Some(now_ts),
        Some(99),
    )];
    let bans = MembershipService::extract_previous_site_bans(&ban_rows, now_ts);
    assert_eq!(bans.len(), 1);
    assert!(!bans[0].is_active);
    assert_eq!(bans[0].public_reason, "Spam");
    assert_eq!(bans[0].private_reason, "Repeat offense");

    let audit_rows = vec![
        audit_log::Model {
            event_id: 1,
            event_type: "user.update".to_owned(),
            created_at: now_ts,
            ip_address: IpNetwork::from(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            user_id: Some(42),
            site_id: None,
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: Some(r#"{"name":"OldHandle"}"#.to_owned()),
            extra_string_2: Some(r#"{"name":"NewHandle"}"#.to_owned()),
            extra_number: None,
        },
        audit_log::Model {
            event_id: 2,
            event_type: "user.update".to_owned(),
            created_at: now_ts,
            ip_address: IpNetwork::from(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            user_id: Some(42),
            site_id: None,
            page_id: None,
            extra_id_1: None,
            extra_id_2: None,
            extra_string_1: Some(r#"{"email":"old@example.com"}"#.to_owned()),
            extra_string_2: Some(r#"{"email":"new@example.com"}"#.to_owned()),
            extra_number: None,
        },
    ];
    let names = MembershipService::extract_previous_usernames(&audit_rows);
    assert_eq!(names.len(), 1);
    assert_eq!(names[0].previous_name, "OldHandle");
}

pub(super) fn site_relation(
    relation_id: i64,
    relation_type: RelationType,
    user_id: i64,
    metadata: serde_json::Value,
) -> relation::Model {
    relation::Model {
        relation_id,
        relation_type,
        dest_type: RelationObjectType::Site,
        dest_id: 1,
        from_type: RelationObjectType::User,
        from_id: user_id,
        metadata,
        created_by: user_id,
        created_at: OffsetDateTime::UNIX_EPOCH,
        overwritten_by: None,
        overwritten_at: None,
        deleted_by: Some(9),
        deleted_at: Some(OffsetDateTime::UNIX_EPOCH),
    }
}

fn application(relation_id: i64, user_id: i64, status: &str) -> relation::Model {
    site_relation(
        relation_id,
        RelationType::SiteApplication,
        user_id,
        serde_json::json!({
            "status": status,
            "comment": format!("application {relation_id}"),
            "reply": null,
        }),
    )
}

pub(super) fn rename(user_id: Option<i64>, previous_name: &str) -> audit_log::Model {
    audit_log::Model {
        event_id: 1,
        event_type: "user.update".to_owned(),
        created_at: OffsetDateTime::UNIX_EPOCH,
        ip_address: sea_orm::prelude::IpNetwork::from(SYSTEM_IP_ADDRESS),
        user_id,
        site_id: None,
        page_id: None,
        extra_id_1: None,
        extra_id_2: None,
        extra_string_1: Some(serde_json::json!({"name": previous_name}).to_string()),
        extra_string_2: None,
        extra_number: None,
    }
}

async fn with_mock_context<T>(
    db: MockDatabase,
    call: impl AsyncFnOnce(&ServiceContext<'_>) -> T,
) -> (T, usize) {
    let database = db.into_connection();
    let state = state_with_database(database.clone()).await;
    let transaction = database.begin().await.unwrap();
    let ctx = ServiceContext::new(&state, &transaction);
    let output = call(&ctx).await;
    drop(ctx);
    transaction.commit().await.unwrap();
    let queries = database
        .into_transaction_log()
        .iter()
        .flat_map(|transaction| transaction.statements())
        .filter(|statement| statement.sql.starts_with("SELECT"))
        .count();
    (output, queries)
}

#[tokio::test]
async fn application_list_loads_every_history_with_two_queries() {
    let ban = serde_json::json!({
        "banned_until": null,
        "public_reason": "spam",
        "private_reason": "spam",
    });
    let member = serde_json::json!({
        "accepted": {"cause": "self_joined"},
        "removed_kind": "revoked",
    });
    let db = MockDatabase::new(DbBackend::Postgres)
        .append_query_results([[
            application(11, 41, "pending"),
            application(12, 42, "pending"),
            application(13, 43, "pending"),
        ]])
        .append_query_results([[41, 42, 43].map(sample_user)])
        .append_query_results([[
            application(1, 41, "declined"),
            application(11, 41, "pending"),
            site_relation(2, RelationType::SiteMember, 41, member),
            site_relation(3, RelationType::SiteBan, 42, ban),
            application(12, 42, "pending"),
        ]])
        .append_query_results([[rename(Some(42), "old name"), rename(None, "nobody")]]);
    let (applications, queries) = with_mock_context(db, async |ctx| {
        MembershipService::list_applications(ctx, 1, None).await
    })
    .await;
    let applications = applications.unwrap();
    assert_eq!(queries, 4);
    assert_eq!(applications.len(), 3);

    let first = &applications[0].history;
    assert_eq!(first.previous_applications.len(), 1);
    assert_eq!(first.previous_applications[0].relation_id, 1);
    assert_eq!(first.previous_revocations.len(), 1);
    assert!(first.previous_site_bans.is_empty());
    let second = &applications[1].history;
    assert!(second.previous_applications.is_empty());
    assert_eq!(second.previous_site_bans.len(), 1);
    assert_eq!(second.previous_usernames[0].previous_name, "old name");
    assert_eq!(
        applications[2].history,
        MembershipApplicationUserHistory::default()
    );
}

#[tokio::test]
async fn single_applicant_history_keeps_every_application() {
    let db = MockDatabase::new(DbBackend::Postgres)
        .append_query_results([[
            application(1, 41, "declined"),
            application(2, 41, "pending"),
        ]])
        .append_query_results([Vec::<audit_log::Model>::new()]);
    let (history, queries) = with_mock_context(db, async |ctx| {
        MembershipService::get_application_user_history(ctx, 1, 41, None).await
    })
    .await;
    assert_eq!(history.unwrap().previous_applications.len(), 2);
    assert_eq!(queries, 2);
}

#[tokio::test]
async fn application_list_without_applicants_loads_no_history() {
    let db = MockDatabase::new(DbBackend::Postgres)
        .append_query_results([Vec::<relation::Model>::new()]);
    let (applications, queries) = with_mock_context(db, async |ctx| {
        MembershipService::list_applications(ctx, 1, None).await
    })
    .await;
    assert!(applications.unwrap().is_empty());
    assert_eq!(queries, 1);
}

#[tokio::test]
async fn applicant_history_database_errors_are_reported() {
    let offline = || sea_orm::DbErr::Custom("offline".to_owned());
    let cases = [
        (
            MockDatabase::new(DbBackend::Postgres).append_query_errors([offline()]),
            "failed to load applicant history",
        ),
        (
            MockDatabase::new(DbBackend::Postgres)
                .append_query_results([Vec::<relation::Model>::new()])
                .append_query_errors([offline()]),
            "failed to load applicant username history",
        ),
    ];
    for (db, expected) in cases {
        let (history, _) = with_mock_context(db, async |ctx| {
            MembershipService::get_application_user_history(ctx, 1, 41, None).await
        })
        .await;
        let error = history.unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn application_instructions_stop_at_the_character_limit() {
    for character in ["i", "\u{3042}"] {
        let longest = character.repeat(MAX_MEMBERSHIP_APPLICATION_INSTRUCTIONS_CHARS);
        assert_eq!(
            MembershipService::validate_application_instructions(Some(&longest)).unwrap(),
            Some(longest.clone())
        );
        let too_long = format!("{longest}{character}");
        let error = MembershipService::validate_application_instructions(Some(&too_long))
            .unwrap_err();
        assert_eq!(error.error_type, ErrorType::BadRequest);
        assert!(error.message.contains("4001 characters"));
    }
}

#[test]
fn unset_application_requirements_stay_unset() {
    assert_eq!(
        MembershipService::validate_application_cooldown_days(None).unwrap(),
        None
    );
    assert_eq!(
        MembershipService::validate_application_instructions(None).unwrap(),
        None
    );
    assert_eq!(
        MembershipService::validate_required_read_page(None).unwrap(),
        None
    );
}

#[test]
fn numeric_requirements_accept_their_bounds_and_nothing_beyond() {
    for (age, accepted) in [(0, false), (1, true), (120, true), (121, false)] {
        let result = MembershipService::validate_minimum_age(Some(age));
        assert_eq!(result.is_ok(), accepted, "{age}");
    }
    for (days, accepted) in [(-1, false), (0, false), (1, true), (3_650, true)] {
        let result = MembershipService::validate_application_cooldown_days(Some(days));
        assert_eq!(result.is_ok(), accepted, "{days}");
    }
    let error =
        MembershipService::validate_application_cooldown_days(Some(3_651)).unwrap_err();
    assert_eq!(error.error_type, ErrorType::BadRequest);
}

#[test]
fn required_read_page_without_any_slug_character_is_rejected() {
    let error =
        MembershipService::validate_required_read_page(Some(" !?! ")).unwrap_err();
    assert_eq!(error.error_type, ErrorType::BadRequest);
}

#[test]
fn age_eligibility_handles_no_minimum_and_dates_past_the_calendar() {
    let birthday = Date::from_calendar_date(2012, Month::May, 15).unwrap();
    for minimum_age in [0, -1] {
        assert_eq!(
            MembershipService::eligible_date_for_minimum_age(birthday, minimum_age),
            Some(birthday)
        );
    }
    assert_eq!(
        MembershipService::eligible_date_for_minimum_age(Date::MAX, 1),
        None
    );
    assert_eq!(
        MembershipService::calculate_age_requirement_ban_until(Date::MAX, 1, birthday),
        None
    );
}

#[test]
fn declined_application_without_a_review_time_has_no_cooldown() {
    assert!(!MembershipService::is_application_cooldown_active(
        MembershipApplicationStatus::Declined,
        None,
        Some(7),
        OffsetDateTime::UNIX_EPOCH,
    ));
}

#[test]
fn denial_reveals_no_reason() {
    let error = MembershipService::denied();
    assert_eq!(error.error_type, ErrorType::PermissionDenied);
    assert_eq!(error.message, "membership action is unavailable");
}
