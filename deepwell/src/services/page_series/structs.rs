/*
 * services/page_series/structs.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use crate::models::page_series::Model as PageSeriesModel;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Deserialize, Debug, Clone)]
pub struct CreatePageSeries {
    pub site_id: i64,
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub created_by_user_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageSeries {
    pub site_id: i64,
    pub slug: String,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ListPageSeries {
    pub site_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct AppendPageToSeries {
    pub site_id: i64,
    pub page_series_id: i64,
    pub page_id: i64,
    #[serde(default)]
    pub label: Option<String>,
    pub user_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct ReorderPageSeries {
    pub site_id: i64,
    pub page_series_id: i64,
    pub ordered_page_ids: Vec<i64>,
}

#[derive(Deserialize, Debug, Clone)]
pub struct RemovePageFromSeries {
    pub site_id: i64,
    pub page_series_id: i64,
    pub page_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct DeletePageSeries {
    pub site_id: i64,
    pub page_series_id: i64,
}

#[derive(Deserialize, Debug, Clone)]
pub struct GetPageSeriesNavigation {
    pub site_id: i64,
    pub page_id: i64,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageSeriesSummary {
    pub page_series_id: i64,
    pub site_id: i64,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub created_by_user_id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
}

impl From<PageSeriesModel> for PageSeriesSummary {
    fn from(model: PageSeriesModel) -> Self {
        Self {
            page_series_id: model.page_series_id,
            site_id: model.site_id,
            slug: model.slug,
            title: model.title,
            description: model.description,
            created_by_user_id: model.created_by_user_id,
            created_at: model.created_at,
            updated_at: model.updated_at,
        }
    }
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageSeriesEntryView {
    pub page_series_entry_id: i64,
    pub page_id: i64,
    pub slug: String,
    pub position: i32,
    pub label: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageSeriesDetail {
    #[serde(flatten)]
    pub summary: PageSeriesSummary,
    pub entries: Vec<PageSeriesEntryView>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageSeriesNavItem {
    pub page_id: i64,
    pub slug: String,
    pub position: i32,
    pub label: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageSeriesNavigation {
    pub page_series_id: i64,
    pub series_slug: String,
    pub series_title: String,
    pub position: i32,
    pub total: usize,
    pub previous: Option<PageSeriesNavItem>,
    pub next: Option<PageSeriesNavItem>,
}
