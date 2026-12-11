#[macro_use]
mod common;

use self::common::{IP_ADDRESS, TestRunner, acquire_page_edit_lease};
use deepwell::constants::ADMIN_USER_ID;
use deepwell::models::moderation_review_item::{
    Column as ItemColumn, Entity as ReviewItem,
};
use deepwell::models::relation::{self as relation_model};
use deepwell::models::site::{Column as SiteColumn, Entity as Site};
use deepwell::models::user::{self as user_model};
use deepwell::models::user_role::{self as user_role_model};
use deepwell::models::vandalism_score::{
    Column as ScoreColumn, Entity as VandalismScoreEntity,
};
use deepwell::services::moderation_review::{
    GetModerationReviewItem, ModerationReviewService, ResolveModerationReviewItem,
};
use deepwell::services::page::{CreatePage, PageService};
use deepwell::services::permission::PermissionCache;
use deepwell::services::role::{GrantUserRoleInput, RoleService};
use deepwell::services::user::{CreateUser, UserService};
use deepwell::services::vandalism::{
    ScorePageEdit, VandalismConfig, VandalismConfigService, VandalismScoringService,
};
use deepwell::types::{Reference, RelationObjectType, RelationType, UserType};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
    Set,
};
use serde_json::json;
use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use time::Duration;

static N: AtomicU64 = AtomicU64::new(0);
fn n() -> u64 {
    N.fetch_add(1, Ordering::Relaxed)
}

async fn site_id(runner: &TestRunner) -> i64 {
    Site::find()
        .order_by_asc(SiteColumn::SiteId)
        .one(runner.context().transaction())
        .await
        .unwrap()
        .unwrap()
        .site_id
}

async fn create_user(runner: &TestRunner, label: &str) -> i64 {
    let unique = format!("{label}-{}", n());
    UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Vandalism {label} {unique}"),
            email: format!("vandalism-{unique}@example.invalid"),
            locales: vec!["en".into()],
            password: format!("vandalism-test-password-{unique}"),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .unwrap()
    .user_id
}

async fn set_account_age(runner: &TestRunner, user_id: i64, days: i64) {
    let created_at = deepwell::utils::now() - Duration::days(days);
    user_model::ActiveModel {
        user_id: Set(user_id),
        created_at: Set(created_at),
        ..Default::default()
    }
    .update(runner.context().transaction())
    .await
    .unwrap();
}

async fn set_membership_age(runner: &TestRunner, site_id: i64, user_id: i64, days: i64) {
    relation_model::ActiveModel {
        relation_type: Set(RelationType::SiteMember),
        dest_type: Set(RelationObjectType::Site),
        dest_id: Set(site_id),
        from_type: Set(RelationObjectType::User),
        from_id: Set(user_id),
        metadata: Set(json!({"accepted": "self_joined"})),
        created_by: Set(user_id),
        created_at: Set(deepwell::utils::now() - Duration::days(days)),
        ..Default::default()
    }
    .insert(runner.context().transaction())
    .await
    .unwrap();
}

async fn grant_staff(runner: &TestRunner, site_id: i64, user_id: i64) {
    let staff = RoleService::get(
        runner.context(),
        site_id,
        Reference::Slug(Cow::Borrowed("staff")),
    )
    .await
    .unwrap();
    user_role_model::ActiveModel {
        user_id: Set(user_id),
        role_id: Set(staff.role_id),
        site_id: Set(site_id),
        assigned_at: Set(deepwell::utils::now()),
        assigned_by: Set(ADMIN_USER_ID),
        ..Default::default()
    }
    .insert(runner.context().transaction())
    .await
    .unwrap();
}

async fn grant_page_edit(runner: &TestRunner, site_id: i64, user_id: i64) {
    let admin = RoleService::get(
        runner.context(),
        site_id,
        Reference::Slug(Cow::Borrowed("admin")),
    )
    .await
    .unwrap();
    RoleService::grant_role_to_user(
        runner.context(),
        GrantUserRoleInput {
            user_id,
            role_id: admin.role_id,
            site_id,
            assigning_user_id: ADMIN_USER_ID,
            expires_at: None,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .unwrap();
    PermissionCache::invalidate_site(runner.context(), site_id)
        .await
        .unwrap();
}

async fn create_unscored_page(
    runner: &TestRunner,
    site_id: i64,
    user_id: i64,
    wikitext: &str,
) -> (i64, i64) {
    let config = VandalismConfig {
        enabled: false,
        ..VandalismConfig::default()
    };
    VandalismConfigService::set(runner.context(), ADMIN_USER_ID, &config, IP_ADDRESS)
        .await
        .unwrap();
    let page = PageService::create(
        runner.context(),
        CreatePage {
            site_id,
            wikitext: wikitext.to_owned(),
            title: format!("Baseline {}", n()),
            alt_title: None,
            secondary_title: None,
            tags: vec![],
            slug: format!("vandalism-baseline-{}", n()),
            layout: None,
            revision_comments: "baseline".to_owned(),
            user_id,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .unwrap();
    let config = VandalismConfig::default();
    VandalismConfigService::set(runner.context(), ADMIN_USER_ID, &config, IP_ADDRESS)
        .await
        .unwrap();
    (page.page_id, page.revision_id)
}

async fn score(
    runner: &TestRunner,
    site_id: i64,
    (page_id, revision_id): (i64, i64),
    actor_user_id: i64,
    previous_wikitext: Option<&str>,
    wikitext: &str,
    tiered_flag_count: usize,
) -> deepwell::services::vandalism::VandalismScoreView {
    VandalismScoringService::score_and_flag(
        runner.context(),
        ScorePageEdit {
            site_id,
            page_id,
            revision_id,
            actor_user_id,
            event_type: "edit",
            wikitext,
            previous_wikitext,
            tiered_flag_count,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .unwrap()
    .expect("scoring should be enabled")
}

#[tokio::test]
async fn new_account_near_total_replacement_scores_high() {
    let runner = TestRunner::setup().await;
    let site_id = site_id(&runner).await;
    let actor = create_user(&runner, "newcomer").await;
    let (page_id, revision_id) = create_unscored_page(
        &runner,
        site_id,
        ADMIN_USER_ID,
        "original line one\noriginal line two",
    )
    .await;

    let result = score(
        &runner,
        site_id,
        (page_id, revision_id),
        actor,
        Some("original line one\noriginal line two"),
        "completely different body\nwith unrelated sentences",
        0,
    )
    .await;

    assert!(
        result.flagged,
        "new account replacing everything should flag"
    );
    assert!(
        result.score >= result.threshold,
        "score {} should cross threshold {}",
        result.score,
        result.threshold
    );
}

#[tokio::test]
async fn longstanding_member_edits_score_low_and_staff_scores_lower() {
    let runner = TestRunner::setup().await;
    let site_id = site_id(&runner).await;
    let member = create_user(&runner, "member").await;
    let staff = create_user(&runner, "staff").await;
    for user_id in [member, staff] {
        set_account_age(&runner, user_id, 900).await;
        set_membership_age(&runner, site_id, user_id, 700).await;
    }
    grant_staff(&runner, site_id, staff).await;

    let (member_page, member_revision) =
        create_unscored_page(&runner, site_id, ADMIN_USER_ID, "old text").await;
    let (staff_page, staff_revision) =
        create_unscored_page(&runner, site_id, ADMIN_USER_ID, "old text").await;

    let member_score = score(
        &runner,
        site_id,
        (member_page, member_revision),
        member,
        Some("old text"),
        "old text with one added sentence",
        0,
    )
    .await;
    let staff_score = score(
        &runner,
        site_id,
        (staff_page, staff_revision),
        staff,
        Some("old text"),
        "old text with one added sentence",
        0,
    )
    .await;

    assert!(
        !member_score.flagged,
        "ordinary member edit should not flag"
    );
    assert!(
        member_score.score < member_score.threshold,
        "ordinary member edit should stay below threshold"
    );
    assert!(
        staff_score.score < member_score.score,
        "staff edit should score lower than the same edit by a non-staff member"
    );
}

#[tokio::test]
async fn page_owner_scores_lower_than_stranger() {
    let runner = TestRunner::setup().await;
    let site_id = site_id(&runner).await;
    let owner = create_user(&runner, "owner").await;
    let stranger = create_user(&runner, "stranger").await;
    for user_id in [owner, stranger] {
        set_account_age(&runner, user_id, 900).await;
        set_membership_age(&runner, site_id, user_id, 700).await;
    }

    let (owner_page, owner_revision) =
        create_unscored_page(&runner, site_id, owner, "shared baseline").await;
    let (stranger_page, stranger_revision) =
        create_unscored_page(&runner, site_id, ADMIN_USER_ID, "shared baseline").await;
    let replacement = "wholly replaced body";

    let owner_score = score(
        &runner,
        site_id,
        (owner_page, owner_revision),
        owner,
        Some("shared baseline"),
        replacement,
        0,
    )
    .await;
    let stranger_score = score(
        &runner,
        site_id,
        (stranger_page, stranger_revision),
        stranger,
        Some("shared baseline"),
        replacement,
        0,
    )
    .await;

    assert!(
        owner_score.score < stranger_score.score,
        "owner edit should score lower than the same edit by a stranger"
    );
}

#[tokio::test]
async fn single_tiered_flag_is_below_threshold_but_combination_can_cross() {
    let runner = TestRunner::setup().await;
    let site_id = site_id(&runner).await;
    let member = create_user(&runner, "flagged-member").await;
    set_account_age(&runner, member, 900).await;
    set_membership_age(&runner, site_id, member, 700).await;
    let newcomer = create_user(&runner, "flagged-newcomer").await;

    let (member_page, member_revision) =
        create_unscored_page(&runner, site_id, ADMIN_USER_ID, "baseline").await;
    let (newcomer_page, newcomer_revision) =
        create_unscored_page(&runner, site_id, ADMIN_USER_ID, "baseline").await;

    let flag_alone = score(
        &runner,
        site_id,
        (member_page, member_revision),
        member,
        Some("baseline"),
        "baseline\nwith one added sentence",
        1,
    )
    .await;
    assert!(
        !flag_alone.flagged && flag_alone.score < flag_alone.threshold,
        "one tiered flag alone must not reach the flag threshold"
    );

    let combined = score(
        &runner,
        site_id,
        (newcomer_page, newcomer_revision),
        newcomer,
        Some("baseline"),
        "entirely different content",
        1,
    )
    .await;
    assert!(
        combined.flagged,
        "the same flag plus other risk factors should cross the threshold"
    );
}

#[tokio::test]
async fn high_score_create_enters_shared_queue_once_and_leaves_revision_untouched() {
    let mut runner = TestRunner::setup().await;
    let site_id = site_id(&runner).await;
    let actor = create_user(&runner, "create-flagger").await;
    runner.set_request_context(deepwell::services::RequestContext {
        user_id: Some(actor),
        ..Default::default()
    });

    let created = PageService::create(
        runner.context(),
        CreatePage {
            site_id,
            wikitext: "entirely new content".to_owned(),
            title: format!("Vandalism create {}", n()),
            alt_title: None,
            secondary_title: None,
            tags: vec![],
            slug: format!("vandalism-flag-{}", n()),
            layout: None,
            revision_comments: "create".to_owned(),
            user_id: actor,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .unwrap();

    let items = ReviewItem::find()
        .filter(ItemColumn::ItemType.eq("vandalism_score"))
        .filter(ItemColumn::ObjectId.eq(created.page_id.to_string()))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert_eq!(items.len(), 1, "exactly one review item should be created");
    let item = &items[0];
    assert_eq!(item.status, "open");
    assert_eq!(item.object_type, "page");
    assert_eq!(item.site_id, Some(site_id));
    assert!(item.vandalism_score_id.is_some());

    runner.set_request_context(deepwell::services::RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let detail = ModerationReviewService::get(
        runner.context(),
        GetModerationReviewItem {
            review_item_id: item.review_item_id,
        },
    )
    .await
    .unwrap();
    let explanation = detail
        .vandalism_score
        .as_ref()
        .expect("review detail carries the vandalism explanation");
    assert!(explanation.flagged);
    assert_eq!(explanation.revision_id, created.revision_id);
    assert_eq!(explanation.model_version, "cluebot-static-v1");
    assert_eq!(explanation.heuristic_version, "heuristic-v1");
    for key in [
        "account_age_risk",
        "membership_age_risk",
        "contribution_risk",
        "recent_edit_risk",
        "recent_forum_risk",
        "staff_risk",
        "replacement_risk",
        "owner_risk",
        "risky_component_risk",
        "tiered_flag_risk",
    ] {
        assert!(
            explanation.factors.get(key).is_some(),
            "missing factor {key} in stored explanation"
        );
    }
    assert!(explanation.config_snapshot.get("weights").is_some());

    let score_rows = VandalismScoreEntity::find()
        .filter(ScoreColumn::RevisionId.eq(created.revision_id))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert_eq!(score_rows.len(), 1);
    assert_eq!(score_rows[0].page_id, created.page_id);

    let page = deepwell::services::page::PageService::get(
        runner.context(),
        site_id,
        Reference::Id(created.page_id),
    )
    .await
    .unwrap();
    assert_eq!(page.latest_revision_id, Some(created.revision_id));
}

#[tokio::test]
async fn max_score_takes_no_automatic_action() {
    let mut runner = TestRunner::setup().await;
    let site_id = site_id(&runner).await;
    let actor = create_user(&runner, "no-action").await;
    runner.set_request_context(deepwell::services::RequestContext {
        user_id: Some(actor),
        ..Default::default()
    });

    let created = PageService::create(
        runner.context(),
        CreatePage {
            site_id,
            wikitext: "maximum risk content".to_owned(),
            title: format!("Vandalism no action {}", n()),
            alt_title: None,
            secondary_title: None,
            tags: vec![],
            slug: format!("vandalism-no-action-{}", n()),
            layout: None,
            revision_comments: "create".to_owned(),
            user_id: actor,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .unwrap();

    let page =
        PageService::get(runner.context(), site_id, Reference::Id(created.page_id))
            .await
            .unwrap();
    assert_eq!(page.latest_revision_id, Some(created.revision_id));
    let user = user_model::Entity::find_by_id(actor)
        .one(runner.context().transaction())
        .await
        .unwrap()
        .unwrap();
    assert!(user.deleted_at.is_none(), "no automatic account freeze");
    assert_eq!(
        user_role_model::Entity::find()
            .filter(user_role_model::Column::UserId.eq(actor))
            .count(runner.context().transaction())
            .await
            .unwrap(),
        0,
        "no automatic role restriction should be applied"
    );
}

#[tokio::test]
async fn disabled_globally_or_per_site_records_no_scores_or_flags() {
    let runner = TestRunner::setup().await;
    let site_id = site_id(&runner).await;
    let actor = create_user(&runner, "disabled").await;

    let config = VandalismConfig {
        enabled: false,
        ..VandalismConfig::default()
    };
    VandalismConfigService::set(runner.context(), ADMIN_USER_ID, &config, IP_ADDRESS)
        .await
        .unwrap();
    let (global_page, global_revision) =
        create_unscored_page(&runner, site_id, actor, "should not be scored").await;
    assert!(
        VandalismScoreEntity::find()
            .filter(ScoreColumn::RevisionId.eq(global_revision))
            .one(runner.context().transaction())
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        ReviewItem::find()
            .filter(ItemColumn::ItemType.eq("vandalism_score"))
            .filter(ItemColumn::ObjectId.eq(global_page.to_string()))
            .one(runner.context().transaction())
            .await
            .unwrap()
            .is_none()
    );

    let config = VandalismConfig {
        enabled: true,
        disabled_site_ids: vec![site_id],
        ..VandalismConfig::default()
    };
    VandalismConfigService::set(runner.context(), ADMIN_USER_ID, &config, IP_ADDRESS)
        .await
        .unwrap();
    let disabled = VandalismScoringService::score_and_flag(
        runner.context(),
        ScorePageEdit {
            site_id,
            page_id: global_page,
            revision_id: global_revision,
            actor_user_id: actor,
            event_type: "edit",
            wikitext: "should not be scored either",
            previous_wikitext: None,
            tiered_flag_count: 0,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .unwrap();
    assert!(disabled.is_none());
}

#[tokio::test]
async fn clearing_a_flag_leaves_revision_and_does_not_retrigger() {
    let mut runner = TestRunner::setup().await;
    let site_id = site_id(&runner).await;
    let actor = create_user(&runner, "clear-flag").await;
    runner.set_request_context(deepwell::services::RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });

    let created = PageService::create(
        runner.context(),
        CreatePage {
            site_id,
            wikitext: "flagged content".to_owned(),
            title: format!("Vandalism clear {}", n()),
            alt_title: None,
            secondary_title: None,
            tags: vec![],
            slug: format!("vandalism-clear-{}", n()),
            layout: None,
            revision_comments: "create".to_owned(),
            user_id: actor,
            bypass_filter: true,
            confirm_redirect: false,
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .unwrap();
    let item = ReviewItem::find()
        .filter(ItemColumn::ItemType.eq("vandalism_score"))
        .filter(ItemColumn::ObjectId.eq(created.page_id.to_string()))
        .one(runner.context().transaction())
        .await
        .unwrap()
        .unwrap();

    let resolved = ModerationReviewService::resolve(
        runner.context(),
        ResolveModerationReviewItem {
            review_item_id: item.review_item_id,
            outcome: "no_action".to_owned(),
            resolution_note: Some("reviewed and cleared".to_owned()),
            ip_address: IP_ADDRESS,
        },
    )
    .await
    .unwrap();
    assert_eq!(resolved.status, "resolved");

    let score_model = VandalismScoreEntity::find_by_id(
        item.vandalism_score_id.expect("score id on review item"),
    )
    .one(runner.context().transaction())
    .await
    .unwrap()
    .unwrap();
    let retriggered_id = ModerationReviewService::commit_vandalism_score(
        runner.context(),
        &score_model,
        IP_ADDRESS,
    )
    .await
    .unwrap();
    assert_eq!(retriggered_id, item.review_item_id);

    let items = ReviewItem::find()
        .filter(ItemColumn::ItemType.eq("vandalism_score"))
        .filter(ItemColumn::ObjectId.eq(created.page_id.to_string()))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert_eq!(
        items.len(),
        1,
        "clearing must not create a second flag for the same revision"
    );
    assert_eq!(items[0].status, "resolved");
    let page =
        PageService::get(runner.context(), site_id, Reference::Id(created.page_id))
            .await
            .unwrap();
    assert_eq!(page.latest_revision_id, Some(created.revision_id));
}

#[tokio::test]
async fn edit_at_save_time_scores_and_flags() {
    let mut runner = TestRunner::setup().await;
    let site_id = site_id(&runner).await;
    let actor = create_user(&runner, "edit-flag").await;
    grant_page_edit(&runner, site_id, actor).await;
    runner.set_request_context(deepwell::services::RequestContext {
        user_id: Some(actor),
        ..Default::default()
    });

    let (page_id, revision_id) =
        create_unscored_page(&runner, site_id, ADMIN_USER_ID, "original content").await;
    let lease = acquire_page_edit_lease(&runner, site_id, &json!(page_id), actor).await;
    let edited = run_endpoint!(
        runner,
        page_edit,
        json!({
            "site_id": site_id,
            "page": page_id,
            "last_revision_id": revision_id,
            "revision_comments": "edit",
            "user_id": actor,
            "wikitext": "completely different content",
            "ip_address": "127.0.0.10",
            "lease": lease,
        })
    )
    .expect("edit should produce a revision");

    let stored = VandalismScoreEntity::find()
        .filter(ScoreColumn::RevisionId.eq(edited.revision_id))
        .one(runner.context().transaction())
        .await
        .unwrap()
        .expect("edit should record a score");
    assert_eq!(stored.event_type, "edit");
    assert!(stored.flagged);
    let items = ReviewItem::find()
        .filter(ItemColumn::ItemType.eq("vandalism_score"))
        .filter(ItemColumn::ObjectId.eq(page_id.to_string()))
        .all(runner.context().transaction())
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
}
