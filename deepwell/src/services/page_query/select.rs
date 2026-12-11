/*
 * services/page_query/select.rs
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

use super::PageQueryService;
use super::structs::{FoundPageFields, FoundPageRow, FoundPages, PageQuery};
use crate::error::prelude::{Error, ErrorType, Result, ResultExt};
use crate::models::page::{self, Entity as Page};
use crate::models::page_category::{self, Entity as PageCategory};
use crate::models::page_revision::{self, Entity as PageRevision};
use crate::services::{ScoreService, ServiceContext};
use sea_orm::prelude::TimeDateTimeWithTimeZone;
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Deserialize, Serialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(default)]
pub struct SelectedFields {
    pub title: bool,
    pub alt_title: bool,
    pub slug: bool,
    pub category: bool,
    pub page_category_id: bool,
    pub page_revision_id: bool,
    pub tags: bool,
    pub preview: bool,
    pub created_at: bool,
    pub created_by: bool,
    pub updated_at: bool,
    pub updated_by: bool,
    pub score: bool,
    pub revision_count: bool,
}

impl SelectedFields {
    pub fn all() -> Self {
        Self {
            title: true,
            alt_title: true,
            slug: true,
            category: true,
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
        }
    }

    pub fn to_found_page_fields(&self) -> FoundPageFields {
        FoundPageFields {
            title: self.title,
            alt_title: self.alt_title,
            slug: self.slug,
            page_category_id: self.page_category_id || self.category,
            page_revision_id: self.page_revision_id,
            tags: self.tags,
            preview: self.preview,
            created_at: self.created_at,
            created_by: self.created_by,
            updated_at: self.updated_at,
            updated_by: self.updated_by,
            score: self.score,
            revision_count: self.revision_count,
        }
    }
}

#[derive(Deserialize, Serialize, Debug, Clone, PartialEq)]
pub struct SelectedPage {
    pub page_id: i64,
    pub site_id: i64,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_category_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_revision_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(with = "time::serde::rfc3339::option")]
    pub created_at: Option<TimeDateTimeWithTimeZone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<TimeDateTimeWithTimeZone>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_by: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision_count: Option<u64>,
}

#[derive(Deserialize, Serialize, Debug, Clone, Default, PartialEq)]
pub struct SelectedPages {
    pub pages: Vec<SelectedPage>,
}

impl SelectedPages {
    #[inline]
    pub fn total(&self) -> usize {
        self.pages.len()
    }
}

impl PageQueryService {
    /// Projects `found` pages in order into `SelectedPages` containing only the
    /// fields requested in `fields`, batch-loading any missing values from the
    /// database when `find()` did not already populate them.
    pub async fn select(
        ctx: &ServiceContext<'_>,
        found: &FoundPages,
        fields: &SelectedFields,
    ) -> Result<SelectedPages> {
        if found.pages.is_empty() {
            return Ok(SelectedPages::default());
        }

        let make_error =
            || Error::new("failed to select page query fields", ErrorType::PageQuery);
        let txn = ctx.transaction();
        let page_ids: Vec<i64> = found.pages.iter().map(|row| row.page_id).collect();

        let needs_page_model = found.pages.iter().any(|row| {
            (fields.slug && row.slug.is_none())
                || ((fields.page_category_id || fields.category)
                    && row.page_category_id.is_none())
                || (fields.page_revision_id && row.page_revision_id.is_none())
                || (fields.created_at && row.created_at.is_none())
                || (fields.created_by && row.created_by.is_none())
                || (fields.updated_at && row.updated_at.is_none())
                || (fields.updated_by && row.updated_by.is_none())
                || (fields.revision_count && row.revision_count.is_none())
                || ((fields.title || fields.alt_title || fields.tags || fields.preview)
                    && row.page_revision_id.is_none())
        });

        let page_models: HashMap<i64, page::Model> = if needs_page_model {
            Page::find()
                .filter(page::Column::PageId.is_in(page_ids.clone()))
                .all(txn)
                .await
                .or_raise(make_error)?
                .into_iter()
                .map(|model| (model.page_id, model))
                .collect()
        } else {
            HashMap::new()
        };

        let mut needed_category_ids = HashSet::new();
        if fields.category {
            for row in &found.pages {
                if let Some(category_id) = row
                    .page_category_id
                    .or_else(|| page_models.get(&row.page_id).map(|m| m.page_category_id))
                {
                    needed_category_ids.insert(category_id);
                }
            }
        }
        let category_slugs: BTreeMap<i64, String> = if needed_category_ids.is_empty() {
            BTreeMap::new()
        } else {
            PageCategory::find()
                .filter(
                    page_category::Column::CategoryId
                        .is_in(needed_category_ids.into_iter().collect::<Vec<_>>()),
                )
                .select_only()
                .column(page_category::Column::CategoryId)
                .column(page_category::Column::Slug)
                .into_tuple::<(i64, String)>()
                .all(txn)
                .await
                .or_raise(make_error)?
                .into_iter()
                .collect()
        };

        let mut needed_revision_ids = HashSet::new();
        for row in &found.pages {
            let missing_rev_field = (fields.title && row.title.is_none())
                || (fields.alt_title && row.alt_title.is_none())
                || (fields.tags && row.tags.is_none())
                || (fields.preview && row.preview.is_none())
                || (fields.updated_by && row.updated_by.is_none())
                || (fields.revision_count && row.revision_count.is_none());
            if missing_rev_field
                && let Some(revision_id) = row.page_revision_id.or_else(|| {
                    page_models
                        .get(&row.page_id)
                        .and_then(|m| m.latest_revision_id)
                })
            {
                needed_revision_ids.insert(revision_id);
            }
        }
        let revision_models: HashMap<i64, page_revision::Model> =
            if needed_revision_ids.is_empty() {
                HashMap::new()
            } else {
                PageRevision::find()
                    .filter(
                        page_revision::Column::RevisionId
                            .is_in(needed_revision_ids.into_iter().collect::<Vec<_>>()),
                    )
                    .all(txn)
                    .await
                    .or_raise(make_error)?
                    .into_iter()
                    .map(|model| (model.revision_id, model))
                    .collect()
            };

        let score_missing_ids: Vec<i64> = if fields.score {
            found
                .pages
                .iter()
                .filter(|row| row.score.is_none())
                .map(|row| row.page_id)
                .collect()
        } else {
            Vec::new()
        };
        let loaded_scores: BTreeMap<i64, f32> = if score_missing_ids.is_empty() {
            BTreeMap::new()
        } else {
            ScoreService::scores_bulk(ctx, &score_missing_ids)
                .await
                .or_raise(make_error)?
                .into_iter()
                .map(|(page_id, score)| (page_id, score_value_to_f32(score)))
                .collect()
        };

        let mut selected_pages = Vec::with_capacity(found.pages.len());
        for row in &found.pages {
            let page_model = page_models.get(&row.page_id);
            let category_id = row
                .page_category_id
                .or_else(|| page_model.map(|m| m.page_category_id));
            let revision_id = row
                .page_revision_id
                .or_else(|| page_model.and_then(|m| m.latest_revision_id));
            let revision_model = revision_id.and_then(|id| revision_models.get(&id));

            selected_pages.push(SelectedPage {
                page_id: row.page_id,
                site_id: row.site_id,
                title: fields
                    .title
                    .then(|| {
                        row.title
                            .clone()
                            .or_else(|| revision_model.map(|r| r.title.clone()))
                    })
                    .flatten(),
                alt_title: fields
                    .alt_title
                    .then(|| {
                        row.alt_title
                            .clone()
                            .or_else(|| revision_model.and_then(|r| r.alt_title.clone()))
                    })
                    .flatten(),
                slug: fields
                    .slug
                    .then(|| {
                        row.slug
                            .clone()
                            .or_else(|| page_model.map(|m| m.slug.clone()))
                    })
                    .flatten(),
                category: fields
                    .category
                    .then(|| category_id.and_then(|id| category_slugs.get(&id).cloned()))
                    .flatten(),
                page_category_id: fields
                    .page_category_id
                    .then_some(category_id)
                    .flatten(),
                page_revision_id: fields
                    .page_revision_id
                    .then_some(revision_id)
                    .flatten(),
                tags: fields
                    .tags
                    .then(|| {
                        row.tags
                            .clone()
                            .or_else(|| revision_model.map(|r| r.tags.clone()))
                    })
                    .flatten(),
                preview: fields
                    .preview
                    .then(|| {
                        row.preview
                            .clone()
                            .or_else(|| revision_model.and_then(|r| r.preview.clone()))
                    })
                    .flatten(),
                created_at: fields
                    .created_at
                    .then(|| row.created_at.or_else(|| page_model.map(|m| m.created_at)))
                    .flatten(),
                created_by: fields.created_by.then_some(row.created_by).flatten(),
                updated_at: fields
                    .updated_at
                    .then(|| {
                        row.updated_at
                            .or_else(|| page_model.and_then(|m| m.updated_at))
                    })
                    .flatten(),
                updated_by: fields
                    .updated_by
                    .then(|| row.updated_by.or_else(|| revision_model.map(|r| r.user_id)))
                    .flatten(),
                score: fields
                    .score
                    .then(|| {
                        row.score
                            .or_else(|| loaded_scores.get(&row.page_id).copied())
                    })
                    .flatten(),
                revision_count: fields
                    .revision_count
                    .then(|| {
                        row.revision_count.or_else(|| {
                            revision_model.map(|r| (r.revision_number.max(0) as u64) + 1)
                        })
                    })
                    .flatten(),
            });
        }

        Ok(SelectedPages {
            pages: selected_pages,
        })
    }

    /// Convenience wrapper that runs `PageQueryService::find()` followed by
    /// `PageQueryService::select()` for callers that do not need intermediate
    /// `FoundPages`.
    pub async fn query(
        ctx: &ServiceContext<'_>,
        mut query: PageQuery<'_>,
        fields: &SelectedFields,
    ) -> Result<SelectedPages> {
        query.fields = fields.to_found_page_fields();
        let found = Self::find(ctx, query).await?;
        Self::select(ctx, &found, fields).await
    }

    /// Pure in-memory projection of `FoundPages` according to `SelectedFields`
    /// and a category slug map, preserving page order and omitting unselected
    /// fields.
    pub fn select_from_found(
        found: &FoundPages,
        fields: &SelectedFields,
        category_slugs: &BTreeMap<i64, String>,
    ) -> SelectedPages {
        SelectedPages {
            pages: found
                .pages
                .iter()
                .map(|row| project_found_row(row, fields, category_slugs))
                .collect(),
        }
    }
}

fn project_found_row(
    row: &FoundPageRow,
    fields: &SelectedFields,
    category_slugs: &BTreeMap<i64, String>,
) -> SelectedPage {
    SelectedPage {
        page_id: row.page_id,
        site_id: row.site_id,
        title: fields.title.then(|| row.title.clone()).flatten(),
        alt_title: fields.alt_title.then(|| row.alt_title.clone()).flatten(),
        slug: fields.slug.then(|| row.slug.clone()).flatten(),
        category: fields
            .category
            .then(|| {
                row.page_category_id
                    .and_then(|id| category_slugs.get(&id).cloned())
            })
            .flatten(),
        page_category_id: fields
            .page_category_id
            .then_some(row.page_category_id)
            .flatten(),
        page_revision_id: fields
            .page_revision_id
            .then_some(row.page_revision_id)
            .flatten(),
        tags: fields.tags.then(|| row.tags.clone()).flatten(),
        preview: fields.preview.then(|| row.preview.clone()).flatten(),
        created_at: fields.created_at.then_some(row.created_at).flatten(),
        created_by: fields.created_by.then_some(row.created_by).flatten(),
        updated_at: fields.updated_at.then_some(row.updated_at).flatten(),
        updated_by: fields.updated_by.then_some(row.updated_by).flatten(),
        score: fields.score.then_some(row.score).flatten(),
        revision_count: fields
            .revision_count
            .then_some(row.revision_count)
            .flatten(),
    }
}

fn score_value_to_f32(score: crate::services::score::ScoreValue) -> f32 {
    match score {
        crate::services::score::ScoreValue::Integer(value) => value as f32,
        crate::services::score::ScoreValue::Float(value) => value as f32,
    }
}
