//! Proxy-aware client IP extraction & lightweight dual-layer in-memory rate limiter.
//! Zero external crate dependencies; lazy pruning keeps memory usage tiny on `t3.micro`.

use axum::http::HeaderMap;
use chrono::Utc;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PRUNE_THRESHOLD_ENTRIES: usize = 500;
const MINUTE_WINDOW: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
struct IpRateBucket {
    minute_started: Instant,
    minute_ai_hits: u32,
    minute_auth_hits: u32,
    utc_day: String,
    anon_day_hits: u32,
}

impl IpRateBucket {
    fn new(now: Instant, today: String) -> Self {
        Self {
            minute_started: now,
            minute_ai_hits: 0,
            minute_auth_hits: 0,
            utc_day: today,
            anon_day_hits: 0,
        }
    }

    fn roll_windows(&mut self, now: Instant, today: &str) {
        if now.duration_since(self.minute_started) >= MINUTE_WINDOW {
            self.minute_started = now;
            self.minute_ai_hits = 0;
            self.minute_auth_hits = 0;
        }
        if self.utc_day != today {
            self.utc_day = today.to_string();
            self.anon_day_hits = 0;
        }
    }
}

#[derive(Clone, Default)]
pub struct IpRateLimiter {
    buckets: Arc<Mutex<HashMap<IpAddr, IpRateBucket>>>,
}

/// Privacy-friendly short FNV-1a hex hash of client IP for non-sensitive rate-limit logs.
pub fn short_ip_hash(ip: IpAddr) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in ip.to_string().as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", (hash & 0xffff_ffff) as u32)
}

/// Extracts real client IP safely:
/// - ONLY trusts `CF-Connecting-IP`, leftmost `X-Forwarded-For`, or `X-Real-IP` when
///   `peer.ip().is_loopback()` (i.e. arriving through local Caddy reverse proxy).
/// - Ignores ALL proxy headers when peer is non-loopback to prevent IP spoofing.
pub fn extract_client_ip(peer: SocketAddr, headers: &HeaderMap) -> IpAddr {
    if !peer.ip().is_loopback() {
        return peer.ip();
    }

    if let Some(cf) = headers
        .get("cf-connecting-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<IpAddr>().ok())
    {
        return cf;
    }

    if let Some(xff) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        if let Some(leftmost) = xff.split(',').next().map(str::trim) {
            if let Ok(ip) = leftmost.parse::<IpAddr>() {
                return ip;
            }
        }
    }

    if let Some(real_ip) = headers
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<IpAddr>().ok())
    {
        return real_ip;
    }

    peer.ip()
}

fn seconds_until_utc_midnight() -> u64 {
    let now = Utc::now();
    let secs_today =
        (now.format("%H").to_string().parse::<u64>().unwrap_or(0) * 3600)
            + (now.format("%M").to_string().parse::<u64>().unwrap_or(0) * 60)
            + now.format("%S").to_string().parse::<u64>().unwrap_or(0);
    86_400u64.saturating_sub(secs_today).max(1)
}

impl IpRateLimiter {
    fn maybe_prune(map: &mut HashMap<IpAddr, IpRateBucket>, now: Instant, today: &str) {
        if map.len() <= PRUNE_THRESHOLD_ENTRIES {
            return;
        }
        map.retain(|_, b| {
            b.utc_day == today || now.duration_since(b.minute_started) < Duration::from_secs(300)
        });
    }

    /// Dual-layer AI rate check:
    /// 1. Per-IP per-minute limit (blocks burst/script abuse for both logged-in and anon callers)
    /// 2. Per-IP daily limit for anonymous (no-JWT) callers (defeats `X-Aegis-Device-Id` rotation)
    /// Returns `Err(retry_after_secs)` when blocked.
    pub fn check_and_hit_ai(
        &self,
        ip: IpAddr,
        is_anon: bool,
        per_minute_limit: u32,
        anon_daily_limit: u32,
    ) -> Result<(), u64> {
        let now = Instant::now();
        let today = Utc::now().format("%Y-%m-%d").to_string();
        let Ok(mut map) = self.buckets.lock() else {
            return Ok(());
        };
        Self::maybe_prune(&mut map, now, &today);

        let bucket = map
            .entry(ip)
            .or_insert_with(|| IpRateBucket::new(now, today.clone()));
        bucket.roll_windows(now, &today);

        if per_minute_limit > 0 && bucket.minute_ai_hits >= per_minute_limit {
            let elapsed = now.duration_since(bucket.minute_started).as_secs();
            return Err(MINUTE_WINDOW.as_secs().saturating_sub(elapsed).max(1));
        }

        if is_anon && anon_daily_limit > 0 && bucket.anon_day_hits >= anon_daily_limit {
            return Err(seconds_until_utc_midnight());
        }

        bucket.minute_ai_hits = bucket.minute_ai_hits.saturating_add(1);
        if is_anon {
            bucket.anon_day_hits = bucket.anon_day_hits.saturating_add(1);
        }
        Ok(())
    }

    /// Lightweight per-IP per-minute limiter for `/v1/auth/google/exchange`.
    pub fn check_and_hit_auth(&self, ip: IpAddr, per_minute_limit: u32) -> Result<(), u64> {
        let now = Instant::now();
        let today = Utc::now().format("%Y-%m-%d").to_string();
        let Ok(mut map) = self.buckets.lock() else {
            return Ok(());
        };
        Self::maybe_prune(&mut map, now, &today);

        let bucket = map
            .entry(ip)
            .or_insert_with(|| IpRateBucket::new(now, today.clone()));
        bucket.roll_windows(now, &today);

        if per_minute_limit > 0 && bucket.minute_auth_hits >= per_minute_limit {
            let elapsed = now.duration_since(bucket.minute_started).as_secs();
            return Err(MINUTE_WINDOW.as_secs().saturating_sub(elapsed).max(1));
        }
        bucket.minute_auth_hits = bucket.minute_auth_hits.saturating_add(1);
        Ok(())
    }
}
