use std::error::Error as StdError;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use tokio::sync::Semaphore;
use url::{Host, Url};

const MAX_IMAGE_SIZE: usize = 2 * 1024 * 1024;
const MAX_REDIRECTS: usize = 4;

pub fn logo_url(origin: &str, channel_id: &str) -> String {
    let id = utf8_percent_encode(channel_id, NON_ALPHANUMERIC);
    format!("{origin}/images/channels/{id}")
}

#[derive(Clone)]
pub struct Images {
    pub origin: String,
    client: reqwest::Client,
    slots: Arc<Semaphore>,
}

impl Images {
    pub fn new(origin: String) -> crate::Result<Self> {
        Ok(Self {
            origin,
            client: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(8))
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .dns_resolver(PublicDnsResolver)
                .build()?,
            slots: Arc::new(Semaphore::new(8)),
        })
    }

    pub async fn fetch(&self, url: Url) -> Response {
        let Ok(_slot) = self.slots.acquire().await else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        let fetched = tokio::time::timeout(Duration::from_secs(8), self.download(url));
        match fetched.await {
            Ok(response) => response,
            Err(_) => StatusCode::BAD_GATEWAY.into_response(),
        }
    }

    async fn download(&self, url: Url) -> Response {
        let mut response = match self.open(url).await {
            Ok(response) => response,
            Err(status) => return status.into_response(),
        };
        let Some(content_type) = response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|content_type| content_type.to_str().ok())
            .and_then(|content_type| image_type(content_type.split(';').next()?.trim()))
        else {
            return StatusCode::BAD_GATEWAY.into_response();
        };
        if response
            .content_length()
            .is_some_and(|size| size > MAX_IMAGE_SIZE as u64)
        {
            return StatusCode::BAD_GATEWAY.into_response();
        }
        let mut image = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if chunk.len() <= MAX_IMAGE_SIZE - image.len() => {
                    image.extend_from_slice(&chunk);
                }
                Ok(None) if !image.is_empty() => break,
                _ => return StatusCode::BAD_GATEWAY.into_response(),
            }
        }

        (
            [
                (header::CONTENT_TYPE, content_type),
                (header::CACHE_CONTROL, "public, max-age=3600"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "default-src 'none'; sandbox",
                ),
            ],
            image,
        )
            .into_response()
    }

    async fn open(&self, mut url: Url) -> Result<reqwest::Response, StatusCode> {
        for hop in 0..=MAX_REDIRECTS {
            if !logo_allowed(&url) {
                return Err(StatusCode::NOT_FOUND);
            }
            let response = self.client.get(url.clone()).send().await.map_err(|error| {
                if is_blocked_address(&error) {
                    StatusCode::NOT_FOUND
                } else {
                    StatusCode::BAD_GATEWAY
                }
            })?;
            let status = response.status();
            if status.is_success() {
                return Ok(response);
            }
            if status == StatusCode::NOT_FOUND {
                return Err(status);
            }
            if !status.is_redirection() || hop == MAX_REDIRECTS {
                break;
            }
            url = response
                .headers()
                .get(header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|location| url.join(location).ok())
                .ok_or(StatusCode::BAD_GATEWAY)?;
        }
        Err(StatusCode::BAD_GATEWAY)
    }
}

#[derive(Debug)]
struct BlockedAddress;

impl fmt::Display for BlockedAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("logo host resolved to a non-public IP address")
    }
}

impl StdError for BlockedAddress {}

struct PublicDnsResolver;

impl reqwest::dns::Resolve for PublicDnsResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            // `reqwest::dns::Name` carries only the host; reqwest/hyper replaces port `0`
            // with the URI's explicit port or scheme default (80/443).
            let addrs: Vec<SocketAddr> =
                tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            if addrs.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::AddrNotAvailable,
                    "no addresses found",
                )) as _);
            }
            let public = filter_public_addrs(addrs)?;
            Ok(Box::new(public.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

fn filter_public_addrs(mut addrs: Vec<SocketAddr>) -> Result<Vec<SocketAddr>, BlockedAddress> {
    addrs.retain(|addr| is_public_ip(addr.ip()));
    if addrs.is_empty() {
        Err(BlockedAddress)
    } else {
        Ok(addrs)
    }
}

fn is_blocked_address(error: &reqwest::Error) -> bool {
    let mut source = error.source();
    while let Some(err) = source {
        if err.is::<BlockedAddress>() {
            return true;
        }
        source = err.source();
    }
    false
}

fn logo_allowed(url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return false;
    }
    match url.host() {
        Some(Host::Domain(_)) => true,
        Some(Host::Ipv4(ip)) => is_public_v4(ip),
        Some(Host::Ipv6(ip)) => is_public_v6(ip),
        None => false,
    }
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    !(
        // 0.0.0.0/8: "this network" / unspecified (RFC 1122 §3.2.1.3, RFC 6890)
        o[0] == 0
        // 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16: private-use (RFC 1918)
        || ip.is_private()
        // 100.64.0.0/10: shared address space / CGNAT (RFC 6598)
        || (o[0] == 100 && (o[1] & 0b1100_0000) == 64)
        // 127.0.0.0/8: loopback (RFC 1122 §3.2.1.3)
        || ip.is_loopback()
        // 169.254.0.0/16: link-local, including cloud metadata (RFC 3927)
        || ip.is_link_local()
        // 192.0.0.0/24: IETF protocol assignments (RFC 6890)
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        // 192.0.2.0/24, 198.51.100.0/24, 203.0.113.0/24: documentation (RFC 5737)
        || ip.is_documentation()
        // 198.18.0.0/15: benchmarking (RFC 2544)
        || (o[0] == 198 && (o[1] & 0b1111_1110) == 18)
        // 224.0.0.0/4: multicast (RFC 5771)
        || ip.is_multicast()
        // 240.0.0.0/4: reserved for future use (RFC 1112 §4) and 255.255.255.255/32 broadcast (RFC 919)
        || o[0] >= 240
    )
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    // ::ffff:0:0/96: IPv4-mapped IPv6 addresses (RFC 4291 §2.5.5.2)
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let s = ip.segments();
    // Allow only 2000::/3 global unicast (RFC 4291), excluding ::/128, ::1/128,
    // 64:ff9b::/96 (NAT64), 100::/64 (discard-only), fc00::/7 (ULA), fe80::/10 (link-local), ff00::/8 (multicast).
    (s[0] & 0xe000) == 0x2000
        // 2001::/23: IETF protocol assignments (RFC 2928 / RFC 6890), including Teredo 2001::/32 (RFC 4380) and benchmarking 2001:2::/48 (RFC 5180)
        && !(s[0] == 0x2001 && s[1] < 0x0200)
        // 2001:db8::/32: documentation (RFC 3849)
        && !(s[0] == 0x2001 && s[1] == 0x0db8)
        // 2002::/16: 6to4 IPv4-embedded tunneling (RFC 3056)
        && s[0] != 0x2002
}

fn image_type(content_type: &str) -> Option<&'static str> {
    [
        "image/png",
        "image/jpeg",
        "image/webp",
        "image/gif",
        "image/avif",
    ]
    .into_iter()
    .find(|allowed| content_type.eq_ignore_ascii_case(allowed))
}

#[cfg(test)]
#[path = "tests/images.rs"]
mod tests;
