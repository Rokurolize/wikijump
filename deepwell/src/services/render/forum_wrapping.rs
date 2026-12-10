/*
 * services/render/forum_wrapping.rs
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

use super::service::escape_list_pages_html_text;
use crate::error::prelude::{Error, ErrorType, Result};

pub const MIN_FORUM_WRAP_LENGTH: i32 = 50;
pub const MAX_FORUM_WRAP_LENGTH: i32 = 100_000;

/// Validate an optional forum content wrap threshold (in visible characters).
/// `None` or `Some(0)` disables wrapping; positive values must lie in
/// `MIN_FORUM_WRAP_LENGTH..=MAX_FORUM_WRAP_LENGTH`.
pub fn validate_forum_wrap_length(
    field_name: &str,
    value: Option<i32>,
) -> Result<Option<i32>> {
    match value {
        None | Some(0) => Ok(None),
        Some(limit)
            if (MIN_FORUM_WRAP_LENGTH..=MAX_FORUM_WRAP_LENGTH).contains(&limit) =>
        {
            Ok(Some(limit))
        }
        Some(limit) => bail!(Error::new(
            format!(
                "{field_name} must be 0 (disabled) or between {MIN_FORUM_WRAP_LENGTH} and {MAX_FORUM_WRAP_LENGTH}, got {limit}"
            ),
            ErrorType::BadRequest,
        )),
    }
}

/// Count visible characters in an HTML fragment, ignoring HTML tags.
pub fn visible_html_text_len(html: &str) -> usize {
    let mut len = 0usize;
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => len += 1,
            _ => {}
        }
    }
    len
}

/// Render a plain-text forum thread summary as HTML, wrapping it in a native
/// `<details>` collapsible when its character count exceeds `max_length`.
pub fn render_wrapped_forum_summary(summary: &str, max_length: Option<i32>) -> String {
    let escaped = escape_list_pages_html_text(summary);
    let Some(limit) = max_length
        .and_then(|limit| usize::try_from(limit).ok())
        .filter(|&l| l > 0)
    else {
        return escaped;
    };

    let char_count = summary.chars().count();
    if char_count <= limit {
        return escaped;
    }

    let preview: String = summary.chars().take(limit).collect();
    let escaped_preview = escape_list_pages_html_text(preview.trim_end());
    format!(
        "<details class=\"forum-long-content forum-long-summary\"><summary class=\"forum-long-content-toggle\">{escaped_preview}&hellip; <span class=\"forum-long-content-hint\">(Show full summary)</span></summary><div class=\"forum-long-content-body\">{escaped}</div></details>"
    )
}

/// Wrap an already-rendered forum post HTML body in a native `<details>`
/// collapsible when its visible text length exceeds `max_length`.
/// Using `<details>` avoids colliding with any `[[collapsible]]` blocks inside
/// the post body.
pub fn wrap_long_forum_post_html(compiled_html: &str, max_length: Option<i32>) -> String {
    let Some(limit) = max_length
        .and_then(|limit| usize::try_from(limit).ok())
        .filter(|&l| l > 0)
    else {
        return compiled_html.to_owned();
    };

    let visible_len = visible_html_text_len(compiled_html);
    if visible_len <= limit {
        return compiled_html.to_owned();
    }

    format!(
        "<details class=\"forum-long-content forum-long-post\"><summary class=\"forum-long-content-toggle\">Show full post ({visible_len} characters)</summary><div class=\"forum-long-content-body\">{compiled_html}</div></details>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_forum_wrap_length_handles_disabled_valid_and_out_of_range() {
        assert_eq!(
            validate_forum_wrap_length("forum_post_wrap_length", None).unwrap(),
            None
        );
        assert_eq!(
            validate_forum_wrap_length("forum_post_wrap_length", Some(0)).unwrap(),
            None
        );
        assert_eq!(
            validate_forum_wrap_length("forum_post_wrap_length", Some(500)).unwrap(),
            Some(500)
        );
        assert!(validate_forum_wrap_length("forum_post_wrap_length", Some(-1)).is_err());
        assert!(validate_forum_wrap_length("forum_post_wrap_length", Some(10)).is_err());
        assert!(
            validate_forum_wrap_length("forum_post_wrap_length", Some(200_000)).is_err()
        );
    }

    #[test]
    fn visible_html_text_len_ignores_tags_and_counts_unicode_chars() {
        assert_eq!(visible_html_text_len("<p>Hello <b>world</b>!</p>"), 12);
        assert_eq!(visible_html_text_len("<div>日本語</div>"), 3);
        assert_eq!(visible_html_text_len(""), 0);
    }

    #[test]
    fn render_wrapped_forum_summary_wraps_only_when_exceeding_threshold() {
        let short = "Short summary <tag>";
        assert_eq!(
            render_wrapped_forum_summary(short, Some(100)),
            "Short summary &lt;tag&gt;"
        );
        assert_eq!(
            render_wrapped_forum_summary(short, None),
            "Short summary &lt;tag&gt;"
        );

        let long = "a".repeat(80);
        let wrapped = render_wrapped_forum_summary(&long, Some(50));
        assert!(
            wrapped
                .starts_with("<details class=\"forum-long-content forum-long-summary\">")
        );
        assert!(wrapped.contains("(Show full summary)"));
        assert!(wrapped.contains(&long));
    }

    #[test]
    fn wrap_long_forum_post_html_preserves_nested_collapsibles_and_short_posts() {
        let short = "<p>Brief reply</p>";
        assert_eq!(wrap_long_forum_post_html(short, Some(100)), short);
        assert_eq!(wrap_long_forum_post_html(short, None), short);

        let long_body = format!(
            "<div class=\"collapsible-block\">{}</div>",
            "word ".repeat(30)
        );
        let wrapped = wrap_long_forum_post_html(&long_body, Some(50));
        assert!(
            wrapped.starts_with("<details class=\"forum-long-content forum-long-post\">")
        );
        assert!(wrapped.contains("Show full post (150 characters)"));
        assert!(wrapped.contains(&long_body));
    }
}
