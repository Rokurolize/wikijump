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
use crate::models::page_revision::Model as PageRevisionModel;
use crate::services::page_query::{
    AuthorSelector, CategoriesSelector, DateSelector, FoundPageFields, FoundPageRow,
    IncludedCategories, OrderBySelector, PageParentSelector, PageQuery,
    PageQueryScoreFilterCache, PageTypeSelector, PaginationSelector, TagCondition,
};
use crate::services::view::viewer_safe_compiled_body_with_budget;
use crate::services::{PageRevisionService, ServiceContext, SiteService, TextService};
use crate::types::Reference;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, VecDeque};
use time::OffsetDateTime;

const WIKIDOT_RSS_ITEM_LIMIT: u64 = 20;
const MAX_WIKIDOT_RSS_ITEM_LIMIT: u64 = 1_000;
const MAX_WIKIDOT_RSS_SELECTOR_BYTES: usize = 8 * 1024;
const FEED_TEXT_BATCH_SIZE: usize = 20;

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
        let mut sources = FeedSources::load(ctx, site_id, pages).await?;
        while let Some(source) = sources.next(ctx).await? {
            let FeedSource {
                page,
                revision,
                wikitext,
                body_html: stored_body_html,
            } = source;
            let body_html = viewer_safe_compiled_body_with_budget(
                ctx,
                site_id,
                page.page_id,
                &revision,
                wikitext.as_deref(),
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

struct FeedSource {
    page: FoundPageRow,
    revision: PageRevisionModel,
    wikitext: Option<String>,
    body_html: String,
}

/// Loads texts [`FEED_TEXT_BATCH_SIZE`] pages at a time, so a feed that runs out
/// of its byte budget has not read the rest of its bodies into memory.
struct FeedSources {
    entries: VecDeque<(FoundPageRow, PageRevisionModel)>,
    texts: HashMap<Vec<u8>, String>,
    batch_remaining: usize,
}

impl FeedSources {
    async fn load(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        pages: Vec<FoundPageRow>,
    ) -> Result<Self> {
        let page_ids = pages.iter().map(|page| page.page_id);
        let mut revisions = PageRevisionService::get_latest_batch(ctx, page_ids).await?;
        let mut entries = VecDeque::with_capacity(pages.len());
        for page in pages {
            match revisions.remove(&(site_id, page.page_id)) {
                Some(revision) => entries.push_back((page, revision)),
                None => warn_incomplete_feed_page(&page, "page revision"),
            }
        }
        Ok(FeedSources {
            entries,
            texts: HashMap::new(),
            batch_remaining: 0,
        })
    }

    async fn next(&mut self, ctx: &ServiceContext<'_>) -> Result<Option<FeedSource>> {
        loop {
            if self.batch_remaining == 0 && !self.entries.is_empty() {
                let batch = self.entries.iter().take(FEED_TEXT_BATCH_SIZE);
                self.batch_remaining = batch.len();
                let hashes = batch.flat_map(|(_, revision)| {
                    [&revision.compiled_body_html_hash, &revision.wikitext_hash]
                });
                self.texts =
                    TextService::get_stored(ctx, hashes.map(Vec::as_slice)).await?;
            }
            let Some((page, revision)) = self.entries.pop_front() else {
                return Ok(None);
            };
            self.batch_remaining -= 1;
            match self.texts.get(&revision.compiled_body_html_hash).cloned() {
                Some(body_html) => {
                    return Ok(Some(FeedSource {
                        wikitext: self.texts.get(&revision.wikitext_hash).cloned(),
                        page,
                        revision,
                        body_html,
                    }));
                }
                None => warn_incomplete_feed_page(&page, "compiled body HTML"),
            }
        }
    }
}

fn warn_incomplete_feed_page(page: &FoundPageRow, missing: &str) {
    let message = format!(
        "Skipping incomplete ListPages RSS page ID {} ({:?}): no {missing} exists",
        page.page_id, page.slug,
    );
    warn!("{message}");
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
    use super::super::super::WikidotListPagesFeedInput;
    use super::super::super::forum_test_support::{read_anonymously, text_rows};
    use super::super::super::service::RenderService;
    use super::super::super::wikidot_site;
    use super::{FeedSources, feed_found_page_fields};
    use crate::hash::k12_hash;
    use crate::models::page_revision;
    use crate::services::ServiceContext;
    use crate::services::page_query::FoundPageRow;
    use crate::services::view::{sample_page, sample_revision};
    use crate::types::{Action, Resource};
    use sea_orm::{IntoMockRow, MockRow};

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

    fn found_row(page_id: i64) -> FoundPageRow {
        FoundPageRow {
            page_id,
            site_id: 1,
            title: None,
            alt_title: None,
            slug: Some(format!("page-{page_id}")),
            page_category_id: Some(5),
            page_revision_id: None,
            tags: None,
            preview: None,
            override_title: None,
            override_description: None,
            created_at: None,
            created_by: None,
            updated_at: None,
            updated_by: None,
            score: None,
            revision_count: None,
        }
    }

    fn feed_input(range: Option<&str>) -> WikidotListPagesFeedInput {
        WikidotListPagesFeedInput {
            site_id: 1,
            pagetype: None,
            category: None,
            tags: None,
            parent: None,
            created_by: None,
            rating: None,
            range: range.map(str::to_owned),
            limit: None,
            rss_limit: None,
            offset: None,
            order: None,
        }
    }

    fn latest_revision(page_id: i64) -> MockRow {
        page_revision::Model {
            page_id,
            compiled_body_html_hash: k12_hash(format!("body {page_id}").as_bytes())
                .to_vec(),
            ..sample_revision()
        }
        .into_mock_row()
    }

    #[tokio::test]
    async fn feed_sources_load_texts_in_batches_and_skip_incomplete_pages() {
        let bodies = |ids: &[i64]| {
            let mut texts = vec!["source".to_owned()];
            texts.extend(ids.iter().map(|id| format!("body {id}")));
            text_rows(&texts.iter().map(String::as_str).collect::<Vec<_>>())
        };
        let first = (1..=21)
            .filter(|id| ![2, 3].contains(id))
            .collect::<Vec<_>>();
        let revisions = (1..=22)
            .filter(|id| *id != 2)
            .map(latest_revision)
            .collect();
        let (served, queries) = read_anonymously(
            [revisions, bodies(&first), bodies(&[22])],
            async |ctx: &ServiceContext<'_>| {
                let pages = (1..=22).map(found_row).collect();
                let mut sources = FeedSources::load(ctx, 1, pages).await.unwrap();
                let mut served = Vec::new();
                while let Some(source) = sources.next(ctx).await.unwrap() {
                    assert_eq!(source.revision.page_id, source.page.page_id);
                    assert_eq!(source.wikitext.as_deref(), Some("source"));
                    served.push((source.page.page_id, source.body_html));
                }
                served
            },
        )
        .await;

        let expected = first
            .into_iter()
            .chain([22])
            .map(|id| (id, format!("body {id}")))
            .collect::<Vec<_>>();
        assert_eq!(served, expected);
        assert_eq!(queries.len(), 3, "{queries:?}");
    }

    #[tokio::test]
    async fn feed_reads_page_texts_with_one_query() {
        let page = || vec![sample_page().into_mock_row()];
        let results = [
            page(),
            Vec::new(),
            Vec::new(),
            vec![wikidot_site("sample-site", None).into_mock_row()],
            Vec::new(),
            vec![latest_revision(10)],
            text_rows(&["body 10", "source"]),
            page(),
        ];
        let (_, queries) = read_anonymously(results, async |ctx: &ServiceContext<'_>| {
            ctx.cache_category_scoped_permission(
                1,
                Resource::Page,
                5,
                Action::View,
                false,
            );
            let _ = RenderService::render_wikidot_list_pages_feed(ctx, feed_input(None))
                .await;
        })
        .await;

        let texts = queries
            .iter()
            .filter(|sql| sql.contains(r#"FROM "text""#))
            .collect::<Vec<_>>();
        assert_eq!(texts, [&queries[6]], "{queries:#?}");
        assert!(queries[7].contains(r#"FROM "page""#), "{queries:#?}");
    }

    #[tokio::test]
    async fn empty_feed_sends_no_query() {
        let (feed, queries) = read_anonymously([], async |ctx: &ServiceContext<'_>| {
            RenderService::render_wikidot_list_pages_feed(ctx, feed_input(Some(".")))
                .await
        })
        .await;
        assert!(feed.unwrap().items.is_empty());
        assert!(queries.is_empty(), "{queries:?}");
    }
}
