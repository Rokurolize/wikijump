/*
 * middleware/datadog.rs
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

use http::{HeaderMap, Request, Response};
use rand::RngExt;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tower::{Layer, Service};

use crate::error::StdResult;

pub const DATADOG_TRACE_ID_HEADER: &str = "x-datadog-trace-id";
pub const DATADOG_PARENT_ID_HEADER: &str = "x-datadog-parent-id";
pub const DATADOG_SAMPLING_PRIORITY_HEADER: &str = "x-datadog-sampling-priority";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct DatadogConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_agent_url")]
    pub agent_url: String,
    #[serde(default = "default_dogstatsd_addr")]
    pub dogstatsd_addr: String,
    #[serde(default = "default_service")]
    pub service: String,
    #[serde(default = "default_env")]
    pub env: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default = "default_sample_rate")]
    pub sample_rate: f64,
    #[serde(default)]
    pub tags: Vec<String>,
}

fn default_agent_url() -> String {
    str!("http://127.0.0.1:8126")
}

fn default_dogstatsd_addr() -> String {
    str!("127.0.0.1:8125")
}

fn default_service() -> String {
    str!("deepwell")
}

fn default_env() -> String {
    str!("development")
}

fn default_sample_rate() -> f64 {
    1.0
}

impl Default for DatadogConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            agent_url: default_agent_url(),
            dogstatsd_addr: default_dogstatsd_addr(),
            service: default_service(),
            env: default_env(),
            version: None,
            sample_rate: default_sample_rate(),
            tags: Vec::new(),
        }
    }
}

impl DatadogConfig {
    pub fn validated_sample_rate(&self) -> f64 {
        if self.sample_rate.is_nan() {
            return 0.0;
        }
        self.sample_rate.clamp(0.0, 1.0)
    }

    pub fn traces_endpoint(&self) -> String {
        format!("{}/v0.4/traces", self.agent_url.trim_end_matches('/'))
    }

    pub fn base_tags(&self) -> Vec<String> {
        let mut tags = Vec::with_capacity(self.tags.len() + 3);
        tags.push(format!("service:{}", self.service));
        tags.push(format!("env:{}", self.env));
        if let Some(version) = &self.version {
            let trimmed = version.trim();
            if !trimmed.is_empty() {
                tags.push(format!("version:{trimmed}"));
            }
        }
        for tag in &self.tags {
            let trimmed = tag.trim();
            if !trimmed.is_empty() {
                tags.push(trimmed.to_owned());
            }
        }
        tags
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DatadogTraceContext {
    pub trace_id: u64,
    pub parent_id: Option<u64>,
    pub sampling_priority: Option<i8>,
}

impl DatadogTraceContext {
    pub fn from_headers(headers: &HeaderMap) -> Option<Self> {
        let trace_id = parse_u64_header(headers, DATADOG_TRACE_ID_HEADER)?;
        if trace_id == 0 {
            return None;
        }
        let parent_id =
            parse_u64_header(headers, DATADOG_PARENT_ID_HEADER).filter(|id| *id != 0);
        let sampling_priority = headers
            .get(DATADOG_SAMPLING_PRIORITY_HEADER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<i8>().ok());

        Some(Self {
            trace_id,
            parent_id,
            sampling_priority,
        })
    }

    pub fn generate() -> Self {
        let mut rng = rand::rng();
        let trace_id = next_non_zero_u64(&mut rng);
        Self {
            trace_id,
            parent_id: None,
            sampling_priority: None,
        }
    }
}

fn parse_u64_header(headers: &HeaderMap, name: &str) -> Option<u64> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
}

fn next_non_zero_u64(rng: &mut impl rand::Rng) -> u64 {
    loop {
        let value: u64 = rng.random();
        if value != 0 {
            return value;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DatadogSpan {
    pub trace_id: u64,
    pub span_id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<u64>,
    pub name: String,
    pub resource: String,
    pub service: String,
    #[serde(rename = "type")]
    pub span_type: String,
    pub start: i64,
    pub duration: i64,
    pub error: i32,
    pub meta: BTreeMap<String, String>,
    pub metrics: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DogStatsdMetricKind {
    Counter,
    Gauge,
    Histogram,
    Distribution,
    Timing,
}

impl DogStatsdMetricKind {
    pub fn wire_code(self) -> &'static str {
        match self {
            Self::Counter => "c",
            Self::Gauge => "g",
            Self::Histogram => "h",
            Self::Distribution => "d",
            Self::Timing => "ms",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct DogStatsdMetric {
    pub name: String,
    pub value: f64,
    pub kind: DogStatsdMetricKind,
    pub sample_rate: Option<f64>,
    pub tags: Vec<String>,
}

impl DogStatsdMetric {
    pub fn format_wire(&self) -> String {
        let mut out = format!("{}:{}|{}", self.name, self.value, self.kind.wire_code());
        if let Some(rate) = self.sample_rate
            && (0.0..1.0).contains(&rate)
        {
            out.push_str(&format!("|@{rate}"));
        }
        if !self.tags.is_empty() {
            out.push_str("|#");
            out.push_str(&self.tags.join(","));
        }
        out
    }
}

#[derive(Debug, Clone)]
pub struct DatadogTracer {
    config: Arc<DatadogConfig>,
    client: Arc<OnceLock<Option<reqwest::Client>>>,
}

impl DatadogTracer {
    pub fn new(config: DatadogConfig) -> Self {
        Self {
            config: Arc::new(config),
            client: Arc::new(OnceLock::new()),
        }
    }

    fn http_client(&self) -> Option<reqwest::Client> {
        if !self.config.enabled {
            return None;
        }
        self.client
            .get_or_init(|| {
                std::panic::catch_unwind(|| {
                    reqwest::Client::builder()
                        .timeout(std::time::Duration::from_secs(2))
                        .build()
                        .ok()
                })
                .ok()
                .flatten()
            })
            .clone()
    }

    pub fn is_enabled(&self) -> bool {
        self.config.enabled
    }

    pub fn config(&self) -> &DatadogConfig {
        &self.config
    }

    pub fn should_sample(&self, context: &DatadogTraceContext) -> bool {
        if !self.config.enabled {
            return false;
        }
        if let Some(priority) = context.sampling_priority {
            return priority > 0;
        }
        let rate = self.config.validated_sample_rate();
        if rate <= 0.0 {
            return false;
        }
        if rate >= 1.0 {
            return true;
        }
        let threshold = (rate * (u64::MAX as f64)) as u64;
        context.trace_id <= threshold
    }

    pub fn build_http_span(
        &self,
        context: DatadogTraceContext,
        method: &str,
        path: &str,
        status_code: u16,
        start_nanos: i64,
        duration_nanos: i64,
    ) -> DatadogSpan {
        let mut rng = rand::rng();
        let span_id = next_non_zero_u64(&mut rng);
        let mut meta = BTreeMap::new();
        meta.insert(str!("env"), self.config.env.clone());
        meta.insert(str!("http.method"), method.to_owned());
        meta.insert(str!("http.url"), path.to_owned());
        meta.insert(str!("http.status_code"), status_code.to_string());
        if let Some(version) = &self.config.version {
            meta.insert(str!("version"), version.clone());
        }

        let mut metrics = BTreeMap::new();
        metrics.insert(str!("_sample_rate"), self.config.validated_sample_rate());

        DatadogSpan {
            trace_id: context.trace_id,
            span_id,
            parent_id: context.parent_id,
            name: str!("deepwell.rpc.request"),
            resource: format!("{method} {path}"),
            service: self.config.service.clone(),
            span_type: str!("web"),
            start: start_nanos,
            duration: duration_nanos.max(0),
            error: i32::from(status_code >= 500),
            meta,
            metrics,
        }
    }

    pub fn emit_span_async(&self, span: DatadogSpan) {
        let Some(client) = self.http_client() else {
            return;
        };
        let endpoint = self.config.traces_endpoint();
        tokio::spawn(async move {
            let payload = vec![vec![span]];
            let _ = client
                .put(endpoint)
                .header("X-Datadog-Trace-Count", "1")
                .json(&payload)
                .send()
                .await;
        });
    }
}

#[derive(Debug, Clone)]
pub struct DatadogLayer {
    tracer: DatadogTracer,
}

impl DatadogLayer {
    pub fn new(config: DatadogConfig) -> Self {
        Self {
            tracer: DatadogTracer::new(config),
        }
    }
}

impl<S> Layer<S> for DatadogLayer {
    type Service = DatadogService<S>;

    fn layer(&self, service: S) -> Self::Service {
        DatadogService {
            service,
            tracer: self.tracer.clone(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DatadogService<S> {
    service: S,
    tracer: DatadogTracer,
}

impl<S, ReqBody, ResBody> Service<Request<ReqBody>> for DatadogService<S>
where
    S: Service<Request<ReqBody>, Response = Response<ResBody>>,
    S::Future: Send + 'static,
    S::Error: Send + 'static,
    ResBody: Send + 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future =
        Pin<Box<dyn Future<Output = StdResult<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<StdResult<(), Self::Error>> {
        self.service.poll_ready(cx)
    }

    fn call(&mut self, request: Request<ReqBody>) -> Self::Future {
        if !self.tracer.is_enabled() {
            let future = self.service.call(request);
            return Box::pin(future);
        }

        let trace_context = DatadogTraceContext::from_headers(request.headers())
            .unwrap_or_else(DatadogTraceContext::generate);
        let sampled = self.tracer.should_sample(&trace_context);
        let method = request.method().as_str().to_owned();
        let path = request.uri().path().to_owned();
        let start_instant = Instant::now();
        let start_nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos() as i64)
            .unwrap_or(0);
        let tracer = self.tracer.clone();
        let future = self.service.call(request);

        Box::pin(async move {
            let result = future.await;
            if sampled {
                let duration_nanos = start_instant.elapsed().as_nanos() as i64;
                let status_code = match &result {
                    Ok(response) => response.status().as_u16(),
                    Err(_) => 500,
                };
                let span = tracer.build_http_span(
                    trace_context,
                    &method,
                    &path,
                    status_code,
                    start_nanos,
                    duration_nanos,
                );
                tracer.emit_span_async(span);
            }
            result
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderValue;

    #[test]
    fn default_config_is_disabled_and_formats_endpoints() {
        let config = DatadogConfig::default();
        assert!(!config.enabled);
        assert_eq!(
            config.traces_endpoint(),
            "http://127.0.0.1:8126/v0.4/traces"
        );
        assert_eq!(config.dogstatsd_addr, "127.0.0.1:8125");
        assert_eq!(
            config.base_tags(),
            vec!["service:deepwell", "env:development"]
        );
    }

    #[test]
    fn trace_context_extracts_datadog_headers() {
        let mut headers = HeaderMap::new();
        headers.insert(
            DATADOG_TRACE_ID_HEADER,
            HeaderValue::from_static("123456789"),
        );
        headers.insert(
            DATADOG_PARENT_ID_HEADER,
            HeaderValue::from_static("987654321"),
        );
        headers.insert(
            DATADOG_SAMPLING_PRIORITY_HEADER,
            HeaderValue::from_static("2"),
        );

        let context = DatadogTraceContext::from_headers(&headers).unwrap();
        assert_eq!(context.trace_id, 123_456_789);
        assert_eq!(context.parent_id, Some(987_654_321));
        assert_eq!(context.sampling_priority, Some(2));
    }

    #[test]
    fn trace_context_rejects_zero_trace_id() {
        let mut headers = HeaderMap::new();
        headers.insert(DATADOG_TRACE_ID_HEADER, HeaderValue::from_static("0"));
        assert!(DatadogTraceContext::from_headers(&headers).is_none());
    }

    #[test]
    fn sampling_respects_priority_and_rate() {
        let config = DatadogConfig {
            enabled: true,
            sample_rate: 0.0,
            ..DatadogConfig::default()
        };
        let tracer = DatadogTracer::new(config);
        let forced_keep = DatadogTraceContext {
            trace_id: 42,
            parent_id: None,
            sampling_priority: Some(1),
        };
        let forced_drop = DatadogTraceContext {
            trace_id: 42,
            parent_id: None,
            sampling_priority: Some(0),
        };
        let rate_dropped = DatadogTraceContext {
            trace_id: 42,
            parent_id: None,
            sampling_priority: None,
        };
        assert!(tracer.should_sample(&forced_keep));
        assert!(!tracer.should_sample(&forced_drop));
        assert!(!tracer.should_sample(&rate_dropped));
    }

    #[test]
    fn build_http_span_serializes_expected_fields() {
        let config = DatadogConfig {
            enabled: true,
            service: str!("deepwell-prod"),
            env: str!("production"),
            version: Some(str!("2026.12.11")),
            ..DatadogConfig::default()
        };
        let tracer = DatadogTracer::new(config);
        let span = tracer.build_http_span(
            DatadogTraceContext {
                trace_id: 111,
                parent_id: Some(222),
                sampling_priority: Some(1),
            },
            "POST",
            "/jsonrpc",
            503,
            1_000,
            250,
        );
        assert_eq!(span.trace_id, 111);
        assert_eq!(span.parent_id, Some(222));
        assert_eq!(span.service, "deepwell-prod");
        assert_eq!(span.resource, "POST /jsonrpc");
        assert_eq!(span.error, 1);
        assert_eq!(
            span.meta.get("http.status_code").map(String::as_str),
            Some("503")
        );
        assert_eq!(
            span.meta.get("version").map(String::as_str),
            Some("2026.12.11")
        );

        let json = serde_json::to_value(&span).unwrap();
        assert_eq!(json["type"], "web");
    }

    #[test]
    fn dogstatsd_metric_wire_format_includes_sample_rate_and_tags() {
        let metric = DogStatsdMetric {
            name: str!("deepwell.rpc.duration"),
            value: 12.5,
            kind: DogStatsdMetricKind::Timing,
            sample_rate: Some(0.5),
            tags: vec![str!("service:deepwell"), str!("env:staging")],
        };
        assert_eq!(
            metric.format_wire(),
            "deepwell.rpc.duration:12.5|ms|@0.5|#service:deepwell,env:staging"
        );
    }
}
