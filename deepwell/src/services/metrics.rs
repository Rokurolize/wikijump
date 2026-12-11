/*
 * services/metrics.rs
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
use std::collections::BTreeMap;

pub const DEFAULT_LATENCY_BUCKETS_MS: &[f64] = &[
    1.0, 5.0, 10.0, 25.0, 50.0, 100.0, 250.0, 500.0, 1000.0, 2500.0, 5000.0,
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LatencyHistogram {
    pub buckets_ms: Vec<f64>,
    pub counts: Vec<u64>,
    pub total_count: u64,
    pub sum_ms: f64,
}

impl Default for LatencyHistogram {
    fn default() -> Self {
        Self::new(DEFAULT_LATENCY_BUCKETS_MS)
    }
}

impl LatencyHistogram {
    pub fn new(buckets_ms: &[f64]) -> Self {
        let mut sorted = buckets_ms.to_vec();
        sorted.sort_by(f64::total_cmp);
        let counts = vec![0; sorted.len() + 1];
        Self {
            buckets_ms: sorted,
            counts,
            total_count: 0,
            sum_ms: 0.0,
        }
    }

    pub fn observe(&mut self, duration_ms: f64) {
        let value = duration_ms.max(0.0);
        self.total_count += 1;
        self.sum_ms += value;
        for (idx, &bound) in self.buckets_ms.iter().enumerate() {
            if value <= bound {
                self.counts[idx] += 1;
            }
        }
        if let Some(inf_slot) = self.counts.last_mut() {
            *inf_slot += 1;
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct ServiceMetricsRegistry {
    counters: BTreeMap<String, u64>,
    gauges: BTreeMap<String, f64>,
    histograms: BTreeMap<String, LatencyHistogram>,
}

impl ServiceMetricsRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn inc_counter(&mut self, name: impl Into<String>, delta: u64) {
        *self.counters.entry(name.into()).or_insert(0) += delta;
    }

    pub fn set_gauge(&mut self, name: impl Into<String>, value: f64) {
        self.gauges.insert(name.into(), value);
    }

    pub fn observe_latency_ms(&mut self, name: impl Into<String>, duration_ms: f64) {
        self.histograms
            .entry(name.into())
            .or_default()
            .observe(duration_ms);
    }

    pub fn counter(&self, name: &str) -> u64 {
        self.counters.get(name).copied().unwrap_or(0)
    }

    pub fn gauge(&self, name: &str) -> Option<f64> {
        self.gauges.get(name).copied()
    }

    /// Renders all registered counters, gauges, and histograms in Prometheus
    /// text exposition format 0.0.4.
    pub fn render_prometheus(&self) -> String {
        let mut out = String::new();
        for (name, value) in &self.counters {
            out.push_str(&format!("# TYPE {name} counter\n{name} {value}\n"));
        }
        for (name, value) in &self.gauges {
            out.push_str(&format!("# TYPE {name} gauge\n{name} {value}\n"));
        }
        for (name, hist) in &self.histograms {
            out.push_str(&format!("# TYPE {name} histogram\n"));
            for (bound, count) in hist.buckets_ms.iter().zip(hist.counts.iter()) {
                out.push_str(&format!("{name}_bucket{{le=\"{bound}\"}} {count}\n"));
            }
            let inf_count = hist.counts.last().copied().unwrap_or(0);
            out.push_str(&format!("{name}_bucket{{le=\"+Inf\"}} {inf_count}\n"));
            out.push_str(&format!("{name}_sum {}\n", hist.sum_ms));
            out.push_str(&format!("{name}_count {}\n", hist.total_count));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_prometheus_counters_gauges_and_histograms() {
        let mut registry = ServiceMetricsRegistry::new();
        registry.inc_counter("deepwell_rpc_requests_total", 3);
        registry.set_gauge("deepwell_active_connections", 12.0);
        registry.observe_latency_ms("deepwell_render_duration_ms", 8.5);
        registry.observe_latency_ms("deepwell_render_duration_ms", 42.0);

        assert_eq!(registry.counter("deepwell_rpc_requests_total"), 3);
        assert_eq!(registry.gauge("deepwell_active_connections"), Some(12.0));

        let text = registry.render_prometheus();
        assert!(text.contains("# TYPE deepwell_rpc_requests_total counter"));
        assert!(text.contains("deepwell_rpc_requests_total 3"));
        assert!(text.contains("# TYPE deepwell_active_connections gauge"));
        assert!(text.contains("deepwell_render_duration_ms_bucket{le=\"10\"} 1"));
        assert!(text.contains("deepwell_render_duration_ms_bucket{le=\"50\"} 2"));
        assert!(text.contains("deepwell_render_duration_ms_count 2"));
    }
}
