/*
 * services/render/page_template_variables.rs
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

use super::RenderService;
use super::list_pages::{load_list_pages_child_counts, load_list_pages_parent_displays};
use super::page_context::PageContextSnapshot;
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::services::blueprint::BlueprintPageService;
use crate::services::page_query::FoundPageFields;
use crate::services::render::service::format_list_pages_rating;
use crate::services::{ServiceContext, SiteService};
use crate::types::Reference;
use ftml::data::PageInfo;

fn first_paragraph(source: &str) -> String {
    let paragraph = source
        .split("\n\n")
        .map(str::trim)
        .find(|paragraph| !paragraph.is_empty())
        .unwrap_or(source);
    paragraph.to_owned()
}

fn summary_and_first_paragraph(wikitext: &str) -> (String, String) {
    let sections = BlueprintPageService::template_content_sections(wikitext);
    let has_separators = sections.len() > 1
        || wikitext.split_inclusive('\n').any(|line| {
            let line = line.strip_suffix('\n').unwrap_or(line);
            let line = line.strip_suffix('\r').unwrap_or(line);
            line.len() >= 4 && line.bytes().all(|byte| byte == b'=')
        });
    let first_section = sections.first().copied().unwrap_or(wikitext);
    let paragraph = first_paragraph(first_section);
    if has_separators {
        (first_section.trim().to_owned(), paragraph)
    } else {
        (paragraph.clone(), paragraph)
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn load_page_template_snapshot(
    ctx: &ServiceContext<'_>,
    site_id: i64,
    page_id: i64,
    page_info: &PageInfo<'_>,
    wikitext: &str,
    viewer_user_id: Option<i64>,
    revision_author: Option<i64>,
    new_revision: bool,
) -> Result<PageContextSnapshot> {
    let make_error = || {
        Error::new(
            format!(
                "failed to load page template variables for page ID {} on site ID {}",
                page_id, site_id,
            ),
            ErrorType::Render,
        )
    };
    let mut snapshot = PageContextSnapshot::from_page_info(page_info);
    let mut row = RenderService::current_page_list_pages_row(
        ctx,
        site_id,
        page_id,
        page_info,
        &FoundPageFields {
            title: true,
            alt_title: true,
            slug: true,
            page_category_id: true,
            page_revision_id: true,
            tags: true,
            preview: true,
            created_at: true,
            created_by: true,
            updated_at: true,
            updated_by: true,
            score: true,
            revision_count: true,
        },
    )
    .await
    .or_raise(make_error)?
    .pages
    .into_iter()
    .next()
    .ok_or_else(make_error)?;
    row.tags = Some(page_info.tags.iter().map(|tag| tag.to_string()).collect());
    if let Some(author) = revision_author {
        if row.created_by.is_none() {
            row.created_by = Some(author);
        }
        row.updated_by = Some(author);
        if new_revision {
            let now = crate::utils::now();
            row.created_at = Some(row.created_at.unwrap_or(now));
            row.updated_at = Some(now);
            row.revision_count = Some(row.revision_count.unwrap_or(0).saturating_add(1));
        }
    }

    let user_displays =
        RenderService::load_wikidot_user_displays(ctx, std::slice::from_ref(&row))
            .await
            .or_raise(make_error)?;
    let snapshot_displays =
        RenderService::load_list_pages_snapshot_displays(ctx, std::slice::from_ref(&row))
            .await
            .or_raise(make_error)?;
    let runtime_displays =
        RenderService::load_list_pages_runtime_displays(ctx, std::slice::from_ref(&row))
            .await
            .or_raise(make_error)?;
    let parent_displays =
        load_list_pages_parent_displays(ctx, viewer_user_id, std::slice::from_ref(&row))
            .await
            .or_raise(make_error)?;
    let child_counts =
        load_list_pages_child_counts(ctx, viewer_user_id, std::slice::from_ref(&row))
            .await
            .or_raise(make_error)?;

    let snapshot_display = snapshot_displays.get(&page_id);
    let runtime_display = runtime_displays.get(&page_id);
    let parent_display = parent_displays.get(&page_id);

    if let Some(tags) = row.tags.as_ref() {
        snapshot.tags = tags.clone();
    }
    snapshot.size = Some(wikitext.chars().count());

    snapshot.created_at = snapshot_display
        .map(|display| display.created_at)
        .or(row.created_at);
    snapshot.updated_at = snapshot_display
        .map(|display| display.updated_at)
        .or(row.updated_at);

    if let Some(display) = snapshot_display
        && display.created_by_name.is_some()
    {
        snapshot.created_by = display.created_by_name.clone();
        snapshot.created_by_unix = display.created_by_slug.clone();
        snapshot.created_by_id = display.created_by_user_id;
        snapshot.created_by_wikidot_profile = true;
    } else if let Some(user_id) = row.created_by {
        let display = user_displays.get(&user_id);
        snapshot.created_by = display.map(|display| display.name.clone());
        snapshot.created_by_unix = display.and_then(|display| display.slug.clone());
        snapshot.created_by_id = Some(user_id);
        snapshot.created_by_wikidot_profile =
            display.is_some_and(|display| display.wikidot_profile);
    }

    if let Some(display) = snapshot_display
        && display.updated_by_name.is_some()
    {
        snapshot.updated_by = display.updated_by_name.clone();
        snapshot.updated_by_unix = display.updated_by_slug.clone();
        snapshot.updated_by_id = display.updated_by_user_id;
        snapshot.updated_by_wikidot_profile = true;
    } else if let Some(user_id) = row.updated_by {
        let display = user_displays.get(&user_id);
        snapshot.updated_by = display.map(|display| display.name.clone());
        snapshot.updated_by_unix = display.and_then(|display| display.slug.clone());
        snapshot.updated_by_id = Some(user_id);
        snapshot.updated_by_wikidot_profile =
            display.is_some_and(|display| display.wikidot_profile);
    }

    if let Some(display) = parent_display {
        snapshot.parent_fullname = Some(display.fullname.clone());
        snapshot.parent_title = Some(display.title.clone());
    } else if let Some(display) = snapshot_display {
        snapshot.parent_fullname = display.parent_fullname.clone();
    }

    if let Some(runtime) = runtime_display {
        snapshot.comments = Some(runtime.comments);
        snapshot.commented_at = runtime.commented_at;
        if runtime.commented_by_name.is_some()
            || runtime.commented_by_slug.is_some()
            || runtime.commented_by_user_id.is_some()
        {
            snapshot.commented_by = runtime
                .commented_by_name
                .clone()
                .or_else(|| runtime.commented_by_slug.clone());
            snapshot.commented_by_unix = runtime.commented_by_slug.clone();
            snapshot.commented_by_id = runtime.commented_by_user_id;
            snapshot.commented_by_wikidot_profile = runtime.commented_by_wikidot_profile;
        }
        snapshot.rating_votes = Some(runtime.rating_votes);
        snapshot.rating_type = Some(runtime.rating_type.clone());
        if runtime.rating_type == "stars" {
            let score = row.score.unwrap_or(0.0);
            snapshot.rating_percent = Some(format_list_pages_rating(Some(score * 20.0)));
        }
    } else if let Some(display) = snapshot_display {
        snapshot.comments = Some(i64::from(display.comments));
        snapshot.commented_at = display.commented_at;
        snapshot.commented_by = display.commented_by_name.clone();
        snapshot.rating_votes = display.rating_votes;
    }

    snapshot.children = Some(
        child_counts
            .and_then(|counts| counts.get(&page_id).copied())
            .unwrap_or(0),
    );
    snapshot.revisions = Some(row.revision_count.unwrap_or(0) as i64);

    let (summary, first_paragraph) = summary_and_first_paragraph(wikitext);
    snapshot.summary = Some(summary);
    snapshot.first_paragraph = Some(first_paragraph);

    let site = SiteService::get(ctx, Reference::Id(site_id))
        .await
        .or_raise(make_error)?;
    snapshot.site_title = Some(site.name);
    snapshot.site_domain = Some(
        site.preferred_domain
            .filter(|domain| !domain.trim().is_empty())
            .unwrap_or_else(|| format!("{}.wikidot.com", site.slug)),
    );
    snapshot.site = site.slug;

    Ok(snapshot)
}
