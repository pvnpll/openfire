use std::time::Duration;

use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};

/// Parsed GitHub API rate-limit status extracted from response headers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubRateLimit {
    pub limit: u32,
    pub remaining: u32,
    pub reset_epoch: Option<u64>,
    pub resource: Option<String>,
}

impl GitHubRateLimit {
    /// Extracts standard `x-ratelimit-*` headers if present.
    #[must_use]
    pub fn from_headers(headers: &HeaderMap) -> Option<Self> {
        let limit = parse_header_u32(headers, "x-ratelimit-limit")?;
        let remaining = parse_header_u32(headers, "x-ratelimit-remaining")?;
        let reset_epoch = parse_header_u64(headers, "x-ratelimit-reset");
        let resource = headers
            .get("x-ratelimit-resource")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        Some(Self {
            limit,
            remaining,
            reset_epoch,
            resource,
        })
    }

    /// Returns `true` when remaining quota has hit zero or the caller's safety threshold.
    #[must_use]
    pub const fn is_exhausted(&self, reserve: u32) -> bool {
        self.remaining <= reserve
    }
}

/// Parses `retry-after` seconds header when GitHub asks clients to back off.
#[must_use]
pub fn parse_retry_after_secs(headers: &HeaderMap) -> Option<u64> {
    parse_header_u64(headers, "retry-after")
}

fn parse_header_u32(headers: &HeaderMap, key: &str) -> Option<u32> {
    headers.get(key)?.to_str().ok()?.trim().parse::<u32>().ok()
}

fn parse_header_u64(headers: &HeaderMap, key: &str) -> Option<u64> {
    headers.get(key)?.to_str().ok()?.trim().parse::<u64>().ok()
}

/// Exponential backoff configuration for transient GitHub errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_retries: u32,
    pub base_delay: Duration,
    pub max_delay: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 2,
            base_delay: Duration::from_millis(250),
            max_delay: Duration::from_secs(5),
        }
    }
}

impl RetryPolicy {
    /// Computes wait duration for `attempt` (`0`-indexed), respecting explicit `Retry-After`.
    #[must_use]
    pub fn delay_for(&self, attempt: u32, retry_after_secs: Option<u64>) -> Duration {
        if let Some(secs) = retry_after_secs {
            return Duration::from_secs(secs).min(self.max_delay);
        }
        let multiplier = 1_u32.checked_shl(attempt.min(10)).unwrap_or(1024);
        self.base_delay
            .saturating_mul(multiplier)
            .min(self.max_delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn parses_rate_limit_and_retry_after_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("x-ratelimit-limit", HeaderValue::from_static("5000"));
        headers.insert("x-ratelimit-remaining", HeaderValue::from_static("4987"));
        headers.insert("x-ratelimit-reset", HeaderValue::from_static("1764700000"));
        headers.insert("x-ratelimit-resource", HeaderValue::from_static("core"));
        headers.insert("retry-after", HeaderValue::from_static("3"));

        let rl = GitHubRateLimit::from_headers(&headers).expect("rate limit parsed");
        assert_eq!(rl.limit, 5000);
        assert_eq!(rl.remaining, 4987);
        assert_eq!(rl.reset_epoch, Some(1_764_700_000));
        assert_eq!(rl.resource.as_deref(), Some("core"));
        assert!(!rl.is_exhausted(10));
        assert_eq!(parse_retry_after_secs(&headers), Some(3));
    }

    #[test]
    fn delay_for_respects_retry_after_and_max_cap() {
        let policy = RetryPolicy {
            max_retries: 3,
            base_delay: Duration::from_millis(100),
            max_delay: Duration::from_secs(2),
        };

        assert_eq!(policy.delay_for(0, None), Duration::from_millis(100));
        assert_eq!(policy.delay_for(1, None), Duration::from_millis(200));
        assert_eq!(policy.delay_for(2, None), Duration::from_millis(400));
        assert_eq!(policy.delay_for(0, Some(1)), Duration::from_secs(1));
        assert_eq!(policy.delay_for(0, Some(60)), Duration::from_secs(2));
    }
}
