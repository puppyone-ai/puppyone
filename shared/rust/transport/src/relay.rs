use std::sync::OnceLock;

/// The runtime the access side's connections live on. Callers outside it
/// (the editor's workers) wait on it with `block_on`.
pub fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("puppyone-transport")
            .enable_all()
            .build()
            .expect("transport runtime")
    })
}

use crate::{lines::ServerError, protocol::MAX_TUNNEL_CHUNK_BYTES};
use futures_util::{Sink, SinkExt, Stream, StreamExt};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::{Error as SocketError, Message};

/// A WebSocket carrying the tunnel's bytes.
pub trait Socket:
    Stream<Item = Result<Message, SocketError>> + Sink<Message, Error = SocketError> + Unpin + Send
{
}
impl<T> Socket for T where
    T: Stream<Item = Result<Message, SocketError>>
        + Sink<Message, Error = SocketError>
        + Unpin
        + Send
{
}

/// Wire scope shared by the certificate issuer and SSH handshakes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CertificateScope {
    Read,
    ExecuteInFolder,
    ExecuteOnComputer,
    Apps,
}

impl CertificateScope {
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Apps => "apps-v1",
            Self::Read => "read-v1",
            Self::ExecuteInFolder => "exec-v1",
            Self::ExecuteOnComputer => "device-exec-v1",
        }
    }
}

/// The Server client selects a resource. Only the Gateway constructs and signs
/// the matching byte tunnel, using the issuer's optional relay origin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TunnelTarget {
    Folder(String),
    Computer(String),
    Apps(String),
}

impl TunnelTarget {
    /// Resolve the wire address and its caller proof together. The account
    /// transport still checks the selected origin against its deployment.
    pub fn endpoint(
        &self,
        api: &str,
        gateway: Option<&str>,
    ) -> Result<(url::Url, String), ServerError> {
        let invalid = || ServerError::new("tunnel_unavailable");
        let api = url::Url::parse(api).map_err(|_| invalid())?;
        let mut url = match gateway.filter(|v| !v.is_empty()) {
            Some(origin) => url::Url::parse(origin).map_err(|_| invalid())?,
            None => api.clone(),
        };
        if !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(invalid());
        }
        let scheme = match url.scheme() {
            "https" | "wss" => "wss",
            "http" | "ws" if api.scheme() == "http" => "ws",
            _ => return Err(invalid()),
        };
        url.set_scheme(scheme).map_err(|_| invalid())?;
        let id = match self {
            Self::Folder(id) | Self::Computer(id) | Self::Apps(id) => id,
        };
        let canonical = uuid::Uuid::parse_str(id)
            .map_err(|_| invalid())?
            .to_string();
        if !id.eq_ignore_ascii_case(&canonical) {
            return Err(invalid());
        }
        let (path, proof) = match self {
            Self::Folder(_) => (
                format!("/api/v1/hosts/folders/{canonical}/tunnel"),
                canonical,
            ),
            Self::Apps(_) => (
                format!("/api/v1/hosts/devices/{canonical}/apps"),
                format!("apps-v1:{canonical}"),
            ),
            Self::Computer(_) => (
                format!("/api/v1/hosts/devices/{canonical}/tunnel"),
                format!("device-exec-v1:{canonical}"),
            ),
        };
        url.set_path(&path);
        Ok((url, proof))
    }
}

/// What the Cloud does for the access side, as the signed-in account. Calls
/// block; the service runs them off its runtime's workers.
pub trait AccessGateway: Send + Sync {
    fn catalog(&self) -> Result<Value, ServerError>;
    /// `POST /hosts/devices/{device}/ssh-certificate`.
    fn certificate(&self, device: &str, public_key: &str) -> Result<Value, ServerError>;
    fn apps_certificate(&self, _device: &str, _key: &str) -> Result<Value, ServerError> {
        Err(ServerError::new("not_allowed"))
    }
    fn device_certificate(
        &self,
        _device: &str,
        _grant: &str,
        _key: &str,
    ) -> Result<Value, ServerError> {
        Err(ServerError::new("not_allowed"))
    }
    /// Older issuers cannot authorize Computer CLI. Never retry with a desktop key.
    fn exec_certificate(
        &self,
        _device: &str,
        _folder: &str,
        _public_key: &str,
    ) -> Result<Value, ServerError> {
        Err(ServerError::new("not_allowed"))
    }
    fn read_certificate(
        &self,
        _device: &str,
        _folder: &str,
        _public_key: &str,
    ) -> Result<Value, ServerError> {
        Err(ServerError::new("not_allowed"))
    }
    /// Signed revocation only. An earlier server may purge history on DELETE.
    fn revoke(&self, device: &str) -> Result<Value, ServerError>;
    fn tunnel(
        &self,
        target: &TunnelTarget,
        gateway: Option<&str>,
    ) -> Result<Box<dyn Socket>, ServerError>;
}

/// The tunnel's binary messages as a byte stream (`socketStream`).
pub fn bytes(socket: Box<dyn Socket>) -> tokio::io::DuplexStream {
    let (near, far) = tokio::io::duplex(256 * 1024);
    let (mut sink, mut source) = socket.split();
    let (mut read, mut write) = tokio::io::split(far);
    tokio::spawn(async move {
        while let Some(Ok(message)) = source.next().await {
            match message {
                Message::Binary(data) => {
                    if write.write_all(&data).await.is_err() {
                        break;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        let _ = write.shutdown().await;
    });
    tokio::spawn(async move {
        let mut buffer = vec![0u8; MAX_TUNNEL_CHUNK_BYTES];
        loop {
            match read.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if sink
                        .send(Message::Binary(buffer[..n].to_vec().into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
        let _ = sink.close().await;
    });
    near
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/unit/po_transport/relay.rs"]
mod unit_tests;
