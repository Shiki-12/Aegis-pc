//! Outbound request safety for admin-configured AI providers.
//! Provider URLs must be public `https://` endpoints (plain `http://` only on loopback and only when
//! `ALLOW_PRIVATE_PROVIDER_URLS` is set for local development). The provider HTTP client never follows
//! redirects and resolves DNS through a filter that drops private, loopback and link-local addresses,
//! so a hostname cannot be rebound to an internal address between validation and connection.

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use url::{Host, Url};

pub const MAX_CHAT_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_MODELS_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_SMALL_RESPONSE_BYTES: usize = 64 * 1024;

fn blocked_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || a == 0
        || a >= 240
        // Carrier-grade NAT 100.64.0.0/10, IETF protocol assignments 192.0.0.0/24, benchmarking 198.18.0.0/15.
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0 && ip.octets()[2] == 0)
        || (a == 198 && (b == 18 || b == 19))
}

/// True for any address a provider must never be reached on.
pub fn is_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => blocked_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return blocked_v4(mapped);
            }
            let seg = v6.segments();
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // Unique local fc00::/7, link local fe80::/10, deprecated site local fec0::/10.
                || (seg[0] & 0xfe00) == 0xfc00
                || (seg[0] & 0xffc0) == 0xfe80
                || (seg[0] & 0xffc0) == 0xfec0
                // NAT64 well-known prefix 64:ff9b::/96 and documentation 2001:db8::/32.
                || (seg[0] == 0x0064 && seg[1] == 0xff9b)
                || (seg[0] == 0x2001 && seg[1] == 0x0db8)
                // IPv4-compatible ::a.b.c.d (deprecated) is judged by its embedded address.
                || (seg[..6].iter().all(|s| *s == 0)
                    && blocked_v4(Ipv4Addr::new(
                        (seg[6] >> 8) as u8,
                        (seg[6] & 0xff) as u8,
                        (seg[7] >> 8) as u8,
                        (seg[7] & 0xff) as u8,
                    ))
                    && seg[6] != 0)
        }
    }
}

fn is_loopback_host(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        None => false,
    }
}

/// Validates scheme, credentials and literal hosts. Hostnames are additionally checked by the
/// filtering DNS resolver at connection time.
pub fn validate_provider_url(raw: &str, allow_private: bool) -> Result<Url, String> {
    let trimmed = raw.trim();
    if trimmed.len() > 2048 {
        return Err("baseUrl is too long.".to_string());
    }
    let url = Url::parse(trimmed).map_err(|_| "baseUrl must be a valid absolute URL.".to_string())?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("baseUrl must not contain credentials.".to_string());
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("baseUrl must not contain a query string or fragment.".to_string());
    }
    let loopback_dev = allow_private && is_loopback_host(&url);
    match url.scheme() {
        "https" => {}
        "http" if loopback_dev => {}
        _ => return Err("baseUrl must use https://.".to_string()),
    }
    if allow_private {
        return Ok(url);
    }
    match url.host() {
        Some(Host::Ipv4(ip)) if is_blocked_ip(IpAddr::V4(ip)) => {
            Err("baseUrl must point to a public host.".to_string())
        }
        Some(Host::Ipv6(ip)) if is_blocked_ip(IpAddr::V6(ip)) => {
            Err("baseUrl must point to a public host.".to_string())
        }
        Some(Host::Domain(name)) => {
            let lower = name.to_ascii_lowercase();
            if lower == "localhost"
                || lower.ends_with(".localhost")
                || lower.ends_with(".local")
                || lower.ends_with(".internal")
                || !lower.contains('.')
            {
                Err("baseUrl must point to a public host.".to_string())
            } else {
                Ok(url)
            }
        }
        Some(_) => Ok(url),
        None => Err("baseUrl must include a host.".to_string()),
    }
}

/// DNS resolver that refuses to return non-public addresses unless private providers are allowed.
#[derive(Debug, Clone)]
pub struct PublicOnlyResolver {
    pub allow_private: bool,
}

impl Resolve for PublicOnlyResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let allow_private = self.allow_private;
        Box::pin(async move {
            let host = name.as_str().to_string();
            let resolved = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let addrs: Vec<SocketAddr> = resolved
                .filter(|addr| allow_private || !is_blocked_ip(addr.ip()))
                .collect();
            if addrs.is_empty() {
                return Err("provider host resolved to a blocked address".into());
            }
            let iter: Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

pub fn build_provider_client(allow_private: bool) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(45))
        .connect_timeout(std::time::Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(PublicOnlyResolver { allow_private })
        .build()
        .expect("failed to initialize provider HTTP client")
}

/// Reads a response body with a hard byte cap, so a hostile or broken provider cannot exhaust memory.
pub async fn read_body_capped(mut resp: reqwest::Response, max_bytes: usize) -> Result<Vec<u8>, String> {
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            return Err("Provider response exceeded the size limit.".to_string());
        }
    }
    let mut out: Vec<u8> = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                if out.len() + chunk.len() > max_bytes {
                    return Err("Provider response exceeded the size limit.".to_string());
                }
                out.extend_from_slice(&chunk);
            }
            Ok(None) => return Ok(out),
            Err(_) => return Err("Provider response could not be read.".to_string()),
        }
    }
}

pub async fn read_json_capped(resp: reqwest::Response, max_bytes: usize) -> Result<serde_json::Value, String> {
    let bytes = read_body_capped(resp, max_bytes).await?;
    serde_json::from_slice(&bytes).map_err(|_| "Provider returned invalid JSON.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_private_loopback_link_local_and_metadata_addresses() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "198.18.0.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
        ] {
            assert!(is_blocked_ip(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["8.8.8.8", "1.1.1.1", "2606:4700::1111"] {
            assert!(!is_blocked_ip(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn provider_urls_must_be_public_https() {
        assert!(validate_provider_url("https://api.openai.com/v1", false).is_ok());
        for bad in [
            "http://api.openai.com/v1",
            "https://169.254.169.254/latest",
            "https://127.0.0.1/v1",
            "https://[::1]/v1",
            "https://10.0.0.5/v1",
            "https://localhost/v1",
            "https://metadata.google.internal/v1",
            "https://intranet/v1",
            "https://user:pass@api.openai.com/v1",
            "https://api.openai.com/v1?key=abc",
            "file:///etc/passwd",
            "ftp://example.com",
        ] {
            assert!(validate_provider_url(bad, false).is_err(), "{bad}");
        }
        // Local development escape hatch: loopback http only.
        assert!(validate_provider_url("http://127.0.0.1:8080", true).is_ok());
        assert!(validate_provider_url("http://10.0.0.5:8080", true).is_err());
    }
}
