use super::prelude::*;
use deepwell_core::services::render::backend_date::{
    render_backend_date, render_backend_date_html,
};
use deepwell_core::utils::now;
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, UtcOffset};

#[derive(Debug, Deserialize)]
pub struct RenderFormatDateInput {
    pub unix_timestamp: i64,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub offset_seconds: Option<i32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct RenderFormatDateOutput {
    pub formatted: String,
    pub relative_tooltip: Option<String>,
    pub html: String,
    pub unix_timestamp: i64,
    pub offset_seconds: i32,
}

pub async fn render_format_date(
    _ctx: &ServiceContext<'_>,
    params: Params<'static>,
) -> Result<RenderFormatDateOutput> {
    let input: RenderFormatDateInput = parse!(params);
    let ts = OffsetDateTime::from_unix_timestamp(input.unix_timestamp).map_err(|_| {
        Error::new(
            "invalid unix_timestamp for date rendering",
            ErrorType::Request,
        )
    })?;
    let offset = UtcOffset::from_whole_seconds(input.offset_seconds.unwrap_or(0))
        .map_err(|_| {
            Error::new(
                "invalid offset_seconds for date rendering",
                ErrorType::Request,
            )
        })?;
    let current = now();
    let rendered = render_backend_date(ts, input.format.as_deref(), offset, current);
    let html = render_backend_date_html(ts, input.format.as_deref(), offset, current);
    Ok(RenderFormatDateOutput {
        formatted: rendered.formatted,
        relative_tooltip: rendered.relative_tooltip,
        html,
        unix_timestamp: rendered.unix_timestamp,
        offset_seconds: rendered.offset_seconds,
    })
}
