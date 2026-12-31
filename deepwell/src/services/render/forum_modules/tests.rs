/*
 * services/render/forum_modules/tests.rs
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

fn recent_post_for_path(page_slug: Option<&str>) -> RecentPost {
    RecentPost {
        forum_post_id: 456,
        forum_thread_id: 123,
        forum_category_id: 1,
        group_name: "Group".to_owned(),
        category_name: "Category".to_owned(),
        thread_title: "Thread Title".to_owned(),
        page_slug: page_slug.map(str::to_owned),
        page_title: None,
        user: ForumUserDisplay {
            user_id: 1,
            name: "User".to_owned(),
            slug: None,
            wikidot_profile: false,
            guest_gravatar_md5: None,
            staff_positions: Vec::new(),
        },
        created_at: time::OffsetDateTime::UNIX_EPOCH,
        title: "Post".to_owned(),
        compiled_html: String::new(),
        signature_html: None,
    }
}

#[test]
fn recent_post_paths_use_the_post_anchor_instead_of_boolean_text() {
    let thread_post = recent_post_for_path(None);
    assert_eq!(
        recent_post_path(&thread_post, true),
        "/forum/t-123/thread-title#post-456",
    );
    assert_eq!(
        recent_post_path(&thread_post, false),
        "/forum/t-123/thread-title"
    );

    let page_post = recent_post_for_path(Some("page-comments"));
    assert_eq!(
        recent_post_path(&page_post, true),
        "/forum/t-123/page-comments#post-456",
    );
    assert_eq!(
        recent_post_path(&page_post, false),
        "/forum/t-123/page-comments",
    );
}

#[test]
fn forum_start_rss_chrome_uses_the_same_origin_feed_icon() {
    let rendered = render_forum_start(&[], &BTreeMap::new(), false);
    assert!(rendered.contains(
        "<span class=\"rss-icon\"><img src=\"/common--theme/base/images/feed/feed-icon-14x14.png\" alt=\"rss icon\"/></span> RSS: <a href=\"/feed/forum/threads.xml\">New threads</a>"
    ));
    assert!(!rendered.contains("www.wikidot.com"));
}

#[test]
fn frontforum_custom_body_malformed_category_suppresses_body() {
    let source = concat!(
        "[[module FrontForum category=\"8503559;bad\" limit=\"1\"]]\n",
        "OWNER CONTROL %%title%%\n",
        "[[/module]]\ntrailing",
    );
    let opener = FORUM_MODULE_REGEX
        .find(source)
        .expect("FrontForum opener is recognized");
    let body = owned_front_forum_body(source, opener.end())
        .expect("recognized FrontForum owns its exact closer");

    assert_eq!(body.source.trim(), "OWNER CONTROL %%title%%");
    assert_eq!(&source[body.replacement_end..], "\ntrailing");
    assert!(matches!(
        forum_front::parse_arguments(r#" category="8503559;bad" limit="1""#,),
        Some(FrontForumArgumentsParse::CategoryError),
    ));
    let rendered = format!(
        "{}{}",
        FRONT_FORUM_CATEGORY_ERROR_HTML,
        &source[body.replacement_end..],
    );
    assert_eq!(
        rendered,
        "<div class=\"error-block\">Problem parsing attribute \"category\".</div>\ntrailing",
    );
    assert!(!rendered.contains("OWNER CONTROL"));
    assert!(!rendered.contains("%%title%%"));
    assert!(!rendered.contains("[[/module]]"));
}

#[test]
fn frontforum_body_owner_does_not_claim_other_module_closers() {
    let nested_boundary = concat!(
        "[[module FrontForum category=\"8503559\"]]\n",
        "body\n",
        "[[module RecentPosts]]\n",
        "[[/module]]",
    );
    let opener = FORUM_MODULE_REGEX
        .find(nested_boundary)
        .expect("FrontForum opener is recognized");
    assert!(owned_front_forum_body(nested_boundary, opener.end()).is_none());

    let comments = "[[module Comments]]\nbody\n[[/module]]";
    let opener = FORUM_MODULE_REGEX
        .captures(comments)
        .and_then(|captures| captures.get(0))
        .expect("Comments opener is recognized");
    assert_ne!(
        module_kind(
            FORUM_MODULE_REGEX
                .captures(comments)
                .and_then(|captures| captures.name("name"))
                .expect("module name is captured")
                .as_str(),
        ),
        ForumModuleKind::FrontForum,
    );
    assert!(next_module_boundary_is_closer(comments, opener.end()));
}

#[test]
fn missing_context_errors_route_only_to_their_live_kinds() {
    for name in [
        "Comments",
        "FrontForum",
        "ForumCategory",
        "ForumNewThread",
        "ForumStart",
        "ForumThread",
        "RecentPosts",
        "RecentThreads",
        "frontforum",
        "FORUMTHREAD",
    ] {
        let kind = module_kind(name);
        let expected = if name.eq_ignore_ascii_case("FrontForum") {
            Some(concat!(
                "<div class=\"error-block\">No forum category has been specified. ",
                "Please use attribute category=\"id\" where id is the index number of the category.</div>",
            ))
        } else if name.eq_ignore_ascii_case("ForumCategory")
            || name.eq_ignore_ascii_case("ForumNewThread")
        {
            Some("<div class=\"error-block\">No forum category has been specified.</div>")
        } else if name.eq_ignore_ascii_case("ForumThread") {
            Some(concat!(
                "<div class=\"error-block\">No thread to show - click Back once or twice ",
                "and try again</div>",
            ))
        } else {
            None
        };
        assert_eq!(missing_context_html(kind), expected, "{name}");
    }

    assert_eq!(module_kind("Comments"), ForumModuleKind::Comments);
    assert_eq!(module_kind("ForumStart"), ForumModuleKind::ForumStart);
    assert_eq!(module_kind("RecentPosts"), ForumModuleKind::RecentPosts);
    assert_eq!(module_kind("RecentThreads"), ForumModuleKind::RecentThreads);
}

#[test]
fn comments_hideform_matrix_parses_only_observed_double_quoted_values() {
    for (head, hide_form) in [
        ("", false),
        ("hideForm=\"false\"", false),
        ("hideForm=\"true\"", true),
        ("hideForm=\"yes\"", true),
    ] {
        let arguments = comments_arguments(head);
        assert!(arguments.query_safe, "{head:?} must stay query-safe");
        assert_eq!(arguments.hide_form, hide_form, "{head:?}");
    }
    for head in [
        "hideForm='true'",
        "hideForm=true",
        "hideForm",
        "hideForm=\"True\"",
        "hideForm=\"YES\"",
        "hideForm=\"\"",
        "hideForm=\"no\"",
        "hideForm=\"true\" hideForm=\"false\"",
        "unknown=\"x\"",
    ] {
        assert!(
            !comments_arguments(head).query_safe,
            "{head:?} must fail closed",
        );
    }
}

#[test]
fn render_forum_user_displays_staff_positions_under_name_when_present() {
    let mut user = forum_user(
        42,
        None,
        None,
        Some("Alice".to_owned()),
        Some("alice".to_owned()),
    );
    assert_eq!(
        render_forum_user(&user, 0),
        r#"<span class="printuser">Alice</span>"#
    );

    user.staff_positions =
        vec!["Administrator".to_owned(), "Technical <Staff>".to_owned()];
    assert_eq!(
        render_forum_user(&user, 0),
        concat!(
            r#"<span class="printuser">Alice</span>"#,
            r#"<div class="user-staff-positions">"#,
            r#"<span class="staff-position">Administrator</span> "#,
            r#"<span class="staff-position">Technical &lt;Staff&gt;</span>"#,
            r#"</div>"#,
        )
    );
}

#[tokio::test]
async fn recent_posts_load_their_bodies_with_one_query() {
    use crate::services::render::forum_test_support::{
        post_row, read_forum, rows, text_rows,
    };

    let posts = [(3, "same"), (2, "other"), (1, "same")];
    let candidates = || rows(posts.map(|(id, body)| post_row(id, body)));
    let (loaded, queries) = read_forum(
        [candidates(), candidates(), text_rows(&["other", "same"])],
        async |ctx| load_recent_posts_page(ctx, 1, None, 1, None).await,
    )
    .await;
    let page = loaded.unwrap().unwrap();
    let bodies = page
        .posts
        .iter()
        .map(|post| (post.forum_post_id, post.compiled_html.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(bodies, posts);
    assert_eq!(queries.len(), 1, "{queries:?}");
}

#[test]
fn recent_threads_runtime_module_replaces_only_matching_module() {
    let page_info = ftml::data::PageInfo::dummy();
    let settings = WikitextSettings::from_mode(
        ftml::settings::WikitextMode::Page,
        ftml::layout::Layout::Wikidot,
    );
    let (mut tree, _) =
        ftml::parse_owned(ftml::tokenize(""), &page_info, &settings).into();
    tree.elements = vec![
        Element::Module(Box::new(Module::Runtime {
            name: Cow::Borrowed("recentthreads"),
            arguments: Vec::new(),
            body: Cow::Borrowed(""),
        })),
        Element::Module(Box::new(Module::Runtime {
            name: Cow::Borrowed("Other"),
            arguments: Vec::new(),
            body: Cow::Borrowed(""),
        })),
        Element::Module(Box::new(Module::Backlinks { page: None })),
    ];

    resolve_typed_root_recent_threads_runtime_modules(&mut tree);
    assert_eq!(
        tree.elements[0],
        Element::Text(Cow::Borrowed(RECENT_THREADS_PLACEHOLDER))
    );
    assert!(matches!(
        &tree.elements[1],
        Element::Module(module) if matches!(module.as_ref(), Module::Runtime { name, .. } if name.as_ref() == "Other")
    ));
    assert!(matches!(
        &tree.elements[2],
        Element::Module(module) if matches!(module.as_ref(), Module::Backlinks { page: None })
    ));
}
