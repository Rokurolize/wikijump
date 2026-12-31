use crate::types::Reference;
use sea_orm::FromQueryResult;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PagePartSelector {
    Index(i32),
    Slug(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, FromQueryResult)]
pub struct PagePartSummary {
    pub page_part_id: i64,
    pub page_id: i64,
    pub part_index: i32,
    pub part_slug: Option<String>,
    pub title: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PagePartListOutput {
    pub page_id: i64,
    pub total_parts: usize,
    pub parts: Vec<PagePartSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PagePartView {
    pub page_part_id: i64,
    pub page_id: i64,
    pub part_index: i32,
    pub total_parts: usize,
    pub part_slug: Option<String>,
    pub title: String,
    pub wikitext: String,
    pub previous_part_index: Option<i32>,
    pub next_part_index: Option<i32>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub updated_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ListPagePartsInput<'a> {
    pub page: Reference<'a>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GetPagePartInput<'a> {
    pub page: Reference<'a>,
    pub selector: PagePartSelector,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreatePagePartInput<'a> {
    pub page: Reference<'a>,
    #[serde(default)]
    pub part_slug: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub wikitext: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpdatePagePartInput<'a> {
    pub page: Reference<'a>,
    pub page_part_id: i64,
    #[serde(default)]
    pub part_slug: Option<Option<String>>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub wikitext: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DeletePagePartInput<'a> {
    pub page: Reference<'a>,
    pub page_part_id: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReorderPagePartsInput<'a> {
    pub page: Reference<'a>,
    pub ordered_part_ids: Vec<i64>,
}
