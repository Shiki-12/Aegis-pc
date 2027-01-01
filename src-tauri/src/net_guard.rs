//! LAN exposure guard for Fleet and Remote Monitor listeners.
//! Services still bind all local NICs so LAN discovery keeps working, but
//! non-LAN / unexpected peers are rejected before any handler logic runs.

use axum::{
    extract::{ConnectInfo, Request},
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::{Duration, Instant};

/// Consecutive secret failures allowed before a lockout starts.
pub const MAX_SECRET_FAILURES: u32 = 5;
/// How long PIN / Join Code checks stay locked after too many failures.
pub const SECRET_LOCKOUT_SECS: u64 = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerPolicy {
    /// Loopback, RFC1918, and IPv4/IPv6 link-local. Used by Fleet LAN monitor.
    FleetLan,
    /// Fleet LAN plus Tailscale CGNAT (`100.64.0.0/10`) for Remote Monitor.
    RemoteAccess,
}

/// True for addresses that belong on a local LAN, loopback, or link-local hop.
pub fn is_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_lan_ipv4(v4),
        IpAddr::V6(v6) => is_lan_ipv6(v6),
    }
}

pub fn is_lan_ipv4(ip: Ipv4Addr) -> bool {
    ip.is_loopback() || ip.is_private() || ip.is_link_local()
}

pub fn is_tailscale_ipv4(ip: Ipv4Addr) -> bool {
    let oct = ip.octets();
    oct[0] == 100 && (64..=127).contains(&oct[1])
}

fn is_lan_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unicast_link_local() {
        return true;
    }
    // Unique local addresses (fc00::/7).
    (ip.octets()[0] & 0xfe) == 0xfc
}

pub fn allow_peer(ip: IpAddr, policy: PeerPolicy) -> bool {
    if is_lan_ip(ip) {
        return true;
    }
    match policy {
        PeerPolicy::FleetLan => false,
        PeerPolicy::RemoteAccess => match ip {
            IpAddr::V4(v4) => is_tailscale_ipv4(v4),
            IpAddr::V6(_) => false,
        },
    }
}

pub fn allow_fleet_peer(ip: IpAddr) -> bool {
    allow_peer(ip, PeerPolicy::FleetLan)
}

pub fn allow_remote_peer(ip: IpAddr) -> bool {
    allow_peer(ip, PeerPolicy::RemoteAccess)
}

/// Unspecified bind is required so every LAN NIC can accept Fleet / Remote traffic.
/// Peer filtering (`allow_*_peer`) is what actually blocks unexpected exposure.
pub fn lan_service_bind_ipv4() -> Ipv4Addr {
    Ipv4Addr::UNSPECIFIED
}

pub fn forbidden_peer_response() -> Response {
    (
        StatusCode::FORBIDDEN,
        axum::Json(serde_json::json!({
            "ok": false,
            "error": "Requests from outside the local network are rejected."
        })),
    )
        .into_response()
}

pub async fn fleet_lan_middleware(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    if !allow_fleet_peer(addr.ip()) {
        return forbidden_peer_response();
    }
    next.run(req).await
}

pub async fn remote_lan_middleware(
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    if !allow_remote_peer(addr.ip()) {
        return forbidden_peer_response();
    }
    next.run(req).await
}

/// Tracks consecutive authentication failures and applies a timed lockout.
#[derive(Debug, Clone)]
pub struct AttemptLimiter {
    max_failures: u32,
    lockout: Duration,
    failures: u32,
    locked_until: Option<Instant>,
}

impl Default for AttemptLimiter {
    fn default() -> Self {
        Self::new(MAX_SECRET_FAILURES, Duration::from_secs(SECRET_LOCKOUT_SECS))
    }
}

impl AttemptLimiter {
    pub fn new(max_failures: u32, lockout: Duration) -> Self {
        Self {
            max_failures: max_failures.max(1),
            lockout,
            failures: 0,
            locked_until: None,
        }
    }

    pub fn is_locked_at(&self, now: Instant) -> bool {
        self.locked_until.map(|until| now < until).unwrap_or(false)
    }

    pub fn is_locked(&self) -> bool {
        self.is_locked_at(Instant::now())
    }

    pub fn record_success(&mut self) {
        self.failures = 0;
        self.locked_until = None;
    }

    /// Records a failure. Returns `true` when this failure triggers (or continues) lockout.
    pub fn record_failure_at(&mut self, now: Instant) -> bool {
        if self.is_locked_at(now) {
            return true;
        }
        if let Some(until) = self.locked_until {
            if now >= until {
                self.failures = 0;
                self.locked_until = None;
            }
        }
        self.failures = self.failures.saturating_add(1);
        if self.failures >= self.max_failures {
            self.locked_until = Some(now + self.lockout);
            self.failures = 0;
            return true;
        }
        false
    }

    pub fn record_failure(&mut self) -> bool {
        self.record_failure_at(Instant::now())
    }
}

/// Constant-time equality for secrets that may differ in length.
pub fn constant_time_bytes_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        let dummy = vec![0u8; a.len().max(1)];
        let _ = constant_time_eq::constant_time_eq(a, &dummy[..a.len().max(1).min(dummy.len())]);
        return false;
    }
    constant_time_eq::constant_time_eq(a, b)
}

pub fn constant_time_str_eq(a: &str, b: &str) -> bool {
    constant_time_bytes_eq(a.as_bytes(), b.as_bytes())
}

/// Compare two ASCII digit secrets of a fixed width without leaking match position.
pub fn constant_time_digit_eq(expected: &str, provided: &str, width: usize) -> bool {
    let mut left = vec![0u8; width];
    let mut right = vec![0u8; width];
    let exp = expected.as_bytes();
    let got = provided.as_bytes();
    for i in 0..width {
        left[i] = *exp.get(i).unwrap_or(&0);
        right[i] = *got.get(i).unwrap_or(&0);
    }
    let lens_ok = expected.len() == width && provided.len() == width;
    constant_time_eq::constant_time_eq(&left, &right) && lens_ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::time::{Duration, Instant};

    #[test]
    fn lan_policy_accepts_private_and_rejects_public() {
        assert!(allow_fleet_peer(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))));
        assert!(allow_fleet_peer(IpAddr::V4(Ipv4Addr::LOCALHOST)));
        assert!(allow_fleet_peer(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 8))));
        assert!(!allow_fleet_peer(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8))));
        assert!(!allow_fleet_peer(IpAddr::V4(Ipv4Addr::new(100, 64, 1, 2))));
        assert!(allow_remote_peer(IpAddr::V4(Ipv4Addr::new(100, 64, 1, 2))));
        assert!(!allow_remote_peer(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));
        assert!(allow_fleet_peer(IpAddr::V6(Ipv6Addr::LOCALHOST)));
    }

    #[test]
    fn attempt_limiter_locks_out_after_max_failures() {
        let mut limiter = AttemptLimiter::new(5, Duration::from_secs(60));
        let t0 = Instant::now();
        for _ in 0..4 {
            assert!(!limiter.record_failure_at(t0));
            assert!(!limiter.is_locked_at(t0));
        }
        assert!(limiter.record_failure_at(t0));
        assert!(limiter.is_locked_at(t0 + Duration::from_secs(10)));
        assert!(!limiter.is_locked_at(t0 + Duration::from_secs(61)));
        limiter.record_success();
        assert!(!limiter.is_locked_at(t0));
    }

    #[test]
    fn constant_time_digit_compare_requires_full_width() {
        assert!(constant_time_digit_eq("123456", "123456", 6));
        assert!(!constant_time_digit_eq("123456", "123457", 6));
        assert!(!constant_time_digit_eq("123456", "12345", 6));
        assert!(!constant_time_str_eq("abc", "abcd"));
        assert!(constant_time_str_eq("token", "token"));
    }
}
