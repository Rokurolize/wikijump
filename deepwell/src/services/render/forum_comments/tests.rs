/*
 * services/render/forum_comments/tests.rs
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
use crate::services::context::RequestContext;
use crate::services::context::test_database::{TestDatabase, row};
use crate::services::context::test_state::{sample_page, sample_site};
use crate::services::render::forum_test_support::{Row, post_row, rows, text_rows};
use crate::types::{Action, Resource};
use sea_orm::MockRow;
use time::OffsetDateTime;

pub(in crate::services::render) const MEMBER: i64 = 42;
pub(in crate::services::render) const THREAD: i64 = 80;
pub(in crate::services::render) const COMMENTS_SQL: &str =
    "WITH RECURSIVE selected_posts";
pub(in crate::services::render) const ROOT_COUNT_SQL: [&str; 2] =
    ["COUNT(", "\"forum_post\""];
pub(in crate::services::render) const STAFF_SQL: &str = "FROM \"user_role\"";

pub(in crate::services::render) fn signed_in() -> RequestContext {
    RequestContext {
        user_id: Some(MEMBER),
        ..Default::default()
    }
}

pub(in crate::services::render) fn forum_group_row() -> forum_group::Model {
    forum_group::Model {
        forum_group_id: 3,
        site_id: 1,
        created_by: 1,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_by: None,
        updated_at: None,
        deleted_by: None,
        deleted_at: None,
        name: "General".to_owned(),
        description: "All & sundry".to_owned(),
        visible: true,
        sort_index: 0,
        from_wikidot: false,
    }
}

pub(in crate::services::render) fn forum_category_row() -> forum_category::Model {
    forum_category::Model {
        forum_category_id: 7,
        forum_group_id: 3,
        site_id: 1,
        created_by: 1,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_by: None,
        updated_at: None,
        deleted_by: None,
        deleted_at: None,
        name: "Open Talk".to_owned(),
        description: "Talk <here>".to_owned(),
        sort_index: 0,
        from_wikidot: false,
        max_nest_level: None,
        per_page_discussion: None,
        layout: None,
    }
}

fn discussion_thread() -> forum_thread::Model {
    forum_thread::Model {
        forum_thread_id: THREAD,
        forum_category_id: 7,
        forum_group_id: 3,
        site_id: 1,
        page_id: Some(10),
        created_by: 1,
        created_at: OffsetDateTime::UNIX_EPOCH,
        updated_by: None,
        updated_at: None,
        deleted_by: None,
        deleted_at: None,
        title: "sample".to_owned(),
        description: String::new(),
        from_wikidot: false,
        sticky: false,
        pinned_author_post_id: None,
    }
}

/// Fills in a readable site with one forum category behind the rules already given.
pub(in crate::services::render) fn open_forum(database: TestDatabase) -> TestDatabase {
    database
        .rows("FROM \"site\"", [sample_site()])
        .rows("FROM \"forum_category\"", [forum_category_row()])
        .rows("FROM \"forum_group\"", [forum_group_row()])
        .grants([
            (Resource::Page, Action::View),
            (Resource::ForumCategory, Action::Create),
        ])
}

/// A post by local user `user-1`, written `id` seconds after the epoch.
pub(in crate::services::render) fn comment_row(
    id: i64,
    parent: Option<i64>,
    depth: i64,
    body: &str,
) -> Row {
    let absent = || Value::String(None);
    let mut row = post_row(id, body);
    row.extend([
        ("title", format!("Post {id}").into()),
        ("parent_post_id", Value::BigInt(parent)),
        ("tree_depth", depth.into()),
        (
            "created_at",
            (OffsetDateTime::UNIX_EPOCH + time::Duration::seconds(id)).into(),
        ),
        ("local_user_name", "User 1".into()),
        ("local_user_slug", "user-1".into()),
        ("revision_number", 0_i32.into()),
        ("source_has_edit", Value::Bool(None)),
        ("revision_created_at", OffsetDateTime::UNIX_EPOCH.into()),
        ("revision_user_id", 1_i64.into()),
        ("is_staff_post", false.into()),
        ("staff_reply_status", "open".into()),
        ("revision_wikidot_user_name", absent()),
        ("revision_wikidot_user_slug", absent()),
        ("revision_local_user_name", absent()),
        ("revision_local_user_slug", absent()),
    ]);
    row
}

/// Two root posts, the first with a reply that has a reply of its own, in no particular order.
pub(in crate::services::render) fn with_comments(database: TestDatabase) -> TestDatabase {
    database
        .rows(ROOT_COUNT_SQL, [row([("num_items", 2_i64.into())])])
        .rows(
            COMMENTS_SQL,
            rows([
                comment_row(2, None, 0, "<p>second</p>"),
                comment_row(4, Some(3), 2, "<p>deep</p>"),
                comment_row(3, Some(1), 1, "<p>reply</p>"),
                comment_row(1, None, 0, "<p>first</p>"),
            ]),
        )
        .rows(
            "FROM \"text\"",
            text_rows(&[
                "<p>first</p>",
                "<p>second</p>",
                "<p>reply</p>",
                "<p>deep</p>",
            ]),
        )
}

pub(in crate::services::render) fn with_discussion(
    database: TestDatabase,
) -> TestDatabase {
    let page = page::Model {
        discussion_thread_id: Some(THREAD),
        ..sample_page()
    };
    open_forum(
        with_comments(database)
            .rows("FROM \"page\"", [page])
            .rows("FROM \"forum_thread\"", [discussion_thread()]),
    )
}

pub(in crate::services::render) const VISIBLE_THREADS_SQL: &str =
    "SELECT t.forum_thread_id, t.page_id";
pub(in crate::services::render) const START_SQL: &str =
    "SELECT t.forum_thread_id, t.forum_category_id, counts.post_count";
pub(in crate::services::render) const RECENT_SQL: &str =
    "SELECT fp.forum_post_id, fp.forum_thread_id, fp.forum_category_id";

/// Threads without a page, which every reader of the site may see.
pub(in crate::services::render) fn visible_threads(
    ids: impl IntoIterator<Item = i64>,
) -> Vec<MockRow> {
    rows(ids.into_iter().map(|id| post_row(id, "")))
}

/// One thread for the forum index, last written in by post `900 + id` of user 2.
pub(in crate::services::render) fn start_row(id: i64, category_id: i64) -> Row {
    let mut row = post_row(id, "");
    row.extend([
        ("forum_category_id", category_id.into()),
        ("post_count", 4_i64.into()),
        ("last_forum_post_id", (900 + id).into()),
        ("last_user_id", 2_i64.into()),
        ("last_created_at", OffsetDateTime::UNIX_EPOCH.into()),
        ("local_user_name", "User 2".into()),
        ("local_user_slug", "user-2".into()),
    ]);
    row
}

/// A forum with one thread that every read shows.
pub(in crate::services::render) fn with_activity(database: TestDatabase) -> TestDatabase {
    with_discussion(
        database
            .rows(VISIBLE_THREADS_SQL, visible_threads([THREAD]))
            .rows(START_SQL, rows([start_row(THREAD, 7)]))
            .rows(RECENT_SQL, rows([comment_row(1, None, 0, "<p>first</p>")])),
    )
}

/// The ids of the rendered posts in document order, each with the number of posts it is nested in.
pub(in crate::services::render) fn post_tree(html: &str) -> Vec<(i64, usize)> {
    let mut open = Vec::new();
    let mut tree = Vec::new();
    for tag in regex::Regex::new(r"<div\b[^>]*>|</div>")
        .unwrap()
        .find_iter(html)
    {
        if tag.as_str() == "</div>" {
            open.pop();
            continue;
        }
        let container = tag
            .as_str()
            .strip_prefix("<div class=\"post-container\" id=\"fpc-");
        if let Some(id) = container {
            let id = id.trim_end_matches("\">").parse().unwrap();
            tree.push((id, open.iter().filter(|post| **post).count()));
        }
        open.push(container.is_some());
    }
    tree
}

async fn load_discussion(
    ctx: &ServiceContext<'_>,
    order: ForumCommentsOrder,
    hide_form: bool,
) -> Result<ForumCommentsLoad> {
    let mut visibility = ForumPageVisibility::new(ctx, ctx.request().user_id);
    load(ctx, 1, &mut visibility, 10, order, hide_form).await
}

fn found(load: Result<ForumCommentsLoad>) -> ForumCommentsOutput {
    match load.unwrap() {
        ForumCommentsLoad::Found(output) => output,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_discussion_nests_replies_and_orders_only_its_root_posts() {
    let runtime = with_discussion(TestDatabase::new()).start().await;
    let ctx = runtime.ctx();

    let forward = found(load_discussion(&ctx, ForumCommentsOrder::Forward, false).await);
    assert_eq!(forward.thread_id, THREAD);
    assert_eq!(
        forward.scripts,
        [THREAD_SCRIPT, POSTS_SCRIPT, NEW_POST_SCRIPT]
    );
    assert_eq!(post_tree(&forward.body), [(1, 0), (3, 1), (4, 2), (2, 0)]);

    let reverse = found(load_discussion(&ctx, ForumCommentsOrder::Reverse, false).await);
    assert_eq!(
        reverse.scripts,
        [THREAD_SCRIPT, NEW_POST_SCRIPT, POSTS_SCRIPT]
    );
    assert_eq!(post_tree(&reverse.body), [(2, 0), (1, 0), (3, 1), (4, 2)]);

    for direction in ["ASC", "DESC"] {
        let order = format!(
            "ORDER BY root.created_at {direction}, root.forum_post_id {direction} LIMIT 10 OFFSET 0"
        );
        assert_eq!(runtime.count([COMMENTS_SQL, &order]), 1, "{direction}");
    }
    assert_eq!(
        runtime.count(["FROM \"forum_thread\"", "\"forum_thread_id\" = 80"]),
        2
    );
}

#[tokio::test]
async fn a_later_page_of_root_posts_starts_after_the_earlier_ones() {
    let runtime = with_discussion(TestDatabase::new()).start().await;
    let ctx = runtime.ctx();
    for page in [0, 1, 3] {
        load_comment_nodes(&ctx, 1, THREAD, ForumCommentsOrder::Forward, page)
            .await
            .unwrap()
            .unwrap();
    }
    assert_eq!(runtime.count([COMMENTS_SQL, "LIMIT 10 OFFSET 0)"]), 2);
    assert_eq!(runtime.count([COMMENTS_SQL, "LIMIT 10 OFFSET 20)"]), 1);
}

#[tokio::test]
async fn the_comment_form_is_open_only_for_those_who_may_post_and_did_not_hide_it() {
    const FORM: &str = "<form id=\"new-post-form\"";
    const OPEN: &str = "style=\"display:  none ; margin-bottom:1em\">Add a New Comment";
    const CLOSED: &str =
        "style=\"display:  block ; margin-bottom:1em\">Add a New Comment";

    let may_post = with_discussion(TestDatabase::new()).start().await;
    let may_only_read =
        with_discussion(TestDatabase::new().grants([(Resource::Page, Action::View)]))
            .start()
            .await;
    for (runtime, hide_form, open) in [
        (&may_post, false, true),
        (&may_post, true, false),
        (&may_only_read, false, false),
    ] {
        let ctx = runtime.ctx();
        let body =
            found(load_discussion(&ctx, ForumCommentsOrder::Forward, hide_form).await)
                .body;
        assert_eq!(body.contains(FORM), open);
        assert_eq!(body.contains(OPEN), open);
        assert_eq!(body.contains(CLOSED), !open);
    }

    let form = render_new_post_form(THREAD);
    assert!(form.contains("<input type=\"hidden\" name=\"threadId\" value=\"80\"/>"));
    for (label, listener) in [
        ("Cancel", "cancel"),
        ("Preview", "preview"),
        ("Post it", "save"),
    ] {
        assert!(form.contains(&format!("value=\"{label}\"")));
        assert!(form.contains(&format!(
            "WIKIDOT.modules.ForumNewPostFormModule.listeners.{listener}(event)"
        )));
    }
}

#[tokio::test]
async fn a_page_without_a_reachable_discussion_reads_as_no_page() {
    let without = |on: &str| with_discussion(TestDatabase::new().rows::<Row>(on, []));
    for (missing, scenario) in [
        ("page", without("FROM \"page\"")),
        ("view permission", without("FROM \"role\"")),
        ("thread", without("FROM \"forum_thread\"")),
        ("category", without("FROM \"forum_category\"")),
        ("group", without("FROM \"forum_group\"")),
    ] {
        let runtime = scenario.start().await;
        let loaded =
            load_discussion(&runtime.ctx(), ForumCommentsOrder::Forward, false).await;
        assert!(
            matches!(loaded, Ok(ForumCommentsLoad::NoPage)),
            "{missing}: {loaded:?}"
        );
        assert_eq!(runtime.count(COMMENTS_SQL), 0, "{missing}");
    }
}

#[tokio::test]
async fn a_page_that_names_no_discussion_thread_uses_the_thread_that_names_it() {
    let runtime =
        with_discussion(TestDatabase::new().rows("FROM \"page\"", [sample_page()]))
            .start()
            .await;
    let ctx = runtime.ctx();
    let output = found(load_discussion(&ctx, ForumCommentsOrder::Forward, false).await);
    assert_eq!(output.thread_id, THREAD);
    assert_eq!(
        runtime.count(["FROM \"forum_thread\"", "\"page_id\" = 10"]),
        1
    );
    assert_eq!(
        runtime.count(["FROM \"forum_thread\"", "\"forum_thread_id\" = 80"]),
        0
    );
}

#[tokio::test]
async fn a_discussion_too_deep_or_too_long_to_show_whole_is_refused() {
    let root = || comment_row(1, None, 0, "<p>first</p>");
    let nested = |depth| [root(), comment_row(2, Some(1), depth, "<p>first</p>")];
    let crowd =
        |posts: i64| (1..=posts).map(|id| comment_row(id, None, 0, "<p>first</p>"));
    for (candidates, shown) in [
        (rows(nested(128)), Some(2)),
        (rows(nested(129)), None),
        (rows(crowd(1_000)), Some(1_000)),
        (rows(crowd(1_001)), None),
    ] {
        let database = TestDatabase::new()
            .rows(COMMENTS_SQL, candidates)
            .rows("FROM \"text\"", text_rows(&["<p>first</p>"]));
        let runtime = with_discussion(database).start().await;
        let loaded =
            load_discussion(&runtime.ctx(), ForumCommentsOrder::Forward, false).await;
        let posts = match loaded.unwrap() {
            ForumCommentsLoad::Found(output) => Some(post_tree(&output.body).len()),
            ForumCommentsLoad::Saturated => None,
            ForumCommentsLoad::NoPage => panic!("the discussion exists"),
        };
        assert_eq!(posts, shown);
    }
}

#[tokio::test]
async fn a_database_error_while_loading_a_discussion_is_reported() {
    let runtime = with_discussion(TestDatabase::new().request(signed_in()))
        .start()
        .await;
    let (failed, swallowed) = runtime
        .swallowed_failures(async |ctx| {
            load_discussion(ctx, ForumCommentsOrder::Forward, false).await
        })
        .await;
    assert!(failed > swallowed.len());
    assert_eq!(swallowed.len(), 1, "{swallowed:?}");
    assert!(swallowed[0].contains(STAFF_SQL));
}

#[test]
fn comments_put_the_new_post_button_after_the_posts_unless_reversed() {
    let render = |order, root_count| {
        render_comments(
            THREAD,
            &[],
            root_count,
            RenderCommentsOptions {
                order,
                can_post: false,
                can_delete_posts: false,
                hide_form: false,
                max_nest_level: 3,
                viewer_user_id: None,
            },
        )
    };
    let landmarks = [
        ("new-post", "id=\"new-post-button\""),
        ("options", "id=\"comments-options-shown\""),
        ("posts", "id=\"thread-container-posts\""),
        ("pager", "page 1 of 2"),
    ];
    for (order, root_count, expected) in [
        (ForumCommentsOrder::Forward, 0, &["posts", "new-post"][..]),
        (ForumCommentsOrder::Reverse, 0, &["new-post", "posts"]),
        (
            ForumCommentsOrder::Forward,
            10,
            &["options", "posts", "new-post"],
        ),
        (
            ForumCommentsOrder::Reverse,
            11,
            &["new-post", "options", "posts", "pager", "pager"],
        ),
    ] {
        let html = render(order, root_count);
        let mut seen = landmarks
            .iter()
            .flat_map(|(name, text)| html.match_indices(text).map(|(at, _)| (at, *name)))
            .collect::<Vec<_>>();
        seen.sort_unstable();
        let seen = seen.into_iter().map(|(_, name)| name).collect::<Vec<_>>();
        assert_eq!(seen, expected, "{order:?} {root_count}");
        assert!(html.starts_with(
            "<script type=\"text/javascript\">WIKIDOT.forumThreadId = 80;</script>"
        ));
    }
}

#[test]
fn no_post_can_be_replied_to_when_nesting_is_off_or_invalid() {
    for level in [0, -1, i16::MIN] {
        assert!(!reply_is_visible(0, level, true), "{level}");
    }
}

#[test]
fn reply_controls_match_the_frozen_live_nesting_matrix() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../shell/tests/fixtures/forum-reply-nesting-live-20261012.json"
    ))
    .unwrap();
    for row in fixture["observations"].as_array().unwrap() {
        let level = i16::try_from(row["level"].as_i64().unwrap()).unwrap();
        let posts = row["posts"].as_array().unwrap();
        for (index, post) in posts.iter().enumerate() {
            let depth = usize::try_from(post["depth"].as_u64().unwrap()).unwrap();
            let last_sibling = !posts[index + 1..]
                .iter()
                .any(|next| next["depth"].as_u64().unwrap() <= depth as u64);
            assert_eq!(
                reply_is_visible(depth, level, last_sibling),
                post["reply"].as_bool().unwrap()
            );
        }
    }
}

fn wikidot_pager(page: u64, page_count: u64, tokens: &str) -> String {
    let link = |target: &str, label: &str| {
        format!(
            "<span class=\"target\"><a href=\"javascript:;\" onclick=\"WIKIDOT.modules.ForumViewThreadPostsModule.listeners.updateList({target})\">{label}</a></span>"
        )
    };
    let mut output = format!(
        "<div class=\"pager\"><span class=\"pager-no\">page {page} of {page_count}</span>"
    );
    for token in tokens.split_whitespace() {
        output.push_str(&if let Some(target) = token.strip_prefix('<') {
            link(target, "&laquo; previous")
        } else if let Some(target) = token.strip_prefix('>') {
            link(target, "next &raquo;")
        } else if token == "..." {
            "<span class=\"dots\">...</span>".to_owned()
        } else if let Some(current) =
            token.strip_prefix('[').and_then(|t| t.strip_suffix(']'))
        {
            format!("<span class=\"current\">{current}</span>")
        } else {
            link(token, token)
        });
    }
    output.push_str("</div>");
    output
}

#[test]
fn thread_pager_matches_every_page_of_a_live_eight_page_thread() {
    for (page, tokens) in [
        (1, "[1] 2 3 ... 7 8 >2"),
        (2, "<1 1 [2] 3 4 ... 7 8 >3"),
        (3, "<2 1 2 [3] 4 5 6 7 8 >4"),
        (4, "<3 1 2 3 [4] 5 6 7 8 >5"),
        (5, "<4 1 2 3 4 [5] 6 7 8 >6"),
        (6, "<5 1 2 3 4 5 [6] 7 8 >7"),
        (7, "<6 1 2 ... 5 6 [7] 8 >8"),
        (8, "<7 1 2 ... 6 7 [8]"),
    ] {
        let mut output = String::new();
        push_pager(&mut output, page, 8);
        assert_eq!(output, wikidot_pager(page, 8, tokens), "page {page}");
    }
}

#[test]
fn thread_pager_is_absent_for_a_single_page() {
    for page_count in [0, 1] {
        let mut output = String::new();
        push_pager(&mut output, 1, page_count);
        assert_eq!(output, "");
    }
}

#[test]
fn comments_post_options_hides_delete_button_without_permission() {
    let without_delete = render_comments(
        100,
        &[],
        0,
        RenderCommentsOptions {
            order: ForumCommentsOrder::Forward,
            can_post: true,
            can_delete_posts: false,
            hide_form: true,
            max_nest_level: 5,
            viewer_user_id: None,
        },
    );
    assert!(!without_delete.contains("deletePost("));
    assert!(!without_delete.contains(">Delete</a>"));
    assert!(without_delete.contains("editPost("));

    let with_delete = render_comments(
        100,
        &[],
        0,
        RenderCommentsOptions {
            order: ForumCommentsOrder::Forward,
            can_post: true,
            can_delete_posts: true,
            hide_form: true,
            max_nest_level: 5,
            viewer_user_id: None,
        },
    );
    assert!(with_delete.contains("deletePost("));
    assert!(with_delete.contains(">Delete</a>"));
}
