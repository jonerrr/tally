use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::http::StatusCode;
use reqwest::dns::{Name, Resolve};
use tokio::net::TcpListener;

use super::*;

impl Images {
    pub(crate) fn with_test_origin(mut self, address: SocketAddr) -> Self {
        self.client = reqwest::Client::builder()
            .no_proxy()
            .resolve("logos.test", address)
            .build()
            .unwrap();
        self
    }
}

#[test]
fn is_public_ip_rejects_private_special_and_mapped_ranges() {
    for public in [
        "1.1.1.1",
        "8.8.8.8",
        "9.9.9.9",
        "99.255.255.255",
        "100.63.255.255",
        "100.128.0.1",
        "172.15.255.255",
        "172.32.0.1",
        "192.0.1.1",
        "192.167.255.255",
        "192.169.0.1",
        "198.17.255.255",
        "198.20.0.1",
        "223.255.255.255",
        "2606:4700:4700::1111",
        "2001:4860:4860::8888",
        "::ffff:8.8.8.8",
    ] {
        let ip: IpAddr = public.parse().unwrap();
        assert!(is_public_ip(ip), "expected {public} to be public");
    }

    for non_public in [
        "0.0.0.0",
        "0.10.0.1",
        "10.0.0.1",
        "100.64.0.1",
        "100.127.255.254",
        "127.0.0.1",
        "127.1.2.3",
        "169.254.169.254",
        "172.16.0.1",
        "172.31.255.254",
        "192.0.0.1",
        "192.0.2.1",
        "192.168.1.1",
        "198.18.0.1",
        "198.19.255.254",
        "198.51.100.1",
        "203.0.113.1",
        "224.0.0.1",
        "240.0.0.1",
        "255.255.255.255",
        "::",
        "::1",
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "::ffff:169.254.169.254",
        "::ffff:192.168.1.1",
        "64:ff9b::1.2.3.4",
        "100::1",
        "2001::1",
        "2001:2::1",
        "2001:db8::1",
        "2002:c000:0201::1",
        "fc00::1",
        "fd12:3456:789a::1",
        "fe80::1",
        "ff02::1",
    ] {
        let ip: IpAddr = non_public.parse().unwrap();
        assert!(!is_public_ip(ip), "expected {non_public} to be blocked");
    }
}

#[test]
fn logo_allowed_accepts_public_http_urls_and_rejects_unsafe_urls() {
    for allowed in [
        "https://cdn.example/logo.png",
        "http://cdn.example:8080/logo.png",
        "https://1.1.1.1/logo.png",
        "http://[2606:4700:4700::1111]/logo.png",
    ] {
        let url = Url::parse(allowed).unwrap();
        assert!(logo_allowed(&url), "expected {allowed} to be allowed");
    }

    for blocked in [
        "ftp://cdn.example/logo.png",
        "file:///etc/passwd",
        "https://user@cdn.example/logo.png",
        "https://user:pass@cdn.example/logo.png",
        "http://127.0.0.1/logo.png",
        "http://10.0.0.5/logo.png",
        "http://169.254.169.254/latest/meta-data/",
        "http://192.168.1.1/logo.png",
        "http://100.64.0.1/logo.png",
        "http://[::1]/logo.png",
        "http://[fd00::1]/logo.png",
        "http://[fe80::1]/logo.png",
        "http://[::ffff:127.0.0.1]/logo.png",
    ] {
        let url = Url::parse(blocked).unwrap();
        assert!(!logo_allowed(&url), "expected {blocked} to be blocked");
    }
}

#[test]
fn filter_public_addrs_keeps_public_entries_and_errors_when_none_remain() {
    let private_addr: SocketAddr = "10.0.0.1:80".parse().unwrap();
    let loopback_addr: SocketAddr = "127.0.0.1:80".parse().unwrap();
    let public_addr: SocketAddr = "93.184.216.34:443".parse().unwrap();

    let mixed = filter_public_addrs(vec![private_addr, public_addr, loopback_addr]).unwrap();
    assert_eq!(mixed, vec![public_addr]);

    assert!(filter_public_addrs(vec![private_addr, loopback_addr]).is_err());
}

#[tokio::test]
async fn fetch_blocks_loopback_ip_and_localhost_without_connecting() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepted = Arc::new(AtomicBool::new(false));
    let accepted_flag = accepted.clone();
    let server = tokio::spawn(async move {
        if let Ok((_stream, _)) = listener.accept().await {
            accepted_flag.store(true, Ordering::SeqCst);
        }
    });

    let images = Images::new("http://tuner.example:5004".into()).unwrap();

    for target in [
        format!("http://127.0.0.1:{port}/logo.png"),
        format!("http://localhost:{port}/logo.png"),
    ] {
        let url = Url::parse(&target).unwrap();
        let response = images.fetch(url).await;
        assert_eq!(
            response.status(),
            StatusCode::NOT_FOUND,
            "expected {target} to return 404"
        );
    }

    assert!(!accepted.load(Ordering::SeqCst));
    server.abort();
}

#[tokio::test]
async fn public_dns_resolver_allows_public_and_blocks_non_public_hosts() {
    let public_name: Name = "1.1.1.1".parse().unwrap();
    let addrs: Vec<SocketAddr> = PublicDnsResolver
        .resolve(public_name)
        .await
        .expect("expected public host to resolve")
        .collect();
    assert_eq!(addrs, vec!["1.1.1.1:0".parse::<SocketAddr>().unwrap()]);

    for host in ["127.0.0.1", "localhost"] {
        let name: Name = host.parse().unwrap();
        let err = match PublicDnsResolver.resolve(name).await {
            Ok(_) => panic!("expected {host} to be blocked"),
            Err(err) => err,
        };
        assert!(
            err.is::<BlockedAddress>(),
            "expected {host} to fail with BlockedAddress, got {err}"
        );
    }
}
