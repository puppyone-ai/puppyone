//! One request per authenticated Apps connection. No Desktop service fallback.
mod jobs;
mod pty;
use crate::platform::process;
use po_contracts::apps::*;
use po_server_ports::apps::{Apps, Entry, Prepared};
use std::{
    io,
    process::Stdio,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(u64::MAX, |t| t.as_secs())
}
static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(16);
async fn packet(r: &mut (impl AsyncRead + Unpin), max: usize) -> io::Result<Vec<u8>> {
    let n = r.read_u32().await? as usize;
    if n > max {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; n];
    r.read_exact(&mut bytes).await?;
    Ok(bytes)
}
async fn frame(w: &mut (impl AsyncWrite + Unpin), kind: u8, bytes: &[u8]) -> io::Result<()> {
    w.write_u8(kind).await?;
    w.write_u32(bytes.len() as u32).await?;
    w.write_all(bytes).await?;
    w.flush().await
}
pub(crate) async fn serve(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    handler: Arc<dyn Apps>,
    caller: String,
    expires: u64,
    legacy: bool,
) {
    let Ok(Ok(bytes)) = timeout(
        Duration::from_secs(10),
        packet(&mut stream, if legacy { 1024 } else { MAX_REQUEST }),
    )
    .await
    else {
        return;
    };
    if !legacy && let Ok(Run { run }) = serde_json::from_slice(&bytes) {
        let id = if valid_id(&run.id) {
            run.id.clone()
        } else {
            "invalid".into()
        };
        let interactive = run.interactive;
        let (mut reader, mut writer) = tokio::io::split(stream);
        let budget = Duration::from_millis(run.timeout_ms.unwrap_or(300000))
            .min(Duration::from_secs(expires.saturating_sub(now())));
        let result = timeout(budget, async {
            let _slot = SLOTS.try_acquire().map_err(|_| Error::Busy)?;
            if now() >= expires {
                return Err(Error::PermissionDenied);
            }
            let namespace = handler.job_scope();
            let owner = caller.clone();
            let (prepared, req) = tokio::task::spawn_blocking(move || {
                handler.prepare(&owner, &run).map(|p| (p, run))
            })
            .await
            .map_err(|_| Error::Unavailable)??;
            if now() >= expires || !(prepared.current)() {
                return Err(Error::PermissionDenied);
            }
            if req.detach {
                let ticket = jobs::start(namespace, caller.clone(), req, prepared, budget, _slot)?;
                frame(
                    &mut writer,
                    STDOUT,
                    format!("{}\n", serde_json::json!({"run_id":ticket})).as_bytes(),
                )
                .await
                .map_err(|_| Error::OutcomeUnknown)?;
                return Ok(0);
            }
            let Prepared {
                entry,
                cwd,
                current,
            } = prepared;
            let revoked = async {
                loop {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    if now() >= expires || !current() {
                        break Err(Error::PermissionDenied);
                    }
                }
            };
            tokio::select! {
                biased;
                res=revoked=>res,
                res=execute(&mut reader,&mut writer,entry,cwd,req)=>res,
            }
        })
        .await
        .unwrap_or(Err(Error::Timeout));
        po_platform::diagnosticln!(
            "Apps run time={} caller={} id={} status={:?}",
            now(),
            caller,
            id,
            result
        );
        // A partial output frame must never be interpreted as a successful exit.
        let _ = timeout(Duration::from_secs(3), async {
            match result {
                Ok(code) => frame(&mut writer, EXIT, &code.to_be_bytes()).await?,
                Err(e) => frame(&mut writer, ERROR, e.code().as_bytes()).await?,
            }
            writer.shutdown().await?;
            if interactive {
                // Rejecting a command before reading its stdin can reset an
                // IPC socket on close, discarding the error we just sent.
                // Drain only bytes in flight, bounded by this timeout and cap.
                let mut pending = reader.take(1024 * 1024);
                let _ = tokio::io::copy(&mut pending, &mut tokio::io::sink()).await;
            }
            Ok::<(), io::Error>(())
        })
        .await;
        return;
    }
    let req = serde_json::from_slice::<Request>(&bytes)
        .ok()
        .filter(Request::valid);
    let reply: Reply = match req {
        Some(req)
            if !legacy
                && matches!(req.action, Action::Status | Action::Cancel)
                && now() < expires =>
        {
            tokio::task::spawn_blocking(move || {
                if !handler.may_control_jobs(&caller) {
                    return Err(Error::PermissionDenied);
                }
                jobs::control(handler.job_scope(), &caller, req)
            })
            .await
            .unwrap_or(Err(Error::Unavailable))
        }
        Some(req)
            if !legacy
                || matches!(
                    req.action,
                    Action::List
                        | Action::Inspect
                        | Action::Install
                        | Action::Update
                        | Action::Repair
                        | Action::Uninstall
                ) =>
        {
            let action = req.action;
            let id = req
                .id
                .as_deref()
                .filter(|s| valid_id(s))
                .unwrap_or("-")
                .to_string();
            tokio::task::spawn_blocking(move || {
                let _slot = SLOTS.try_acquire().map_err(|_| Error::Busy)?;
                if now() >= expires {
                    return Err(Error::PermissionDenied);
                }
                let result = handler.handle(&caller, req);
                po_platform::diagnosticln!(
                    "Apps time={} caller={} action={:?} id={} error={:?}",
                    now(),
                    caller,
                    action,
                    id,
                    result.as_ref().err()
                );
                result
            })
            .await
            .unwrap_or(Err(Error::OutcomeUnknown))
        }
        _ => Err(Error::InvalidRequest),
    };
    let Ok(mut value) = serde_json::to_value(reply) else {
        return;
    };
    if legacy {
        fn strip(row: &mut serde_json::Value) {
            if let Some(o) = row.as_object_mut() {
                o.remove("enabled");
                o.remove("callable");
            }
        }
        if let Some(rows) = value["Ok"].as_array_mut() {
            for row in rows {
                strip(row)
            }
        } else if let Some(row) = value.get_mut("Ok") {
            strip(row)
        }
    }
    if let Ok(data) = serde_json::to_vec(&value)
        && data.len() <= MAX_REPLY
        && stream.write_u32(data.len() as u32).await.is_ok()
    {
        let _ = stream.write_all(&data).await;
        let _ = stream.shutdown().await;
    }
}

async fn receive(
    reader: &mut (impl AsyncRead + Unpin),
    mut sink: impl AsyncWrite + Unpin,
    limit: usize,
) -> io::Result<()> {
    let mut total = 0usize;
    loop {
        let kind = reader.read_u8().await?;
        let data = packet(reader, MAX_FRAME).await?;
        total = total.saturating_add(data.len());
        match kind {
            STDIN if !data.is_empty() && total <= limit => sink.write_all(&data).await?,
            EOF if data.is_empty() => return sink.shutdown().await,
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

struct Tree(process::SubtreeGuard);
impl Drop for Tree {
    fn drop(&mut self) {
        self.0.terminate(true);
    }
}

async fn execute(
    reader: &mut (impl AsyncRead + Unpin),
    writer: &mut (impl AsyncWrite + Unpin),
    entry: Entry,
    cwd: std::path::PathBuf,
    req: Invocation,
) -> Result<u32, Error> {
    const LOST: Error = Error::OutcomeUnknown;
    let (program, args) = match entry {
        Entry::Builtin(job) => {
            let mut bytes = vec![];
            if req.interactive {
                receive(reader, &mut bytes, 4 * 1024 * 1024)
                    .await
                    .map_err(|_| Error::InvalidRequest)?;
            }
            let output = tokio::task::spawn_blocking(move || job(bytes))
                .await
                .map_err(|_| LOST)??;
            for part in output.chunks(MAX_FRAME) {
                frame(writer, STDOUT, part).await.map_err(|_| LOST)?;
            }
            return Ok(0);
        }
        Entry::Shell(script) => process::native_shell_command(&script).ok_or(Error::Unavailable)?,
        Entry::Native(path) => (path, req.args),
    };
    let mut cmd = process::tokio_command(program);
    cmd.args(args)
        .current_dir(cwd)
        .env_clear()
        .kill_on_drop(true)
        .stdin(if req.interactive {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for key in [
        "HOME",
        "USER",
        "LANG",
        "TMPDIR",
        "SystemRoot",
        "TEMP",
        "USERPROFILE",
        "LOCALAPPDATA",
        "APPDATA",
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XDG_RUNTIME_DIR",
    ] {
        if let Some(v) = std::env::var_os(key) {
            cmd.env(key, v);
        }
    }
    process::set_app_path(&mut cmd);
    cmd.envs(req.env);
    if req.tty {
        return pty::run(reader, writer, cmd, req.interactive).await;
    }
    process::isolate_tokio(&mut cmd);
    let mut child = cmd.spawn().map_err(|_| Error::Unavailable)?;
    let _tree = Tree(process::SubtreeGuard::attach_pid(child.id()));
    let (mut stdout, mut stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let stdin = child.stdin.take();
    let input = async {
        if let Some(sink) = stdin
            && let Err(e) = receive(reader, sink, usize::MAX).await
            && e.kind() != io::ErrorKind::BrokenPipe
        {
            return Err(LOST);
        }
        // EOF closes only the child's stdin. Disconnect or cancel ends the subtree.
        let _ = reader.read_u8().await;
        Err(LOST)
    };
    let output = async {
        let (mut out, mut err) = (vec![0; MAX_FRAME], vec![0; MAX_FRAME]);
        let (mut a, mut b) = (true, true);
        while a || b {
            tokio::select! {
                n=stdout.read(&mut out),if a=>{
                    let n=n.map_err(|_|LOST)?;
                    if n==0{a=false}else{frame(writer,STDOUT,&out[..n]).await.map_err(|_|LOST)?}
                }
                n=stderr.read(&mut err),if b=>{
                    let n=n.map_err(|_|LOST)?;
                    if n==0{b=false}else{frame(writer,STDERR,&err[..n]).await.map_err(|_|LOST)?}
                }
            }
        }
        let status = child.wait().await.map_err(|_| LOST)?;
        Ok(status.code().unwrap_or(1) as u32)
    };
    tokio::select! {r=input=>r,r=output=>r}
}
