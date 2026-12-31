/*
 * tests/integration_a/forum_batching.rs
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

use crate::common;
use crate::common::TestRunner;
use deepwell::constants::{ADMIN_USER_ID, SAMPLE_USER_ID, SYSTEM_USER_ID};
use deepwell::error::ErrorType;
use deepwell::models::{
    forum_post, forum_post_lock, moderation_review_incidence, moderation_review_item,
    page, role, role_permission,
};
use deepwell::services::audit::ObjectScope;
use deepwell::services::filter::{CreateFilter, FilterClass, FilterService, FilterType};
use deepwell::services::forum::{CreateForumCategory, CreateForumGroup, ForumService};
use deepwell::services::forum_post::{
    CreateForumPost, ForumPostService, StaffPostReplyStatus,
};
use deepwell::services::forum_thread::{CreateForumThread, ForumThreadService};
use deepwell::services::moderation_review::ModerationReviewService;
use deepwell::services::relation::{
    CreateSiteMember, GetSiteMember, PageAttributionKind, PageAttributionMetadata,
    RelationObject, SiteMemberAccepted, SiteMemberData,
};
use deepwell::services::role::SystemRole;
use deepwell::services::{RelationService, RequestContext};
use deepwell::types::{
    Action, FilterMatchKind, FilterSeverity, PageVisibilityPolicy, RelationType, Resource,
};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use serde_json::{Value, json};
use time::OffsetDateTime;

const PLAIN_MEMBER_USER_ID: i64 = -6;

fn act_as(runner: &mut TestRunner, user_id: Option<i64>, site_id: i64) {
    runner.set_request_context(RequestContext {
        user_id,
        site_id: Some(site_id),
        ..Default::default()
    });
}

async fn authoring_site(runner: &TestRunner) -> i64 {
    run_endpoint!(runner, site_get, json!({ "site": "scpaiueouiuiuiui" }))
        .expect("editable authoring site should exist")
        .site
        .site_id
}

async fn ensure_member(runner: &TestRunner, site_id: i64, user_id: i64) {
    let member = RelationService::get_optional_site_member(
        runner.context(),
        GetSiteMember { site_id, user_id },
    )
    .await
    .expect("site membership should be readable");
    if member.is_none() {
        RelationService::create_site_member(
            runner.context(),
            CreateSiteMember {
                site_id,
                user_id,
                metadata: SiteMemberData {
                    accepted: SiteMemberAccepted::Accepted(SYSTEM_USER_ID),
                },
                created_by: SYSTEM_USER_ID,
            },
            common::IP_ADDRESS,
        )
        .await
        .expect("membership fixture should insert");
    }
}

async fn create_category(runner: &TestRunner, site_id: i64, name: &str) -> i64 {
    let group = ForumService::create_group(
        runner.context(),
        CreateForumGroup {
            site_id,
            user_id: ADMIN_USER_ID,
            name: format!("{name} group"),
            description: String::new(),
            visible: true,
            sort_index: None,
            from_wikidot: false,
        },
    )
    .await
    .expect("forum group fixture should insert");
    ForumService::create_category(
        runner.context(),
        CreateForumCategory {
            forum_group_id: group.forum_group_id,
            user_id: ADMIN_USER_ID,
            name: format!("{name} category"),
            description: String::new(),
            sort_index: None,
            max_nest_level: Some(3),
            per_page_discussion: Some(false),
            layout: None,
            from_wikidot: false,
        },
    )
    .await
    .expect("forum category fixture should insert")
    .forum_category_id
}

async fn create_thread(
    runner: &TestRunner,
    forum_category_id: i64,
    associated_page_id: Option<i64>,
) -> i64 {
    ForumThreadService::create(
        runner.context(),
        CreateForumThread {
            forum_category_id,
            user_id: ADMIN_USER_ID,
            associated_page_id,
            title: "Batched thread".to_owned(),
            description: String::new(),
            sticky: false,
            from_wikidot: false,
        },
    )
    .await
    .expect("forum thread fixture should insert")
    .forum_thread_id
}

fn new_post(
    forum_thread_id: i64,
    parent_post_id: Option<i64>,
    user_id: i64,
    wikitext: &str,
) -> CreateForumPost {
    CreateForumPost {
        forum_thread_id,
        parent_post_id,
        user_id,
        title: format!("Title of {wikitext}"),
        wikitext: wikitext.to_owned(),
        comments: String::new(),
        from_wikidot: false,
    }
}

async fn create_page(runner: &mut TestRunner, site_id: i64, slug: &str) -> i64 {
    act_as(runner, Some(ADMIN_USER_ID), site_id);
    run_endpoint!(
        runner,
        page_create,
        json!({
            "site_id": site_id,
            "wikitext": "forum batching page",
            "title": "Forum batching",
            "alt_title": null,
            "slug": slug,
            "layout": "wikidot",
            "revision_comments": "",
            "user_id": ADMIN_USER_ID,
            "ip_address": common::IP_ADDRESS,
        }),
    )
    .page_id
}

async fn change_page(runner: &TestRunner, change: page::ActiveModel) {
    change
        .update(runner.context().transaction())
        .await
        .expect("page fixture should update");
}

async fn let_only_page_authors_view(runner: &TestRunner, site_id: i64, page_id: i64) {
    let transaction = runner.context().transaction();
    let category_id = page::Entity::find_by_id(page_id)
        .one(transaction)
        .await
        .expect("page should be readable")
        .expect("page should exist")
        .page_category_id;
    let page_author = role::Entity::find()
        .filter(role::Column::SiteId.eq(site_id))
        .filter(role::Column::Name.eq(<&str>::from(SystemRole::PageAuthor)))
        .one(transaction)
        .await
        .expect("roles should be readable")
        .expect("the site should have a page author role");
    role_permission::ActiveModel {
        role_id: Set(page_author.role_id),
        site_id: Set(site_id),
        resource_type: Set(Resource::Page),
        resource_category_id: Set(Some(category_id)),
        action: Set(Action::View),
        ..Default::default()
    }
    .insert(transaction)
    .await
    .expect("category grant fixture should insert");
}

#[tokio::test]
async fn posts_on_many_pages_follow_each_page_rule() {
    let mut runner = TestRunner::setup().await;
    let site_id = authoring_site(&runner).await;
    ensure_member(&runner, site_id, SAMPLE_USER_ID).await;
    ensure_member(&runner, site_id, PLAIN_MEMBER_USER_ID).await;

    let mut pages = Vec::new();
    for slug in [
        "forum-batch-one",
        "forum-batch-two",
        "forum-batch-locked:three",
        "forum-batch-locked:four",
        "forum-batch-members",
        "forum-batch-reserved",
        "forum-batch-gone",
    ] {
        pages.push(create_page(&mut runner, site_id, slug).await);
    }
    let [one, two, three, four, members, reserved, gone] = pages[..] else {
        panic!("seven pages should exist");
    };

    let category_id = create_category(&runner, site_id, "batched posts").await;
    let mut posts = Vec::new();
    for page_id in [one, two, three, four, members, reserved, gone] {
        let thread_id = create_thread(&runner, category_id, Some(page_id)).await;
        let mut ids = Vec::new();
        for (user_id, body) in [(ADMIN_USER_ID, "first"), (SAMPLE_USER_ID, "second")] {
            let wikitext = format!("{body} on {page_id}");
            let post = ForumPostService::create(
                runner.context(),
                new_post(thread_id, None, user_id, &wikitext),
            )
            .await
            .expect("forum post fixture should insert");
            ids.push(post.forum_post_id);
        }
        posts.push(ids);
    }
    create_thread(&runner, category_id, None).await;

    let_only_page_authors_view(&runner, site_id, three).await;
    RelationService::create(
        runner.context(),
        RelationType::PageAttribution,
        RelationObject::Page(four),
        RelationObject::User(SAMPLE_USER_ID),
        SYSTEM_USER_ID,
        &PageAttributionMetadata {
            attribution_type: PageAttributionKind::Author,
            attribution_date: OffsetDateTime::now_utc().date(),
        },
    )
    .await
    .expect("attribution fixture should insert");
    change_page(
        &runner,
        page::ActiveModel {
            page_id: Set(members),
            visibility_policy: Set(PageVisibilityPolicy::MembersOnly),
            ..Default::default()
        },
    )
    .await;
    page::Entity::delete_many()
        .filter(page::Column::SiteId.eq(site_id))
        .filter(page::Column::Slug.eq("_admin"))
        .exec(runner.context().transaction())
        .await
        .expect("a seeded _admin page should make room for the fixture");
    change_page(
        &runner,
        page::ActiveModel {
            page_id: Set(reserved),
            slug: Set("_admin".to_owned()),
            ..Default::default()
        },
    )
    .await;
    change_page(
        &runner,
        page::ActiveModel {
            page_id: Set(gone),
            deleted_at: Set(Some(OffsetDateTime::now_utc())),
            ..Default::default()
        },
    )
    .await;

    let every_post = posts.concat();
    for (user_id, viewable) in [
        (None, vec![0, 1]),
        (Some(PLAIN_MEMBER_USER_ID), vec![0, 1, 4]),
        (Some(SAMPLE_USER_ID), vec![0, 1, 3, 4]),
        (Some(ADMIN_USER_ID), vec![0, 1, 4, 5]),
    ] {
        act_as(&mut runner, user_id, site_id);
        let expected = viewable
            .iter()
            .flat_map(|&index: &usize| posts[index].clone())
            .collect::<Vec<_>>();
        let mut selected =
            run_endpoint!(runner, forum_post_select, json!({ "site_id": site_id }));
        selected.retain(|id| every_post.contains(id));
        assert_eq!(selected, expected, "viewer {user_id:?}");

        let requested = every_post
            .iter()
            .rev()
            .chain(&every_post[..1])
            .copied()
            .collect::<Vec<_>>();
        let mut found = Vec::<Value>::new();
        for posts in requested.chunks(8) {
            let output = run_endpoint!(
                runner,
                forum_post_get,
                json!({ "site_id": site_id, "posts": posts }),
            );
            found.extend(
                output.iter().map(|post| {
                    serde_json::to_value(post).expect("posts should serialize")
                }),
            );
        }
        let visible = requested
            .into_iter()
            .filter(|id| expected.contains(id))
            .collect::<Vec<_>>();
        assert_eq!(
            found.iter().map(|post| &post["id"]).collect::<Vec<_>>(),
            visible.iter().collect::<Vec<_>>(),
            "viewer {user_id:?}"
        );
        let first = found.last().expect("the first post is always visible");
        assert_eq!(first["fullname"], "forum-batch-one");
        assert_eq!(first["content"], format!("first on {one}"));
        assert_eq!(first["title"], format!("Title of first on {one}"));
    }
    runner.teardown().await;
}

async fn insert_chain(
    runner: &TestRunner,
    site_id: i64,
    forum_category_id: i64,
    forum_thread_id: i64,
    length: usize,
) -> Vec<i64> {
    let transaction = runner.context().transaction();
    let root = ForumPostService::create(
        runner.context(),
        new_post(forum_thread_id, None, ADMIN_USER_ID, "root"),
    )
    .await
    .expect("root post fixture should insert")
    .forum_post_id;
    let forum_group_id = forum_post::Entity::find_by_id(root)
        .one(transaction)
        .await
        .expect("root post should be readable")
        .expect("root post should exist")
        .forum_group_id;
    let mut chain = vec![root];
    while chain.len() < length {
        let post = forum_post::ActiveModel {
            parent_post_id: Set(chain.last().copied()),
            forum_thread_id: Set(forum_thread_id),
            forum_category_id: Set(forum_category_id),
            forum_group_id: Set(forum_group_id),
            site_id: Set(site_id),
            user_id: Set(ADMIN_USER_ID),
            from_wikidot: Set(false),
            ..Default::default()
        }
        .insert(transaction)
        .await
        .expect("reply fixture should insert");
        chain.push(post.forum_post_id);
    }
    chain
}

async fn change_post(runner: &TestRunner, change: forum_post::ActiveModel) {
    change
        .update(runner.context().transaction())
        .await
        .expect("forum post fixture should update");
}

#[tokio::test]
async fn replies_deep_in_a_thread_follow_every_ancestor() {
    let mut runner = TestRunner::setup().await;
    let site_id = authoring_site(&runner).await;
    ensure_member(&runner, site_id, PLAIN_MEMBER_USER_ID).await;
    let category_id = create_category(&runner, site_id, "batched replies").await;
    let thread_id = create_thread(&runner, category_id, None).await;
    let chain = insert_chain(&runner, site_id, category_id, thread_id, 65).await;
    act_as(&mut runner, Some(PLAIN_MEMBER_USER_ID), site_id);
    let ctx = runner.context();
    let reply = async |parent: i64, wikitext: &str| {
        ForumPostService::create(
            ctx,
            new_post(thread_id, Some(parent), PLAIN_MEMBER_USER_ID, wikitext),
        )
        .await
    };

    let created = reply(chain[39], "capped at the nesting limit")
        .await
        .expect("a deep reply should be accepted");
    let created = forum_post::Entity::find_by_id(created.forum_post_id)
        .one(ctx.transaction())
        .await
        .expect("the reply should be readable")
        .expect("the reply should exist");
    assert_eq!(created.parent_post_id, Some(chain[38]));
    reply(chain[63], "at the ancestor limit")
        .await
        .expect("64 posts are within the lock check limit");
    let error = reply(chain[64], "past the ancestor limit")
        .await
        .unwrap_err();
    assert_contains_error!(error, ErrorType::PermissionDenied);

    let lock = forum_post_lock::ActiveModel {
        forum_post_id: Set(chain[1]),
        user_id: Set(ADMIN_USER_ID),
        reason: Set("batched".to_owned()),
        lock_type: Set("moderator_only".to_owned()),
        cascading: Set(false),
        ..Default::default()
    }
    .insert(ctx.transaction())
    .await
    .expect("post lock fixture should insert");
    reply(chain[30], "below a lock that does not cascade")
        .await
        .expect("a lock that does not cascade should leave replies open");
    let cascade = |expires_at| forum_post_lock::ActiveModel {
        forum_post_lock_id: Set(lock.forum_post_lock_id),
        cascading: Set(true),
        expires_at: Set(expires_at),
        ..Default::default()
    };
    cascade(None)
        .update(ctx.transaction())
        .await
        .expect("post lock fixture should update");
    let error = reply(chain[30], "below a cascading lock")
        .await
        .unwrap_err();
    assert_contains_error!(error, ErrorType::PermissionDenied);
    let past = OffsetDateTime::now_utc() - time::Duration::days(1);
    cascade(Some(past))
        .update(ctx.transaction())
        .await
        .expect("post lock fixture should update");
    reply(chain[30], "below an expired lock")
        .await
        .expect("an expired lock should leave replies open");

    let staff = |status: StaffPostReplyStatus| forum_post::ActiveModel {
        forum_post_id: Set(chain[2]),
        is_staff_post: Set(true),
        staff_reply_status: Set(status.as_str().to_owned()),
        ..Default::default()
    };
    change_post(&runner, staff(StaffPostReplyStatus::Protected)).await;
    let error = reply(chain[30], "not mentioned").await.unwrap_err();
    assert_contains_error!(error, ErrorType::ForumStaffPostRestricted { .. });

    let member = run_endpoint!(runner, user_get, json!({ "user": PLAIN_MEMBER_USER_ID }))
        .expect("the member should exist");
    let member = serde_json::to_value(member).expect("the member should serialize");
    let slug = member["slug"].as_str().expect("the member has a slug");
    let mention = ForumPostService::create(
        ctx,
        new_post(
            thread_id,
            Some(chain[0]),
            ADMIN_USER_ID,
            &format!("over to @{slug}"),
        ),
    )
    .await
    .expect("the mentioning post should insert")
    .forum_post_id;
    change_post(
        &runner,
        forum_post::ActiveModel {
            forum_post_id: Set(chain[5]),
            parent_post_id: Set(Some(mention)),
            ..Default::default()
        },
    )
    .await;
    change_post(
        &runner,
        forum_post::ActiveModel {
            forum_post_id: Set(chain[6]),
            is_staff_post: Set(true),
            staff_reply_status: Set("protected".to_owned()),
            ..Default::default()
        },
    )
    .await;
    reply(chain[30], "mentioned by an ancestor")
        .await
        .expect("a member mentioned above should be able to reply");
    change_post(
        &runner,
        forum_post::ActiveModel {
            forum_post_id: Set(chain[6]),
            staff_reply_status: Set("closed".to_owned()),
            ..Default::default()
        },
    )
    .await;
    let error = reply(chain[30], "below a closed staff post")
        .await
        .unwrap_err();
    assert_contains_error!(error, ErrorType::ForumStaffPostRestricted { .. });

    change_post(
        &runner,
        forum_post::ActiveModel {
            forum_post_id: Set(chain[6]),
            is_staff_post: Set(false),
            deleted_at: Set(Some(OffsetDateTime::now_utc())),
            deleted_by: Set(Some(ADMIN_USER_ID)),
            ..Default::default()
        },
    )
    .await;
    let error = reply(chain[30], "below a deleted post").await.unwrap_err();
    assert_contains_error!(error, ErrorType::ForumPostNotFound);
    runner.teardown().await;
}

#[tokio::test]
async fn tags_and_repeated_flags_are_stored_once_each() {
    let mut runner = TestRunner::setup().await;
    let site_id = authoring_site(&runner).await;
    act_as(&mut runner, Some(ADMIN_USER_ID), site_id);
    let category_id = create_category(&runner, site_id, "batched tags").await;
    let forum_thread_id = create_thread(&runner, category_id, None).await;
    let forum_post_id = ForumPostService::create(
        runner.context(),
        new_post(forum_thread_id, None, ADMIN_USER_ID, "tagged"),
    )
    .await
    .expect("forum post fixture should insert")
    .forum_post_id;
    for tags in [
        json!(["idea", "draft", "critique", "Draft"]),
        json!(["draft", "greenlit", "released"]),
        json!([]),
    ] {
        let mut expected = tags
            .as_array()
            .expect("tags are a list")
            .iter()
            .map(|tag| tag.as_str().expect("tags are text").to_lowercase())
            .collect::<Vec<_>>();
        expected.sort();
        expected.dedup();
        let thread = run_endpoint!(
            runner,
            forum_thread_tags_set,
            json!({ "forum_thread_id": forum_thread_id, "tags": tags }),
        );
        assert_eq!(thread.tags, expected);
        let post = run_endpoint!(
            runner,
            forum_post_tags_set,
            json!({ "forum_post_id": forum_post_id, "tags": tags }),
        );
        assert_eq!(post.tags, expected);
    }

    let ctx = runner.context();
    for term in ["batched-flag-a", "batched-flag-b"] {
        FilterService::create(
            ctx,
            None,
            CreateFilter {
                affects_user: false,
                affects_email: false,
                affects_page: false,
                affects_file: false,
                affects_forum: true,
                affects_message: false,
                match_kind: FilterMatchKind::Substring,
                severity: FilterSeverity::Flag,
                public_reason: None,
                case_sensitive: false,
                regex: term.to_owned(),
                description: "forum batching".to_owned(),
            },
        )
        .await
        .expect("filter fixture should insert");
    }
    let matcher =
        FilterService::get_matcher(ctx, FilterClass::Platform, FilterType::Forum)
            .await
            .expect("the filter matcher should load");
    let mut flags = Vec::new();
    for (field, text) in [
        ("title", "batched-flag-a"),
        ("wikitext", "batched-flag-a batched-flag-b"),
        ("title", "batched-flag-a"),
    ] {
        flags.extend(
            matcher
                .verify_or_override(
                    ctx,
                    field,
                    text,
                    ObjectScope::Other,
                    None,
                    common::IP_ADDRESS,
                    false,
                )
                .await
                .expect("flag filters should not block"),
        );
    }
    assert_eq!(flags.len(), 4);
    for _ in 0..2 {
        let warnings = ModerationReviewService::commit_filter_flags(
            ctx,
            flags.clone(),
            Some(site_id),
            "forum_post",
            &forum_post_id.to_string(),
            common::IP_ADDRESS,
        )
        .await
        .expect("filter flags should commit");
        assert_eq!(warnings.len(), 4);
    }
    let items = moderation_review_item::Entity::find()
        .filter(moderation_review_item::Column::ObjectId.eq(forum_post_id.to_string()))
        .order_by_asc(moderation_review_item::Column::ReviewItemId)
        .all(ctx.transaction())
        .await
        .expect("review items should be readable");
    assert_eq!(
        items
            .iter()
            .map(|item| (item.field.as_deref(), item.occurrence_count))
            .collect::<Vec<_>>(),
        [
            (Some("title"), 4),
            (Some("wikitext"), 2),
            (Some("wikitext"), 2)
        ]
    );
    let incidences = moderation_review_incidence::Entity::find()
        .filter(
            moderation_review_incidence::Column::ReviewItemId
                .is_in(items.iter().map(|item| item.review_item_id)),
        )
        .all(ctx.transaction())
        .await
        .expect("review incidences should be readable");
    assert_eq!(incidences.len(), 8);
    runner.teardown().await;
}
