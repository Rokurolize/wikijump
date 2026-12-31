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

use super::{push_pager, reply_is_visible};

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
    use super::{ForumCommentsOrder, RenderCommentsOptions, render_comments};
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
