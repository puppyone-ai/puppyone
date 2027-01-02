//! Private per-turn transport behind PuppyOne CLI. Only the owner of the
//! live lease can connect to the selected Headless App Server.
mod session;
use super::ServerConnections;
use crate::agent::contract::session_port::ComputerReference;
use crate::agent::contract::session_port::ComputerShell;
use crate::application::computers::Device;
use crate::platform::chat_ipc as local_ipc;
use crate::platform::fs;
use crate::server_access::connections::runtime;
use crate::server_access::execute::Target;
use futures_util::future::BoxFuture;
pub use session::{ChatSession, Listing, Managed, managed, write_list};
use std::{
    io::{self, Write},
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::JoinHandle;
use tokio::time::timeout;

pub fn valid_command(script: &str) -> bool {
    !script.trim().is_empty() && !script.contains('\0') && script.len() <= 65536
}

const MAX_FRAME: usize = 256 * 1024;
const STDOUT: u8 = 1;
const STDERR: u8 = 2;
const EXIT: u8 = 3;
const UNKNOWN: &str = "Computer command outcome unknown. Do not retry automatically.";
const LIFETIME: Duration = Duration::from_secs(30 * 60);

/// Recheck the chat's current selection just before dispatch.
pub type CheckAttachment = Arc<dyn Fn() -> BoxFuture<'static, bool> + Send + Sync>;

/// The optional account directory is pinned to a single private turn. A name
/// cannot start referring to a different registration after the turn starts.
pub struct Directory {
    pub servers: Arc<ServerConnections>,
    pub peers: Vec<Device>,
}

enum Scope {
    Selected(Box<Target>, Listing),
    Directory(Vec<Device>),
}

/// Owned by exactly one submitting chat. Stop also drops in-flight SSH I/O.
pub struct Lease {
    pub reference: ComputerReference,
    worker: JoinHandle<()>,
    _directory: tempfile::TempDir,
    endpoint: std::path::PathBuf,
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.worker.abort();
        // Long Unix paths can put the socket outside the temporary directory.
        let _ = std::fs::remove_file(&self.endpoint);
    }
}

impl Lease {
    pub async fn open(
        servers: Arc<ServerConnections>,
        target: Target,
        alias: String,
    ) -> io::Result<Self> {
        Self::open_checked(servers, target, alias, None).await
    }

    pub async fn open_checked(
        servers: Arc<ServerConnections>,
        target: Target,
        alias: String,
        check: Option<CheckAttachment>,
    ) -> io::Result<Self> {
        // An old folder or machine-command selection cannot create an Apps lease.
        if target.purpose != po_transport::relay::CertificateScope::Apps {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let (platform, shell) = target.app_platform();
        let listing = Listing::selected(&alias, platform);
        Self::listen(
            servers,
            Scope::Selected(Box::new(target), listing),
            alias,
            shell,
            check,
        )
        .await
    }

    pub async fn directory(mut dir: Directory, check: CheckAttachment) -> io::Result<Self> {
        // Discovery and Apps availability are independent. Offline, paused
        // and Apps-disabled peers remain visible but cannot be dialed.
        dir.peers
            .retain(|d| d.managed_by.is_none() && !d.id.starts_with("vm:"));
        Self::listen(
            dir.servers,
            Scope::Directory(dir.peers),
            "directory".into(),
            ComputerShell::Multiple,
            Some(check),
        )
        .await
    }

    async fn listen(
        servers: Arc<ServerConnections>,
        scope: Scope,
        alias: String,
        shell: ComputerShell,
        check: Option<CheckAttachment>,
    ) -> io::Result<Self> {
        let scope = Arc::new(scope);
        let directory = tempfile::Builder::new()
            .prefix("po-turn-")
            .rand_bytes(20)
            .tempdir()?;
        let dir = directory.path();
        fs::set_private_dir_permissions(dir)?;

        let reference = ComputerReference {
            directory: matches!(scope.as_ref(), Scope::Directory(_)),
            shell,
            intent: None,
            alias: alias.clone(),
            endpoint: dir
                .to_str()
                .ok_or_else(|| io::Error::other("Invalid CLI path"))?
                .to_owned(),
        };
        if !reference.valid() {
            return Err(io::Error::other("Invalid computer selection"));
        }
        let mut token = [0u8; 32];
        getrandom::fill(&mut token).map_err(|_| io::Error::other("IPC unavailable"))?;
        fs::open_private_create_new(&dir.join("token"))?.write_all(&token)?;
        let endpoint = local_ipc::named_endpoint_path(dir, "exec.sock");
        let listener = local_ipc::Listener::bind(&endpoint).await?;
        let worker = runtime().spawn(async move {
            // Keep every task under this lease. Dropping JoinSet cancels
            // pending reads, handshakes and active SSH channels together.
            let _ = timeout(LIFETIME, async {
                let mut requests = tokio::task::JoinSet::new();
                loop {
                    tokio::select! {
                        _ = requests.join_next(), if !requests.is_empty() => {}
                        stream = listener.accept(), if requests.len() < 8 => {
                            let Ok(mut stream) = stream else { break };
                            let (servers, scope) = (servers.clone(), scope.clone());
                            let check = check.clone();
                            requests.spawn(async move {
                                let ready = timeout(Duration::from_secs(5), request(&mut stream, &token)).await;
                                if let Ok(Ok(args)) = ready {
                                    let _ = respond(&mut stream, &servers, &scope, &args, check).await;
                                }
                            });
                        }
                    }
                }
            })
            .await;
        });
        Ok(Self {
            reference,
            worker,
            _directory: directory,
            endpoint,
        })
    }
}

async fn read_frame(stream: &mut local_ipc::Stream) -> io::Result<Vec<u8>> {
    let len = stream.read_u32().await? as usize;
    if len > MAX_FRAME {
        return Err(io::Error::other("Computer frame too large"));
    }
    let mut bytes = vec![0; len];
    stream.read_exact(&mut bytes).await?;
    Ok(bytes)
}

async fn request(stream: &mut local_ipc::Stream, token: &[u8; 32]) -> io::Result<Vec<String>> {
    let mut received = [0u8; 32];
    stream.read_exact(&mut received).await?;
    if blake3::hash(&received) != blake3::hash(token) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(serde_json::from_slice(&read_frame(stream).await?)?)
}

async fn frame(stream: &mut local_ipc::Stream, kind: u8, data: &[u8]) -> io::Result<()> {
    stream.write_u8(kind).await?;
    stream.write_u32(data.len() as u32).await?;
    stream.write_all(data).await
}

async fn reject(stream: &mut local_ipc::Stream, code: &str) -> io::Result<()> {
    frame(stream, STDERR, code.as_bytes()).await?;
    exit_status(stream, 125).await
}

async fn respond(
    stream: &mut local_ipc::Stream,
    servers: &ServerConnections,
    scope: &Scope,
    args: &[String],
    check: Option<CheckAttachment>,
) -> io::Result<()> {
    if servers.check_login().is_err()
        || (if let Some(allowed) = &check {
            !allowed().await
        } else {
            false
        })
    {
        return reject(stream, "context_expired").await;
    }
    // Never dial peers for directory reads. The scope lives only in the
    // trusted Client. The CLI cannot choose an endpoint, purpose or caller.
    let target = match scope {
        Scope::Selected(target, listing) => {
            if matches!(args, [op] if op == "ls") {
                frame(stream, STDOUT, &serde_json::to_vec(listing)?).await?;
                return exit_status(stream, 0).await;
            }
            if !matches!(args,[op,name] if op=="apps" && *name==listing.name) {
                return exit_status(stream, 2).await;
            }
            target.as_ref().clone()
        }
        Scope::Directory(peers) => {
            if matches!(args,[op] if op=="ls") {
                let rows: Vec<_> = peers.iter().map(Listing::device).collect();
                let mut data = Vec::new();
                write_list(&rows, true, &mut data).map_err(io::Error::other)?;
                if data.len() > MAX_FRAME {
                    return reject(stream, "directory_too_large").await;
                }
                frame(stream, STDOUT, &data).await?;
                return exit_status(stream, 0).await;
            }
            let [op, name] = args else {
                return exit_status(stream, 2).await;
            };
            if op != "apps" || name == "local" {
                return exit_status(stream, 2).await;
            }
            let device = match Device::resolve_personal(peers, name) {
                Ok(d) => d,
                Err(e) => return reject(stream, e).await,
            };
            if device.paused() {
                return reject(stream, "computer_paused").await;
            }
            if !device.online || device.state != "active" {
                return reject(stream, "computer_offline").await;
            }
            let Some(target) = Target::apps(device) else {
                return reject(stream, "apps_unavailable").await;
            };
            target
        }
    };
    let Ok(rows) = servers.catalog().await else {
        return reject(stream, "directory_unavailable").await;
    };
    let Some(device) = rows
        .iter()
        .find(|d| Target::apps(d).as_ref() == Some(&target))
    else {
        return reject(stream, "target_changed").await;
    };
    let Ok(channel) = crate::server_access::apps::Session::remote(servers, device, true).await
    else {
        return reject(stream, "apps_unavailable").await;
    };
    if let Some(allowed) = &check
        && !allowed().await
    {
        return exit_status(stream, 125).await;
    }
    exit_status(stream, 0).await?;
    // One bounded App exchange. The lease owns both streams, never a login.
    let detached = async {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if servers.check_login().is_err()
                || (if let Some(allowed) = &check {
                    !allowed().await
                } else {
                    false
                })
            {
                break;
            }
        }
    };
    tokio::select! {r=channel.relay(stream)=>r,_=detached=>Ok(())}
}

async fn exit_status(stream: &mut local_ipc::Stream, code: u32) -> io::Result<()> {
    stream.write_u8(EXIT).await?;
    stream.write_u32(code).await
}

#[derive(Debug)]
enum InvocationError {
    Local(io::Error),
    Unconfirmed(io::Error),
}

impl std::fmt::Display for InvocationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Local(err) => {
                write!(
                    f,
                    "PuppyOne CLI could not connect locally ({err}). No command was sent."
                )?;
                if err.kind() == io::ErrorKind::PermissionDenied {
                    write!(
                        f,
                        " If blocked by the local sandbox, request the provider's one-time approval for this exact invocation. Do not change remote permissions."
                    )?;
                }
                Ok(())
            }
            Self::Unconfirmed(err) => write!(f, "PuppyOne CLI interrupted ({err}). {UNKNOWN}"),
        }
    }
}

// The receiver cannot dispatch before it has the argument frame. Once we
// start writing that frame, treat any lost acknowledgement conservatively.
async fn prepare_invocation(
    dir: &Path,
    args: &[String],
) -> io::Result<(local_ipc::Stream, Vec<u8>)> {
    let token = std::fs::read(dir.join("token"))?;
    let data = serde_json::to_vec(args)?;
    if token.len() != 32 || data.len() > MAX_FRAME {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut stream = local_ipc::connect(&local_ipc::named_endpoint_path(dir, "exec.sock")).await?;
    stream.write_all(&token).await?;
    stream.write_u32(data.len() as u32).await?;
    Ok((stream, data))
}

async fn invoke(
    dir: &Path,
    args: &[String],
    out: &mut (impl Write + Send),
    err: &mut (impl Write + Send),
) -> Result<i32, InvocationError> {
    let (mut stream, data) = prepare_invocation(dir, args)
        .await
        .map_err(InvocationError::Local)?;
    exchange(&mut stream, &data, out, err)
        .await
        .map_err(InvocationError::Unconfirmed)
}

async fn exchange(
    stream: &mut local_ipc::Stream,
    data: &[u8],
    out: &mut (impl Write + Send),
    err: &mut (impl Write + Send),
) -> io::Result<i32> {
    stream.write_all(data).await?;
    loop {
        let dest: &mut (dyn Write + Send) = match stream.read_u8().await? {
            EXIT => return Ok(stream.read_u32().await? as i32),
            STDOUT => out,
            STDERR => err,
            _ => return Err(io::ErrorKind::InvalidData.into()),
        };
        dest.write_all(&read_frame(stream).await?)?;
        dest.flush()?;
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/integration/po_client/server_access/execute/cli.rs"]
mod integration_tests;
