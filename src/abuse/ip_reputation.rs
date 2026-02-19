use dashmap::DashMap;
use std::net::IpAddr;
use std::time::{SystemTime, UNIX_EPOCH};

/// Window duration: 5 minutes.
const WINDOW_SECS: u64 = 5 * 60;

/// Absolute failure threshold: block if >= 20 failed validations in window.
const HARD_FAIL_THRESHOLD: u32 = 20;

/// Volume threshold for ratio-based blocking: need at least 10 total.
const RATIO_VOLUME_THRESHOLD: u32 = 10;

/// Failure ratio threshold: block if >= 80% of requests failed.
const RATIO_FAIL_THRESHOLD: f64 = 0.80;

/// Rate limit: max total requests per window before 429.
const RATE_LIMIT_PER_WINDOW: u32 = 100;

/// Eviction: remove entries not seen for 6 hours.
const EVICTION_SECS: u64 = 6 * 60 * 60;

/// Backoff durations in seconds: 1m, 5m, 30m, 2h (cap).
const BACKOFF_SECS: &[u64] = &[60, 300, 1800, 7200];

/// In-memory IP reputation tracker for abuse protection.
/// No database access -- purely in-memory rate limiting and blocking.
pub struct IpReputation {
    map: DashMap<IpAddr, IpState>,
}

struct IpState {
    /// Start of the current counting window (unix seconds).
    window_start: u64,
    /// Total requests in the current window.
    tasks_total: u32,
    /// Failed validation count in the current window.
    tasks_failed: u32,
    /// If set, the IP is blocked until this unix timestamp.
    blocked_until: Option<u64>,
    /// Number of times this IP has been blocked (for backoff escalation).
    block_count: u32,
    /// Last activity timestamp (unix seconds), for eviction.
    last_seen: u64,
}

/// Result of checking an IP against the reputation system.
pub enum IngressDecision {
    /// Request is allowed (202)
    Allow,
    /// IP is blocklisted (403)
    Blocked,
    /// Rate limit exceeded (429)
    RateLimited,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl IpReputation {
    pub fn new() -> Self {
        Self {
            map: DashMap::new(),
        }
    }

    /// Check if an IP is allowed to make a request. Increments the total counter.
    /// Called by ingress handlers before enqueueing a task.
    pub fn check_and_increment(&self, ip: IpAddr) -> IngressDecision {
        let now = now_secs();

        let mut entry = self.map.entry(ip).or_insert_with(|| IpState {
            window_start: now,
            tasks_total: 0,
            tasks_failed: 0,
            blocked_until: None,
            block_count: 0,
            last_seen: now,
        });

        let state = entry.value_mut();
        state.last_seen = now;

        // 1. Check if currently blocked
        if let Some(until) = state.blocked_until {
            if now < until {
                return IngressDecision::Blocked;
            }
            // Block expired -- reset for a fresh window
            state.blocked_until = None;
            state.window_start = now;
            state.tasks_total = 0;
            state.tasks_failed = 0;
        }

        // 2. Roll the window if expired
        if now - state.window_start >= WINDOW_SECS {
            state.window_start = now;
            state.tasks_total = 0;
            state.tasks_failed = 0;
        }

        // 3. Check rate limit
        if state.tasks_total >= RATE_LIMIT_PER_WINDOW {
            return IngressDecision::RateLimited;
        }

        // 4. Increment and allow
        state.tasks_total += 1;
        IngressDecision::Allow
    }

    /// Called by the worker when session validation fails for a request from this IP.
    /// May trigger a block if thresholds are exceeded.
    pub fn report_validation_failed(&self, ip: IpAddr) {
        let now = now_secs();

        let mut entry = self.map.entry(ip).or_insert_with(|| IpState {
            window_start: now,
            tasks_total: 0,
            tasks_failed: 0,
            blocked_until: None,
            block_count: 0,
            last_seen: now,
        });

        let state = entry.value_mut();
        state.last_seen = now;

        // Roll window if expired
        if now - state.window_start >= WINDOW_SECS {
            state.window_start = now;
            state.tasks_total = 0;
            state.tasks_failed = 0;
        }

        state.tasks_failed += 1;

        // Check blocking thresholds
        let should_block = state.tasks_failed >= HARD_FAIL_THRESHOLD
            || (state.tasks_total >= RATIO_VOLUME_THRESHOLD
                && state.tasks_total > 0
                && (state.tasks_failed as f64 / state.tasks_total as f64) >= RATIO_FAIL_THRESHOLD);

        if should_block {
            let backoff_idx = (state.block_count as usize).min(BACKOFF_SECS.len() - 1);
            let block_duration = BACKOFF_SECS[backoff_idx];
            state.blocked_until = Some(now + block_duration);
            state.block_count = state.block_count.saturating_add(1);

            tracing::warn!(
                ip = %ip,
                block_duration_secs = block_duration,
                block_count = state.block_count,
                failed = state.tasks_failed,
                total = state.tasks_total,
                "IP blocked due to abuse"
            );
        }
    }

    /// Called by the worker when session validation succeeds. Decays the failure counter.
    pub fn report_validation_ok(&self, ip: IpAddr) {
        if let Some(mut entry) = self.map.get_mut(&ip) {
            let state = entry.value_mut();
            state.last_seen = now_secs();
            state.tasks_failed = state.tasks_failed.saturating_sub(1);
        }
    }

    /// Remove entries not seen for 6 hours. Call periodically from a background task.
    pub fn evict_stale(&self) {
        let cutoff = now_secs().saturating_sub(EVICTION_SECS);
        self.map.retain(|_ip, state| state.last_seen > cutoff);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn test_ip() -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(192, 168, 1, 100))
    }

    #[test]
    fn allows_normal_traffic() {
        let rep = IpReputation::new();
        let ip = test_ip();

        for _ in 0..10 {
            assert!(matches!(rep.check_and_increment(ip), IngressDecision::Allow));
        }
    }

    #[test]
    fn rate_limits_at_threshold() {
        let rep = IpReputation::new();
        let ip = test_ip();

        for _ in 0..RATE_LIMIT_PER_WINDOW {
            assert!(matches!(rep.check_and_increment(ip), IngressDecision::Allow));
        }

        // Next request should be rate limited
        assert!(matches!(
            rep.check_and_increment(ip),
            IngressDecision::RateLimited
        ));
    }

    #[test]
    fn blocks_after_hard_fail_threshold() {
        let rep = IpReputation::new();
        let ip = test_ip();

        // Simulate some requests so total > 0
        for _ in 0..HARD_FAIL_THRESHOLD {
            rep.check_and_increment(ip);
        }

        // Report enough failures to trigger hard block
        for _ in 0..HARD_FAIL_THRESHOLD {
            rep.report_validation_failed(ip);
        }

        // Should now be blocked
        assert!(matches!(
            rep.check_and_increment(ip),
            IngressDecision::Blocked
        ));
    }

    #[test]
    fn blocks_on_high_failure_ratio() {
        let rep = IpReputation::new();
        let ip = test_ip();

        // Send 10 requests
        for _ in 0..10 {
            rep.check_and_increment(ip);
        }

        // Fail 9 of them (90% > 80% threshold, and total >= 10)
        for _ in 0..9 {
            rep.report_validation_failed(ip);
        }

        // Should be blocked now
        assert!(matches!(
            rep.check_and_increment(ip),
            IngressDecision::Blocked
        ));
    }

    #[test]
    fn decay_reduces_failure_count() {
        let rep = IpReputation::new();
        let ip = test_ip();

        // Add some requests
        for _ in 0..5 {
            rep.check_and_increment(ip);
        }

        // Add some failures
        for _ in 0..3 {
            rep.report_validation_failed(ip);
        }

        // Decay
        rep.report_validation_ok(ip);
        rep.report_validation_ok(ip);

        // Check that failures decreased (we can verify via internal state)
        let entry = rep.map.get(&ip).unwrap();
        assert_eq!(entry.tasks_failed, 1);
    }

    #[test]
    fn eviction_removes_stale_entries() {
        let rep = IpReputation::new();
        let ip = test_ip();

        // Insert an entry
        rep.check_and_increment(ip);
        assert_eq!(rep.map.len(), 1);

        // Manually set last_seen to 7 hours ago
        if let Some(mut entry) = rep.map.get_mut(&ip) {
            entry.last_seen = now_secs() - (7 * 60 * 60);
        }

        rep.evict_stale();
        assert_eq!(rep.map.len(), 0);
    }

    #[test]
    fn different_ips_are_independent() {
        let rep = IpReputation::new();
        let ip1 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1));
        let ip2 = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));

        // Rate-limit ip1
        for _ in 0..RATE_LIMIT_PER_WINDOW {
            rep.check_and_increment(ip1);
        }

        // ip2 should still be allowed
        assert!(matches!(rep.check_and_increment(ip2), IngressDecision::Allow));
        // ip1 should be rate limited
        assert!(matches!(
            rep.check_and_increment(ip1),
            IngressDecision::RateLimited
        ));
    }
}
