//! Proxy-aware client IP extraction & lightweight dual-layer in-memory rate limiter.
//! Zero external crate dependencies; lazy pruning keeps memory usage tiny on `t3.micro`.

use axum::http::HeaderMap;
use chrono::Utc;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PRUNE_THRESHOLD_ENTRIES: usize = 500;
/// Hard memory ceiling for the limiter table on a 1 GB instance.
const MAX_TRACKED_KEYS: usize = 50_000;
const MINUTE_WINDOW: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
struct IpRateBucket {
    minute_started: Instant,
    minute_ai_hits: u32,
    minute_auth_hits: u32,
    minute_client_hits: u32,
    utc_day: String,
    anon_day_hits: u32,
}

impl IpRateBucket {
    fn new(now: Instant, today: String) -> Self {
        Self {
            minute_started: now,
            minute_ai_hits: 0,
            minute_auth_hits: 0,
            minute_client_hits: 0,
            utc_day: today,
            anon_day_hits: 0,
        }
    }

    fn roll_windows(&mut self, now: Instant, today: &str) {
        if now.duration_since(self.minute_started) >= MINUTE_WINDOW {
            self.minute_started = now;
            self.minute_ai_hits = 0;
            self.minute_auth_hits = 0;
            self.minute_client_hits = 0;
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

/// Cloudflare edge ranges (https://www.cloudflare.com/ips/, fetched 2027-01-01).
const CLOUDFLARE_V4: &[(&str, u32)] = &[
    ("173.245.48.0", 20),
    ("103.21.244.0", 22),
    ("103.22.200.0", 22),
    ("103.31.4.0", 22),
    ("141.101.64.0", 18),
    ("108.162.192.0", 18),
    ("190.93.240.0", 20),
    ("188.114.96.0", 20),
    ("197.234.240.0", 22),
    ("198.41.128.0", 17),
    ("162.158.0.0", 15),
    ("104.16.0.0", 13),
    ("104.24.0.0", 14),
    ("172.64.0.0", 13),
    ("131.0.72.0", 22),
];
const CLOUDFLARE_V6: &[(&str, u32)] = &[
    ("2400:cb00::", 32),
    ("2606:4700::", 32),
    ("2803:f800::", 32),
    ("2405:b500::", 32),
    ("2405:8100::", 32),
    ("2a06:98c0::", 29),
    ("2c0f:f248::", 32),
];

pub fn is_cloudflare_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let addr = u32::from(v4);
            CLOUDFLARE_V4.iter().any(|(net, bits)| {
                let mask = if *bits == 0 { 0 } else { u32::MAX << (32 - bits) };
                net.parse::<std::net::Ipv4Addr>()
                    .map(|n| (u32::from(n) & mask) == (addr & mask))
                    .unwrap_or(false)
            })
        }
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_cloudflare_ip(IpAddr::V4(mapped));
            }
            let addr = u128::from(v6);
            CLOUDFLARE_V6.iter().any(|(net, bits)| {
                let mask = if *bits == 0 { 0 } else { u128::MAX << (128 - bits) };
                net.parse::<std::net::Ipv6Addr>()
                    .map(|n| (u128::from(n) & mask) == (addr & mask))
                    .unwrap_or(false)
            })
        }
    }
}

fn header_ip(headers: &HeaderMap, name: &str) -> Option<IpAddr> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<IpAddr>().ok())
}

/// Extracts the real client IP without trusting anything the caller can write:
/// - Proxy headers are read ONLY when the TCP peer is loopback (the local Caddy reverse proxy).
/// - The edge address is the RIGHTMOST `X-Forwarded-For` entry, which Caddy appends itself; anything
///   the client put to its left is ignored.
/// - `CF-Connecting-IP` is honoured only when that edge address belongs to Cloudflare, so a caller
///   reaching the origin directly cannot pick its own IP.
/// - `X-Real-IP` and non-loopback peers never influence the result.
pub fn extract_client_ip(peer: SocketAddr, headers: &HeaderMap) -> IpAddr {
    if !peer.ip().is_loopback() {
        return peer.ip();
    }

    let edge = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|xff| xff.rsplit(',').next())
        .and_then(|s| s.trim().parse::<IpAddr>().ok());

    match edge {
        Some(edge_ip) if is_cloudflare_ip(edge_ip) => {
            header_ip(headers, "cf-connecting-ip").unwrap_or(edge_ip)
        }
        Some(edge_ip) => edge_ip,
        // Direct loopback call with no proxy headers (health checks, local tooling).
        None => peer.ip(),
    }
}

/// Rate-limit key: IPv4 stays exact, IPv6 is grouped by /64 so one subscriber cannot rotate addresses.
pub fn rate_limit_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) if v6.to_ipv4_mapped().is_none() => {
            let mut octets = v6.octets();
            octets[8..].fill(0);
            IpAddr::V6(std::net::Ipv6Addr::from(octets))
        }
        IpAddr::V6(v6) => IpAddr::V4(v6.to_ipv4_mapped().unwrap_or(std::net::Ipv4Addr::UNSPECIFIED)),
        other => other,
    }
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
            (b.utc_day == today && b.anon_day_hits > 0)
                || now.duration_since(b.minute_started) < Duration::from_secs(300)
        });
    }

    /// Returns the bucket for `ip`, or `None` when the table is full even after pruning.
    fn bucket_for<'a>(
        map: &'a mut HashMap<IpAddr, IpRateBucket>,
        ip: IpAddr,
        now: Instant,
        today: &str,
    ) -> Option<&'a mut IpRateBucket> {
        let key = rate_limit_key(ip);
        Self::maybe_prune(map, now, today);
        if !map.contains_key(&key) && map.len() >= MAX_TRACKED_KEYS {
            return None;
        }
        Some(
            map.entry(key)
                .or_insert_with(|| IpRateBucket::new(now, today.to_string())),
        )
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
        let Some(bucket) = Self::bucket_for(&mut map, ip, now, &today) else {
            return Err(MINUTE_WINDOW.as_secs());
        };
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
        let Some(bucket) = Self::bucket_for(&mut map, ip, now, &today) else {
            return Err(MINUTE_WINDOW.as_secs());
        };
        bucket.roll_windows(now, &today);

        if per_minute_limit > 0 && bucket.minute_auth_hits >= per_minute_limit {
            let elapsed = now.duration_since(bucket.minute_started).as_secs();
            return Err(MINUTE_WINDOW.as_secs().saturating_sub(elapsed).max(1));
        }
        bucket.minute_auth_hits = bucket.minute_auth_hits.saturating_add(1);
        Ok(())
    }

    /// Per-IP per-minute limiter for the unauthenticated attestation handshake endpoints.
    pub fn check_and_hit_client(&self, ip: IpAddr, per_minute_limit: u32) -> Result<(), u64> {
        let now = Instant::now();
        let today = Utc::now().format("%Y-%m-%d").to_string();
        let Ok(mut map) = self.buckets.lock() else {
            return Ok(());
        };
        let Some(bucket) = Self::bucket_for(&mut map, ip, now, &today) else {
            return Err(MINUTE_WINDOW.as_secs());
        };
        bucket.roll_windows(now, &today);
        if per_minute_limit > 0 && bucket.minute_client_hits >= per_minute_limit {
            let elapsed = now.duration_since(bucket.minute_started).as_secs();
            return Err(MINUTE_WINDOW.as_secs().saturating_sub(elapsed).max(1));
        }
        bucket.minute_client_hits = bucket.minute_client_hits.saturating_add(1);
        Ok(())
    }
}
