use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// Holds the raw counters — lives inside a Mutex, never shared directly.
#[derive(Debug)]
struct Stats {
    total_requests: u64,
    total_errors: u64,
    total_latency_ms: f64, // running sum, we compute the avg on the fly
}

/// What we serialize to JSON for the /proxy-stats endpoint.
#[derive(Serialize, Deserialize)]
pub struct StatsSnapshot {
    pub total_requests: u64,
    pub total_errors: u64,
    pub average_latency_ms: f64,
}

impl Stats {
    fn new() -> Self {
        Stats {
            total_requests: 0,
            total_errors: 0,
            total_latency_ms: 0.0,
        }
    }

    fn record_request(&mut self, latency_ms: f64, is_error: bool) {
        self.total_requests += 1;
        self.total_latency_ms += latency_ms;
        if is_error {
            self.total_errors += 1;
        }
    }

    fn snapshot(&self) -> StatsSnapshot {
        let average_latency_ms = if self.total_requests > 0 {
            self.total_latency_ms / self.total_requests as f64
        } else {
            0.0
        };

        StatsSnapshot {
            total_requests: self.total_requests,
            total_errors: self.total_errors,
            average_latency_ms,
        }
    }
}

/// Thread-safe wrapper around Stats using Arc<Mutex<>>.
/// Clone is cheap here — it just bumps a reference count.
#[derive(Debug, Clone)]
pub struct SharedStats {
    inner: Arc<Mutex<Stats>>,
}

impl SharedStats {
    pub fn new() -> Self {
        SharedStats {
            inner: Arc::new(Mutex::new(Stats::new())),
        }
    }

    /// Record a completed request with its latency and whether it errored.
    pub fn record(&self, latency_ms: f64, is_error: bool) {
        let mut stats = self.inner.lock().expect("stats mutex poisoned");
        stats.record_request(latency_ms, is_error);
    }

    /// Returns pretty-printed JSON of the current stats.
    pub fn to_json(&self) -> String {
        let stats = self.inner.lock().expect("stats mutex poisoned");
        let snapshot = stats.snapshot();
        serde_json::to_string_pretty(&snapshot).unwrap_or_else(|_| "{}".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new_stats_are_zero() {
        let stats = SharedStats::new();
        let json = stats.to_json();
        let snapshot: StatsSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(snapshot.total_requests, 0);
        assert_eq!(snapshot.total_errors, 0);
        assert_eq!(snapshot.average_latency_ms, 0.0);
    }

    #[test]
    fn test_record_successful_request() {
        let stats = SharedStats::new();
        stats.record(100.0, false);
        stats.record(200.0, false);

        let json = stats.to_json();
        let snapshot: StatsSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(snapshot.total_requests, 2);
        assert_eq!(snapshot.total_errors, 0);
        assert_eq!(snapshot.average_latency_ms, 150.0);
    }

    #[test]
    fn test_record_error_request() {
        let stats = SharedStats::new();
        stats.record(50.0, false);
        stats.record(150.0, true);

        let json = stats.to_json();
        let snapshot: StatsSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(snapshot.total_requests, 2);
        assert_eq!(snapshot.total_errors, 1);
        assert_eq!(snapshot.average_latency_ms, 100.0);
    }
}
