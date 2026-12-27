//! Native Cloud HTTP and WebSocket routing. An upgrade is an HTTP request until
//! the peer accepts it. Keep DNS, proxy selection, CONNECT, TLS and exclusions in
//! the same client rather than redialing the destination with a raw TCP socket.
use super::{Error, ServerTunnel, model::Result, transport::response_error};
use crate::platform::proxy;
use reqwest::{Client, StatusCode, header};
use std::time::Duration;
use tokio_tungstenite::tungstenite::{handshake, protocol::Role};
use url::Url;

#[derive(Clone)]
pub struct Routes {
    remote: Client,
    loopback: Client,
}

impl Routes {
    pub fn new() -> Result<Self> {
        Self::build(proxy::system)
    }

    /// A test-only override for isolated loopback HTTPS / WSS fixtures.
    #[cfg(feature = "test-support")]
    pub fn for_test(route: impl FnOnce(reqwest::ClientBuilder) -> reqwest::ClientBuilder) -> Result<Self> {
        Self::build(route)
    }

    fn build(route: impl FnOnce(reqwest::ClientBuilder) -> reqwest::ClientBuilder) -> Result<Self> {
        // The native transport uses HTTP/1.1 Upgrade, not HTTP/2 extended CONNECT.
        let builder = || {
            Client::builder()
                .http1_only()
                .redirect_policy(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(15))
        };
        Ok(Self {
            remote: route(builder()).build().map_err(|_| Error::Unavailable)?,
            loopback: builder()
                .no_proxy()
                .build()
                .map_err(|_| Error::Unavailable)?,
        })
    }

    pub fn client(&self, url: &Url) -> &Client {
        if proxy::is_loopback(url) {
            &self.loopback
        } else {
            &self.remote
        }
    }

    /// The caller validates endpoint ownership and scope. Only the first
    /// subprotocol is negotiable: the second is a bearer or single-use ticket.
    pub async fn websocket(
        &self,
        target: &Url,
        protocols: Option<(&str, &str)>,
        proof: &[(String, String)],
        timeout: Duration,
    ) -> Result<ServerTunnel> {
        let mut url = target.clone();
        let scheme = match target.scheme() {
            "wss" => "https",
            "ws" if proxy::is_loopback(target) => "http",
            _ => return Err(Error::Configuration),
        };
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(Error::Configuration);
        }
        url.set_scheme(scheme).map_err(|_| Error::Configuration)?;
        let key = handshake::client::generate_key();
        let mut request = self
            .client(&url)
            .get(url)
            .timeout(timeout)
            .header(header::CONNECTION, "Upgrade")
            .header(header::UPGRADE, "websocket")
            .header(header::SEC_WEBSOCKET_VERSION, "13")
            .header(header::SEC_WEBSOCKET_KEY, &key);
        if let Some((name, credential)) = protocols {
            if credential.contains(',') {
                return Err(Error::InvalidCredentials);
            }
            let mut offer = header::HeaderValue::from_str(&format!("{name}, {credential}"))
                .map_err(|_| Error::InvalidCredentials)?;
            offer.set_sensitive(true);
            request = request.header(header::SEC_WEBSOCKET_PROTOCOL, offer);
        }
        for (name, value) in proof {
            let name = header::HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| Error::Configuration)?;
            if !name.as_str().starts_with("x-puppyone-") {
                return Err(Error::Configuration);
            }
            let mut value =
                header::HeaderValue::from_str(value).map_err(|_| Error::Configuration)?;
            value.set_sensitive(true);
            request = request.header(name, value);
        }
        let response = request.send().await.map_err(|e| {
            if e.is_timeout() {
                Error::Timeout
            } else {
                Error::Unavailable
            }
        })?;
        if response.status() != StatusCode::SWITCHING_PROTOCOLS {
            return Err(refusal(response).await);
        }
        verify(response.headers(), &key, protocols.map(|(name, _)| name))?;
        // hyper preserves bytes coalesced with the 101, including a first ready frame.
        let stream = response.upgrade().await.map_err(|_| Error::Unavailable)?;
        Ok(ServerTunnel::from_raw_socket(stream, Role::Client, None).await)
    }
}

/// RFC 6455 §4.1. Never accept a credential echo, duplicate choices or an
/// unsolicited extension. The HTTP client does not validate WebSocket headers.
fn verify(headers: &header::HeaderMap, key: &str, protocol: Option<&str>) -> Result<()> {
    let one = |name| {
        let mut values = headers.get_all(name).iter();
        let value = values
            .next()
            .map(|v| v.to_str())
            .transpose()
            .map_err(|_| Error::InvalidResponse)?;
        if values.next().is_some() {
            return Err(Error::InvalidResponse);
        }
        Ok(value)
    };
    let connection = headers.get_all(header::CONNECTION).iter().any(|v| {
        v.to_str().is_ok_and(|v| {
            v.split(',')
                .any(|t| t.trim().eq_ignore_ascii_case("upgrade"))
        })
    });
    if !connection
        || !one(header::UPGRADE)?.is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
        || one(header::SEC_WEBSOCKET_ACCEPT)?
            != Some(handshake::derive_accept_key(key.as_bytes()).as_str())
        || one(header::SEC_WEBSOCKET_PROTOCOL)? != protocol
        || headers.contains_key(header::SEC_WEBSOCKET_EXTENSIONS)
    {
        return Err(Error::InvalidResponse);
    }
    Ok(())
}

/// Keep status and allowlisted service codes (especially revocation), never
/// expose arbitrary response text or let a stalled body erase a known denial.
async fn refusal(mut response: reqwest::Response) -> Error {
    let status = response.status().as_u16();
    if !(400..600).contains(&status) {
        return Error::InvalidResponse;
    }
    let read = async {
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.ok()? {
            if bytes.len() + chunk.len() > 64 * 1024 {
                return None;
            }
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).ok()
    };
    let body = tokio::time::timeout(Duration::from_secs(1), read)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    response_error(status, &body)
}
