#[macro_use]
mod common;

use self::common::TestRunner;
use deepwell::constants::{ADMIN_USER_ID, SAMPLE_USER_ID};
use deepwell::models::moderation_review_incidence::{
    Column as IncidenceColumn, Entity as Incidence,
};
use deepwell::models::moderation_review_item::{
    Column as ItemColumn, Entity as ReviewItem,
};
use deepwell::models::role_permission;
use deepwell::models::site::{Column as SiteColumn, Entity as Site};
use deepwell::services::RequestContext;
use deepwell::services::filter::{CreateFilter, FilterClass, FilterService, FilterType};
use deepwell::services::forum::{CreateForumCategory, CreateForumGroup, ForumService};
use deepwell::services::forum_thread::{CreateForumThread, ForumThreadService};
use deepwell::services::moderation_review::{
    GetModerationReviewItem, ModerationReviewService, ResolveModerationReviewItem,
};
use deepwell::services::page::{CreatePage, PageService};
use deepwell::services::permission::PermissionCache;
use deepwell::services::role::RoleService;
use deepwell::services::user::{CreateUser, UserService};
use deepwell::types::{
    Action, FilterMatchKind, FilterSeverity, Reference, Resource, UserType,
};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use serde_json::json;
use std::sync::atomic::{AtomicU64, Ordering};

static N: AtomicU64 = AtomicU64::new(0);
fn n() -> u64 {
    N.fetch_add(1, Ordering::Relaxed)
}

fn filter(
    pattern: &str,
    kind: FilterMatchKind,
    severity: FilterSeverity,
    reason: Option<&str>,
) -> CreateFilter {
    CreateFilter {
        affects_user: true,
        affects_email: false,
        affects_page: true,
        affects_file: false,
        affects_forum: true,
        affects_message: true,
        match_kind: kind,
        severity,
        public_reason: reason.map(str::to_owned),
        case_sensitive: false,
        regex: pattern.to_owned(),
        description: "tiered moderation test".to_owned(),
    }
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

#[tokio::test]
async fn literal_filters_match_text_not_regex_and_carry_block_reason() {
    let runner = TestRunner::setup().await;
    let ctx = runner.context();
    let unique = format!("literal+[needle]-{}", n());
    let created = FilterService::create(
        ctx,
        None,
        filter(
            &unique,
            FilterMatchKind::Substring,
            FilterSeverity::Block,
            Some("Public literal reason"),
        ),
    )
    .await
    .unwrap();
    assert_eq!(created.match_kind, FilterMatchKind::Substring);
    assert_eq!(created.severity, FilterSeverity::Block);
    assert_eq!(
        created.public_reason.as_deref(),
        Some("Public literal reason")
    );
    let matcher =
        FilterService::get_matcher(ctx, FilterClass::Platform, FilterType::Page)
            .await
            .unwrap();
    matcher
        .verify(
            ctx,
            "title",
            &format!("prefix {} suffix", unique.to_uppercase()),
            deepwell::services::audit::ObjectScope::Other,
            common::IP_ADDRESS,
        )
        .await
        .expect_err("literal text should match case-insensitively");
    matcher
        .verify(
            ctx,
            "title",
            "literal needle-",
            deepwell::services::audit::ObjectScope::Other,
            common::IP_ADDRESS,
        )
        .await
        .expect("regex metacharacters in the literal must not become a pattern");
    let compat_suffix = n();
    let compat = format!("ＦＵＬＬＷＩＤＴＨ-{compat_suffix}");
    let compat_rule = FilterService::create(
        ctx,
        None,
        filter(
            &compat,
            FilterMatchKind::Substring,
            FilterSeverity::Block,
            Some("Compatibility reason"),
        ),
    )
    .await
    .unwrap();
    assert_eq!(compat_rule.regex, format!("fullwidth-{compat_suffix}"));
    let matcher =
        FilterService::get_matcher(ctx, FilterClass::Platform, FilterType::Page)
            .await
            .unwrap();
    matcher
        .verify(
            ctx,
            "title",
            &format!("prefix FULLWIDTH-{compat_suffix} suffix"),
            deepwell::services::audit::ObjectScope::Other,
            common::IP_ADDRESS,
        )
        .await
        .expect_err("NFKC compatibility forms and case fold together");
    let spaced_suffix = n();
    let spaced = format!("wide\u{a0}space-{spaced_suffix}");
    FilterService::create(
        ctx,
        None,
        filter(
            &spaced,
            FilterMatchKind::Substring,
            FilterSeverity::Block,
            Some("Whitespace reason"),
        ),
    )
    .await
    .unwrap();
    let matcher =
        FilterService::get_matcher(ctx, FilterClass::Platform, FilterType::Page)
            .await
            .unwrap();
    matcher
        .verify(
            ctx,
            "title",
            &format!("wide space-{spaced_suffix}"),
            deepwell::services::audit::ObjectScope::Other,
            common::IP_ADDRESS,
        )
        .await
        .expect_err("NFKC normalizes compatibility whitespace");
    let homoglyph_unique = format!("latin-a-{}", n());
    FilterService::create(
        ctx,
        None,
        filter(
            &homoglyph_unique,
            FilterMatchKind::Substring,
            FilterSeverity::Block,
            Some("Homoglyph reason"),
        ),
    )
    .await
    .unwrap();
    let matcher =
        FilterService::get_matcher(ctx, FilterClass::Platform, FilterType::Page)
            .await
            .unwrap();
    matcher
        .verify(
            ctx,
            "title",
            &homoglyph_unique.replace("latin-a", "latin-"),
            deepwell::services::audit::ObjectScope::Other,
            common::IP_ADDRESS,
        )
        .await
        .expect("homoglyphs are outside the documented normalization contract");
    matcher
        .verify(
            ctx,
            "title",
            &format!("wide\u{200b}space-{spaced_suffix}"),
            deepwell::services::audit::ObjectScope::Other,
            common::IP_ADDRESS,
        )
        .await
        .expect("invisible characters are not stripped by normalization");

    let bad = FilterService::create(
        ctx,
        None,
        filter("x", FilterMatchKind::Substring, FilterSeverity::Block, None),
    )
    .await
    .expect_err("blocking literal rules require a public reason");
    assert!(format!("{bad:?}").contains("public reason"));
    let bad = FilterService::create(
        ctx,
        None,
        filter("(", FilterMatchKind::Regex, FilterSeverity::Block, None),
    )
    .await
    .expect_err("invalid regex remains invalid");
    let _ = bad;
}

#[tokio::test]
async fn page_forum_dm_and_user_flags_create_coalesced_review_evidence() {
    let mut runner = TestRunner::setup().await;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let ctx = runner.context();
    let site_id = site_id(&runner).await;
    let unique = format!("flag-term-{}", n());
    FilterService::create(
        ctx,
        None,
        filter(
            &unique,
            FilterMatchKind::Substring,
            FilterSeverity::Flag,
            None,
        ),
    )
    .await
    .unwrap();

    let page = PageService::create(
        ctx,
        CreatePage {
            site_id,
            wikitext: format!("body with {unique}"),
            title: format!("Tiered page {unique}"),
            alt_title: None,
            secondary_title: None,
            tags: vec![],
            slug: format!("tiered-page-{unique}"),
            layout: None,
            revision_comments: "tiered moderation test".to_owned(),
            user_id: SAMPLE_USER_ID,
            bypass_filter: false,
            confirm_redirect: false,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("flagged page creation should succeed");
    assert_eq!(
        page.content_flags.len(),
        2,
        "title and wikitext should both report warnings"
    );

    let group = ForumService::create_group(
        ctx,
        CreateForumGroup {
            site_id,
            user_id: ADMIN_USER_ID,
            name: format!("tiered group {}", unique),
            description: String::new(),
            visible: true,
            sort_index: None,
            from_wikidot: false,
        },
    )
    .await
    .unwrap();
    let category = ForumService::create_category(
        ctx,
        CreateForumCategory {
            forum_group_id: group.forum_group_id,
            user_id: ADMIN_USER_ID,
            name: format!("tiered category {}", unique),
            description: String::new(),
            sort_index: None,
            max_nest_level: None,
            per_page_discussion: None,
            layout: None,
            from_wikidot: false,
        },
    )
    .await
    .unwrap();
    let admin_role = RoleService::get(
        ctx,
        site_id,
        Reference::Slug(std::borrow::Cow::Borrowed("admin")),
    )
    .await
    .unwrap();
    role_permission::ActiveModel {
        role_id: Set(admin_role.role_id),
        site_id: Set(site_id),
        resource_type: Set(Resource::ForumCategory),
        resource_category_id: Set(Some(category.forum_category_id)),
        action: Set(Action::Create),
        ..Default::default()
    }
    .insert(ctx.transaction())
    .await
    .unwrap();
    PermissionCache::invalidate_site(ctx, site_id)
        .await
        .unwrap();

    let thread = ForumThreadService::create(
        ctx,
        CreateForumThread {
            forum_category_id: category.forum_category_id,
            user_id: ADMIN_USER_ID,
            associated_page_id: None,
            title: format!("thread {}", unique),
            description: String::new(),
            sticky: false,
            from_wikidot: false,
        },
    )
    .await
    .unwrap();
    let post = run_endpoint!(
        runner,
        forum_post_create,
        json!({
            "site_id": site_id, "forum_thread_id": thread.forum_thread_id, "parent_post_id": null, "title": format!("post {}", unique),
            "wikitext": format!("post body {}", unique), "ip_address": "127.0.0.10"
        })
    );
    assert!(!post.content_flags.is_empty());

    let draft = run_endpoint!(
        runner,
        message_draft_create,
        json!({
            "user_id": ADMIN_USER_ID, "recipients": [SAMPLE_USER_ID], "carbon_copy": [], "blind_carbon_copy": [],
            "locale": "en", "subject": format!("message {}", unique), "wikitext": "ordinary body", "reply_to": null, "forwarded_from": null
        })
    );
    let sent = run_endpoint!(
        runner,
        message_draft_send,
        json!({"message_draft_id": draft.external_id, "ip_address": "127.0.0.10"})
    );
    assert!(!sent.content_flags.is_empty());

    let user = UserService::create(
        ctx,
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Tiered User {unique}"),
            email: format!("tiered-{unique}@example.invalid"),
            locales: vec!["en".into()],
            password: "tiered-test-password".into(),
            bypass_filter: false,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .expect("flagged user creation should succeed");
    assert!(!user.content_flags.is_empty());

    let items = ReviewItem::find()
        .filter(ItemColumn::FilterId.is_not_null())
        .all(ctx.transaction())
        .await
        .unwrap();
    assert!(
        items.iter().any(|item| item.object_type == "page"
            && item.object_id == page.page_id.to_string())
    );
    assert!(items.iter().any(|item| item.object_type == "forum_post"
        && item.object_id == post.forum_post_id.to_string()));
    assert!(
        items
            .iter()
            .any(|item| item.object_type == "message"
                && item.object_id == sent.external_id)
    );
    assert!(
        items.iter().any(|item| item.object_type == "user"
            && item.object_id == user.user_id.to_string())
    );

    let review = items
        .iter()
        .find(|item| {
            item.object_type == "page" && item.object_id == page.page_id.to_string()
        })
        .unwrap();
    let detail = ModerationReviewService::get(
        ctx,
        GetModerationReviewItem {
            review_item_id: review.review_item_id,
        },
    )
    .await
    .unwrap();
    assert_eq!(detail.item.occurrence_count, 1);
    assert!(!detail.incidences.is_empty());
    assert!(
        detail
            .incidences
            .iter()
            .all(|incidence| !incidence.submitted_value.is_empty())
    );

    let resolved = ModerationReviewService::resolve(
        ctx,
        ResolveModerationReviewItem {
            review_item_id: review.review_item_id,
            outcome: "action_taken".to_owned(),
            resolution_note: Some("covered in test".to_owned()),
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .unwrap();
    assert_eq!(resolved.status, "resolved");
    assert_eq!(resolved.resolution_outcome.as_deref(), Some("action_taken"));
}

#[tokio::test]
async fn review_item_coalesces_same_object_field_and_filter() {
    let runner = TestRunner::setup().await;
    let ctx = runner.context();
    let unique = format!("coalesce-term-{}", n());
    let rule = FilterService::create(
        ctx,
        None,
        filter(
            &unique,
            FilterMatchKind::Substring,
            FilterSeverity::Flag,
            None,
        ),
    )
    .await
    .unwrap();
    let matcher =
        FilterService::get_matcher(ctx, FilterClass::Platform, FilterType::Page)
            .await
            .unwrap();
    let flags = matcher
        .verify_or_override(
            ctx,
            "title",
            &unique,
            deepwell::services::audit::ObjectScope::Other,
            None,
            common::IP_ADDRESS,
            false,
        )
        .await
        .unwrap();
    assert_eq!(flags.len(), 1);
    for _ in 0..2 {
        ModerationReviewService::commit_filter_flags(
            ctx,
            flags.clone(),
            None,
            "page",
            "90001",
            common::IP_ADDRESS,
        )
        .await
        .unwrap();
    }
    let item = ReviewItem::find()
        .filter(ItemColumn::FilterId.eq(rule.filter_id))
        .filter(ItemColumn::ObjectId.eq("90001"))
        .one(ctx.transaction())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(item.occurrence_count, 2);
    let incidences = Incidence::find()
        .filter(IncidenceColumn::ReviewItemId.eq(item.review_item_id))
        .all(ctx.transaction())
        .await
        .unwrap();
    assert_eq!(incidences.len(), 2);
}

#[tokio::test]
async fn review_endpoints_enforce_platform_admin_authorization() {
    let mut runner = TestRunner::setup().await;
    let user_id = UserService::create(
        runner.context(),
        CreateUser {
            user_type: UserType::Regular,
            name: format!("Review Unauthorized {}", n()),
            email: format!("review-unauth-{}@example.invalid", n()),
            locales: vec!["en".into()],
            password: "tiered-test-password".into(),
            bypass_filter: true,
            bypass_email_verification: true,
            override_user_id: None,
            passcode: None,
            ip_address: common::IP_ADDRESS,
        },
    )
    .await
    .unwrap()
    .user_id;
    runner.set_request_context(RequestContext {
        user_id: Some(user_id),
        ..Default::default()
    });
    let denied =
        run_endpoint_err!(runner, moderation_review_list, json!({"site_id": null}));
    let _ = denied;
    runner.set_request_context(RequestContext {
        user_id: Some(ADMIN_USER_ID),
        ..Default::default()
    });
    let list = run_endpoint!(
        runner,
        moderation_review_list,
        json!({"site_id": null, "status": "open"})
    );
    assert!(list.items.len() <= 50);
}
