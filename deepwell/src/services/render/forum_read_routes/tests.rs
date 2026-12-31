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

use super::{
    ForumThreadView, push_forum_category_pager, render_forum_category,
    render_forum_thread, render_forum_thread_description,
};
use crate::services::render::forum_modules::forum_guest_user;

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
