use crate::types::Maybe;
use ftml::layout::Layout;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

#[derive(Deserialize, Debug, Clone)]
pub struct CreateSlotRange {
    pub site_id: i64,
    pub name: String,
    #[serde(default = "default_category")]
    pub category_slug: String,
    #[serde(default)]
    pub slug_prefix: String,
    #[serde(default)]
    pub slug_suffix: String,
    pub start_number: i32,
    pub end_number: i32,
    #[serde(default)]
    pub zero_pad_width: i16,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(default)]
pub struct UpdateSlotRange {
    pub name: Maybe<String>,
    pub category_slug: Maybe<String>,
    pub slug_prefix: Maybe<String>,
    pub slug_suffix: Maybe<String>,
    pub start_number: Maybe<i32>,
    pub end_number: Maybe<i32>,
    pub zero_pad_width: Maybe<i16>,
    pub enabled: Maybe<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct PickRandomSlotOutput {
    pub slot_range_id: i64,
    pub range_name: String,
    pub number: i32,
    pub slug: String,
    pub remaining_slots: usize,
}

#[derive(Deserialize, Debug, Clone)]
pub struct CreatePageInRandomSlot {
    pub site_id: i64,
    pub slot_range_id: i64,
    pub wikitext: String,
    pub title: String,
    #[serde(default)]
    pub alt_title: Option<String>,
    #[serde(default)]
    pub secondary_title: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub layout: Option<Layout>,
    pub revision_comments: String,
    pub user_id: i64,
    #[serde(default)]
    pub bypass_filter: bool,
    #[serde(default)]
    pub confirm_redirect: bool,
    pub ip_address: IpAddr,
}

fn default_category() -> String {
    String::from("_default")
}

fn default_true() -> bool {
    true
}
