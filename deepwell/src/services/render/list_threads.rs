use std::collections::HashSet;
use std::fmt::Write as _;

use super::forum_visibility::ForumPageVisibility;
use super::module_arguments::{WikidotModuleArgumentValueKind, wikidot_module_arguments};
use super::service::{escape_list_pages_html_attr, escape_list_pages_html_text};
use crate::error::prelude::Result;
use crate::services::ServiceContext;
use crate::services::forum_thread::{
    ForumThreadOrder, ForumThreadService, ForumThreadSummary, ListSiteForumThreads,
};

const DEFAULT_LIMIT: u64 = 20;
const MAX_LIMIT: u64 = 100;
const MAX_CATEGORY_IDS: usize = 32;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ListThreadsArguments {
    pub category_ids: Vec<i64>,
    pub exclude_category_ids: Vec<i64>,
    pub order: ForumThreadOrder,
    pub limit: u64,
    pub offset: u64,
    pub sticky: Option<bool>,
    pub has_page: Option<bool>,
    pub separate: bool,
}

impl Default for ListThreadsArguments {
    fn default() -> Self {
        Self {
            category_ids: Vec::new(),
            exclude_category_ids: Vec::new(),
            order: ForumThreadOrder::UpdatedAtDesc,
            limit: DEFAULT_LIMIT,
            offset: 0,
            sticky: None,
            has_page: None,
            separate: true,
        }
    }
}

pub(super) fn parse_arguments(head: &str) -> Option<ListThreadsArguments> {
    if head.trim().is_empty() {
        return Some(ListThreadsArguments::default());
    }
    let arguments = wikidot_module_arguments(head)?;
    let mut parsed = ListThreadsArguments::default();
    let mut seen_keys = HashSet::new();

    for argument in arguments {
        if argument.op != "="
            || argument.value_kind != WikidotModuleArgumentValueKind::DoubleQuoted
        {
            continue;
        }
        let key = argument.key.to_ascii_lowercase();
        if !seen_keys.insert(key.clone()) {
            return None;
        }
        match key.as_str() {
            "category" | "categories" => {
                let mut include_seen = HashSet::new();
                let mut exclude_seen = HashSet::new();
                for token in argument
                    .value
                    .split([';', ',', ' '])
                    .map(str::trim)
                    .filter(|token| !token.is_empty())
                {
                    if let Some(neg) = token.strip_prefix('-') {
                        let id = neg.parse::<i64>().ok().filter(|id| *id > 0)?;
                        if exclude_seen.insert(id) {
                            if parsed.exclude_category_ids.len() == MAX_CATEGORY_IDS {
                                return None;
                            }
                            parsed.exclude_category_ids.push(id);
                        }
                    } else {
                        let id = token.parse::<i64>().ok().filter(|id| *id > 0)?;
                        if include_seen.insert(id) {
                            if parsed.category_ids.len() == MAX_CATEGORY_IDS {
                                return None;
                            }
                            parsed.category_ids.push(id);
                        }
                    }
                }
            }
            "order" => {
                parsed.order = ForumThreadOrder::parse_module_order(argument.value)?;
            }
            "limit" | "perpage" => {
                let limit = argument.value.parse::<u64>().ok()?;
                parsed.limit = limit.clamp(1, MAX_LIMIT);
            }
            "offset" => {
                parsed.offset = argument.value.parse::<u64>().ok()?;
            }
            "sticky" => {
                parsed.sticky = match argument.value {
                    "true" | "yes" | "1" => Some(true),
                    "false" | "no" | "0" => Some(false),
                    _ => return None,
                };
            }
            "haspage" | "has_page" => {
                parsed.has_page = match argument.value {
                    "true" | "yes" | "1" => Some(true),
                    "false" | "no" | "0" => Some(false),
                    _ => return None,
                };
            }
            "separate" => {
                parsed.separate = match argument.value {
                    "true" | "yes" | "1" => true,
                    "false" | "no" | "0" => false,
                    _ => return None,
                };
            }
            _ => return None,
        }
    }

    Some(parsed)
}

pub(super) async fn load(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    viewer_user_id: Option<i64>,
    arguments: &ListThreadsArguments,
) -> Result<Option<Vec<ForumThreadSummary>>> {
    let mut visibility = ForumPageVisibility::new(ctx, viewer_user_id);
    if !visibility.site_is_viewable(site_id).await? {
        return Ok(None);
    }
    let output = ForumThreadService::list_site_threads(
        ctx,
        ListSiteForumThreads {
            site_id,
            category_ids: (!arguments.category_ids.is_empty())
                .then(|| arguments.category_ids.clone()),
            exclude_category_ids: (!arguments.exclude_category_ids.is_empty())
                .then(|| arguments.exclude_category_ids.clone()),
            created_by: None,
            sticky: arguments.sticky,
            has_page: arguments.has_page,
            order: arguments.order,
            limit: Some(arguments.limit),
            offset: Some(arguments.offset),
            include_hidden_groups: false,
        },
    )
    .await?;
    Ok(Some(output.threads))
}

pub(super) fn render_default(items: &[ForumThreadSummary]) -> String {
    let mut html = String::from("<div class=\"list-threads-box\">");
    if items.is_empty() {
        html.push_str("<p>No forum threads found.</p></div>");
        return html;
    }
    html.push_str(
        "<table class=\"wiki-content-table\"><thead><tr>\
         <th>Thread</th><th>Category</th><th>Posts</th>\
         </tr></thead><tbody>",
    );
    for item in items {
        let href = format!("/forum/t-{}", item.forum_thread_id);
        let _ = write!(
            html,
            "<tr><td><a href=\"{}\">{}</a></td><td>{}</td><td>{}</td></tr>",
            escape_list_pages_html_attr(&href),
            escape_list_pages_html_text(&item.title),
            escape_list_pages_html_text(&item.category_name),
            item.post_count,
        );
    }
    html.push_str("</tbody></table></div>");
    html
}

pub(super) fn render_custom_body(
    items: &[ForumThreadSummary],
    body: &str,
    separate: bool,
) -> String {
    let template = body.trim();
    if template.is_empty() {
        return render_default(items);
    }
    let separator = if separate { "\n\n" } else { "\n" };
    items
        .iter()
        .map(|item| {
            let link = format!("/forum/t-{}", item.forum_thread_id);
            let title_linked = format!("[{} {}]", link, item.title);
            let created_at = item.created_at.to_string();
            let updated_at = item
                .updated_at
                .map(|ts| ts.to_string())
                .unwrap_or_else(|| created_at.clone());
            template
                .replace("%%title_linked%%", &title_linked)
                .replace("%%title%%", &item.title)
                .replace("%%description%%", &item.description)
                .replace("%%category%%", &item.category_name)
                .replace("%%category_id%%", &item.forum_category_id.to_string())
                .replace("%%group%%", &item.group_name)
                .replace("%%posts%%", &item.post_count.to_string())
                .replace("%%sticky%%", if item.sticky { "true" } else { "false" })
                .replace("%%link%%", &link)
                .replace("%%thread_id%%", &item.forum_thread_id.to_string())
                .replace("%%created_at%%", &created_at)
                .replace("%%updated_at%%", &updated_at)
        })
        .collect::<Vec<_>>()
        .join(separator)
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::OffsetDateTime;

    fn sample_thread(
        id: i64,
        title: &str,
        category: &str,
        posts: i64,
    ) -> ForumThreadSummary {
        ForumThreadSummary {
            forum_thread_id: id,
            forum_category_id: 10,
            forum_group_id: 2,
            site_id: 1,
            category_name: category.to_owned(),
            group_name: "General".to_owned(),
            page_id: None,
            created_by: 42,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: None,
            title: title.to_owned(),
            description: "Summary".to_owned(),
            sticky: false,
            post_count: posts,
        }
    }

    #[test]
    fn parses_list_threads_arguments() {
        let args = parse_arguments(
            r#" category="1;2;-3" order="posts desc" limit="50" offset="10" sticky="true" hasPage="false" separate="false""#,
        )
        .expect("valid arguments");
        assert_eq!(args.category_ids, vec![1, 2]);
        assert_eq!(args.exclude_category_ids, vec![3]);
        assert_eq!(args.order, ForumThreadOrder::PostCountDesc);
        assert_eq!(args.limit, 50);
        assert_eq!(args.offset, 10);
        assert_eq!(args.sticky, Some(true));
        assert_eq!(args.has_page, Some(false));
        assert!(!args.separate);
    }

    #[test]
    fn rejects_invalid_list_threads_arguments() {
        assert!(parse_arguments(r#" order="bogus""#).is_none());
        assert!(parse_arguments(r#" unknown="1""#).is_none());
        assert!(parse_arguments(r#" category="abc""#).is_none());
    }

    #[test]
    fn renders_default_and_custom_templates() {
        let threads = vec![
            sample_thread(101, "Alpha <1>", "News", 5),
            sample_thread(102, "Beta", "Help", 2),
        ];
        let html = render_default(&threads);
        assert!(html.contains("/forum/t-101"));
        assert!(html.contains("Alpha &lt;1&gt;"));
        assert!(html.contains("News"));
        assert!(html.contains("Beta"));

        let custom = render_custom_body(
            &threads,
            "* %%title_linked%% (%%category%%, %%posts%%)",
            false,
        );
        assert_eq!(
            custom,
            "* [/forum/t-101 Alpha <1>] (News, 5)\n* [/forum/t-102 Beta] (Help, 2)"
        );
    }
}
