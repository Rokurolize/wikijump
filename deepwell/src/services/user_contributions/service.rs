use super::structs::{
    ContributionSortOrder, ListUserContributionsInput, ListUserContributionsOutput,
    UserContributionItem, UserContributionKind,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::file_revision::{self, Entity as FileRevision};
use crate::models::forum_post_revision::{self, Entity as ForumPostRevision};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::services::ServiceContext;
use sea_orm::{ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder};
use std::cmp::Ordering;
use std::collections::HashSet;

pub const DEFAULT_CONTRIBUTIONS_LIMIT: u64 = 50;
pub const MAX_CONTRIBUTIONS_LIMIT: u64 = 200;

pub fn extract_slug_category(slug: &str) -> &str {
    slug.split_once(':')
        .map(|(cat, _)| cat)
        .filter(|cat| !cat.is_empty())
        .unwrap_or("_default")
}

pub fn filter_and_paginate_contributions(
    mut items: Vec<UserContributionItem>,
    input: &ListUserContributionsInput,
) -> Result<ListUserContributionsOutput> {
    if let (Some(after), Some(before)) = (input.created_after, input.created_before)
        && after > before
    {
        bail!(Error::new(
            "created_after must not be later than created_before",
            ErrorType::BadRequest,
        ));
    }

    let allowed_kinds: Option<HashSet<UserContributionKind>> = if input.kinds.is_empty() {
        None
    } else {
        Some(input.kinds.iter().copied().collect())
    };
    let category_filter = input
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let query_filter = input
        .query
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);

    items.retain(|item| {
        if let Some(site_id) = input.site_id
            && item.site_id != site_id
        {
            return false;
        }
        if let Some(ref kinds) = allowed_kinds
            && !kinds.contains(&item.kind)
        {
            return false;
        }
        if let Some(page_id) = input.page_id
            && item.page_id != Some(page_id)
        {
            return false;
        }
        if let Some(thread_id) = input.forum_thread_id
            && item.forum_thread_id != Some(thread_id)
        {
            return false;
        }
        if let Some(after) = input.created_after
            && item.created_at < after
        {
            return false;
        }
        if let Some(before) = input.created_before
            && item.created_at > before
        {
            return false;
        }
        if let Some(ref expected_cat) = category_filter {
            let Some(ref slug) = item.page_slug else {
                return false;
            };
            if extract_slug_category(slug).to_lowercase() != *expected_cat {
                return false;
            }
        }
        if let Some(ref q) = query_filter {
            let matched = item.comments.to_lowercase().contains(q)
                || item
                    .title
                    .as_deref()
                    .is_some_and(|t| t.to_lowercase().contains(q))
                || item
                    .page_slug
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(q))
                || item
                    .file_name
                    .as_deref()
                    .is_some_and(|f| f.to_lowercase().contains(q));
            if !matched {
                return false;
            }
        }
        true
    });

    items.sort_by(|a, b| {
        let primary = match input.sort_order {
            ContributionSortOrder::NewestFirst => b.created_at.cmp(&a.created_at),
            ContributionSortOrder::OldestFirst => a.created_at.cmp(&b.created_at),
        };
        if primary != Ordering::Equal {
            primary
        } else {
            b.contribution_id.cmp(&a.contribution_id)
        }
    });

    let total_count = items.len();
    let offset = usize::try_from(input.offset.unwrap_or(0)).unwrap_or(usize::MAX);
    let limit = usize::try_from(
        input
            .limit
            .unwrap_or(DEFAULT_CONTRIBUTIONS_LIMIT)
            .clamp(1, MAX_CONTRIBUTIONS_LIMIT),
    )
    .unwrap_or(DEFAULT_CONTRIBUTIONS_LIMIT as usize);

    let page_items: Vec<UserContributionItem> =
        items.into_iter().skip(offset).take(limit).collect();
    let has_more = offset.saturating_add(page_items.len()) < total_count;

    Ok(ListUserContributionsOutput {
        items: page_items,
        total_count,
        has_more,
    })
}

#[derive(Debug)]
pub struct UserContributionsService;

impl UserContributionsService {
    pub async fn list(
        ctx: &ServiceContext<'_>,
        input: ListUserContributionsInput,
    ) -> Result<ListUserContributionsOutput> {
        if let (Some(after), Some(before)) = (input.created_after, input.created_before)
            && after > before
        {
            bail!(Error::new(
                "created_after must not be later than created_before",
                ErrorType::BadRequest,
            ));
        }

        let make_error = || {
            Error::new(
                format!("failed to list contributions for user ID {}", input.user_id),
                ErrorType::User,
            )
        };
        let txn = ctx.transaction();

        let include_all = input.kinds.is_empty();
        let include_pages =
            include_all || input.kinds.contains(&UserContributionKind::PageRevision);
        let include_files =
            include_all || input.kinds.contains(&UserContributionKind::FileRevision);
        let include_forum =
            include_all || input.kinds.contains(&UserContributionKind::ForumPost);

        let mut combined = Vec::new();

        if include_pages && input.forum_thread_id.is_none() {
            let rows = PageRevision::find()
                .filter(
                    Condition::all()
                        .add(page_revision::Column::UserId.eq(input.user_id))
                        .add_option(
                            input.site_id.map(|id| page_revision::Column::SiteId.eq(id)),
                        )
                        .add_option(
                            input.page_id.map(|id| page_revision::Column::PageId.eq(id)),
                        )
                        .add_option(
                            input
                                .created_after
                                .map(|ts| page_revision::Column::CreatedAt.gte(ts)),
                        )
                        .add_option(
                            input
                                .created_before
                                .map(|ts| page_revision::Column::CreatedAt.lte(ts)),
                        ),
                )
                .order_by_desc(page_revision::Column::CreatedAt)
                .all(txn)
                .await
                .or_raise(make_error)?;

            for rev in rows {
                combined.push(UserContributionItem {
                    kind: UserContributionKind::PageRevision,
                    contribution_id: rev.revision_id,
                    site_id: rev.site_id,
                    user_id: rev.user_id,
                    page_id: Some(rev.page_id),
                    page_slug: Some(rev.slug),
                    file_id: None,
                    file_name: None,
                    forum_thread_id: None,
                    forum_post_id: None,
                    revision_number: rev.revision_number,
                    title: Some(rev.title),
                    comments: rev.comments,
                    created_at: rev.created_at,
                });
            }
        }

        if include_files && input.forum_thread_id.is_none() && input.category.is_none() {
            let rows = FileRevision::find()
                .filter(
                    Condition::all()
                        .add(file_revision::Column::UserId.eq(input.user_id))
                        .add_option(
                            input.site_id.map(|id| file_revision::Column::SiteId.eq(id)),
                        )
                        .add_option(
                            input.page_id.map(|id| file_revision::Column::PageId.eq(id)),
                        )
                        .add_option(
                            input
                                .created_after
                                .map(|ts| file_revision::Column::CreatedAt.gte(ts)),
                        )
                        .add_option(
                            input
                                .created_before
                                .map(|ts| file_revision::Column::CreatedAt.lte(ts)),
                        ),
                )
                .order_by_desc(file_revision::Column::CreatedAt)
                .all(txn)
                .await
                .or_raise(make_error)?;

            for rev in rows {
                combined.push(UserContributionItem {
                    kind: UserContributionKind::FileRevision,
                    contribution_id: rev.revision_id,
                    site_id: rev.site_id,
                    user_id: rev.user_id,
                    page_id: Some(rev.page_id),
                    page_slug: None,
                    file_id: Some(rev.file_id),
                    file_name: Some(rev.name),
                    forum_thread_id: None,
                    forum_post_id: None,
                    revision_number: rev.revision_number,
                    title: None,
                    comments: rev.comments,
                    created_at: rev.created_at,
                });
            }
        }

        if include_forum && input.page_id.is_none() && input.category.is_none() {
            let rows =
                ForumPostRevision::find()
                    .filter(
                        Condition::all()
                            .add(forum_post_revision::Column::UserId.eq(input.user_id))
                            .add_option(
                                input
                                    .site_id
                                    .map(|id| forum_post_revision::Column::SiteId.eq(id)),
                            )
                            .add_option(input.forum_thread_id.map(|id| {
                                forum_post_revision::Column::ForumThreadId.eq(id)
                            }))
                            .add_option(
                                input.created_after.map(|ts| {
                                    forum_post_revision::Column::CreatedAt.gte(ts)
                                }),
                            )
                            .add_option(input.created_before.map(|ts| {
                                forum_post_revision::Column::CreatedAt.lte(ts)
                            })),
                    )
                    .order_by_desc(forum_post_revision::Column::CreatedAt)
                    .all(txn)
                    .await
                    .or_raise(make_error)?;

            for rev in rows {
                combined.push(UserContributionItem {
                    kind: UserContributionKind::ForumPost,
                    contribution_id: rev.forum_post_revision_id,
                    site_id: rev.site_id,
                    user_id: rev.user_id,
                    page_id: None,
                    page_slug: None,
                    file_id: None,
                    file_name: None,
                    forum_thread_id: Some(rev.forum_thread_id),
                    forum_post_id: Some(rev.forum_post_id),
                    revision_number: rev.revision_number,
                    title: Some(rev.title),
                    comments: rev.comments,
                    created_at: rev.created_at,
                });
            }
        }

        filter_and_paginate_contributions(combined, &input)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    fn sample_items() -> Vec<UserContributionItem> {
        vec![
            UserContributionItem {
                kind: UserContributionKind::PageRevision,
                contribution_id: 1,
                site_id: 10,
                user_id: 42,
                page_id: Some(100),
                page_slug: Some("scp-173".to_owned()),
                file_id: None,
                file_name: None,
                forum_thread_id: None,
                forum_post_id: None,
                revision_number: 1,
                title: Some("SCP-173".to_owned()),
                comments: "Initial draft".to_owned(),
                created_at: datetime!(2026-12-01 10:00:00 UTC),
            },
            UserContributionItem {
                kind: UserContributionKind::ForumPost,
                contribution_id: 2,
                site_id: 20,
                user_id: 42,
                page_id: None,
                page_slug: None,
                file_id: None,
                file_name: None,
                forum_thread_id: Some(500),
                forum_post_id: Some(501),
                revision_number: 0,
                title: Some("Critique reply".to_owned()),
                comments: "Great pacing".to_owned(),
                created_at: datetime!(2026-12-02 12:00:00 UTC),
            },
            UserContributionItem {
                kind: UserContributionKind::PageRevision,
                contribution_id: 3,
                site_id: 10,
                user_id: 42,
                page_id: Some(101),
                page_slug: Some("theme:black-highlighter".to_owned()),
                file_id: None,
                file_name: None,
                forum_thread_id: None,
                forum_post_id: None,
                revision_number: 2,
                title: Some("Black Highlighter".to_owned()),
                comments: "CSS fix".to_owned(),
                created_at: datetime!(2026-12-03 15:00:00 UTC),
            },
        ]
    }

    fn base_input() -> ListUserContributionsInput {
        ListUserContributionsInput {
            user_id: 42,
            site_id: None,
            kinds: Vec::new(),
            page_id: None,
            forum_thread_id: None,
            category: None,
            query: None,
            created_after: None,
            created_before: None,
            sort_order: ContributionSortOrder::NewestFirst,
            limit: None,
            offset: None,
        }
    }

    #[test]
    fn filters_by_site_kind_category_query_and_date_range() {
        let mut by_site = base_input();
        by_site.site_id = Some(20);
        let out = filter_and_paginate_contributions(sample_items(), &by_site).unwrap();
        assert_eq!(out.total_count, 1);
        assert_eq!(out.items[0].kind, UserContributionKind::ForumPost);

        let mut by_cat = base_input();
        by_cat.category = Some("theme".to_owned());
        let out = filter_and_paginate_contributions(sample_items(), &by_cat).unwrap();
        assert_eq!(out.total_count, 1);
        assert_eq!(out.items[0].contribution_id, 3);

        let mut by_query = base_input();
        by_query.query = Some("PACING".to_owned());
        let out = filter_and_paginate_contributions(sample_items(), &by_query).unwrap();
        assert_eq!(out.total_count, 1);
        assert_eq!(out.items[0].contribution_id, 2);

        let mut by_date = base_input();
        by_date.created_after = Some(datetime!(2026-12-02 00:00:00 UTC));
        by_date.created_before = Some(datetime!(2026-12-02 23:59:59 UTC));
        let out = filter_and_paginate_contributions(sample_items(), &by_date).unwrap();
        assert_eq!(out.total_count, 1);
        assert_eq!(out.items[0].contribution_id, 2);
    }

    #[test]
    fn sorts_paginates_and_rejects_inverted_date_range() {
        let mut asc = base_input();
        asc.sort_order = ContributionSortOrder::OldestFirst;
        asc.limit = Some(2);
        asc.offset = Some(0);
        let out = filter_and_paginate_contributions(sample_items(), &asc).unwrap();
        assert_eq!(out.total_count, 3);
        assert!(out.has_more);
        assert_eq!(
            out.items
                .iter()
                .map(|i| i.contribution_id)
                .collect::<Vec<_>>(),
            vec![1, 2],
        );

        let mut invalid = base_input();
        invalid.created_after = Some(datetime!(2026-12-05 00:00:00 UTC));
        invalid.created_before = Some(datetime!(2026-12-01 00:00:00 UTC));
        assert_eq!(
            filter_and_paginate_contributions(sample_items(), &invalid)
                .unwrap_err()
                .error_type,
            ErrorType::BadRequest,
        );
    }

    #[test]
    fn extract_slug_category_defaults_when_unprefixed() {
        assert_eq!(extract_slug_category("scp-173"), "_default");
        assert_eq!(extract_slug_category("theme:sigma"), "theme");
        assert_eq!(extract_slug_category(":leading"), "_default");
    }
}
