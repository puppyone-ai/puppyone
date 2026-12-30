//! An App-owned PTY. No Terminal Server or interactive shell session.
use super::*;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::io::{Read, Write};
use tokio::sync::mpsc;

pub(super) async fn run(
    reader: &mut (impl AsyncRead + Unpin),
    writer: &mut (impl AsyncWrite + Unpin),
    command: tokio::process::Command,
    interactive: bool,
) -> Result<u32, Error> {
    let raw = command.as_std();
    let mut start = CommandBuilder::new(raw.get_program());
    start.args(raw.get_args());
    start.cwd(raw.get_current_dir().ok_or(Error::InvalidRequest)?);
    start.env_clear();
    for (key, value) in raw.get_envs() {
        if let Some(value) = value {
            start.env(key, value)
        }
    }
    start.env("TERM", "xterm-256color");
    let unavailable = |_| Error::Unavailable;
    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(unavailable)?;
    #[cfg(unix)]
    if !interactive {
        po_platform::platform::terminal::suppress_pty_echo(&*pair.master)
            .map_err(|_| Error::Unavailable)?;
    }
    let mut source = pair.master.try_clone_reader().map_err(unavailable)?;
    let mut target = pair.master.take_writer().map_err(unavailable)?;
    let (send, mut data) = mpsc::channel(4);
    let (input, mut recv) = mpsc::channel::<Vec<u8>>(4);
    // Start draining before spawning a short-lived command. On macOS a PTY
    // hangup can discard output if the reader is still waiting for a worker.
    let (ready, draining) = tokio::sync::oneshot::channel();
    let pump = tokio::task::spawn_blocking(move || {
        let mut buf = vec![0; MAX_FRAME];
        if ready.send(()).is_err() {
            return Ok(());
        }
        loop {
            match source.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if send.blocking_send(buf[..n].to_owned()).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return Err(Error::OutcomeUnknown),
            }
        }
        Ok(())
    });
    draining.await.map_err(|_| Error::Unavailable)?;
    let mut child = pair.slave.spawn_command(start).map_err(unavailable)?;
    let _tree = Tree(process::SubtreeGuard::attach_pid(child.process_id()));
    drop(pair.slave);
    tokio::task::spawn_blocking(move || {
        while let Some(buf) = recv.blocking_recv() {
            if target.write_all(&buf).and_then(|_| target.flush()).is_err() {
                break;
            }
        }
    });
    let status = tokio::task::spawn_blocking(move || child.wait());
    let output = async {
        while let Some(buf) = data.recv().await {
            frame(writer, STDOUT, &buf)
                .await
                .map_err(|_| Error::OutcomeUnknown)?;
        }
        pump.await.map_err(|_| Error::OutcomeUnknown)??;
        let status = status
            .await
            .map_err(|_| Error::OutcomeUnknown)?
            .map_err(|_| Error::OutcomeUnknown)?;
        Ok(status.exit_code())
    };
    let upload = async {
        if interactive {
            loop {
                let kind = reader.read_u8().await.map_err(|_| Error::OutcomeUnknown)?;
                let bytes = packet(reader, MAX_FRAME)
                    .await
                    .map_err(|_| Error::OutcomeUnknown)?;
                match kind {
                    STDIN if !bytes.is_empty() => {
                        input.send(bytes).await.map_err(|_| Error::OutcomeUnknown)?
                    }
                    EOF if bytes.is_empty() => break,
                    _ => return Err(Error::OutcomeUnknown),
                }
            }
        }
        let _ = input.send(vec![4]).await;
        let _ = reader.read_u8().await;
        Err(Error::OutcomeUnknown)
    };
    tokio::select! {res=output=>res,res=upload=>res}
}
