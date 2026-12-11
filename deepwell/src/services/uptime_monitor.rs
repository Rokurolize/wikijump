/*
 * services/uptime_monitor.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentStatus {
    Operational,
    Degraded,
    Outage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UptimeSample {
    pub timestamp_unix: i64,
    pub status: ComponentStatus,
    pub latency_ms: u32,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentUptimeSummary {
    pub component: String,
    pub current_status: ComponentStatus,
    pub uptime_percent: f64,
    pub sample_count: usize,
    pub p50_latency_ms: u32,
    pub p95_latency_ms: u32,
    pub p99_latency_ms: u32,
    pub recent_samples: Vec<UptimeSample>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatusPageSnapshot {
    pub overall_status: ComponentStatus,
    pub overall_uptime_percent: f64,
    pub components: Vec<ComponentUptimeSummary>,
}

#[derive(Debug)]
pub struct UptimeMonitor {
    max_samples_per_component: usize,
    history: HashMap<String, VecDeque<UptimeSample>>,
}

impl Default for UptimeMonitor {
    fn default() -> Self {
        Self::new(1440)
    }
}

fn percentile(sorted: &[u32], pct: f64) -> u32 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * pct).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

impl UptimeMonitor {
    pub fn new(max_samples_per_component: usize) -> Self {
        Self {
            max_samples_per_component: max_samples_per_component.max(1),
            history: HashMap::new(),
        }
    }

    pub fn record(&mut self, component: impl Into<String>, sample: UptimeSample) {
        let queue = self.history.entry(component.into()).or_default();
        if queue.len() >= self.max_samples_per_component {
            queue.pop_front();
        }
        queue.push_back(sample);
    }

    pub fn component_summary(&self, component: &str) -> Option<ComponentUptimeSummary> {
        let queue = self.history.get(component)?;
        if queue.is_empty() {
            return None;
        }
        let total = queue.len();
        let healthy = queue
            .iter()
            .filter(|s| s.status != ComponentStatus::Outage)
            .count();
        let uptime_percent = (healthy as f64 / total as f64) * 100.0;
        let current_status = queue
            .back()
            .map(|s| s.status)
            .unwrap_or(ComponentStatus::Operational);

        let mut latencies: Vec<u32> = queue.iter().map(|s| s.latency_ms).collect();
        latencies.sort_unstable();

        Some(ComponentUptimeSummary {
            component: component.to_owned(),
            current_status,
            uptime_percent,
            sample_count: total,
            p50_latency_ms: percentile(&latencies, 0.50),
            p95_latency_ms: percentile(&latencies, 0.95),
            p99_latency_ms: percentile(&latencies, 0.99),
            recent_samples: queue.iter().cloned().collect(),
        })
    }

    pub fn snapshot(&self) -> StatusPageSnapshot {
        let mut names: Vec<&String> = self.history.keys().collect();
        names.sort();

        let components: Vec<ComponentUptimeSummary> = names
            .into_iter()
            .filter_map(|name| self.component_summary(name))
            .collect();

        let overall_status = if components
            .iter()
            .any(|c| c.current_status == ComponentStatus::Outage)
        {
            ComponentStatus::Outage
        } else if components
            .iter()
            .any(|c| c.current_status == ComponentStatus::Degraded)
        {
            ComponentStatus::Degraded
        } else {
            ComponentStatus::Operational
        };

        let overall_uptime_percent = if components.is_empty() {
            100.0
        } else {
            components.iter().map(|c| c.uptime_percent).sum::<f64>()
                / components.len() as f64
        };

        StatusPageSnapshot {
            overall_status,
            overall_uptime_percent,
            components,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_uptime_percentiles_and_eviction() {
        let mut monitor = UptimeMonitor::new(4);
        for (idx, ms) in [10u32, 20, 30, 40, 120].into_iter().enumerate() {
            monitor.record(
                "deepwell-rpc",
                UptimeSample {
                    timestamp_unix: 1_700_000_000 + idx as i64 * 60,
                    status: if ms > 100 {
                        ComponentStatus::Degraded
                    } else {
                        ComponentStatus::Operational
                    },
                    latency_ms: ms,
                    message: None,
                },
            );
        }
        let summary = monitor.component_summary("deepwell-rpc").expect("summary");
        assert_eq!(summary.sample_count, 4);
        assert_eq!(summary.current_status, ComponentStatus::Degraded);
        assert!((summary.uptime_percent - 100.0).abs() < 0.01);
        assert!(summary.p95_latency_ms >= 40);

        monitor.record(
            "framerail-web",
            UptimeSample {
                timestamp_unix: 1_700_000_300,
                status: ComponentStatus::Outage,
                latency_ms: 5000,
                message: Some("timeout".to_owned()),
            },
        );
        let snap = monitor.snapshot();
        assert_eq!(snap.overall_status, ComponentStatus::Outage);
        assert_eq!(snap.components.len(), 2);
    }
}
