//! Single-use Apps channels. No retry, routing by command name or shell fallback.
pub mod managed;
use super::{ServerError, connections::ServerConnections, ssh::Access};
use crate::{application::computers::Device, platform::local_ipc};
use po_contracts::apps::*;
use std::{io::Write, time::Duration};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;

trait Wire: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Wire for T {}
pub struct Session {
    stream: Box<dyn Wire>,
    _access: Option<Access>,
}
fn unavailable() -> ServerError {
    ServerError::new("apps_unavailable")
}
fn invalid() -> ServerError {
    ServerError::new("invalid_request")
}
fn unknown() -> ServerError {
    ServerError::lost(true)
}
impl Session {
    pub(crate) async fn remote(
        servers: &ServerConnections,
        device: &Device,
        chat: bool,
    ) -> Result<Self, ServerError> {
        let access = servers.connect_apps(device).await?;
        let channel = timeout(
            Duration::from_secs(20),
            access.apps_channel(if chat { CHAT } else { HEADLESS }),
        )
        .await
        .map_err(|_| unavailable())??;
        servers.check_login()?;
        Ok(Self {
            stream: Box::new(channel.into_stream()),
            _access: Some(access),
        })
    }
    pub(crate) fn ipc(stream: local_ipc::Stream) -> Self {
        Self {
            stream: Box::new(stream),
            _access: None,
        }
    }
    pub(crate) async fn relay(mut self, stream: &mut local_ipc::Stream) -> std::io::Result<()> {
        tokio::io::copy_bidirectional(stream, &mut self.stream)
            .await
            .map(|_| ())
    }
    pub(crate) async fn local() -> Result<Self, ServerError> {
        let dir = po_transport::profile::state_dir(&crate::platform::paths::server_data_dir());
        let (path, secret) = po_transport::control::paths(&dir);
        let token = std::fs::read_to_string(secret).map_err(|_| unavailable())?;
        let hello = serde_json::json!({"type":"hello","role":"headless-apps","token":token});
        let mut stream = local_ipc::connect(&path).await.map_err(|_| unavailable())?;
        stream
            .write_all(format!("{hello}\n").as_bytes())
            .await
            .map_err(|_| unavailable())?;
        let mut welcome = [0u8; 19];
        stream
            .read_exact(&mut welcome)
            .await
            .map_err(|_| unavailable())?;
        if &welcome != b"{\"type\":\"apps-v2\"}\n" {
            return Err(unavailable());
        }
        Ok(Self::ipc(stream))
    }

    async fn send(&mut self, bytes: Vec<u8>, writes: bool) -> Result<(), ServerError> {
        if bytes.len() > MAX_REQUEST {
            return Err(invalid());
        }
        self.stream
            .write_u32(bytes.len() as u32)
            .await
            .map_err(|_| ServerError::lost(writes))?;
        self.stream
            .write_all(&bytes)
            .await
            .map_err(|_| ServerError::lost(writes))
    }
    pub async fn request(mut self, req: &Request) -> Result<Response, ServerError> {
        if !req.valid() {
            return Err(invalid());
        }
        let lost = || ServerError::lost(req.action.writes());
        timeout(Duration::from_secs(60), async {
            self.send(
                serde_json::to_vec(req).map_err(|_| invalid())?,
                req.action.writes(),
            )
            .await?;
            let n = self.stream.read_u32().await.map_err(|_| lost())? as usize;
            if n > MAX_REPLY {
                return Err(lost());
            }
            let mut bytes = vec![0; n];
            self.stream
                .read_exact(&mut bytes)
                .await
                .map_err(|_| lost())?;
            serde_json::from_slice::<Reply>(&bytes)
                .map_err(|_| lost())?
                .map_err(|e| ServerError::new(e.code()))
        })
        .await
        .map_err(|_| lost())?
    }
    pub async fn run(
        mut self,
        req: Invocation,
        mut input: impl AsyncRead + Unpin,
        out: &mut impl Write,
        err: &mut impl Write,
    ) -> Result<u32, ServerError> {
        if !req.valid() {
            return Err(invalid());
        }
        let interactive = req.interactive;
        let duration = Duration::from_millis(req.timeout_ms.unwrap_or(300000) + 5000);
        self.send(
            serde_json::to_vec(&Run { run: req }).map_err(|_| invalid())?,
            true,
        )
        .await?;
        let (mut r, mut w) = tokio::io::split(&mut self.stream);
        let upload = async {
            if interactive {
                let mut buf = vec![0; MAX_FRAME];
                loop {
                    let n = input.read(&mut buf).await.map_err(|_| unknown())?;
                    w.write_u8(if n == 0 { EOF } else { STDIN })
                        .await
                        .map_err(|_| unknown())?;
                    w.write_u32(n as u32).await.map_err(|_| unknown())?;
                    if n == 0 {
                        break;
                    }
                    w.write_all(&buf[..n]).await.map_err(|_| unknown())?;
                }
            }
            std::future::pending::<Result<u32, ServerError>>().await
        };
        let download = async {
            loop {
                let kind = r.read_u8().await.map_err(|_| unknown())?;
                let n = r.read_u32().await.map_err(|_| unknown())? as usize;
                if n > MAX_FRAME {
                    return Err(unknown());
                }
                let mut buf = vec![0; n];
                r.read_exact(&mut buf).await.map_err(|_| unknown())?;
                match kind {
                    STDOUT => out
                        .write_all(&buf)
                        .and_then(|_| out.flush())
                        .map_err(|_| unknown())?,
                    STDERR => err
                        .write_all(&buf)
                        .and_then(|_| err.flush())
                        .map_err(|_| unknown())?,
                    EXIT if n == 4 => return Ok(u32::from_be_bytes(buf.try_into().unwrap())),
                    ERROR
                        if n <= 64 && buf.iter().all(|c| c.is_ascii_lowercase() || *c == b'_') =>
                    {
                        return Err(ServerError::new(&String::from_utf8_lossy(&buf)));
                    }
                    _ => return Err(unknown()),
                }
            }
        };
        // A denied or short-lived command can close stdin while its final
        // frame is already on the wire. Keep partially read frames intact.
        tokio::pin!(download);
        let deadline = tokio::time::Instant::now() + duration;
        tokio::select! {
            biased;
            result = &mut download => result,
            failure = upload => {
                let grace = tokio::time::Instant::now() + Duration::from_secs(3);
                tokio::time::timeout_at(deadline.min(grace), download).await.unwrap_or(failure)
            }
            _ = tokio::time::sleep_until(deadline) => Err(unknown()),
        }
    }
}
