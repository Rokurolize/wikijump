/*
 * services/page_series/service.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use super::structs::{
    AppendPageToSeries, CreatePageSeries, DeletePageSeries, GetPageSeries,
    GetPageSeriesNavigation, ListPageSeries, PageSeriesDetail, PageSeriesEntryView,
    PageSeriesNavItem, PageSeriesNavigation, PageSeriesSummary, RemovePageFromSeries,
    ReorderPageSeries,
};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page};
use crate::models::page_series::{self, Entity as PageSeries, Model as PageSeriesModel};
use crate::models::page_series_entry::{self, Entity as PageSeriesEntry};
use crate::services::{PageService, ServiceContext};
use crate::types::Reference;
use crate::utils::now;
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use std::collections::{BTreeSet, HashMap};
use wikidot_normalize::normalize;

#[derive(Debug)]
pub struct PageSeriesService;

impl PageSeriesService {
    pub async fn create(
        ctx: &ServiceContext<'_>,
        mut input: CreatePageSeries,
    ) -> Result<PageSeriesSummary> {
        let make_error =
            || Error::new("failed to create page series", ErrorType::PageSeries);
        normalize(&mut input.slug);
        if input.slug.is_empty() || input.title.trim().is_empty() {
            bail!(Error::new(
                "page series slug and title cannot be empty",
                ErrorType::BadRequest,
            ));
        }
        let existing = PageSeries::find()
            .filter(page_series::Column::SiteId.eq(input.site_id))
            .filter(page_series::Column::Slug.eq(&input.slug))
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?;
        if existing.is_some() {
            bail!(Error::new(
                "a page series with this slug already exists",
                ErrorType::PageSeriesExists,
            ));
        }

        let model = page_series::ActiveModel {
            created_at: Set(now()),
            updated_at: Set(None),
            site_id: Set(input.site_id),
            slug: Set(input.slug),
            title: Set(input.title.trim().to_owned()),
            description: Set(input.description),
            created_by_user_id: Set(input.created_by_user_id),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(make_error)?;

        Ok(PageSeriesSummary::from(model))
    }

    pub async fn get(
        ctx: &ServiceContext<'_>,
        GetPageSeries { site_id, mut slug }: GetPageSeries,
    ) -> Result<PageSeriesDetail> {
        let make_error =
            || Error::new("failed to load page series", ErrorType::PageSeries);
        normalize(&mut slug);
        let series = PageSeries::find()
            .filter(page_series::Column::SiteId.eq(site_id))
            .filter(page_series::Column::Slug.eq(&slug))
            .one(ctx.transaction())
            .await
            .or_raise(make_error)?
            .ok_or_else(|| {
                Error::new("page series not found", ErrorType::PageSeriesNotFound)
            })?;
        let entries = Self::load_entry_views(ctx, series.page_series_id).await?;
        Ok(PageSeriesDetail {
            summary: PageSeriesSummary::from(series),
            entries,
        })
    }

    pub async fn list(
        ctx: &ServiceContext<'_>,
        ListPageSeries { site_id }: ListPageSeries,
    ) -> Result<Vec<PageSeriesSummary>> {
        let make_error =
            || Error::new("failed to list page series", ErrorType::PageSeries);
        let rows = PageSeries::find()
            .filter(page_series::Column::SiteId.eq(site_id))
            .order_by_asc(page_series::Column::Slug)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        Ok(rows.into_iter().map(PageSeriesSummary::from).collect())
    }

    pub async fn append_page(
        ctx: &ServiceContext<'_>,
        AppendPageToSeries {
            site_id,
            page_series_id,
            page_id,
            label,
            user_id,
        }: AppendPageToSeries,
    ) -> Result<PageSeriesDetail> {
        let make_error =
            || Error::new("failed to append page to series", ErrorType::PageSeries);
        let series = Self::find_in_site(ctx, site_id, page_series_id).await?;
        let _page = PageService::get(ctx, site_id, Reference::Id(page_id))
            .await
            .or_raise(make_error)?;

        let existing_entries = PageSeriesEntry::find()
            .filter(page_series_entry::Column::PageSeriesId.eq(page_series_id))
            .order_by_asc(page_series_entry::Column::Position)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        if existing_entries
            .iter()
            .any(|entry| entry.page_id == page_id)
        {
            bail!(Error::new(
                "page is already a member of this series",
                ErrorType::BadRequest,
            ));
        }
        let next_pos = next_series_position(
            &existing_entries
                .iter()
                .map(|e| e.position)
                .collect::<Vec<_>>(),
        );

        page_series_entry::ActiveModel {
            created_at: Set(now()),
            page_series_id: Set(page_series_id),
            page_id: Set(page_id),
            position: Set(next_pos),
            label: Set(label),
            added_by_user_id: Set(user_id),
            ..Default::default()
        }
        .insert(ctx.transaction())
        .await
        .or_raise(make_error)?;

        page_series::ActiveModel {
            page_series_id: Set(page_series_id),
            updated_at: Set(Some(now())),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(make_error)?;

        let entries = Self::load_entry_views(ctx, page_series_id).await?;
        Ok(PageSeriesDetail {
            summary: PageSeriesSummary::from(series),
            entries,
        })
    }

    pub async fn reorder(
        ctx: &ServiceContext<'_>,
        ReorderPageSeries {
            site_id,
            page_series_id,
            ordered_page_ids,
        }: ReorderPageSeries,
    ) -> Result<PageSeriesDetail> {
        let make_error =
            || Error::new("failed to reorder page series", ErrorType::PageSeries);
        let series = Self::find_in_site(ctx, site_id, page_series_id).await?;
        let existing_entries = PageSeriesEntry::find()
            .filter(page_series_entry::Column::PageSeriesId.eq(page_series_id))
            .order_by_asc(page_series_entry::Column::Position)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let existing_ids: Vec<i64> = existing_entries.iter().map(|e| e.page_id).collect();
        validate_series_reorder(&existing_ids, &ordered_page_ids)?;

        let entry_by_page: HashMap<i64, i64> = existing_entries
            .iter()
            .map(|e| (e.page_id, e.page_series_entry_id))
            .collect();

        // Temporarily negate positions to avoid unique (page_series_id, position) collisions.
        for entry in &existing_entries {
            page_series_entry::ActiveModel {
                page_series_entry_id: Set(entry.page_series_entry_id),
                position: Set(-entry.position),
                ..Default::default()
            }
            .update(ctx.transaction())
            .await
            .or_raise(make_error)?;
        }
        for (idx, page_id) in ordered_page_ids.iter().enumerate() {
            let entry_id = entry_by_page[page_id];
            page_series_entry::ActiveModel {
                page_series_entry_id: Set(entry_id),
                position: Set((idx + 1) as i32),
                ..Default::default()
            }
            .update(ctx.transaction())
            .await
            .or_raise(make_error)?;
        }
        page_series::ActiveModel {
            page_series_id: Set(page_series_id),
            updated_at: Set(Some(now())),
            ..Default::default()
        }
        .update(ctx.transaction())
        .await
        .or_raise(make_error)?;

        let entries = Self::load_entry_views(ctx, page_series_id).await?;
        Ok(PageSeriesDetail {
            summary: PageSeriesSummary::from(series),
            entries,
        })
    }

    pub async fn remove_page(
        ctx: &ServiceContext<'_>,
        RemovePageFromSeries {
            site_id,
            page_series_id,
            page_id,
        }: RemovePageFromSeries,
    ) -> Result<PageSeriesDetail> {
        let make_error =
            || Error::new("failed to remove page from series", ErrorType::PageSeries);
        let series = Self::find_in_site(ctx, site_id, page_series_id).await?;
        PageSeriesEntry::delete_many()
            .filter(page_series_entry::Column::PageSeriesId.eq(page_series_id))
            .filter(page_series_entry::Column::PageId.eq(page_id))
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let remaining = PageSeriesEntry::find()
            .filter(page_series_entry::Column::PageSeriesId.eq(page_series_id))
            .order_by_asc(page_series_entry::Column::Position)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        for (idx, entry) in remaining.into_iter().enumerate() {
            let target_pos = (idx + 1) as i32;
            if entry.position != target_pos {
                page_series_entry::ActiveModel {
                    page_series_entry_id: Set(entry.page_series_entry_id),
                    position: Set(target_pos),
                    ..Default::default()
                }
                .update(ctx.transaction())
                .await
                .or_raise(make_error)?;
            }
        }

        let entries = Self::load_entry_views(ctx, page_series_id).await?;
        Ok(PageSeriesDetail {
            summary: PageSeriesSummary::from(series),
            entries,
        })
    }

    pub async fn delete(
        ctx: &ServiceContext<'_>,
        DeletePageSeries {
            site_id,
            page_series_id,
        }: DeletePageSeries,
    ) -> Result<bool> {
        let make_error =
            || Error::new("failed to delete page series", ErrorType::PageSeries);
        let _series = Self::find_in_site(ctx, site_id, page_series_id).await?;
        let res = PageSeries::delete_by_id(page_series_id)
            .exec(ctx.transaction())
            .await
            .or_raise(make_error)?;
        Ok(res.rows_affected > 0)
    }

    pub async fn get_navigation(
        ctx: &ServiceContext<'_>,
        GetPageSeriesNavigation { site_id, page_id }: GetPageSeriesNavigation,
    ) -> Result<Vec<PageSeriesNavigation>> {
        let make_error = || {
            Error::new(
                "failed to load page series navigation",
                ErrorType::PageSeries,
            )
        };
        let memberships = PageSeriesEntry::find()
            .filter(page_series_entry::Column::PageId.eq(page_id))
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        if memberships.is_empty() {
            return Ok(Vec::new());
        }
        let series_ids: Vec<i64> = memberships.iter().map(|m| m.page_series_id).collect();
        let series_list = PageSeries::find()
            .filter(page_series::Column::SiteId.eq(site_id))
            .filter(page_series::Column::PageSeriesId.is_in(series_ids))
            .order_by_asc(page_series::Column::Slug)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;

        let mut navs = Vec::with_capacity(series_list.len());
        for series in series_list {
            let entries = Self::load_entry_views(ctx, series.page_series_id).await?;
            if let Some(nav) = build_series_navigation(
                series.page_series_id,
                series.slug,
                series.title,
                &entries,
                page_id,
            ) {
                navs.push(nav);
            }
        }
        Ok(navs)
    }

    async fn find_in_site(
        ctx: &ServiceContext<'_>,
        site_id: i64,
        page_series_id: i64,
    ) -> Result<PageSeriesModel> {
        PageSeries::find()
            .filter(page_series::Column::SiteId.eq(site_id))
            .filter(page_series::Column::PageSeriesId.eq(page_series_id))
            .one(ctx.transaction())
            .await
            .or_raise(|| {
                Error::new("failed to query page series", ErrorType::PageSeries)
            })?
            .ok_or_else(|| {
                Error::new("page series not found", ErrorType::PageSeriesNotFound).into()
            })
    }

    async fn load_entry_views(
        ctx: &ServiceContext<'_>,
        page_series_id: i64,
    ) -> Result<Vec<PageSeriesEntryView>> {
        let make_error =
            || Error::new("failed to load page series entries", ErrorType::PageSeries);
        let entries = PageSeriesEntry::find()
            .filter(page_series_entry::Column::PageSeriesId.eq(page_series_id))
            .order_by_asc(page_series_entry::Column::Position)
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?;
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let page_ids: Vec<i64> = entries.iter().map(|e| e.page_id).collect();
        let pages: HashMap<i64, String> = Page::find()
            .filter(page::Column::PageId.is_in(page_ids))
            .all(ctx.transaction())
            .await
            .or_raise(make_error)?
            .into_iter()
            .map(|p| (p.page_id, p.slug))
            .collect();

        Ok(entries
            .into_iter()
            .filter_map(|entry| {
                let slug = pages.get(&entry.page_id)?.clone();
                Some(PageSeriesEntryView {
                    page_series_entry_id: entry.page_series_entry_id,
                    page_id: entry.page_id,
                    slug,
                    position: entry.position,
                    label: entry.label,
                })
            })
            .collect())
    }
}

pub(crate) fn next_series_position(existing_positions: &[i32]) -> i32 {
    existing_positions.iter().copied().max().unwrap_or(0) + 1
}

pub(crate) fn validate_series_reorder(
    existing_page_ids: &[i64],
    ordered_page_ids: &[i64],
) -> Result<()> {
    if existing_page_ids.len() != ordered_page_ids.len() {
        bail!(Error::new(
            "reordered page list must contain every page currently in the series",
            ErrorType::BadRequest,
        ));
    }
    let existing_set: BTreeSet<i64> = existing_page_ids.iter().copied().collect();
    let ordered_set: BTreeSet<i64> = ordered_page_ids.iter().copied().collect();
    if existing_set != ordered_set {
        bail!(Error::new(
            "reordered page list must match the exact set of pages in the series",
            ErrorType::BadRequest,
        ));
    }
    Ok(())
}

pub(crate) fn build_series_navigation(
    page_series_id: i64,
    series_slug: String,
    series_title: String,
    entries: &[PageSeriesEntryView],
    current_page_id: i64,
) -> Option<PageSeriesNavigation> {
    let idx = entries.iter().position(|e| e.page_id == current_page_id)?;
    let to_nav = |e: &PageSeriesEntryView| PageSeriesNavItem {
        page_id: e.page_id,
        slug: e.slug.clone(),
        position: e.position,
        label: e.label.clone(),
    };
    Some(PageSeriesNavigation {
        page_series_id,
        series_slug,
        series_title,
        position: entries[idx].position,
        total: entries.len(),
        previous: idx.checked_sub(1).and_then(|i| entries.get(i)).map(to_nav),
        next: entries.get(idx + 1).map(to_nav),
    })
}

#[cfg(test)]
mod series_tests;

#[cfg(test)]
mod tests {
    use super::{
        PageSeriesEntryView, build_series_navigation, next_series_position,
        validate_series_reorder,
    };

    #[test]
    fn next_series_position_appends_monotonically() {
        assert_eq!(next_series_position(&[]), 1);
        assert_eq!(next_series_position(&[1, 2, 3]), 4);
        assert_eq!(next_series_position(&[1, 5]), 6);
    }

    #[test]
    fn validate_series_reorder_checks_exact_permutation() {
        assert!(validate_series_reorder(&[10, 20, 30], &[30, 10, 20]).is_ok());
        assert!(validate_series_reorder(&[10, 20], &[10, 10]).is_err());
        assert!(validate_series_reorder(&[10, 20], &[10]).is_err());
        assert!(validate_series_reorder(&[10, 20], &[10, 99]).is_err());
    }

    #[test]
    fn build_series_navigation_resolves_previous_and_next_items() {
        let entries = vec![
            PageSeriesEntryView {
                page_series_entry_id: 1,
                page_id: 101,
                slug: str!("part-1"),
                position: 1,
                label: Some(str!("Prologue")),
            },
            PageSeriesEntryView {
                page_series_entry_id: 2,
                page_id: 102,
                slug: str!("part-2"),
                position: 2,
                label: None,
            },
            PageSeriesEntryView {
                page_series_entry_id: 3,
                page_id: 103,
                slug: str!("part-3"),
                position: 3,
                label: Some(str!("Finale")),
            },
        ];

        let mid = build_series_navigation(
            7,
            str!("canon-arc"),
            str!("Canon Arc"),
            &entries,
            102,
        )
        .expect("middle page should have navigation");
        assert_eq!(mid.position, 2);
        assert_eq!(mid.total, 3);
        assert_eq!(
            mid.previous.as_ref().map(|p| p.slug.as_str()),
            Some("part-1")
        );
        assert_eq!(mid.next.as_ref().map(|n| n.slug.as_str()), Some("part-3"));

        let first = build_series_navigation(
            7,
            str!("canon-arc"),
            str!("Canon Arc"),
            &entries,
            101,
        )
        .expect("first page should have navigation");
        assert!(first.previous.is_none());
        assert_eq!(first.next.as_ref().map(|n| n.page_id), Some(102));
    }
}
