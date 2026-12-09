//! Requests are served only to the owner's machine and local network, under a known host name.

use std::net::{IpAddr, SocketAddr};

use axum::{
    Json,
    extract::{ConnectInfo, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::json;

use super::Web;

/// Accepts same-origin requests from this machine or the local network only. The interface has
/// no login, so a request from a public address is refused even when the port is reachable.
pub(super) async fn local_request(
    State(web): State<Web>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let reject = || {
        (
            StatusCode::FORBIDDEN,
            Json(json!({"message":"This interface accepts same-origin requests from the local network only."})),
        )
            .into_response()
    };
    if !on_local_network(peer.ip()) {
        return reject();
    }
    let Some(host) = request
        .headers()
        .get(header::HOST)
        .and_then(|host| host.to_str().ok())
    else {
        return reject();
    };
    if !known_host(host, &web.allowed_hosts) {
        return reject();
    }
    if request.headers().get_all(header::HOST).iter().count() != 1 {
        return reject();
    }
    if let Some(origin) = request.headers().get(header::ORIGIN)
        && origin.to_str().ok() != Some(format!("http://{host}").as_str())
    {
        return reject();
    }
    if request
        .headers()
        .get("sec-fetch-site")
        .is_some_and(|value| value == "cross-site")
    {
        return reject();
    }
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response.headers_mut().insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'; img-src 'self' data:; connect-src 'self'"));
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Loopback, private and link-local addresses, including IPv4 addresses mapped into IPv6.
pub(super) fn on_local_network(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            address.is_loopback() || address.is_private() || address.is_link_local()
        }
        IpAddr::V6(address) => match address.to_ipv4_mapped() {
            Some(mapped) => on_local_network(IpAddr::V4(mapped)),
            None => {
                address.is_loopback()
                    || address.is_unique_local()
                    || address.is_unicast_link_local()
            }
        },
    }
}

/// An IP address, localhost or a configured name. A page on another domain that resolves to
/// this machine (DNS rebinding) still sends its own name, so it is refused.
pub(super) fn known_host(host: &str, allowed: &[String]) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => match rest.split_once(']') {
            Some((name, _)) => name,
            None => return false,
        },
        None => host.split_once(':').map_or(host, |(name, _)| name),
    };
    let name = name.to_ascii_lowercase();
    name == "localhost" || name.parse::<IpAddr>().is_ok() || allowed.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::{known_host, on_local_network};
    #[test]
    fn the_local_network_reaches_the_interface_and_public_addresses_do_not() {
        for local in [
            "127.0.0.1",
            "10.0.0.5",
            "172.20.1.2",
            "192.168.1.20",
            "169.254.3.4",
            "::1",
            "fd12:3456::1",
            "fe80::1",
            "::ffff:192.168.1.20",
        ] {
            assert!(on_local_network(local.parse().unwrap()), "{local}");
        }
        for public in [
            "8.8.8.8",
            "100.64.0.1",
            "172.32.0.1",
            "2001:db8::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!on_local_network(public.parse().unwrap()), "{public}");
        }
    }

    #[test]
    fn addresses_and_configured_names_are_hosts_other_names_are_not() {
        let allowed = vec!["services.lan".to_owned()];
        for host in [
            "localhost:17835",
            "127.0.0.1:17835",
            "192.168.1.20:17835",
            "192.168.1.20",
            "[fd12::1]:17835",
            "Services.LAN:17835",
        ] {
            assert!(known_host(host, &allowed), "{host}");
        }
        for host in [
            "evil.example:17835",
            "services.lan.evil.example",
            "[fd12::1",
            "",
        ] {
            assert!(!known_host(host, &allowed), "{host}");
        }
    }
}
