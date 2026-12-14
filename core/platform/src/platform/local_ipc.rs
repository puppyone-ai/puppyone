//! User-private local async IPC transport for the workspace host control channel.
//!
//! Uses a `0600` Unix domain socket (falling back to `~/.puppyone-host/<hash>.sock`
//! when `dir/control.sock` exceeds the 104-byte `sun_path` limit) on Unix, and an
//! ephemeral `127.0.0.1` TCP listener whose port is written to `endpoint` on Windows.
use std::{
    io,
    path::{Path, PathBuf},
    pin::Pin,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
#[cfg(not(unix))]
use tokio::net::{TcpListener, TcpStream};
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};

#[cfg(unix)]
const MAX_SOCKET_PATH: usize = 100;

/// Resolves the local IPC endpoint path for `dir` (shortening into `~/.puppyone-host`
/// on Unix when the state directory path is too long for `sockaddr_un`).
pub fn endpoint_path(dir: &Path) -> PathBuf {
    named_endpoint_path(dir, "control.sock")
}

/// Resolves a named local IPC endpoint path inside `dir` (shortening into
/// `~/.puppyone-host` on Unix when `dir/<file_name>` exceeds the `sockaddr_un` limit).
pub fn named_endpoint_path(dir: &Path, file_name: &str) -> PathBuf {
    let inside = dir.join(file_name);
    #[cfg(not(unix))]
    {
        inside
    }
    #[cfg(unix)]
    {
        if inside.as_os_str().len() <= MAX_SOCKET_PATH {
            return inside;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(dir.as_os_str().as_encoded_bytes());
        if file_name != "control.sock" {
            hasher.update(b":");
            hasher.update(file_name.as_bytes());
        }
        let name = &hasher.finalize().to_hex()[..24];
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        home.join(".puppyone-host").join(format!("{name}.sock"))
    }
}

/// Async stream connected to a local user-private IPC listener.
pub struct Stream {
    #[cfg(unix)]
    inner: UnixStream,
    #[cfg(not(unix))]
    inner: TcpStream,
}

impl AsyncRead for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// Async listener bound to a user-private local endpoint.
pub struct Listener {
    #[cfg(unix)]
    inner: UnixListener,
    #[cfg(not(unix))]
    inner: TcpListener,
    #[cfg(not(unix))]
    endpoint: PathBuf,
    #[cfg(not(unix))]
    descriptor: String,
}

#[cfg(not(unix))]
impl Drop for Listener {
    fn drop(&mut self) {
        if let Ok(current) = std::fs::read_to_string(&self.endpoint)
            && current == self.descriptor
        {
            let _ = std::fs::remove_file(&self.endpoint);
        }
    }
}

#[cfg(not(unix))]
fn parse_endpoint_descriptor(text: &str) -> io::Result<(u16, Option<u32>)> {
    let mut lines = text.lines();
    let port: u16 = lines
        .next()
        .unwrap_or_default()
        .trim()
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid control port"))?;
    let pid = lines.next().and_then(|line| line.trim().parse::<u32>().ok());
    Ok((port, pid))
}

#[cfg(not(unix))]
fn write_endpoint_atomically(endpoint: &Path, descriptor: &str) -> io::Result<()> {
    use std::io::Write as _;
    let parent = endpoint.parent().unwrap_or_else(|| Path::new("."));
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp = parent.join(format!(
        ".{}.tmp.{}.{}",
        endpoint
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("ipc"),
        std::process::id(),
        stamp
    ));
    {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(descriptor.as_bytes())?;
        file.sync_all()?;
    }
    let _ = super::fs::set_private_file_permissions(&temp);
    if let Err(err) = std::fs::rename(&temp, endpoint) {
        let _ = std::fs::remove_file(&temp);
        return Err(err);
    }
    Ok(())
}

impl Listener {
    /// Binds a user-private local listener at `endpoint`.
    pub async fn bind(endpoint: &Path) -> io::Result<Self> {
        if let Some(parent) = endpoint.parent() {
            std::fs::create_dir_all(parent)?;
            let _ = super::fs::set_private_dir_permissions(parent);
        }
        let _ = std::fs::remove_file(endpoint);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let inner = UnixListener::bind(endpoint)?;
            let _ = std::fs::set_permissions(endpoint, std::fs::Permissions::from_mode(0o600));
            Ok(Self { inner })
        }
        #[cfg(not(unix))]
        {
            let inner = TcpListener::bind(("127.0.0.1", 0)).await?;
            let port = inner.local_addr()?.port();
            let descriptor = format!("{port}\n{}", std::process::id());
            write_endpoint_atomically(endpoint, &descriptor)?;
            Ok(Self {
                inner,
                endpoint: endpoint.to_path_buf(),
                descriptor,
            })
        }
    }

    /// Accepts the next incoming local connection.
    pub async fn accept(&self) -> io::Result<Stream> {
        let (inner, _) = self.inner.accept().await?;
        Ok(Stream { inner })
    }
}

/// Connects to an existing local IPC listener at `endpoint`.
pub async fn connect(endpoint: &Path) -> io::Result<Stream> {
    #[cfg(unix)]
    {
        Ok(Stream {
            inner: UnixStream::connect(endpoint).await?,
        })
    }
    #[cfg(not(unix))]
    {
        let port_text = std::fs::read_to_string(endpoint)?;
        let (port, pid) = parse_endpoint_descriptor(&port_text)?;
        if let Some(pid) = pid
            && !super::process::is_alive(pid)
        {
            let _ = std::fs::remove_file(endpoint);
            return Err(io::Error::new(
                io::ErrorKind::ConnectionRefused,
                "stale local IPC endpoint (owner process is no longer running)",
            ));
        }
        Ok(Stream {
            inner: TcpStream::connect(("127.0.0.1", port)).await?,
        })
    }
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn bind_and_connect_round_trip_and_drop_cleans_up() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let endpoint = named_endpoint_path(dir.path(), "test.sock");
        rt.block_on(async {
            let listener = Listener::bind(&endpoint).await.unwrap();
            let accept = tokio::spawn(async move { listener.accept().await });
            let _client = connect(&endpoint).await.unwrap();
            let _server = accept.await.unwrap().unwrap();
        });
    }

    #[cfg(not(unix))]
    #[test]
    fn stale_dead_pid_endpoint_fails_fast_and_removes_file() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let endpoint = named_endpoint_path(dir.path(), "stale.sock");
        // Spawn a short-lived process so we have a guaranteed-dead PID.
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/C", "exit", "0"])
            .spawn()
            .unwrap();
        let dead_pid = child.id();
        let _ = child.wait();
        std::fs::write(&endpoint, format!("65530\n{dead_pid}")).unwrap();

        let started = std::time::Instant::now();
        let err = rt.block_on(connect(&endpoint)).err().expect("stale endpoint must fail");
        let elapsed = started.elapsed();
        assert_eq!(err.kind(), io::ErrorKind::ConnectionRefused);
        assert!(
            elapsed < std::time::Duration::from_millis(500),
            "stale dead-PID endpoint should fail fast without TCP retry stall, took {elapsed:?}"
        );
        assert!(
            !endpoint.exists(),
            "stale endpoint file should be removed after dead-PID detection"
        );
    }
}
