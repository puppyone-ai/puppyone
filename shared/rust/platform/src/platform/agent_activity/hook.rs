//! Port of `bridge/puppyone-agent-hook.mjs`: the process an Agent CLI runs
//! for each Hook event. Outside a prepared PuppyOne terminal (no endpoint in
//! the environment) it does nothing; inside one it projects the event and
//! sends one frame. It always exits successfully and within the Hook's
//! timeout, so it can never fail or slow the Agent's tool call.
use super::{env, limits, projector, transport::Envelope, valid_provider_id};
use std::io::Read;

/// The executable's argument that selects this mode (before any UI starts).
pub const FLAG: &str = "--agent-activity-hook";

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let lookup = |key: &str| std::env::var(key).ok();
    let cwd = std::env::current_dir()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let _ = forward(&lookup, &args, std::io::stdin(), &cwd, |endpoint, frame| {
        send(endpoint, frame)
    });
}

/// `forwardHookInput`.
pub fn forward(
    lookup: &dyn Fn(&str) -> Option<String>,
    args: &[String],
    input: impl Read,
    cwd: &str,
    send: impl FnOnce(&str, &str) -> bool,
) -> bool {
    let value = |key: &str| lookup(key).filter(|v| !v.is_empty());
    let (Some(endpoint), Some(token), Some(terminal_session_id)) = (
        value(env::ENDPOINT),
        value(env::TOKEN),
        value(env::TERMINAL_SESSION_ID),
    ) else {
        return false;
    };
    let Some(provider_id) = value(env::PROVIDER).or_else(|| provider_argument(args)) else {
        return false;
    };
    let Some(raw) = read_bounded(input, limits::FRAME_BYTES * 4) else {
        return false;
    };
    let Ok(native) = serde_json::from_slice::<serde_json::Value>(&raw) else {
        return false;
    };
    let Some(payload) = projector::project(&native, cwd) else {
        return false;
    };
    let frame = Envelope {
        terminal_session_id,
        provider_id,
        token,
        payload,
    }
    .to_frame();
    frame.len() <= limits::FRAME_BYTES && send(&endpoint, &frame)
}

fn provider_argument(args: &[String]) -> Option<String> {
    let index = args.iter().position(|a| a == "--provider")?;
    args.get(index + 1)
        .filter(|p| valid_provider_id(p))
        .cloned()
}

fn read_bounded(mut input: impl Read, limit: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = input.read(&mut chunk).ok()?;
        if n == 0 {
            return (!bytes.is_empty()).then_some(bytes);
        }
        bytes.extend_from_slice(&chunk[..n]);
        if bytes.len() > limit {
            return None;
        }
    }
}

/// `sendFrame`: one connection, 200ms at most.
#[cfg(unix)]
pub(super) fn send(endpoint: &str, frame: &str) -> bool {
    use std::io::Write as _;
    let Ok(mut stream) = std::os::unix::net::UnixStream::connect(endpoint) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(200)));
    let sent = stream.write_all(frame.as_bytes()).is_ok();
    let _ = stream.shutdown(std::net::Shutdown::Write);
    sent
}
#[cfg(not(unix))]
pub(super) fn send(endpoint: &str, frame: &str) -> bool {
    use std::{
        io::Write as _,
        net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream},
        time::Duration,
    };
    let Ok(port_text) = std::fs::read_to_string(endpoint) else {
        return false;
    };
    let Ok(port) = port_text.trim().parse::<u16>() else {
        return false;
    };
    if port == 0 {
        return false;
    }
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(200)) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let sent = stream.write_all(frame.as_bytes()).is_ok();
    let _ = stream.shutdown(Shutdown::Write);
    sent
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/unit/po_platform/agent_activity/hook.rs"]
mod unit_tests;
