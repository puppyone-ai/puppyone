//! Bridge an authorized SSH execution channel to a sandboxed process.
use super::files::Folders;
use russh::{Channel, ChannelMsg, server::Msg};
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::Arc,
};
use tokio::sync::{mpsc, watch};

pub use po_platform::platform::sandbox::{
    Execution, FolderSandbox, Mechanism, OwnerSignIn, Prepared, Pty, Run, agent_state_paths, bubblewrap_args,
    seatbelt_profile,
};

pub(super) trait RunGrant {
    fn capability(&self) -> super::protocol::Capability;
    fn allowed(&self, grant: &super::files::Grant) -> bool;
}

impl RunGrant for Run {
    fn capability(&self) -> super::protocol::Capability {
        use super::protocol::Capability;
        match self {
            Self::Shell | Self::Command(_) | Self::Scoped(_) => Capability::Shell,
            Self::Agent(_) | Self::SignIn(_) => Capability::Agent,
        }
    }

    /// Evaluate one coherent grant both at SSH admission and immediately
    /// before spawn. The requested operation determines its own capability.
    fn allowed(&self, grant: &super::files::Grant) -> bool {
        grant.allows(self.capability())
    }
}

/// Bridges one session channel to `run` in the folder, until either ends.
#[allow(clippy::too_many_arguments)]
pub async fn bridge(
    execution: Arc<dyn Execution>,
    folders: Arc<dyn Folders>,
    folder: String,
    run: Run,
    pty: Option<Pty>,
    env: Vec<(String, String)>,
    sizes: watch::Receiver<(u16, u16)>,
    channel: Channel<Msg>,
    mut revoked: watch::Receiver<bool>,
) {
    let (mut read, write) = channel.split();
    let fail = |code: u32, message: &'static str| {
        let write = &write;
        async move {
            let _ = write
                .extended_data_bytes(1, format!("PuppyOne: {message}\r\n").into_bytes())
                .await;
            let _ = write.exit_status(code).await;
            let _ = write.eof().await;
            let _ = write.close().await;
        }
    };
    let Some(grant) = folders
        .resolve(&folder)
        .filter(|g| !*revoked.borrow() && run.allowed(g))
    else {
        fail(126, "folder_unavailable").await;
        return;
    };
    let prepared = match execution.prepare(&grant.root, &run) {
        Ok(prepared) => prepared,
        Err(code) => {
            fail(126, code).await;
            return;
        }
    };
    let env: Vec<(String, String)> = prepared.env.iter().cloned().chain(env).collect();
    let (input, inputs) = std::sync::mpsc::channel::<Vec<u8>>();
    // Pipe readers are blocking threads. Apply backpressure after 1 MiB
    // instead of buffering an unbounded command result behind a slow tunnel.
    let (output, mut outputs) = mpsc::channel::<(bool, Vec<u8>)>(64);
    let (done, mut status) = mpsc::unbounded_channel::<u32>();
    let root = grant.root.clone();
    let spawned = match pty {
        Some(pty) => spawn_pty(prepared, root, env, pty, sizes, inputs, output, done),
        None => spawn_plain(prepared, root, env, inputs, output, done),
    };
    let pid = match spawned {
        Ok(pid) => pid,
        Err(code) => {
            fail(127, code).await;
            return;
        }
    };
    let mut stdin_open = true;
    let mut output_open = true;
    loop {
        tokio::select! {
            _ = revoked.changed() => {
                end_group(pid);
                // No exit status was observed. The client must not assume
                // that a partially executed command is safe to replay.
                let _ = write.close().await;
                return;
            }
            message = read.wait() => match message {
                Some(ChannelMsg::Data { data }) if stdin_open => {
                    let _ = input.send(data.to_vec());
                }
                Some(ChannelMsg::Eof) if stdin_open => {
                    let _ = input.send(Vec::new());
                    stdin_open = false;
                }
                // The other computer went away: what it started here ends.
                None | Some(ChannelMsg::Close) => {
                    end_group(pid);
                    return;
                }
                _ => {}
            },
            chunk = outputs.recv(), if output_open => match chunk {
                Some((false, bytes)) => {
                    let _ = write.data_bytes(bytes).await;
                }
                Some((true, bytes)) => {
                    let _ = write.extended_data_bytes(1, bytes).await;
                }
                None => output_open = false,
            },
            code = status.recv() => {
                while let Ok(Some((stderr, bytes))) = tokio::time::timeout(
                    std::time::Duration::from_millis(250),
                    outputs.recv(),
                )
                .await
                {
                    let _ = if stderr {
                        write.extended_data_bytes(1, bytes).await
                    } else {
                        write.data_bytes(bytes).await
                    };
                }
                let _ = write.exit_status(code.unwrap_or(1)).await;
                let _ = write.eof().await;
                let _ = write.close().await;
                return;
            }
        }
    }
}

/// Ends a session's whole process group (`stopAll`).
fn end_group(pid: i32) {
    if pid > 0 {
        let _ = crate::platform::process::terminate_pid(pid as u32, true, true);
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_pty(
    prepared: Prepared,
    root: PathBuf,
    env: Vec<(String, String)>,
    pty: Pty,
    mut sizes: watch::Receiver<(u16, u16)>,
    inputs: std::sync::mpsc::Receiver<Vec<u8>>,
    output: mpsc::Sender<(bool, Vec<u8>)>,
    done: mpsc::UnboundedSender<u32>,
) -> Result<i32, &'static str> {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    let size = |cols: u16, rows: u16| PtySize {
        rows,
        cols,
        pixel_width: 0,
        pixel_height: 0,
    };
    let pair = native_pty_system()
        .openpty(size(pty.cols, pty.rows))
        .map_err(|_| "start_failed")?;
    let mut command = CommandBuilder::new(&prepared.program);
    command.args(&prepared.args);
    command.cwd(&root);
    command.env_clear();
    command.env(
        "TERM",
        if pty.term.is_empty() {
            "xterm-256color"
        } else {
            &pty.term
        },
    );
    for (key, value) in &env {
        command.env(key, value);
    }
    let mut child = pair
        .slave
        .spawn_command(command)
        .map_err(|_| "start_failed")?;
    drop(pair.slave);
    // The pty's child leads its own session, so its group is its pid.
    let pid = child.process_id().map_or(0, |p| p as i32);
    let mut reader = pair.master.try_clone_reader().map_err(|_| "start_failed")?;
    let mut writer = pair.master.take_writer().map_err(|_| "start_failed")?;
    std::thread::spawn(move || {
        let mut buffer = [0u8; 16 * 1024];
        while let Ok(n) = reader.read(&mut buffer) {
            if n == 0 || output.blocking_send((false, buffer[..n].to_vec())).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        while let Ok(bytes) = inputs.recv() {
            if bytes.is_empty() || writer.write_all(&bytes).is_err() {
                break;
            }
        }
    });
    let master = pair.master;
    tokio::spawn(async move {
        while sizes.changed().await.is_ok() {
            let (cols, rows) = *sizes.borrow();
            let _ = master.resize(size(cols, rows));
        }
    });
    std::thread::spawn(move || {
        let code = child.wait().map(|s| s.exit_code()).unwrap_or(1);
        let _ = done.send(code);
    });
    Ok(pid)
}

fn spawn_plain(
    prepared: Prepared,
    root: PathBuf,
    env: Vec<(String, String)>,
    inputs: std::sync::mpsc::Receiver<Vec<u8>>,
    output: mpsc::Sender<(bool, Vec<u8>)>,
    done: mpsc::UnboundedSender<u32>,
) -> Result<i32, &'static str> {
    let mut command = crate::platform::process::command(&prepared.program);
    crate::platform::process::isolate(&mut command);
    let mut child = command
        .args(&prepared.args)
        .current_dir(&root)
        .env_clear()
        .envs(env)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|_| "start_failed")?;
    let pid = child.id() as i32;
    let (mut stdin, stdout, stderr) = (
        child.stdin.take().ok_or("start_failed")?,
        child.stdout.take().ok_or("start_failed")?,
        child.stderr.take().ok_or("start_failed")?,
    );
    std::thread::spawn(move || {
        while let Ok(bytes) = inputs.recv() {
            if bytes.is_empty() || stdin.write_all(&bytes).is_err() {
                break;
            }
        }
    });
    let pipe =
        |mut from: Box<dyn Read + Send>, err: bool, output: mpsc::Sender<(bool, Vec<u8>)>| {
            std::thread::spawn(move || {
                let mut buffer = [0u8; 16 * 1024];
                while let Ok(n) = from.read(&mut buffer) {
                    if n == 0 || output.blocking_send((err, buffer[..n].to_vec())).is_err() {
                        break;
                    }
                }
            })
        };
    let out = pipe(Box::new(stdout), false, output.clone());
    let err = pipe(Box::new(stderr), true, output);
    std::thread::spawn(move || {
        let code = child
            .wait()
            .ok()
            .and_then(|s| s.code())
            .map_or(1, |c| c as u32);
        let _ = out.join();
        let _ = err.join();
        let _ = done.send(code);
    });
    Ok(pid)
}

#[cfg(test)]
#[path = "../../../tests/regression/server/integration/po_server_runtime/process_channel.rs"]
mod integration_tests;

#[cfg(all(test, target_os = "macos", feature = "native-probes"))]
#[path = "../../../tests/regression/server/native/po_server_runtime/process_channel.rs"]
mod e2e_native_tests;
