/*
 * endpoints/page_query.rs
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

use super::prelude::*;
use crate::services::page_query::{
    AuthorSelector, CategoriesSelector, DateSelector, FoundPageFields, FoundPages,
    IncludedCategories, OrderBySelector, OrderProperty, PageParentSelector, PageQuery,
    PageQueryResultMetadata, PageQueryService, PageTypeSelector, PaginationSelector,
    TagCondition,
};
use std::borrow::Cow;
use time::OffsetDateTime;

const PAGE_QUERY_DTO_VERSION: u8 = 1;

fn default_version() -> u8 {
    PAGE_QUERY_DTO_VERSION
}

fn default_per_page() -> u8 {
    PaginationSelector::default().per_page
}

/// Versioned endpoint DTO (v1). Only the pinned selector subset is exposed;
/// internal PageQuery selectors remain free to change behind this boundary.
#[derive(Deserialize, Debug, Clone)]
pub struct PageQueryRequestV1 {
    #[serde(default = "default_version")]
    pub version: u8,
    pub site_id: i64,
    #[serde(default)]
    pub category: CategorySelectorInput,
    #[serde(default)]
    pub tags: TagSelectorInput,
    #[serde(default)]
    pub order: Option<OrderSelectorInput>,
    #[serde(default)]
    pub pagination: PaginationInput,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct CategorySelectorInput {
    pub included: IncludedCategoriesInput,
    pub excluded: Vec<String>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(untagged)]
pub enum IncludedCategoriesInput {
    All(AllMarker),
    List(Vec<String>),
}

#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "snake_case")]
pub enum AllMarker {
    All,
}

impl Default for IncludedCategoriesInput {
    fn default() -> Self {
        Self::All(AllMarker::All)
    }
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct TagSelectorInput {
    pub any_present: Vec<String>,
    pub all_present: Vec<String>,
    pub none_present: Vec<String>,
    pub untagged: bool,
}

#[derive(Deserialize, Debug, Clone)]
pub struct OrderSelectorInput {
    pub property: OrderPropertyInput,
    #[serde(default)]
    pub ascending: bool,
}

#[derive(Deserialize, Debug, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum OrderPropertyInput {
    PageSlug,
    FullSlug,
    Title,
    AltTitle,
    CreatedBy,
    CreatedAt,
    UpdatedAt,
    Size,
    Score,
    Votes,
    Revisions,
    Comments,
    Random,
}

impl From<OrderPropertyInput> for OrderProperty {
    fn from(value: OrderPropertyInput) -> Self {
        match value {
            OrderPropertyInput::PageSlug => Self::PageSlug,
            OrderPropertyInput::FullSlug => Self::FullSlug,
            OrderPropertyInput::Title => Self::Title,
            OrderPropertyInput::AltTitle => Self::AltTitle,
            OrderPropertyInput::CreatedBy => Self::CreatedBy,
            OrderPropertyInput::CreatedAt => Self::CreatedAt,
            OrderPropertyInput::UpdatedAt => Self::UpdatedAt,
            OrderPropertyInput::Size => Self::Size,
            OrderPropertyInput::Score => Self::Score,
            OrderPropertyInput::Votes => Self::Votes,
            OrderPropertyInput::Revisions => Self::Revisions,
            OrderPropertyInput::Comments => Self::Comments,
            OrderPropertyInput::Random => Self::Random,
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct PaginationInput {
    pub offset: u32,
    pub limit: Option<u64>,
    pub per_page: u8,
    pub reversed: bool,
}

impl Default for PaginationInput {
    fn default() -> Self {
        Self {
            offset: 0,
            limit: None,
            per_page: default_per_page(),
            reversed: false,
        }
    }
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageIdentityMetadata {
    pub page_id: i64,
    pub site_id: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slug: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alt_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page_category_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(with = "time::serde::rfc3339::option")]
    pub created_at: Option<time::OffsetDateTime>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<time::OffsetDateTime>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageQueryFindOutput {
    pub version: u8,
    pub pages: Vec<PageIdentityMetadata>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageQueryCountMetadata {
    pub candidate_count: Option<usize>,
    pub cap_exceeded: bool,
    pub exact_count_safe: bool,
    pub unsupported_reason: Option<String>,
}

impl From<PageQueryResultMetadata> for PageQueryCountMetadata {
    fn from(value: PageQueryResultMetadata) -> Self {
        Self {
            candidate_count: value.candidate_count,
            cap_exceeded: value.cap_exceeded,
            exact_count_safe: value.exact_count_safe,
            unsupported_reason: value.unsupported_reason,
        }
    }
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct PageQueryCountOutput {
    pub version: u8,
    pub metadata: PageQueryCountMetadata,
}

struct OwnedQueryData {
    included_categories: Vec<Cow<'static, str>>,
    excluded_categories: Vec<Cow<'static, str>>,
    any_tags: Vec<Cow<'static, str>>,
    all_tags: Vec<Cow<'static, str>>,
    no_tags: Vec<Cow<'static, str>>,
}

impl OwnedQueryData {
    fn from_request(req: &PageQueryRequestV1) -> Self {
        let included_categories = match &req.category.included {
            IncludedCategoriesInput::All(_) => Vec::new(),
            IncludedCategoriesInput::List(values) => {
                values.iter().cloned().map(Cow::Owned).collect()
            }
        };
        Self {
            included_categories,
            excluded_categories: req
                .category
                .excluded
                .iter()
                .cloned()
                .map(Cow::Owned)
                .collect(),
            any_tags: req
                .tags
                .any_present
                .iter()
                .cloned()
                .map(Cow::Owned)
                .collect(),
            all_tags: req
                .tags
                .all_present
                .iter()
                .cloned()
                .map(Cow::Owned)
                .collect(),
            no_tags: req
                .tags
                .none_present
                .iter()
                .cloned()
                .map(Cow::Owned)
                .collect(),
        }
    }

    fn as_query<'a>(&'a self, req: &'a PageQueryRequestV1) -> PageQuery<'a> {
        let included_categories = match &req.category.included {
            IncludedCategoriesInput::All(_) => IncludedCategories::All,
            IncludedCategoriesInput::List(_) => {
                IncludedCategories::List(&self.included_categories)
            }
        };
        PageQuery {
            current_page_id: 0,
            current_site_id: req.site_id,
            queried_site_id: Some(req.site_id),
            page_type: PageTypeSelector::Normal,
            categories: CategoriesSelector {
                included_categories,
                excluded_categories: &self.excluded_categories,
            },
            tags: TagCondition {
                any_present: &self.any_tags,
                all_present: &self.all_tags,
                none_present: &self.no_tags,
                untagged: req.tags.untagged,
            },
            page_parent: PageParentSelector::All,
            contains_outgoing_links: &[],
            creation_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            update_date: DateSelector::FromPresent {
                start: OffsetDateTime::UNIX_EPOCH,
            },
            author: AuthorSelector::All,
            score: &[],
            votes: &[],
            offset: req.pagination.offset,
            name: None,
            slug: None,
            slugs: &[],
            data_form_fields: &[],
            order: req.order.as_ref().map(|o| OrderBySelector {
                property: o.property.into(),
                ascending: o.ascending,
            }),
            candidate_limit: None,
            pagination: PaginationSelector {
                limit: req.pagination.limit,
                per_page: req.pagination.per_page,
                reversed: req.pagination.reversed,
            },
            fields: FoundPageFields {
                title: true,
                alt_title: true,
                slug: true,
                page_category_id: true,
                created_at: true,
                updated_at: true,
                ..FoundPageFields::default()
            },
        }
    }
}

fn ensure_supported_version(version: u8) -> Result<()> {
    if version != PAGE_QUERY_DTO_VERSION {
        return Err(Error::new(
            format!("unsupported page_query DTO version: {version}"),
            ErrorType::BadRequest,
        )
        .into());
    }
    Ok(())
}

fn map_found_page(
    row: crate::services::page_query::FoundPageRow,
) -> PageIdentityMetadata {
    PageIdentityMetadata {
        page_id: row.page_id,
        site_id: row.site_id,
        slug: row.slug,
        title: row.title,
        alt_title: row.alt_title,
        page_category_id: row.page_category_id,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }
}

pub async fn page_query_find(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageQueryFindOutput> {
    let req: PageQueryRequestV1 = parse!(params, PageQuery);
    ensure_supported_version(req.version)?;
    let owned = OwnedQueryData::from_request(&req);
    let query = owned.as_query(&req);
    let found: FoundPages = PageQueryService::find(ctx, query)
        .await
        .or_raise(|| Error::new("failed to query pages", ErrorType::PageQuery))?;
    Ok(PageQueryFindOutput {
        version: PAGE_QUERY_DTO_VERSION,
        pages: found.pages.into_iter().map(map_found_page).collect(),
    })
}

pub async fn page_query_count(
    ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<PageQueryCountOutput> {
    let req: PageQueryRequestV1 = parse!(params, PageQuery);
    ensure_supported_version(req.version)?;
    let owned = OwnedQueryData::from_request(&req);
    let query = owned.as_query(&req);
    let result = PageQueryService::count_with_metadata(ctx, query)
        .await
        .or_raise(|| Error::new("failed to count queried pages", ErrorType::PageQuery))?;
    Ok(PageQueryCountOutput {
        version: PAGE_QUERY_DTO_VERSION,
        metadata: result.metadata.into(),
    })
}
