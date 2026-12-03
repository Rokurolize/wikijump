/*
 * services/render/list_pages/feed.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::super::render_budget::{RenderCostBudget, SharedRenderCostBudget};
use super::super::runtime::RenderRuntime;
use super::super::service::RenderService;
use super::super::{
    WikidotListPagesFeedInput, WikidotListPagesFeedItem, WikidotListPagesFeedOutput,
};
use super::presentation::{
    render_list_pages_snapshot_user, render_list_pages_wikidot_feed_user,
};
use super::substitution::{
    WikidotUserDisplay, parse_list_pages_order, parse_list_pages_score_selector,
    split_list_pages_values,
};
use crate::error::prelude::{Error, ErrorType, ExnError, Result, ResultExt};
use crate::services::page_query::{
    AuthorSelector, CategoriesSelector, DateSelector, FoundPageFields,
    IncludedCategories, OrderBySelector, PageParentSelector, PageQuery,
    PageQueryScoreFilterCache, PageTypeSelector, PaginationSelector, TagCondition,
};
use crate::services::view::viewer_safe_compiled_body_with_budget;
use crate::services::{PageRevisionService, ServiceContext, SiteService, TextService};
use crate::types::Reference;
use std::borrow::Cow;
use std::collections::BTreeMap;
use time::OffsetDateTime;

const WIKIDOT_RSS_ITEM_LIMIT: u64 = 20;
const MAX_WIKIDOT_RSS_ITEM_LIMIT: u64 = 1_000;
const MAX_WIKIDOT_RSS_SELECTOR_BYTES: usize = 8 * 1024;

pub(in crate::services::render) fn charge_list_pages_feed_body_bytes(
    render_cost_budget: &SharedRenderCostBudget,
    body_html: &str,
) -> Result<()> {
    render_cost_budget
        .charge_expanded_bytes(body_html.len(), "list pages feed")
        .map_err(|error| Error::new(error.to_string(), ErrorType::Render).into())
}

impl RenderService {
    pub async fn render_wikidot_list_pages_feed(
        ctx: &ServiceContext<'_>,
        input: WikidotListPagesFeedInput,
    ) -> Result<WikidotListPagesFeedOutput> {
        let render_cost_budget = RenderCostBudget::new_default();
        let WikidotListPagesFeedInput {
            site_id,
            pagetype,
            category,
            tags,
            parent,
            created_by,
            rating,
            range,
            limit,
            rss_limit,
            offset,
            order,
        } = input;
        for selector in [
            pagetype.as_deref(),
            category.as_deref(),
            tags.as_deref(),
            parent.as_deref(),
            created_by.as_deref(),
            rating.as_deref(),
            range.as_deref(),
        ]
        .into_iter()
        .flatten()
        {
            if selector.len() > MAX_WIKIDOT_RSS_SELECTOR_BYTES {
                return Err(Error::new(
                    "Wikidot ListPages feed selector is too long",
                    ErrorType::BadRequest,
                )
                .into());
            }
        }

        // The feed honors the ListPages windowing parameters serialized into
        // its path: `rssLimit` overrides `limit`, and `offset` / `order`
        // carry the listing's windowing and ordering into the feed
        // (finding #1459).
        let item_limit = parse_feed_count(
            rss_limit.as_deref().or(limit.as_deref()),
            WIKIDOT_RSS_ITEM_LIMIT,
            "Invalid limit argument.",
        )?
        .min(MAX_WIKIDOT_RSS_ITEM_LIMIT);
        let item_offset = u32::try_from(parse_feed_count(
            offset.as_deref(),
            0,
            "Invalid offset argument.",
        )?)
        .map_err(|_| wikidot_feed_argument_error("Invalid offset argument."))?;
        let item_order = match order.as_deref().map(str::trim) {
            None | Some("") => OrderBySelector::default(),
            Some(value) => parse_list_pages_order(value)
                .ok_or_else(|| wikidot_feed_argument_error("Invalid order argument."))?,
        };

        SiteService::get(ctx, Reference::Id(site_id))
            .await
            .or_raise(|| {
                Error::new(
                    format!("failed to load site ID {site_id} for ListPages feed"),
                    ErrorType::Render,
                )
            })?;

        let page_type = match pagetype.as_deref().map(str::trim) {
            None | Some("") | Some("normal") => PageTypeSelector::Normal,
            Some("*") => PageTypeSelector::All,
            Some("hidden") => PageTypeSelector::Hidden,
            Some(_) => {
                return Err(wikidot_feed_argument_error("Invalid pagetype attribute."));
            }
        };

        let mut categories = Vec::new();
        let mut excluded_categories = Vec::new();
        let category_all = if let Some(category) = category.as_deref() {
            let values = split_list_pages_values(category);
            let mut saw_all = values.is_empty();
            for value in values {
                if value == "*" {
                    saw_all = true;
                    continue;
                }
                if let Some(value) = value.strip_prefix('-') {
                    excluded_categories.push(Cow::Owned(value.to_owned()));
                } else {
                    categories.push(Cow::Owned(
                        value.strip_prefix('+').unwrap_or(&value).to_owned(),
                    ));
                }
            }
            categories.is_empty() && saw_all
        } else {
            true
        };

        let mut any_tags = Vec::new();
        let mut all_tags = Vec::new();
        let mut no_tags = Vec::new();
        let mut untagged = false;
        let mut empty_result = match range.as_deref().map(str::trim) {
            None | Some("") => false,
            Some(".") => true,
            Some(_) => {
                return Err(wikidot_feed_argument_error("Invalid range argument."));
            }
        };
        if let Some(tags) = tags.as_deref() {
            for value in split_list_pages_values(tags) {
                match value.as_str() {
                    "-" => untagged = true,
                    "=" | "==" => empty_result = true,
                    _ if value.starts_with('+') => {
                        all_tags.push(Cow::Owned(value[1..].to_owned()));
                    }
                    _ if value.starts_with('-') => {
                        no_tags.push(Cow::Owned(value[1..].to_owned()));
                    }
                    _ => any_tags.push(Cow::Owned(value)),
                }
            }
        }

        let parent_reference;
        let parent_references;
        let page_parent = match parent.as_deref().map(str::trim) {
            None | Some("") | Some("*") => PageParentSelector::All,
            Some("-") => PageParentSelector::NoParent,
            Some("." | "=" | "-=") => {
                empty_result = true;
                PageParentSelector::All
            }
            Some(parent) => {
                parent_reference = Reference::Slug(Cow::Owned(parent.to_owned()));
                parent_references = [parent_reference];
                PageParentSelector::HasParents(parent_references.to_vec())
            }
        };

        let created_by = created_by.as_deref().map(str::trim);
        if created_by == Some("=") {
            empty_result = true;
        }
        let authors = created_by
            .filter(|author| !author.is_empty())
            .filter(|author| *author != "=")
            .map(|author| vec![Cow::Owned(author.to_owned())])
            .unwrap_or_default();
        let resolved_authors = if authors.is_empty() {
            None
        } else {
            Some(
                Self::resolve_list_pages_authors(ctx, site_id, 0, &authors, true, false)
                    .await?,
            )
        };
        let score = match rating.as_deref().map(str::trim) {
            None | Some("") => Vec::new(),
            Some(rating) if wikidot_feed_rating_is_valid(rating) => {
                vec![parse_list_pages_score_selector(rating).ok_or_else(|| {
                    wikidot_feed_argument_error("Invalid rating argument.")
                })?]
            }
            Some(_) => {
                return Err(wikidot_feed_argument_error("Invalid rating argument."));
            }
        };

        let pages = if empty_result {
            Vec::new()
        } else {
            let query = PageQuery {
                current_page_id: 0,
                current_site_id: site_id,
                queried_site_id: None,
                page_type,
                categories: CategoriesSelector {
                    included_categories: if category_all {
                        IncludedCategories::All
                    } else {
                        IncludedCategories::List(&categories)
                    },
                    excluded_categories: &excluded_categories,
                },
                tags: TagCondition {
                    any_present: &any_tags,
                    all_present: &all_tags,
                    none_present: &no_tags,
                    untagged,
                },
                page_parent,
                contains_outgoing_links: &[],
                creation_date: DateSelector::FromPresent {
                    start: OffsetDateTime::UNIX_EPOCH,
                },
                update_date: DateSelector::FromPresent {
                    start: OffsetDateTime::UNIX_EPOCH,
                },
                author: resolved_authors
                    .as_ref()
                    .map_or(AuthorSelector::All, |authors| authors.as_selector()),
                score: &score,
                votes: &[],
                // The runtime scan always starts at offset 0, so the
                // feed offset is applied to the viewable rows below.
                offset: 0,
                name: None,
                slug: None,
                slugs: &[],
                data_form_fields: &[],
                order: Some(item_order),
                candidate_limit: None,
                pagination: PaginationSelector {
                    limit: Some(item_limit),
                    per_page: item_limit.clamp(1, u8::MAX as u64) as u8,
                    reversed: false,
                },
                fields: feed_found_page_fields(),
            };
            let mut permission_cache = BTreeMap::new();
            let mut score_filter_cache = PageQueryScoreFilterCache::default();
            // Evaluate the feed for the actual caller, not anonymously, so
            // the view gate matches direct page view for members and site
            // admins as well as anonymous callers (finding #1455).
            let rows = RenderRuntime::for_viewer(ctx, ctx.request().user_id)
                .find_viewable_list_pages_rows(
                    query,
                    (item_offset as usize).saturating_add(item_limit as usize),
                    &mut permission_cache,
                    Some(&mut score_filter_cache),
                )
                .await?
                .pages
                .pages;
            rows.into_iter()
                .skip(item_offset as usize)
                .collect::<Vec<_>>()
        };

        let user_displays = Self::load_wikidot_user_displays(ctx, &pages).await?;
        let snapshot_displays =
            Self::load_list_pages_snapshot_displays(ctx, &pages).await?;
        let avatar_timestamp = OffsetDateTime::now_utc().unix_timestamp();
        let mut items = Vec::with_capacity(pages.len());
        for page in pages {
            let revision = match PageRevisionService::get_latest(
                ctx,
                site_id,
                page.page_id,
            )
            .await
            {
                Ok(revision) => revision,
                Err(error) if error.error_type == ErrorType::PageRevisionNotFound => {
                    warn!(
                        "Skipping incomplete ListPages RSS page ID {} ({:?}): no page revision exists",
                        page.page_id, page.slug,
                    );
                    continue;
                }
                Err(error) => {
                    return Err(error).or_raise(|| {
                        Error::new(
                            "failed to load a ListPages feed revision",
                            ErrorType::Render,
                        )
                    });
                }
            };
            let stored_body_html = match TextService::get(
                ctx,
                &revision.compiled_body_html_hash,
            )
            .await
            {
                Ok(body_html) => body_html,
                Err(error) if error.error_type == ErrorType::TextNotFound => {
                    warn!(
                        "Skipping incomplete ListPages RSS page ID {} ({:?}): no compiled body HTML exists",
                        page.page_id, page.slug,
                    );
                    continue;
                }
                Err(error) => {
                    return Err(error).or_raise(|| {
                        Error::new(
                            "failed to load ListPages feed page HTML",
                            ErrorType::Render,
                        )
                    });
                }
            };
            let body_html = viewer_safe_compiled_body_with_budget(
                ctx,
                site_id,
                page.page_id,
                &revision,
                None,
                ctx.request().user_id,
                stored_body_html,
                Some(render_cost_budget.clone()),
            )
            .await
            .or_raise(|| {
                Error::new(
                    "failed to prepare ListPages feed page HTML for viewer",
                    ErrorType::Render,
                )
            })?;
            charge_list_pages_feed_body_bytes(&render_cost_budget, &body_html)?;
            let snapshot = snapshot_displays.get(&page.page_id);
            let created_by_html = snapshot
                .and_then(|snapshot| {
                    snapshot.created_by_name.as_deref().map(|name| {
                        snapshot
                            .created_by_user_id
                            .map(|user_id| {
                                let display = WikidotUserDisplay {
                                    user_id,
                                    name: name.to_owned(),
                                    slug: snapshot.created_by_slug.clone(),
                                    wikidot_profile: true,
                                    avatar_data: None,
                                };
                                render_list_pages_wikidot_feed_user(
                                    user_id,
                                    Some(&display),
                                    avatar_timestamp,
                                )
                            })
                            .unwrap_or_else(|| render_list_pages_snapshot_user(name))
                    })
                })
                .or_else(|| {
                    page.created_by.and_then(|user_id| {
                        user_displays.get(&user_id).map(|user| {
                            render_list_pages_wikidot_feed_user(
                                user_id,
                                Some(user),
                                avatar_timestamp,
                            )
                        })
                    })
                })
                .unwrap_or_default();
            items.push(WikidotListPagesFeedItem {
                slug: page.slug.unwrap_or(revision.slug),
                title: page.title.unwrap_or(revision.title),
                created_at: snapshot
                    .map(|snapshot| snapshot.created_at)
                    .or(page.created_at)
                    .unwrap_or(revision.created_at),
                body_html,
                created_by_html,
            });
        }

        Ok(WikidotListPagesFeedOutput { items })
    }
}

fn feed_found_page_fields() -> FoundPageFields {
    FoundPageFields {
        title: true,
        slug: true,
        page_category_id: true,
        page_revision_id: true,
        created_at: true,
        created_by: true,
        ..FoundPageFields::default()
    }
}

fn parse_feed_count(
    value: Option<&str>,
    default: u64,
    error_message: &'static str,
) -> Result<u64> {
    match value.map(str::trim) {
        None | Some("") => Ok(default),
        Some(value) => value
            .parse::<u64>()
            .map_err(|_| wikidot_feed_argument_error(error_message)),
    }
}

fn wikidot_feed_rating_is_valid(value: &str) -> bool {
    let value = [">=", "<=", "<>", ">", "<", "="]
        .into_iter()
        .find_map(|prefix| value.strip_prefix(prefix))
        .unwrap_or(value);
    let digits = value.strip_prefix('-').unwrap_or(value);
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

fn wikidot_feed_argument_error(message: &'static str) -> ExnError {
    Error::new(message, ErrorType::BadRequest).into()
}

#[cfg(test)]
mod tests {
    use super::feed_found_page_fields;

    #[test]
    fn feed_projects_the_category_view_filtering_needs() {
        let fields = feed_found_page_fields();
        assert!(fields.page_category_id);
        assert!(fields.title);
        assert!(fields.slug);
        assert!(fields.page_revision_id);
        assert!(fields.created_at);
        assert!(fields.created_by);
    }

    #[test]
    fn list_pages_feed_charges_cumulative_expanded_byte_budget() {
        use super::super::super::render_budget::RenderCostBudget;
        use super::charge_list_pages_feed_body_bytes;

        let budget = RenderCostBudget::new_default();
        let item_body = "x".repeat(500_000);
        for _ in 0..8 {
            charge_list_pages_feed_body_bytes(&budget, &item_body)
                .expect("8 x 500kB items fit within 4 MiB feed budget");
        }
        let error = charge_list_pages_feed_body_bytes(&budget, &item_body)
            .expect_err("9th 500kB item must exceed 4 MiB feed budget");
        assert!(format!("{error:?}").contains("list pages feed"));
    }
}
