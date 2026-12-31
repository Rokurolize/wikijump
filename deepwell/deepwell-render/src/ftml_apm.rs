/*
 * services/render/ftml_apm.rs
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

//! Optional DataDog APM instrumentation for FTML parsing and rendering
//! (WJ-788).
//!
//! Controlled by the non-default `datadog-apm` Cargo feature flag. When the
//! feature is disabled, [`FtmlApmRecorder::from_feature_default`] operates as a
//! zero-allocation no-op. When enabled (or explicitly constructed via
//! [`FtmlApmRecorder::new_enabled`]), it records spans and DogStatsD-compatible
//! metrics for recursion depth overflows, warnings, parse calls, render calls
//! by type, remote handle calls by type, and parser rule hits with success/fail
//! outcomes.

#![warn(missing_docs)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Output format category for a recorded FTML render call.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum RenderCallType {
    /// Standard HTML rendering.
    Html,
    /// Plain-text rendering.
    Text,
    /// Markdown rendering.
    Markdown,
    /// Position-preserving whitespace rendering.
    Whitespace,
    /// HTML-to-wikitext reverse rendering.
    ReverseHtml,
}

impl RenderCallType {
    /// Returns the DataDog metric tag value for this render call type.
    pub const fn as_tag(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Text => "text",
            Self::Markdown => "markdown",
            Self::Whitespace => "whitespace",
            Self::ReverseHtml => "reverse_html",
        }
    }
}

/// Operation category for a recorded remote handle call.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "kebab-case")]
pub enum HandleCallType {
    /// Page existence check.
    PageExists,
    /// Page title lookup.
    PageTitle,
    /// User info lookup.
    UserInfo,
    /// Attachment file URL lookup.
    FileUrl,
    /// Include source lookup.
    IncludeSource,
    /// Hosted code block posting.
    PostCode,
}

impl HandleCallType {
    /// Returns the DataDog metric tag value for this handle call type.
    pub const fn as_tag(self) -> &'static str {
        match self {
            Self::PageExists => "page_exists",
            Self::PageTitle => "page_title",
            Self::UserInfo => "user_info",
            Self::FileUrl => "file_url",
            Self::IncludeSource => "include_source",
            Self::PostCode => "post_code",
        }
    }
}

/// Hit and outcome counters for a single parser rule.
#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct RuleHitCounter {
    /// Total invocations of the rule.
    pub total: u64,
    /// Invocations that succeeded.
    pub success: u64,
    /// Invocations that failed or fell back.
    pub failure: u64,
}

/// Recorded timing span emitted by [`FtmlApmSpan`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct RecordedApmSpan {
    /// Span operation name (e.g. `"ftml.parse"`).
    pub name: String,
    /// Resource name or rule identifier.
    pub resource: String,
    /// Elapsed duration in microseconds.
    pub duration_us: u64,
}

/// Point-in-time snapshot of all FTML APM metrics.
#[derive(Serialize, Deserialize, Debug, Default, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub struct FtmlApmMetricsSnapshot {
    /// Number of times maximum recursion depth was exceeded.
    pub max_recursion_depth_exceeded: u64,
    /// Total parse warnings recorded.
    pub warnings_total: u64,
    /// Total parse calls recorded.
    pub parse_calls: u64,
    /// Render calls broken down by [`RenderCallType`].
    pub render_calls: BTreeMap<RenderCallType, u64>,
    /// Remote handle calls broken down by [`HandleCallType`].
    pub handle_calls: BTreeMap<HandleCallType, u64>,
    /// Parser rule hits keyed by rule name with success/failure breakdown.
    pub rules_hit: BTreeMap<String, RuleHitCounter>,
    /// Completed spans captured by the recorder.
    pub spans: Vec<RecordedApmSpan>,
}

/// Thread-safe FTML DataDog APM recorder.
#[derive(Debug, Clone)]
pub struct FtmlApmRecorder {
    enabled: bool,
    state: Arc<Mutex<FtmlApmMetricsSnapshot>>,
}

impl Default for FtmlApmRecorder {
    fn default() -> Self {
        Self::from_feature_default()
    }
}

impl FtmlApmRecorder {
    /// Creates a recorder whose enabled state matches the `datadog-apm` Cargo
    /// feature flag.
    pub fn from_feature_default() -> Self {
        Self {
            enabled: cfg!(feature = "datadog-apm"),
            state: Arc::new(Mutex::new(FtmlApmMetricsSnapshot::default())),
        }
    }

    /// Creates an explicitly enabled recorder (useful for instrumentation tests
    /// and opt-in runtime diagnostics).
    pub fn new_enabled() -> Self {
        Self {
            enabled: true,
            state: Arc::new(Mutex::new(FtmlApmMetricsSnapshot::default())),
        }
    }

    /// Returns `true` if metric and span collection is active.
    pub const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Starts a scoped RAII APM span that records elapsed microseconds on drop.
    pub fn start_span(
        &self,
        name: impl Into<String>,
        resource: impl Into<String>,
    ) -> FtmlApmSpan {
        FtmlApmSpan {
            recorder: self.enabled.then(|| self.clone()),
            name: name.into(),
            resource: resource.into(),
            started_at: Instant::now(),
        }
    }

    /// Records a max-recursion-depth-exceeded event.
    pub fn record_max_recursion_depth_exceeded(&self) {
        if !self.enabled {
            return;
        }
        if let Ok(mut guard) = self.state.lock() {
            guard.max_recursion_depth_exceeded += 1;
        }
    }

    /// Records `count` parse warnings.
    pub fn record_warnings(&self, count: u64) {
        if !self.enabled || count == 0 {
            return;
        }
        if let Ok(mut guard) = self.state.lock() {
            guard.warnings_total += count;
        }
    }

    /// Records a parse invocation.
    pub fn record_parse(&self) {
        if !self.enabled {
            return;
        }
        if let Ok(mut guard) = self.state.lock() {
            guard.parse_calls += 1;
        }
    }

    /// Records a render invocation tagged with `kind`.
    pub fn record_render(&self, kind: RenderCallType) {
        if !self.enabled {
            return;
        }
        if let Ok(mut guard) = self.state.lock() {
            *guard.render_calls.entry(kind).or_insert(0) += 1;
        }
    }

    /// Records a remote handle invocation tagged with `kind`.
    pub fn record_handle(&self, kind: HandleCallType) {
        if !self.enabled {
            return;
        }
        if let Ok(mut guard) = self.state.lock() {
            *guard.handle_calls.entry(kind).or_insert(0) += 1;
        }
    }

    /// Records a parser rule hit with its rule `name` and `succeeded` outcome.
    pub fn record_rule_hit(&self, name: &str, succeeded: bool) {
        if !self.enabled {
            return;
        }
        if let Ok(mut guard) = self.state.lock() {
            let entry = guard.rules_hit.entry(name.to_owned()).or_default();
            entry.total += 1;
            if succeeded {
                entry.success += 1;
            } else {
                entry.failure += 1;
            }
        }
    }

    /// Returns a cloned snapshot of all recorded metrics and spans.
    pub fn snapshot(&self) -> FtmlApmMetricsSnapshot {
        self.state
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Formats current metrics into DogStatsD wire lines suitable for forwarding
    /// to a local DataDog agent.
    pub fn format_dogstatsd_lines(&self) -> Vec<String> {
        let snap = self.snapshot();
        let mut lines = vec![
            format!(
                "ftml.recursion.max_depth_exceeded:{}|c",
                snap.max_recursion_depth_exceeded
            ),
            format!("ftml.warnings.total:{}|c", snap.warnings_total),
            format!("ftml.parse.calls:{}|c", snap.parse_calls),
        ];
        for (kind, count) in &snap.render_calls {
            lines.push(format!(
                "ftml.render.calls:{count}|c|#type:{}",
                kind.as_tag()
            ));
        }
        for (kind, count) in &snap.handle_calls {
            lines.push(format!(
                "ftml.handle.calls:{count}|c|#type:{}",
                kind.as_tag()
            ));
        }
        for (rule, counter) in &snap.rules_hit {
            lines.push(format!(
                "ftml.rule.hits:{}|c|#rule:{rule},success:true",
                counter.success
            ));
            lines.push(format!(
                "ftml.rule.hits:{}|c|#rule:{rule},success:false",
                counter.failure
            ));
        }
        lines
    }
}

/// RAII span helper created by [`FtmlApmRecorder::start_span`].
#[derive(Debug)]
pub struct FtmlApmSpan {
    recorder: Option<FtmlApmRecorder>,
    name: String,
    resource: String,
    started_at: Instant,
}

impl Drop for FtmlApmSpan {
    fn drop(&mut self) {
        if let Some(recorder) = &self.recorder
            && let Ok(mut guard) = recorder.state.lock()
        {
            guard.spans.push(RecordedApmSpan {
                name: std::mem::take(&mut self.name),
                resource: std::mem::take(&mut self.resource),
                duration_us: self.started_at.elapsed().as_micros() as u64,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_all_requested_ftml_apm_metrics_and_spans() {
        let apm = FtmlApmRecorder::new_enabled();
        {
            let _span = apm.start_span("ftml.parse", "scp-173");
            apm.record_parse();
            apm.record_warnings(2);
            apm.record_max_recursion_depth_exceeded();
            apm.record_render(RenderCallType::Html);
            apm.record_render(RenderCallType::Markdown);
            apm.record_handle(HandleCallType::PageExists);
            apm.record_rule_hit("block-div", true);
            apm.record_rule_hit("block-div", false);
        }

        let snap = apm.snapshot();
        assert_eq!(snap.parse_calls, 1);
        assert_eq!(snap.warnings_total, 2);
        assert_eq!(snap.max_recursion_depth_exceeded, 1);
        assert_eq!(snap.render_calls.get(&RenderCallType::Html), Some(&1));
        assert_eq!(snap.handle_calls.get(&HandleCallType::PageExists), Some(&1));
        assert_eq!(
            snap.rules_hit.get("block-div"),
            Some(&RuleHitCounter {
                total: 2,
                success: 1,
                failure: 1,
            })
        );
        assert_eq!(snap.spans.len(), 1);
        assert_eq!(snap.spans[0].name, "ftml.parse");

        let lines = apm.format_dogstatsd_lines();
        assert!(lines.iter().any(|l| l == "ftml.parse.calls:1|c"));
        assert!(
            lines
                .iter()
                .any(|l| l == "ftml.render.calls:1|c|#type:html")
        );
        assert!(
            lines
                .iter()
                .any(|l| l == "ftml.rule.hits:1|c|#rule:block-div,success:true")
        );
    }

    #[test]
    fn every_call_type_has_a_distinct_tag() {
        assert_eq!(
            [
                RenderCallType::Html,
                RenderCallType::Text,
                RenderCallType::Markdown,
                RenderCallType::Whitespace,
                RenderCallType::ReverseHtml,
            ]
            .map(RenderCallType::as_tag),
            ["html", "text", "markdown", "whitespace", "reverse_html"],
        );
        assert_eq!(
            [
                HandleCallType::PageExists,
                HandleCallType::PageTitle,
                HandleCallType::UserInfo,
                HandleCallType::FileUrl,
                HandleCallType::IncludeSource,
                HandleCallType::PostCode,
            ]
            .map(HandleCallType::as_tag),
            [
                "page_exists",
                "page_title",
                "user_info",
                "file_url",
                "include_source",
                "post_code",
            ],
        );
    }

    fn record_everything(recorder: &FtmlApmRecorder) {
        recorder.record_max_recursion_depth_exceeded();
        recorder.record_warnings(2);
        recorder.record_parse();
        recorder.record_render(RenderCallType::Html);
        recorder.record_handle(HandleCallType::UserInfo);
        recorder.record_rule_hit("rule", true);
        drop(recorder.start_span("name", "resource"));
    }

    #[test]
    fn disabled_recorder_collects_nothing() {
        let recorder = FtmlApmRecorder::default();
        assert_eq!(recorder.is_enabled(), cfg!(feature = "datadog-apm"));

        let disabled = FtmlApmRecorder {
            enabled: false,
            ..recorder
        };
        record_everything(&disabled);
        assert_eq!(disabled.snapshot(), FtmlApmMetricsSnapshot::default());
    }

    #[test]
    fn poisoned_recorder_drops_updates_instead_of_panicking() {
        let recorder = FtmlApmRecorder::new_enabled();
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _guard = recorder.state.lock().unwrap();
                    panic!("poison the recorder");
                })
                .join()
                .unwrap_err();
        });

        record_everything(&recorder);
        assert_eq!(recorder.snapshot(), FtmlApmMetricsSnapshot::default());
    }

    #[test]
    fn zero_warnings_are_not_recorded() {
        let recorder = FtmlApmRecorder::new_enabled();
        recorder.record_warnings(0);
        recorder.record_warnings(3);
        assert_eq!(recorder.snapshot().warnings_total, 3);
    }
}
