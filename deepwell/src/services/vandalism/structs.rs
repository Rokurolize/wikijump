use sea_orm::prelude::TimeDateTimeWithTimeZone;
use serde::Serialize;
use serde_json::Value as JsonValue;
use std::net::IpAddr;

#[derive(Debug, Clone)]
pub struct ScorePageEdit<'a> {
    pub site_id: i64,
    pub page_id: i64,
    pub revision_id: i64,
    pub actor_user_id: i64,
    pub event_type: &'a str,
    pub wikitext: &'a str,
    pub previous_wikitext: Option<&'a str>,
    pub tiered_flag_count: usize,
    pub ip_address: IpAddr,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct VandalismScoreView {
    pub score_id: i64,
    pub created_at: TimeDateTimeWithTimeZone,
    pub site_id: i64,
    pub page_id: i64,
    pub revision_id: i64,
    pub actor_user_id: Option<i64>,
    pub event_type: String,
    pub score: f64,
    pub threshold: f64,
    pub flagged: bool,
    pub model_version: String,
    pub heuristic_version: String,
    pub config_snapshot: JsonValue,
    pub factors: JsonValue,
    pub inputs: JsonValue,
}
