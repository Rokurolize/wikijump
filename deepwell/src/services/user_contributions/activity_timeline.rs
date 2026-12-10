use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::UserContributionsService;
use super::structs::{
    ContributionSortOrder, ListUserContributionsInput, UserContributionItem,
    UserContributionKind,
};
use crate::error::prelude::Result;
use crate::services::ServiceContext;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserActivityTimelineInput {
    pub user_id: i64,
    #[serde(default)]
    pub site_id: Option<i64>,
    #[serde(default)]
    pub max_days: Option<usize>,
    #[serde(default)]
    pub fetch_limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActivityPageEditGroup {
    pub site_id: i64,
    pub page_id: i64,
    pub slug: String,
    pub title: String,
    pub edit_count: usize,
    pub summary: String,
    pub items: Vec<UserContributionItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActivityThreadCommentGroup {
    pub site_id: i64,
    pub forum_thread_id: i64,
    pub thread_title: String,
    pub comment_count: usize,
    pub summary: String,
    pub items: Vec<UserContributionItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActivityDayBucket {
    /// UTC date string `YYYY-MM-DD`.
    pub date: String,
    pub total_events: usize,
    pub total_edits: usize,
    pub total_comments: usize,
    pub page_edit_groups: Vec<ActivityPageEditGroup>,
    pub thread_comment_groups: Vec<ActivityThreadCommentGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UserActivityTimelineOutput {
    pub user_id: i64,
    pub total_events: usize,
    pub days: Vec<ActivityDayBucket>,
}

fn format_utc_date(dt: OffsetDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        dt.year(),
        u8::from(dt.month()),
        dt.day()
    )
}

/// Aggregates a flat stream of user contributions (revisions + forum comments) into a unified,
/// GitHub-style day-grouped, collapsible activity timeline.
pub fn build_activity_timeline(
    user_id: i64,
    items: Vec<UserContributionItem>,
    max_days: usize,
) -> UserActivityTimelineOutput {
    let mut by_day: BTreeMap<String, Vec<UserContributionItem>> = BTreeMap::new();
    for item in items {
        let day = format_utc_date(item.created_at);
        by_day.entry(day).or_default().push(item);
    }

    let mut days = Vec::new();
    for (date, day_items) in by_day.into_iter().rev().take(max_days) {
        let mut page_groups: BTreeMap<(i64, i64), Vec<UserContributionItem>> =
            BTreeMap::new();
        let mut thread_groups: BTreeMap<(i64, i64), Vec<UserContributionItem>> =
            BTreeMap::new();

        for item in day_items {
            match item.kind {
                UserContributionKind::PageRevision
                | UserContributionKind::FileRevision => {
                    let pid = item.page_id.unwrap_or(item.contribution_id);
                    page_groups
                        .entry((item.site_id, pid))
                        .or_default()
                        .push(item);
                }
                UserContributionKind::ForumPost => {
                    let tid = item.forum_thread_id.unwrap_or(item.contribution_id);
                    thread_groups
                        .entry((item.site_id, tid))
                        .or_default()
                        .push(item);
                }
            }
        }

        let mut page_edit_groups: Vec<ActivityPageEditGroup> = page_groups
            .into_iter()
            .map(|((site_id, page_id), mut group_items)| {
                group_items.sort_by_key(|a| std::cmp::Reverse(a.created_at));
                let slug = group_items[0]
                    .page_slug
                    .clone()
                    .unwrap_or_else(|| format!("page-{page_id}"));
                let title = group_items[0].title.clone().unwrap_or_else(|| slug.clone());
                let edit_count = group_items.len();
                let summary = if edit_count == 1 {
                    format!("Made 1 edit to {slug}")
                } else {
                    format!("Made {edit_count} edits to {slug}")
                };
                ActivityPageEditGroup {
                    site_id,
                    page_id,
                    slug,
                    title,
                    edit_count,
                    summary,
                    items: group_items,
                }
            })
            .collect();
        page_edit_groups.sort_by(|a, b| {
            b.edit_count
                .cmp(&a.edit_count)
                .then_with(|| a.slug.cmp(&b.slug))
        });

        let mut thread_comment_groups: Vec<ActivityThreadCommentGroup> = thread_groups
            .into_iter()
            .map(|((site_id, forum_thread_id), mut group_items)| {
                group_items.sort_by_key(|a| std::cmp::Reverse(a.created_at));
                let thread_title = group_items[0]
                    .title
                    .clone()
                    .unwrap_or_else(|| format!("thread-{forum_thread_id}"));
                let comment_count = group_items.len();
                let summary = if comment_count == 1 {
                    format!("1 comment in {thread_title}")
                } else {
                    format!("{comment_count} comments in {thread_title}")
                };
                ActivityThreadCommentGroup {
                    site_id,
                    forum_thread_id,
                    thread_title,
                    comment_count,
                    summary,
                    items: group_items,
                }
            })
            .collect();
        thread_comment_groups.sort_by(|a, b| {
            b.comment_count
                .cmp(&a.comment_count)
                .then_with(|| a.thread_title.cmp(&b.thread_title))
        });

        let total_edits: usize = page_edit_groups.iter().map(|g| g.edit_count).sum();
        let total_comments: usize =
            thread_comment_groups.iter().map(|g| g.comment_count).sum();
        days.push(ActivityDayBucket {
            date,
            total_events: total_edits + total_comments,
            total_edits,
            total_comments,
            page_edit_groups,
            thread_comment_groups,
        });
    }

    let total_events: usize = days.iter().map(|d| d.total_events).sum();
    UserActivityTimelineOutput {
        user_id,
        total_events,
        days,
    }
}

impl UserContributionsService {
    /// Returns a unified, day-aggregated, collapsible user activity timeline combining
    /// page revisions and forum comments while preserving existing segregated lists.
    pub async fn activity_timeline(
        ctx: &ServiceContext<'_>,
        input: UserActivityTimelineInput,
    ) -> Result<UserActivityTimelineOutput> {
        let max_days = input.max_days.unwrap_or(30).clamp(1, 365);
        let fetch_limit =
            u64::try_from(input.fetch_limit.unwrap_or(200).clamp(1, 200)).unwrap_or(200);

        let list_out = Self::list(
            ctx,
            ListUserContributionsInput {
                user_id: input.user_id,
                site_id: input.site_id,
                kinds: Vec::new(),
                page_id: None,
                forum_thread_id: None,
                category: None,
                query: None,
                created_after: None,
                created_before: None,
                sort_order: ContributionSortOrder::NewestFirst,
                limit: Some(fetch_limit),
                offset: Some(0),
            },
        )
        .await?;

        Ok(build_activity_timeline(
            input.user_id,
            list_out.items,
            max_days,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::OffsetDateTime;

    fn mk_rev(id: i64, page_id: i64, slug: &str, ts: i64) -> UserContributionItem {
        UserContributionItem {
            kind: UserContributionKind::PageRevision,
            contribution_id: id,
            site_id: 1,
            user_id: 42,
            page_id: Some(page_id),
            page_slug: Some(slug.to_owned()),
            file_id: None,
            file_name: None,
            forum_thread_id: None,
            forum_post_id: None,
            revision_number: 1,
            title: Some(slug.to_owned()),
            comments: "edit".to_owned(),
            created_at: OffsetDateTime::from_unix_timestamp(ts).unwrap(),
        }
    }

    fn mk_post(id: i64, thread_id: i64, title: &str, ts: i64) -> UserContributionItem {
        UserContributionItem {
            kind: UserContributionKind::ForumPost,
            contribution_id: id,
            site_id: 1,
            user_id: 42,
            page_id: None,
            page_slug: None,
            file_id: None,
            file_name: None,
            forum_thread_id: Some(thread_id),
            forum_post_id: Some(id),
            revision_number: 0,
            title: Some(title.to_owned()),
            comments: "comment".to_owned(),
            created_at: OffsetDateTime::from_unix_timestamp(ts).unwrap(),
        }
    }

    #[test]
    fn groups_edits_and_comments_by_utc_day_in_reverse_chronological_order() {
        // 2026-12-10 = 1796860800, 2026-12-09 = 1796774400
        let items = vec![
            mk_rev(1, 10, "a-page", 1_796_860_900),
            mk_rev(2, 10, "a-page", 1_796_861_000),
            mk_rev(3, 10, "a-page", 1_796_861_100),
            mk_rev(4, 11, "another-page", 1_796_861_200),
            mk_post(5, 20, "a-thread", 1_796_861_300),
            mk_post(6, 20, "a-thread", 1_796_861_400),
            mk_post(7, 21, "another-thread", 1_796_774_500),
        ];

        let out = build_activity_timeline(42, items, 30);
        assert_eq!(out.total_events, 7);
        assert_eq!(out.days.len(), 2);
        assert_eq!(out.days[0].date, "2026-12-10");
        assert_eq!(out.days[0].total_edits, 4);
        assert_eq!(out.days[0].total_comments, 2);
        assert_eq!(
            out.days[0].page_edit_groups[0].summary,
            "Made 3 edits to a-page"
        );
        assert_eq!(
            out.days[0].page_edit_groups[1].summary,
            "Made 1 edit to another-page"
        );
        assert_eq!(
            out.days[0].thread_comment_groups[0].summary,
            "2 comments in a-thread"
        );
        assert_eq!(out.days[1].date, "2026-12-09");
        assert_eq!(
            out.days[1].thread_comment_groups[0].summary,
            "1 comment in another-thread"
        );
    }
}
