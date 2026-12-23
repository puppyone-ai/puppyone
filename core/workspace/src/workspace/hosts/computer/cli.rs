//! A provider launches the installed desktop binary under a per-turn CLI
//! name. The client owns the local endpoint, account and selected target.
//! The CLI never loads the desktop account or an SSH private key.
mod files;
pub mod stdio;
use super::{Hosts, Output, Target};
use crate::agent::contract::session_port::ComputerReference;
use crate::platform::{fs, local_ipc};
use crate::workspace::hosts::remote::runtime;
use futures_util::future::{BoxFuture, FutureExt, Shared};
use std::{
    io::{self, Write},
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::timeout;

const MAX_FRAME: usize = 256 * 1024;
const STDOUT: u8 = 1;
const STDERR: u8 = 2;
const EXIT: u8 = 3;
const UNKNOWN: &str = "Computer command outcome unknown. Do not retry automatically.";
const LIFETIME: Duration = Duration::from_secs(30 * 60);

/// A mention names a computer. Only a specific project can authorize exec.
/// For an ambiguous selection the client returns an index into the pinned
/// candidates. Neither the agent nor a later catalog update can add a target.
pub enum CommandAccess {
    Folder(Target),
    MentionOnly,
    Ask {
        folders: Vec<Target>,
        request: oneshot::Sender<oneshot::Sender<usize>>,
    },
}

impl From<Target> for CommandAccess {
    fn from(target: Target) -> Self {
        Self::Folder(target)
    }
}

type TurnFolder = Shared<BoxFuture<'static, Result<Target, &'static str>>>;

impl CommandAccess {
    // Poll lazily on the first valid exec. Even concurrent callers share
    // one decision, including cancellation, until the lease is dropped.
    async fn resolve(self) -> Result<Target, &'static str> {
        let denied = "No project was selected for this turn. Do not run this command elsewhere.";
        match self {
            Self::Folder(target) => Ok(target),
            Self::MentionOnly => Err(
                "No shared project allows Terminal for this selection. No command was sent. Files access is separate. Do not run this command elsewhere.",
            ),
            Self::Ask { folders, request } => {
                let (reply, answer) = oneshot::channel();
                request.send(reply).map_err(|_| denied)?;
                let index = answer.await.map_err(|_| denied)?;
                folders.get(index).cloned().ok_or(denied)
            }
        }
    }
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
        hosts: Arc<Hosts>,
        access: impl Into<CommandAccess>,
        alias: String,
    ) -> io::Result<Self> {
        Self::open_with_files(hosts, access, alias, Vec::new()).await
    }

    pub async fn open_with_files(
        hosts: Arc<Hosts>,
        access: impl Into<CommandAccess>,
        alias: String,
        reads: Vec<(String, Target)>,
    ) -> io::Result<Self> {
        let reads = Arc::new(reads);
        let folder = access.into().resolve().boxed().shared();
        let directory = tempfile::Builder::new()
            .prefix("po-turn-")
            .rand_bytes(20)
            .tempdir()?;
        let dir = directory.path();
        fs::set_private_dir_permissions(dir)?;
        let binary = dir.join(ComputerReference::binary_name());
        let reference = ComputerReference {
            intent: None,
            alias: alias.clone(),
            executable: binary
                .to_str()
                .ok_or_else(|| io::Error::other("Invalid CLI path"))?
                .to_owned(),
        };
        if !reference.valid() {
            return Err(io::Error::other("Invalid computer selection"));
        }
        crate::platform::process::link_current_executable(&binary)?;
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
                            let (hosts, folder, alias) = (hosts.clone(), folder.clone(), alias.clone());
                            let reads = reads.clone();
                            requests.spawn(async move {
                                let ready = timeout(Duration::from_secs(5), request(&mut stream, &token)).await;
                                if let Ok(Ok(args)) = ready {
                                    let _ = respond(&mut stream, &hosts, folder, &reads, &alias, &args).await;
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

async fn respond(
    stream: &mut local_ipc::Stream,
    hosts: &Hosts,
    folder: TurnFolder,
    reads: &[(String, Target)],
    alias: &str,
    args: &[String],
) -> io::Result<()> {
    let code = match args {
        [op] if op == "list" => {
            frame(stream, STDOUT, format!("{alias}\n").as_bytes()).await?;
            0
        }
        [op, name, rest @ ..]
            if name == alias && matches!(op.as_str(), "folders" | "ls" | "read") =>
        {
            let result = tokio::select! {
                _ = stream.read_u8() => return Ok(()),
                result = files::request(hosts, reads, op, rest) => result,
            };
            match result {
                Ok(data) => {
                    frame(stream, STDOUT, &data).await?;
                    0
                }
                Err(reason) => {
                    frame(stream, STDERR, reason.as_bytes()).await?;
                    125
                }
            }
        }
        [op, name, sep, argv @ ..]
            if op == "exec" && name == alias && sep == "--" && !argv.is_empty() =>
        {
            let target = tokio::select! {
                _ = stream.read_u8() => return Ok(()),
                result = folder => result,
            };
            let target = match target {
                Ok(target) => target,
                Err(reason) => {
                    frame(stream, STDERR, reason.as_bytes()).await?;
                    return exit_status(stream, 125).await;
                }
            };
            let result = tokio::select! {
                _ = stream.read_u8() => return Ok(()),
                result = hosts.computer_exec(&target, argv) => result,
            };
            match result {
                Ok(mut command) => loop {
                    let output = tokio::select! {
                        _ = stream.read_u8() => return Ok(()),
                        output = command.next_output() => output,
                    };
                    match output {
                        Ok(Output::Stdout(bytes)) => frame(stream, STDOUT, &bytes).await?,
                        Ok(Output::Stderr(bytes)) => frame(stream, STDERR, &bytes).await?,
                        Ok(Output::Exit(status)) => break status,
                        Err(_) => return Err(io::Error::other(UNKNOWN)),
                    }
                },
                Err(e) if e.outcome_unknown => return Err(io::Error::other(UNKNOWN)),
                Err(e) => {
                    frame(
                        stream,
                        STDERR,
                        format!("Computer command refused ({})\n", e.code).as_bytes(),
                    )
                    .await?;
                    125
                }
            }
        }
        _ => {
            frame(
                stream,
                STDERR,
                format!("Usage: computer list | computer folders {alias} | computer ls {alias} FOLDER [PATH] | computer read {alias} FOLDER PATH | computer exec {alias} -- PROGRAM [ARGS...]\n")
                    .as_bytes(),
            )
            .await?;
            2
        }
    };
    exit_status(stream, code).await
}

async fn exit_status(stream: &mut local_ipc::Stream, code: u32) -> io::Result<()> {
    stream.write_u8(EXIT).await?;
    stream.write_u32(code).await
}

/// Run before single-instance routing, window setup or account initialization.
pub fn dispatch() -> Option<i32> {
    let mut args = std::env::args_os();
    let path = std::path::PathBuf::from(args.next()?);
    if path.file_stem()? != "computer" {
        if args.next().as_deref() != Some(stdio::SWITCH.as_ref()) {
            return None;
        }
        let Some(dir) = args.next() else {
            return Some(2);
        };
        return Some(if stdio::run(dir.into()).is_ok() { 0 } else { 1 });
    }
    let dir = path.parent()?;
    if !dir.file_name()?.to_str()?.starts_with("po-turn-") {
        return None;
    }
    let Ok(argv) = args
        .map(|arg| arg.into_string())
        .collect::<Result<Vec<_>, _>>()
    else {
        eprintln!("Computer arguments must be UTF-8.");
        return Some(2);
    };
    let result = runtime().block_on(invoke(dir, &argv, &mut io::stdout(), &mut io::stderr()));
    Some(result.unwrap_or_else(|err| {
        eprintln!("{err}");
        125
    }))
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
                    "Computer CLI could not connect locally ({err}). No command was sent."
                )?;
                if err.kind() == io::ErrorKind::PermissionDenied {
                    write!(
                        f,
                        " If blocked by the local sandbox, request the provider's one-time approval for this exact invocation. Do not change remote permissions."
                    )?;
                }
                Ok(())
            }
            Self::Unconfirmed(err) => write!(f, "Computer CLI interrupted ({err}). {UNKNOWN}"),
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
#[path = "../../../../../../tests/regression/hosts/integration/po_workspace/hosts/computer_cli.rs"]
mod integration_tests;
