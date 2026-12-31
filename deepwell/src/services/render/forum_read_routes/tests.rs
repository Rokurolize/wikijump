/*
 * services/render/forum_read_routes/tests.rs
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
use crate::models::user_role;
use crate::services::context::test_database::{TestDatabase, TestRuntime, row};
use crate::services::context::test_state::{sample_role, sample_site};
use crate::services::render::forum_comments::tests::{
    COMMENTS_SQL, MEMBER, RECENT_SQL, ROOT_COUNT_SQL, STAFF_SQL, START_SQL, THREAD,
    VISIBLE_THREADS_SQL, open_forum, post_tree, signed_in, start_row, visible_threads,
    with_activity,
};
use crate::services::render::forum_test_support::{Row, post_row, rows, text_rows};
use crate::types::{Action, Resource};
use sea_orm::MockRow;
use time::OffsetDateTime;

fn pager(page: u32) -> String {
    let mut output = String::new();
    push_forum_category_pager(&mut output, 1_113_520, page, 11);
    output
}

#[test]
fn category_pager_matches_the_four_sealed_live_sequences() {
    assert_eq!(
        pager(1),
        concat!(
            r#"<div class="pager"><span class="pager-no">page 1 of 11</span>"#,
            r#"<span class="current">1</span><span class="target"><a href="/forum/c-1113520/p/2">2</a></span>"#,
            r#"<span class="target"><a href="/forum/c-1113520/p/3">3</a></span><span class="dots">...</span>"#,
            r#"<span class="target"><a href="/forum/c-1113520/p/10">10</a></span><span class="target"><a href="/forum/c-1113520/p/11">11</a></span>"#,
            r#"<span class="target"><a href="/forum/c-1113520/p/2">next &raquo;</a></span></div>"#,
        ),
    );
    assert_eq!(
        pager(2),
        concat!(
            r#"<div class="pager"><span class="pager-no">page 2 of 11</span><span class="target"><a href="/forum/c-1113520/p/1">&laquo; previous</a></span>"#,
            r#"<span class="target"><a href="/forum/c-1113520/p/1">1</a></span><span class="current">2</span>"#,
            r#"<span class="target"><a href="/forum/c-1113520/p/3">3</a></span><span class="target"><a href="/forum/c-1113520/p/4">4</a></span>"#,
            r#"<span class="dots">...</span><span class="target"><a href="/forum/c-1113520/p/10">10</a></span>"#,
            r#"<span class="target"><a href="/forum/c-1113520/p/11">11</a></span><span class="target"><a href="/forum/c-1113520/p/3">next &raquo;</a></span></div>"#,
        ),
    );
    assert_eq!(
        pager(11),
        concat!(
            r#"<div class="pager"><span class="pager-no">page 11 of 11</span><span class="target"><a href="/forum/c-1113520/p/10">&laquo; previous</a></span>"#,
            r#"<span class="target"><a href="/forum/c-1113520/p/1">1</a></span><span class="target"><a href="/forum/c-1113520/p/2">2</a></span>"#,
            r#"<span class="dots">...</span><span class="target"><a href="/forum/c-1113520/p/9">9</a></span>"#,
            r#"<span class="target"><a href="/forum/c-1113520/p/10">10</a></span><span class="current">11</span></div>"#,
        ),
    );
    assert_eq!(
        pager(12),
        concat!(
            r#"<div class="pager"><span class="pager-no">page 12 of 11</span><span class="target"><a href="/forum/c-1113520/p/11">&laquo; previous</a></span>"#,
            r#"<span class="target"><a href="/forum/c-1113520/p/1">1</a></span><span class="target"><a href="/forum/c-1113520/p/2">2</a></span>"#,
            r#"<span class="dots">...</span><span class="target"><a href="/forum/c-1113520/p/10">10</a></span>"#,
            r#"<span class="target"><a href="/forum/c-1113520/p/11">11</a></span><span class="current">12</span>"#,
            r#"<span class="target"><a href="/forum/c-1113520/p/13">next &raquo;</a></span></div>"#,
        ),
    );
}

#[test]
fn category_pager_is_absent_for_a_single_page() {
    let mut output = String::new();
    push_forum_category_pager(&mut output, 1_113_520, 1, 1);
    assert_eq!(output, "", "a single-page category must not render a pager",);
}

#[test]
fn forum_category_and_thread_rss_chrome_uses_the_same_origin_feed_icon() {
    const ICON: &str = "<img src=\"/common--theme/base/images/feed/feed-icon-14x14.png\" alt=\"rss icon\"/>";

    let category = render_forum_category(7, "Group", "Category", "", &[], 1, None);
    assert!(category.contains(ICON));

    let thread = ForumThreadView {
        forum_thread_id: 11,
        forum_category_id: 7,
        group_name: "Group".to_owned(),
        category_name: "Category".to_owned(),
        title: "Thread".to_owned(),
        description: String::new(),
        page_slug: None,
        page_title: None,
        created_at: time::OffsetDateTime::UNIX_EPOCH,
        post_count: 0,
        creator: forum_guest_user("Guest".to_owned(), "0".repeat(32)),
        last_post: None,
    };
    let thread_html = render_forum_thread(&thread, "", false, None);
    assert!(thread_html.contains(ICON));

    for rendered in [category, thread_html] {
        assert!(!rendered.contains("www.wikidot.com/common--theme"));
    }
}

#[test]
fn page_discussion_thread_links_its_page_instead_of_a_summary() {
    let mut thread = ForumThreadView {
        forum_thread_id: 17_768_232,
        forum_category_id: 50_742,
        group_name: "Per Page Discussions".to_owned(),
        category_name: "Per page discussions".to_owned(),
        title: "National Fog Safety Initiative".to_owned(),
        description: "This is the discussion related to the wiki page National Fog Safety Initiative .".to_owned(),
        page_slug: Some("scp-9506".to_owned()),
        page_title: Some("National Fog Safety Initiative".to_owned()),
        created_at: time::OffsetDateTime::UNIX_EPOCH,
        post_count: 95,
        creator: forum_guest_user("Guest".to_owned(), "0".repeat(32)),
        last_post: None,
    };
    assert_eq!(
        render_forum_thread_description(&thread, None),
        r#"This is the discussion related to the wiki page <a href="/scp-9506">National Fog Safety Initiative</a>."#,
    );
    assert!(!render_forum_thread(&thread, "", false, None).contains("Summary:"));

    thread.page_title = Some(String::new());
    assert!(
        render_forum_thread_description(&thread, None)
            .ends_with(r#"<a href="/scp-9506">scp-9506</a>."#)
    );

    thread.page_slug = None;
    thread.description = "A <plain> thread".to_owned();
    assert_eq!(
        render_forum_thread_description(&thread, None),
        r#"<div class="head">Summary:</div>A &lt;plain&gt; thread"#,
    );

    thread.description = "Long summary ".repeat(10);
    let wrapped = render_forum_thread_description(&thread, Some(50));
    assert!(wrapped.contains("forum-long-summary"));
}

#[test]
fn forum_thread_post_options_hides_delete_button_without_permission() {
    let thread = ForumThreadView {
        forum_thread_id: 42,
        forum_category_id: 7,
        group_name: "General".to_owned(),
        category_name: "Discussion".to_owned(),
        title: "Thread".to_owned(),
        description: String::new(),
        page_slug: None,
        page_title: None,
        created_at: time::OffsetDateTime::UNIX_EPOCH,
        post_count: 1,
        creator: forum_guest_user("Guest".to_owned(), "0".repeat(32)),
        last_post: None,
    };

    let without_delete = render_forum_thread(&thread, "", false, None);
    assert!(!without_delete.contains("deletePost("));
    assert!(!without_delete.contains(">Delete</a>"));
    assert!(without_delete.contains("editPost("));

    let with_delete = render_forum_thread(&thread, "", true, None);
    assert!(with_delete.contains("deletePost("));
    assert!(with_delete.contains(">Delete</a>"));
}

#[test]
fn forum_thread_post_promotes_edit_for_author_and_renders_staff_badge() {
    let post = super::ForumThreadPostView {
        forum_post_id: 501,
        parent_post_id: None,
        author_user_id: 42,
        user: forum_guest_user("StaffUser".to_owned(), "0".repeat(32)),
        created_at: time::OffsetDateTime::UNIX_EPOCH,
        title: "Announcement".to_owned(),
        compiled_html: "<p>Official notice</p>".to_owned(),
        signature_html: None,
        is_staff_post: true,
        staff_reply_status: "protected".to_owned(),
        edit: None,
    };

    let own_html = super::render_forum_thread_post(&post, "", 0, true, Some(42));
    assert!(own_html.contains("editPost(event,'501')"));
    assert!(!own_html.contains("postReply(event,501)"));
    assert!(
        own_html.contains(
            r#"<span class="wj-staff-post-badge" data-reply-status="protected">Staff Post</span>"#
        )
    );

    let other_html = super::render_forum_thread_post(&post, "", 0, true, Some(99));
    assert!(other_html.contains("postReply(event,501)"));
    assert!(!other_html.contains("editPost(event,'501')"));
}

#[tokio::test]
async fn a_feed_loads_only_the_bodies_it_shows_with_one_query() {
    use super::{FORUM_FEED_ITEM_LIMIT, WikidotForumFeedKind, WikidotForumFeedScope};
    use crate::hash::k12_hash;
    use crate::services::RenderService;
    use crate::services::render::forum_test_support::{
        post_row, read_forum, rows, text_rows,
    };

    let mut hidden = post_row(1_000, "hidden");
    hidden.insert("page_id", 9_i64.into());
    let shown = FORUM_FEED_ITEM_LIMIT as i64;
    let candidates = std::iter::once(hidden)
        .chain(
            (0..shown).map(|id| post_row(id, if id % 2 == 0 { "even" } else { "odd" })),
        )
        .chain([post_row(shown, "past the limit")]);
    let (feed, queries) = read_forum(
        [rows(candidates), text_rows(&["odd", "even"])],
        async |ctx| {
            RenderService::wikidot_forum_feed(
                ctx,
                1,
                WikidotForumFeedKind::Posts,
                WikidotForumFeedScope::Site,
            )
            .await
        },
    )
    .await;
    let items = feed.unwrap().unwrap().items;
    assert_eq!(items.len(), FORUM_FEED_ITEM_LIMIT);
    for (id, item) in (0..).zip(&items) {
        assert_eq!(item.forum_post_id, id);
        assert_eq!(item.content_html, if id % 2 == 0 { "even" } else { "odd" });
    }
    assert_eq!(queries.len(), 1, "{queries:?}");
    let hidden_hash = hex::encode(k12_hash(b"hidden")).to_uppercase();
    assert!(!queries[0].to_uppercase().contains(&hidden_hash));
}

const THREADS_SQL: &str =
    "SELECT t.forum_thread_id, t.forum_category_id, g.name AS group_name";
const FEED_SQL: &str = "SELECT fp.forum_post_id, t.forum_thread_id";
const FEED_CATEGORY_SQL: &str =
    "SELECT g.name AS group_name, c.name AS category_name FROM";
const FEED_THREAD_SQL: &str =
    "SELECT g.name AS group_name, c.name AS category_name, t.title";
const GUEST_MD5: &str = "0123456789abcdef0123456789abcdef";

const FORUM_START: &str = "forum/ForumStartModule";
const COMMENTS: &str = "forum/ForumCommentsListModule";
const CATEGORY: &str = "forum/ForumViewCategoryModule";
const VIEW_THREAD: &str = "forum/ForumViewThreadModule";
const THREAD_POSTS: &str = "forum/ForumViewThreadPostsModule";
const RECENT_POSTS: &str = "forum/ForumRecentPostsListModule";

fn thread_row(id: i64) -> Row {
    let absent = || Value::String(None);
    let mut row = start_row(id, 7);
    row.extend([
        ("group_name", "General".into()),
        ("category_name", "Open Talk".into()),
        ("title", format!("Thread {id}").into()),
        ("description", format!("About <{id}>").into()),
        ("creator_user_id", 1_i64.into()),
        ("creator_wikidot_name", absent()),
        ("creator_wikidot_slug", absent()),
        ("creator_local_name", "User 1".into()),
        ("creator_local_slug", "user-1".into()),
        ("last_wikidot_name", absent()),
        ("last_wikidot_slug", absent()),
        ("last_local_name", "User 2".into()),
        ("last_local_slug", "user-2".into()),
        ("last_guest_name", absent()),
        ("last_guest_email_md5", absent()),
    ]);
    row
}

fn threads(ids: impl IntoIterator<Item = i64>) -> Vec<MockRow> {
    rows(ids.into_iter().map(thread_row))
}

fn forum(database: TestDatabase) -> TestDatabase {
    with_activity(database.rows(THREADS_SQL, threads([THREAD])))
}

async fn module(
    ctx: &ServiceContext<'_>,
    module_name: &str,
    parameters: &[(&str, &str)],
) -> Result<WikidotForumModuleResponse> {
    let request = WikidotForumModuleRequest {
        module_name: module_name.to_owned(),
        parameters: parameters
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect(),
    };
    RenderService::render_wikidot_forum_module(ctx, 1, request).await
}

async fn ask(
    runtime: &TestRuntime,
    module_name: &str,
    parameters: &[(&str, &str)],
) -> WikidotForumModuleResponse {
    module(&runtime.ctx(), module_name, parameters)
        .await
        .unwrap()
}

fn long_date(at: OffsetDateTime) -> String {
    render_forum_date(
        at,
        "format_%25e%20%25b%20%25Y%2C%20%25H%3A%25M%7Cagohover",
        "%e %b %Y %H:%M",
    )
}

#[test]
fn feed_scopes_name_themselves_and_the_item_they_are_limited_to() {
    for (scope, name, id) in [
        (WikidotForumFeedScope::Site, "site", None),
        (WikidotForumFeedScope::Category(7), "category", Some(7)),
        (WikidotForumFeedScope::Thread(80), "thread", Some(80)),
    ] {
        assert_eq!((scope.as_str(), scope.id()), (name, id));
    }
}

#[test]
fn positive_decimals_are_plain_digits_without_a_leading_zero_that_fit() {
    for (text, value) in [
        ("1", Some(1)),
        ("4294967295", Some(u32::MAX)),
        ("4294967296", None),
        ("", None),
        ("0", None),
        ("01", None),
        ("+1", None),
        ("-1", None),
        ("1 ", None),
        ("1a", None),
    ] {
        assert_eq!(wikidot_positive_decimal::<u32>(text), value, "{text:?}");
    }
}

#[test]
fn feeds_order_by_their_own_kind_and_filter_by_their_scope() {
    let posts = "WHERE fp.site_id = $1 AND t.deleted_at IS NULL AND (t.page_id IS NULL OR p.page_id IS NOT NULL)";
    let threads = "WHERE t.site_id = $1 AND t.deleted_at IS NULL AND (t.page_id IS NULL OR p.page_id IS NOT NULL)";
    let by_post =
        " ORDER BY fp.created_at DESC, fp.forum_post_id DESC LIMIT $2 OFFSET $3";
    let by_thread =
        " ORDER BY t.created_at DESC, t.forum_thread_id DESC LIMIT $2 OFFSET $3";
    use {WikidotForumFeedKind as Kind, WikidotForumFeedScope as Scope};
    for (kind, scope, tail) in [
        (Kind::Posts, Scope::Site, format!("{posts}{by_post}")),
        (
            Kind::Posts,
            Scope::Thread(80),
            format!("{posts} AND t.forum_thread_id = 80{by_post}"),
        ),
        (Kind::Threads, Scope::Site, format!("{threads}{by_thread}")),
        (
            Kind::Threads,
            Scope::Category(7),
            format!("{threads} AND t.forum_category_id = 7{by_thread}"),
        ),
    ] {
        let sql = forum_feed_candidate_sql(kind, scope);
        assert!(sql.ends_with(&tail), "{sql}");
        assert_eq!(
            sql.contains("ORDER BY fp.created_at ASC, fp.forum_post_id ASC LIMIT 1"),
            kind == Kind::Threads,
        );
    }
}

#[tokio::test]
async fn malformed_module_requests_are_answered_without_reading_the_forum() {
    let runtime = forum(TestDatabase::new()).start().await;
    for (name, parameters, status) in [
        ("forum/Unknown", &[][..], "not_ok"),
        (FORUM_START, &[("hidden", "false")], "not_ok"),
        (FORUM_START, &[("page", "1")], "not_ok"),
        (COMMENTS, &[], "not_ok"),
        (COMMENTS, &[("pageId", "0")], "no_page"),
        (
            COMMENTS,
            &[("pageId", "10"), ("order", "backwards")],
            "not_ok",
        ),
        (CATEGORY, &[("c", "7")], "not_ok"),
        (CATEGORY, &[("c", "x"), ("p", "1")], "no_category"),
        (CATEGORY, &[("c", "7"), ("p", "0")], "not_ok"),
        (CATEGORY, &[("c", "7"), ("p", "51")], "not_ok"),
        (VIEW_THREAD, &[("t", "x")], "no_thread"),
        (THREAD_POSTS, &[("t", "x"), ("pageNo", "1")], "no_thread"),
        (THREAD_POSTS, &[("t", "80"), ("pageNo", "x")], "not_ok"),
        (RECENT_POSTS, &[("page", "x"), ("categoryId", "")], "not_ok"),
        (
            RECENT_POSTS,
            &[("page", "1"), ("categoryId", "x")],
            "not_ok",
        ),
        (
            RECENT_POSTS,
            &[("page", "51"), ("categoryId", "")],
            "not_ok",
        ),
    ] {
        let response = ask(&runtime, name, parameters).await;
        assert_eq!(response.status, status, "{name} {parameters:?}");
        assert_eq!(response.body, "", "{name} {parameters:?}");
    }
    assert_eq!(runtime.count("forum_"), 0);
}

#[tokio::test]
async fn a_closed_forum_or_an_unreadable_site_serves_no_module_and_no_feed() {
    let closed = crate::models::site::Model {
        forum_enabled: false,
        ..sample_site()
    };
    for (database, status, body) in [
        (
            TestDatabase::new().rows("FROM \"site\"", [closed]),
            "forum_disabled",
            FORUM_DISABLED_HTML,
        ),
        (
            TestDatabase::new().rows::<Row>("FROM \"role\"", []),
            "not_ok",
            "",
        ),
    ] {
        let runtime = forum(database).start().await;
        let response = ask(&runtime, FORUM_START, &[]).await;
        assert_eq!((&*response.status, &*response.body), (status, body));
        let feed = feed(&runtime.ctx(), WikidotForumFeedScope::Site).await;
        assert!(feed.unwrap().is_none(), "{status}");
        assert_eq!(runtime.count("forum_"), 0, "{status}");
    }
}

#[tokio::test]
async fn the_forum_index_shows_hidden_groups_only_when_asked() {
    let runtime = forum(TestDatabase::new()).start().await;
    let index = ask(&runtime, FORUM_START, &[]).await;
    assert_eq!(index.status, "ok");
    assert!(index.body.contains(
        "<a href=\"/forum/c-7/open-talk\">Open Talk</a></div><div class=\"description\">Talk &lt;here&gt;</div></td><td class=\"threads\">1</td><td class=\"posts\">4</td>"
    ));
    assert!(index.body.contains("Show hidden</a>"));
    let visible_groups = ["FROM \"forum_group\"", "\"visible\" = TRUE"];
    assert_eq!(runtime.count(visible_groups), 1);

    let index = ask(&runtime, FORUM_START, &[("hidden", "true")]).await;
    assert_eq!(index.status, "ok");
    assert!(index.body.contains("Hide hidden</a>"));
    assert_eq!(runtime.count(visible_groups), 1);
    assert_eq!(runtime.count("FROM \"forum_group\""), 2);

    let crowded =
        TestDatabase::new().rows(START_SQL, rows((1..=1_001).map(|id| start_row(id, 7))));
    let runtime = forum(crowded).start().await;
    let index = ask(&runtime, FORUM_START, &[]).await;
    assert_eq!((&*index.status, &*index.body), ("not_ok", ""));
}

#[tokio::test]
async fn the_comments_module_returns_the_thread_it_shows() {
    let runtime = forum(TestDatabase::new()).start().await;
    let forward: &[_] = &[(1, 0), (3, 1), (4, 2), (2, 0)];
    let reverse: &[_] = &[(2, 0), (1, 0), (3, 1), (4, 2)];
    for (order, tree, last_script) in [
        (None, forward, "ForumNewPostFormModule.js"),
        (Some("forwards"), forward, "ForumNewPostFormModule.js"),
        (Some("reverse"), reverse, "ForumViewThreadPostsModule.js"),
    ] {
        let parameters = std::iter::once(("pageId", "10"))
            .chain(order.map(|order| ("order", order)))
            .collect::<Vec<_>>();
        let response = ask(&runtime, COMMENTS, &parameters).await;
        assert_eq!(response.status, "ok");
        assert_eq!(response.thread_id, Some(THREAD));
        assert_eq!(post_tree(&response.body), tree);
        assert_eq!(response.js_include.len(), 3);
        assert!(response.js_include[2].ends_with(last_script));
    }

    let too_deep = crate::services::render::forum_comments::tests::comment_row(
        1,
        None,
        129,
        "<p>first</p>",
    );
    for (database, status) in [
        (
            TestDatabase::new().rows::<Row>("FROM \"page\"", []),
            "no_page",
        ),
        (
            TestDatabase::new().rows(COMMENTS_SQL, rows([too_deep])),
            "not_ok",
        ),
    ] {
        let runtime = forum(database).start().await;
        let response = ask(&runtime, COMMENTS, &[("pageId", "10")]).await;
        assert_eq!((&*response.status, &*response.body), (status, ""));
        assert_eq!(response.thread_id, None);
    }
}

#[tokio::test]
async fn a_category_lists_who_started_each_thread_and_who_wrote_last() {
    let mut quiet = thread_row(81);
    quiet.extend([
        ("post_count", 0_i64.into()),
        ("last_forum_post_id", Value::BigInt(None)),
        ("last_user_id", Value::BigInt(None)),
        ("last_created_at", Value::TimeDateTimeWithTimeZone(None)),
    ]);
    let mut visited = thread_row(82);
    visited.extend([
        ("last_user_id", crate::constants::ANONYMOUS_USER_ID.into()),
        ("last_guest_name", "Visitor <1>".into()),
        ("last_guest_email_md5", GUEST_MD5.into()),
    ]);
    let database =
        TestDatabase::new().rows(THREADS_SQL, rows([thread_row(THREAD), quiet, visited]));
    let runtime = forum(database).start().await;
    let response = ask(&runtime, CATEGORY, &[("c", "7"), ("p", "1")]).await;
    assert_eq!(response.status, "ok");
    assert_eq!(response.category_title.as_deref(), Some("Open Talk"));
    let body = response.body;
    assert!(body.starts_with("<div class=\"forum-category-box\"><div class=\"forum-breadcrumbs\"><a href=\"/forum/start\">Forum</a> &raquo; General / Open Talk</div>"));
    assert!(body.contains("Number of threads: 3<br/>Number of posts: 8<br/>"));
    assert!(body.contains("New posts</a></div>Talk &lt;here&gt;</div>"));

    let started = |id: i64, posts: i64| {
        format!(
            "<tr><td class=\"name\"><div class=\"title\"><a href=\"/forum/t-{id}/thread-{id}\">Thread {id}</a><br/></div><div class=\"description\">About &lt;{id}&gt;</div></td><td class=\"started\">by: <span class=\"printuser\">User 1</span><br/>{}</td><td class=\"posts\">{posts}</td><td class=\"last\">",
            long_date(OffsetDateTime::UNIX_EPOCH),
        )
    };
    let last = |id: i64, user: &str| {
        format!(
            "by {user}<br/>{}<a href=\"/forum/t-{id}/thread-{id}#post-{}\">Jump!</a></td></tr>",
            render_forum_date(
                OffsetDateTime::UNIX_EPOCH,
                "format_%28%25O%20%25A%29",
                "%e %b %Y %H:%M",
            ),
            900 + id,
        )
    };
    let guest = render_forum_user(
        &forum_guest_user("Visitor <1>".to_owned(), GUEST_MD5.to_owned()),
        0,
    );
    assert!(guest.contains("Visitor &lt;1&gt; (guest)"));
    let table = [
        started(80, 4) + &last(80, "<span class=\"printuser\">User 2</span>"),
        started(81, 0) + "&nbsp;</td></tr>",
        started(82, 4) + &last(82, &guest),
    ]
    .concat();
    assert!(
        body.ends_with(&format!("<td>Recent post</td></tr>{table}</table></div>")),
        "{body}"
    );
}

#[tokio::test]
async fn a_category_shows_twenty_threads_a_page() {
    let database = TestDatabase::new().rows(THREADS_SQL, threads(1..=21));
    let runtime = forum(database).start().await;
    for (page, shown, pagers) in [("1", 20, 2), ("2", 1, 1), ("3", 0, 1)] {
        let body = ask(&runtime, CATEGORY, &[("c", "7"), ("p", page)])
            .await
            .body;
        assert_eq!(body.matches("<td class=\"name\">").count(), shown, "{page}");
        assert_eq!(
            body.matches("<div class=\"pager\">").count(),
            pagers,
            "{page}"
        );
    }
}

#[tokio::test]
async fn an_empty_unknown_or_overfull_category_is_told_apart() {
    let nothing_visible = || TestDatabase::new().rows::<Row>(VISIBLE_THREADS_SQL, []);
    let overfull = || TestDatabase::new().rows(THREADS_SQL, threads(1..=1_001));
    let more_than_known =
        overfull().rows(VISIBLE_THREADS_SQL, visible_threads(1..=1_001));
    for (database, category, page, status, note) in [
        (
            nothing_visible(),
            "7",
            "1",
            "ok",
            "Number of threads: 0<br/>",
        ),
        (nothing_visible(), "7", "2", "not_ok", ""),
        (overfull(), "7", "1", "not_ok", ""),
        (
            more_than_known,
            "7",
            "1",
            "ok",
            "Number of threads: 1001<br/>",
        ),
        (TestDatabase::new(), "8", "1", "no_category", ""),
    ] {
        let runtime = forum(database).start().await;
        let response = ask(&runtime, CATEGORY, &[("c", category), ("p", page)]).await;
        assert_eq!(response.status, status, "{category} {page}");
        assert!(response.body.contains(note), "{category} {page}");
        assert_eq!(response.body.is_empty(), status != "ok");
    }
}

#[tokio::test]
async fn a_thread_is_shown_with_its_first_page_of_posts() {
    let runtime = forum(TestDatabase::new()).start().await;
    let response = ask(&runtime, VIEW_THREAD, &[("t", "80")]).await;
    assert_eq!(response.status, "ok");
    assert_eq!(response.thread_title.as_deref(), Some("Thread 80"));
    assert_eq!(response.js_include, [THREAD_POSTS_SCRIPT, THREAD_SCRIPT]);
    assert_eq!(post_tree(&response.body), [(1, 0), (3, 1), (4, 2), (2, 0)]);
    assert!(response.body.contains(&format!(
        "Started by: <span class=\"printuser\">User 1</span><br/>Date: {}<br/>Number of posts: 4<br/>",
        long_date(OffsetDateTime::UNIX_EPOCH),
    )));
    assert!(!response.body.contains("deletePost("));
    assert_eq!(
        runtime.count([THREADS_SQL, "80 IS NULL OR t.forum_thread_id = 80"]),
        0
    );
    assert_eq!(
        runtime.count([
            THREADS_SQL,
            "(80::BIGINT IS NULL OR t.forum_thread_id = 80)"
        ]),
        1
    );

    let moderator = TestDatabase::new()
        .grants([
            (Resource::Page, Action::View),
            (Resource::Site, Action::Edit),
        ])
        .request(signed_in());
    let runtime = forum(moderator).start().await;
    let response = ask(&runtime, VIEW_THREAD, &[("t", "80")]).await;
    assert!(response.body.contains("deletePost("));
}

#[tokio::test]
async fn thread_posts_are_served_by_page() {
    let database =
        TestDatabase::new().rows(ROOT_COUNT_SQL, [row([("num_items", 11_i64.into())])]);
    let runtime = forum(database).start().await;
    let response = ask(&runtime, THREAD_POSTS, &[("t", "80"), ("pageNo", "2")]).await;
    assert_eq!(response.status, "ok");
    assert_eq!(response.js_include, [THREAD_POSTS_SCRIPT]);
    assert_eq!(post_tree(&response.body), [(1, 0), (3, 1), (4, 2), (2, 0)]);
    assert_eq!(response.body.matches("page 2 of 2").count(), 2);
    assert_eq!(runtime.count([COMMENTS_SQL, "LIMIT 10 OFFSET 10)"]), 1);

    let response = ask(&runtime, THREAD_POSTS, &[("t", "80"), ("pageNo", "3")]).await;
    assert_eq!((&*response.status, &*response.body), ("not_ok", ""));
}

#[tokio::test]
async fn a_thread_that_is_missing_or_cannot_be_shown_whole_is_refused() {
    let too_deep = crate::services::render::forum_comments::tests::comment_row(
        1,
        None,
        129,
        "<p>first</p>",
    );
    for (database, status) in [
        (
            TestDatabase::new().rows::<Row>(THREADS_SQL, []),
            "no_thread",
        ),
        (
            TestDatabase::new().rows(THREADS_SQL, threads(1..=1_001)),
            "not_ok",
        ),
        (
            TestDatabase::new().rows(COMMENTS_SQL, rows([too_deep])),
            "not_ok",
        ),
    ] {
        let runtime = forum(database).start().await;
        for (name, parameters) in [
            (VIEW_THREAD, &[("t", "80")][..]),
            (THREAD_POSTS, &[("t", "80"), ("pageNo", "1")]),
        ] {
            let response = ask(&runtime, name, parameters).await;
            assert_eq!((&*response.status, &*response.body), (status, ""), "{name}");
        }
    }
}

#[tokio::test]
async fn recent_posts_can_be_limited_to_a_category() {
    let runtime = forum(TestDatabase::new()).start().await;
    for (category, filter) in [("", "(NULL::BIGINT IS NULL"), ("7", "(7::BIGINT IS NULL")]
    {
        let response = ask(
            &runtime,
            RECENT_POSTS,
            &[("page", "1"), ("categoryId", category)],
        )
        .await;
        assert_eq!(response.status, "ok");
        assert!(
            response
                .body
                .starts_with("<div id=\"recent-posts-container\">")
        );
        assert!(response.body.contains("<div class=\"post\" id=\"post-1\">"));
        assert_eq!(runtime.count([RECENT_SQL, filter]), 1, "{category:?}");
    }
}

#[tokio::test]
async fn a_database_error_in_a_forum_module_is_reported() {
    let runtime = forum(TestDatabase::new().request(signed_in()))
        .start()
        .await;
    for (name, parameters, unnamed_staff) in [
        (FORUM_START, &[][..], 0),
        (COMMENTS, &[("pageId", "10")], 1),
        (CATEGORY, &[("c", "7"), ("p", "1")], 0),
        (VIEW_THREAD, &[("t", "80")], 1),
        (THREAD_POSTS, &[("t", "80"), ("pageNo", "1")], 1),
        (RECENT_POSTS, &[("page", "1"), ("categoryId", "")], 0),
    ] {
        let (failed, swallowed) = runtime
            .swallowed_failures(async |ctx| {
                let response = module(ctx, name, parameters).await?;
                assert_eq!(response.status, "ok", "{name}");
                Ok(response)
            })
            .await;
        assert!(failed > swallowed.len(), "{name}");
        assert_eq!(swallowed.len(), unnamed_staff, "{name}: {swallowed:?}");
        assert!(
            swallowed.iter().all(|sql| sql.contains(STAFF_SQL)),
            "{name}"
        );
    }
}

async fn feed(
    ctx: &ServiceContext<'_>,
    scope: WikidotForumFeedScope,
) -> Result<Option<WikidotForumFeedOutput>> {
    RenderService::wikidot_forum_feed(ctx, 1, WikidotForumFeedKind::Posts, scope).await
}

fn feed_category() -> MockRow {
    row([
        ("group_name", "General".into()),
        ("category_name", "Open Talk".into()),
    ])
}

fn feed_thread(page_id: Option<i64>) -> MockRow {
    row([
        ("group_name", "General".into()),
        ("category_name", "Open Talk".into()),
        ("thread_title", "Thread 80".into()),
        ("page_id", Value::BigInt(page_id)),
        ("page_category_id", Value::BigInt(None)),
        ("page_slug", Value::String(None)),
    ])
}

fn feed_forum(database: TestDatabase) -> TestDatabase {
    open_forum(
        database
            .rows(FEED_CATEGORY_SQL, [feed_category()])
            .rows(FEED_THREAD_SQL, [feed_thread(None)])
            .rows(FEED_SQL, rows([post_row(5, "<p>first</p>")]))
            .rows("FROM \"text\"", text_rows(&["<p>first</p>"])),
    )
}

#[tokio::test]
async fn a_feed_describes_the_category_or_thread_it_covers() {
    let runtime = feed_forum(TestDatabase::new()).start().await;
    let general = Some("General");
    let talk = Some("Open Talk");
    for (scope, group, category, thread) in [
        (
            WikidotForumFeedScope::Site,
            None,
            (None, None),
            (None, None),
        ),
        (
            WikidotForumFeedScope::Category(7),
            general,
            (Some(7), talk),
            (None, None),
        ),
        (
            WikidotForumFeedScope::Thread(80),
            general,
            (None, talk),
            (Some(80), Some("Thread 80")),
        ),
    ] {
        let output = feed(&runtime.ctx(), scope).await.unwrap().unwrap();
        assert_eq!(output.scope, scope.as_str());
        assert_eq!(output.site_name, "Test Site");
        assert_eq!(output.forum_group_name.as_deref(), group);
        assert_eq!(
            (
                output.forum_category_id,
                output.forum_category_name.as_deref()
            ),
            category
        );
        assert_eq!(
            (output.forum_thread_id, output.forum_thread_title.as_deref()),
            thread
        );
        let [item] = &output.items[..] else {
            panic!("{:?}", output.items);
        };
        assert_eq!((item.forum_post_id, item.forum_thread_id), (5, 5));
        assert_eq!(item.thread_slug, "thread");
        assert_eq!(item.forum_category_slug, "category");
        assert_eq!(item.content_html, "<p>first</p>");
    }
}

#[tokio::test]
async fn a_feed_of_a_missing_category_or_an_unreadable_thread_does_not_exist() {
    for (database, scope) in [
        (
            TestDatabase::new().rows::<Row>(FEED_CATEGORY_SQL, []),
            WikidotForumFeedScope::Category(7),
        ),
        (
            TestDatabase::new().rows::<Row>(FEED_THREAD_SQL, []),
            WikidotForumFeedScope::Thread(80),
        ),
        (
            TestDatabase::new().rows(FEED_THREAD_SQL, [feed_thread(Some(9))]),
            WikidotForumFeedScope::Thread(80),
        ),
    ] {
        let runtime = feed_forum(database).start().await;
        assert!(feed(&runtime.ctx(), scope).await.unwrap().is_none());
        assert_eq!(runtime.count(FEED_SQL), 0);
    }
}

#[tokio::test]
async fn a_feed_names_its_authors_by_the_best_name_it_knows() {
    let names = [
        "guest_name",
        "author_wikidot_name",
        "author_wikidot_slug",
        "author_local_name",
        "author_local_slug",
    ];
    let candidates = (0..=names.len()).map(|known| {
        let mut row = post_row(known as i64, "<p>first</p>");
        row.extend(names[known..].iter().map(|name| (*name, (*name).into())));
        row
    });
    let database = TestDatabase::new().rows(FEED_SQL, rows(candidates));
    let runtime = feed_forum(database).start().await;
    let output = feed(&runtime.ctx(), WikidotForumFeedScope::Site)
        .await
        .unwrap()
        .unwrap();
    let authors = output
        .items
        .iter()
        .map(|item| item.author_name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(authors[..5], names);
    assert_eq!(authors[5..], ["1"]);
}

#[tokio::test]
async fn a_feed_reads_on_past_hidden_posts_up_to_its_scan_limit() {
    let hidden = || {
        rows((0..FORUM_FEED_BATCH_LIMIT as i64).map(|id| {
            let mut row = post_row(id, "<p>first</p>");
            row.insert("page_id", 9_i64.into());
            row
        }))
    };
    let runtime = feed_forum(TestDatabase::new().rows_once(FEED_SQL, hidden()))
        .start()
        .await;
    let output = feed(&runtime.ctx(), WikidotForumFeedScope::Site)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(output.items.len(), 1);
    assert_eq!(runtime.count([FEED_SQL, "LIMIT 250 OFFSET 0"]), 1);
    assert_eq!(runtime.count([FEED_SQL, "LIMIT 250 OFFSET 250"]), 1);

    let runtime = feed_forum(
        TestDatabase::new()
            .rows_once(FEED_SQL, hidden())
            .rows::<Row>(FEED_SQL, []),
    )
    .start()
    .await;
    let output = feed(&runtime.ctx(), WikidotForumFeedScope::Site)
        .await
        .unwrap()
        .unwrap();
    assert!(output.items.is_empty());
    assert_eq!(runtime.count(FEED_SQL), 2);

    let runtime = feed_forum(TestDatabase::new().rows(FEED_SQL, hidden()))
        .start()
        .await;
    let output = feed(&runtime.ctx(), WikidotForumFeedScope::Site).await;
    assert!(output.unwrap().is_none());
    assert_eq!(
        runtime.count(FEED_SQL),
        FORUM_FEED_SCAN_LIMIT / FORUM_FEED_BATCH_LIMIT
    );
}

#[tokio::test]
async fn a_database_error_in_a_feed_is_reported() {
    let runtime = feed_forum(TestDatabase::new().request(signed_in()))
        .start()
        .await;
    for scope in [
        WikidotForumFeedScope::Category(7),
        WikidotForumFeedScope::Thread(80),
    ] {
        runtime
            .assert_every_failure_is_reported(async |ctx| {
                let output = feed(ctx, scope).await?;
                assert_eq!(output.as_ref().unwrap().items.len(), 1);
                Ok(output)
            })
            .await;
    }

    for (sql, scope, context) in [
        (
            FEED_CATEGORY_SQL,
            WikidotForumFeedScope::Category(7),
            "failed to load forum feed category ID 7",
        ),
        (
            FEED_THREAD_SQL,
            WikidotForumFeedScope::Thread(80),
            "failed to load forum feed thread ID 80",
        ),
        (
            FEED_SQL,
            WikidotForumFeedScope::Site,
            "failed to load public forum feed",
        ),
    ] {
        let runtime = feed_forum(TestDatabase::new().fails(sql)).start().await;
        let error = feed(&runtime.ctx(), scope).await.unwrap_err();
        assert!(format!("{error:?}").contains(context), "{error:?}");
    }
}

fn post_candidate(id: i64) -> ForumThreadPostCandidate {
    ForumThreadPostCandidate {
        forum_post_id: id,
        parent_post_id: None,
        tree_depth: 0,
        user_id: 1,
        created_at: OffsetDateTime::UNIX_EPOCH,
        revision_number: 0,
        source_has_edit: None,
        revision_created_at: OffsetDateTime::UNIX_EPOCH,
        revision_user_id: 2,
        title: format!("Post {id}"),
        compiled_html_hash: crate::hash::k12_hash(b"<p>first</p>").to_vec(),
        wikidot_user_name: None,
        wikidot_user_slug: None,
        local_user_name: Some("User 1".to_owned()),
        local_user_slug: Some("user-1".to_owned()),
        forum_signature: None,
        guest_name: None,
        guest_email_md5: None,
        is_staff_post: false,
        staff_reply_status: "open".to_owned(),
        revision_wikidot_user_name: None,
        revision_wikidot_user_slug: None,
        revision_local_user_name: Some("User <2>".to_owned()),
        revision_local_user_slug: Some("user-2".to_owned()),
    }
}

fn posts_forum(signatures: bool) -> TestDatabase {
    let site = crate::models::site::Model {
        forum_signatures_enabled: signatures,
        ..sample_site()
    };
    let staff = user_role::Model {
        user_id: 1,
        role_id: sample_role().role_id,
        site_id: 1,
        assigned_at: OffsetDateTime::UNIX_EPOCH,
        assigned_by: 1,
        expires_at: None,
        deleted_at: None,
    };
    open_forum(
        TestDatabase::new()
            .rows("FROM \"site\"", [site])
            .rows(STAFF_SQL, [(staff, sample_role())])
            .rows("FROM \"text\"", text_rows(&["<p>first</p>"])),
    )
}

#[tokio::test]
async fn posts_carry_signatures_only_where_the_site_shows_them() {
    let signed = |id, signature: Option<&str>| ForumThreadPostCandidate {
        forum_signature: signature.map(str::to_owned),
        ..post_candidate(id)
    };
    for enabled in [true, false] {
        let runtime = posts_forum(enabled).start().await;
        let posts = hydrate_forum_posts(
            &runtime.ctx(),
            1,
            vec![
                signed(1, Some("**Kind regards**")),
                signed(2, Some("**Kind regards**")),
                signed(3, Some("")),
                signed(4, None),
            ],
        )
        .await
        .unwrap();
        let shown = posts
            .iter()
            .map(|post| {
                post.signature_html
                    .as_ref()
                    .is_some_and(|html| html.contains("<strong>Kind regards</strong>"))
            })
            .collect::<Vec<_>>();
        assert_eq!(shown, [enabled, enabled, false, false]);
        assert_eq!(posts[2].signature_html, None);
        assert_eq!(posts[3].signature_html, None);
    }
}

#[tokio::test]
async fn posts_know_their_edits_and_the_staff_positions_of_members_only() {
    let runtime = posts_forum(false).start().await;
    let edited = |id, source_has_edit, revision_number| ForumThreadPostCandidate {
        source_has_edit,
        revision_number,
        ..post_candidate(id)
    };
    let guest = |id, md5: Option<&str>| ForumThreadPostCandidate {
        guest_name: Some("Visitor".to_owned()),
        guest_email_md5: md5.map(str::to_owned),
        ..post_candidate(id)
    };
    let posts = hydrate_forum_posts(
        &runtime.ctx(),
        1,
        vec![
            edited(1, None, 0),
            edited(2, None, 1),
            edited(3, Some(false), 1),
            edited(4, Some(true), 0),
            guest(5, Some(GUEST_MD5)),
            guest(6, None),
        ],
    )
    .await
    .unwrap();
    let edits = posts.iter().map(|post| post.edit.is_some());
    assert_eq!(
        edits.collect::<Vec<_>>(),
        [false, true, false, true, false, false]
    );
    let positions = posts.iter().map(|post| post.user.staff_positions.join(","));
    assert_eq!(
        positions.collect::<Vec<_>>(),
        ["Editors", "Editors", "Editors", "Editors", "", ""]
    );
    assert!(render_forum_user(&posts[4].user, 0).contains("Visitor (guest)"));
    assert_eq!(
        render_forum_user(&posts[5].user, 0),
        "<span class=\"printuser\">User 1</span>"
    );

    let html = render_forum_thread_post(&posts[1], "", 0, false, None);
    assert!(html.contains(&format!(
        "<div class=\"content\" id=\"post-content-2\"><p>first</p></div><div class=\"changes\">Last edited on {} by <span class=\"printuser\">User &lt;2&gt;</span> <a href=\"javascript:;\" onclick=\"WIKIDOT.modules.ForumViewThreadModule.listeners.showHistory(event,2)\"><i class=\"icon-plus\"></i> Show more</a></div>",
        long_date(OffsetDateTime::UNIX_EPOCH),
    )));
    assert!(!html.contains("postReply("));
    assert!(!html.contains("editPost("));
}

#[tokio::test]
async fn posts_without_a_stored_body_are_an_error() {
    let runtime = posts_forum(false).start().await;
    let ctx = runtime.ctx();
    assert!(
        hydrate_forum_posts(&ctx, 1, Vec::new())
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(runtime.count("FROM \"text\""), 0);

    let missing = ForumThreadPostCandidate {
        compiled_html_hash: crate::hash::k12_hash(b"<p>lost</p>").to_vec(),
        ..post_candidate(2)
    };
    let error = hydrate_forum_posts(&ctx, 1, vec![post_candidate(1), missing])
        .await
        .unwrap_err();
    assert!(format!("{error:?}").contains("failed to load forum thread posts"));
}

#[test]
fn a_post_shows_its_signature_under_its_body() {
    let mut post = ForumThreadPostView {
        forum_post_id: 5,
        parent_post_id: None,
        author_user_id: MEMBER,
        user: forum_guest_user("Visitor".to_owned(), GUEST_MD5.to_owned()),
        created_at: OffsetDateTime::UNIX_EPOCH,
        title: "Post".to_owned(),
        compiled_html: "<p>first</p>".to_owned(),
        signature_html: None,
        is_staff_post: false,
        staff_reply_status: "open".to_owned(),
        edit: None,
    };
    assert!(!render_forum_thread_post(&post, "", 0, true, None).contains("signature"));
    post.signature_html = Some("<p>Bye</p>".to_owned());
    assert!(render_forum_thread_post(&post, "", 0, true, None).contains(
        "<p>first</p></div><div class=\"signature\"><hr class=\"signature-separator\"/><p>Bye</p></div><div class=\"options\"><strong><a href=\"javascript:;\" onclick=\"postReply(event,5)\""
    ));
}
