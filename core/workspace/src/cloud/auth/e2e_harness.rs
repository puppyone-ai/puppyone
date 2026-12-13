//! Feature-gated (`test-support`) CLI harness that drives the real native
//! `cloud::auth::Broker`, `Http` transport, and loopback callback server for
//! cross-repo end-to-end authentication tests (`e2e/desktop-login/`).
//!
//! Never compiled into production builds or packaged installers. Never emits
//! access tokens, refresh tokens, or other secrets to stdout/stderr.
use super::{
    fixtures::MemoryStore,
    http::Http,
    model::{Environment, Snapshot, Status},
    service::{Broker, BrowserEvent},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Write},
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum Command {
    SignIn {
        #[serde(default = "default_start_timeout_ms")]
        timeout_ms: u64,
    },
    SignUp {
        #[serde(default = "default_start_timeout_ms")]
        timeout_ms: u64,
    },
    WaitAuthenticated {
        #[serde(default = "default_wait_timeout_ms")]
        timeout_ms: u64,
    },
    Restore {
        #[serde(default = "default_start_timeout_ms")]
        timeout_ms: u64,
    },
    SignOut {
        #[serde(default = "default_start_timeout_ms")]
        timeout_ms: u64,
    },
    ReadState,
    Quit,
}

fn default_start_timeout_ms() -> u64 {
    30_000
}

fn default_wait_timeout_ms() -> u64 {
    90_000
}

fn status_name(status: Status) -> &'static str {
    match status {
        Status::SignedOut => "signed-out",
        Status::Restoring => "restoring",
        Status::SigningIn => "signing-in",
        Status::Authenticated => "authenticated",
        Status::Offline => "offline",
        Status::Refreshing => "refreshing",
        Status::SigningOut => "signing-out",
        Status::StorageBlocked => "storage-blocked",
    }
}

fn state_json(snapshot: &Snapshot, store: &MemoryStore) -> Value {
    let saved = store.saved.lock().unwrap();
    let has_refresh_credential = saved.is_some();
    let credential_valid = saved.as_ref().is_some_and(|c| c.valid());
    drop(saved);
    json!({
        "status": status_name(snapshot.status),
        "epoch": snapshot.epoch,
        "email": snapshot.account.as_ref().map(|a| a.email.as_str()),
        "user_id": snapshot.account.as_ref().map(|a| a.binding.user.as_str()),
        "error": snapshot.error.map(|e| format!("{e:?}")),
        "error_message": snapshot.error.map(|e| e.to_string()),
        "has_refresh_credential": has_refresh_credential,
        "credential_valid": credential_valid,
    })
}

fn emit(out: &mut impl Write, payload: &Value) -> io::Result<()> {
    writeln!(out, "{payload}")?;
    out.flush()
}

fn wait_for_browser_event(
    broker: &Broker,
    browser_rx: &async_channel::Receiver<BrowserEvent>,
    store: &MemoryStore,
    timeout: Duration,
) -> Value {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(event) = browser_rx.try_recv() {
            let snapshot = broker.subscribe().borrow().clone();
            return json!({
                "event": "browser_url",
                "url": event.url,
                "epoch": event.epoch,
                "state": state_json(&snapshot, store),
            });
        }
        let snapshot = broker.subscribe().borrow().clone();
        if snapshot.status != Status::SigningIn {
            return json!({
                "event": "error",
                "message": snapshot
                    .error
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "Desktop sign-in exited before emitting a login URL.".into()),
                "state": state_json(&snapshot, store),
            });
        }
        if Instant::now() >= deadline {
            return json!({
                "event": "error",
                "message": "Timed out waiting for Desktop login URL.",
                "state": state_json(&snapshot, store),
            });
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn wait_until(
    broker: &Broker,
    timeout: Duration,
    done: impl Fn(&Snapshot) -> bool,
) -> (Snapshot, bool) {
    let deadline = Instant::now() + timeout;
    loop {
        let snapshot = broker.subscribe().borrow().clone();
        if done(&snapshot) {
            return (snapshot, true);
        }
        if Instant::now() >= deadline {
            return (snapshot, false);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Runs the JSON-lines stdin/stdout E2E harness using `CLOUD_API_BASE` and
/// `CLOUD_WEB_ORIGIN`.
pub fn run_cli() -> Result<(), String> {
    let api_base = std::env::var("CLOUD_API_BASE")
        .map_err(|_| "Missing required environment variable CLOUD_API_BASE".to_owned())?;
    let web_origin = std::env::var("CLOUD_WEB_ORIGIN")
        .map_err(|_| "Missing required environment variable CLOUD_WEB_ORIGIN".to_owned())?;
    let environment = Environment::new(api_base.trim(), web_origin.trim())
        .map_err(|e| format!("Invalid CLOUD_API_BASE / CLOUD_WEB_ORIGIN: {e}"))?;
    let http = Http::new().map_err(|e| format!("Failed to initialize native HTTP client: {e}"))?;
    let store = Arc::new(MemoryStore::default());
    let (broker, browser_rx) = Broker::new(environment, Arc::new(http), store.clone());

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    let initial = broker.subscribe().borrow().clone();
    emit(
        &mut out,
        &json!({
            "event": "ready",
            "state": state_json(&initial, &store),
        }),
    )
    .map_err(|e| format!("Failed to write ready event: {e}"))?;

    for line in stdin.lock().lines() {
        let line = line.map_err(|e| format!("Failed to read stdin: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let command: Command = match serde_json::from_str(trimmed) {
            Ok(cmd) => cmd,
            Err(error) => {
                let snapshot = broker.subscribe().borrow().clone();
                emit(
                    &mut out,
                    &json!({
                        "event": "error",
                        "message": format!("Invalid harness command: {error}"),
                        "state": state_json(&snapshot, &store),
                    }),
                )
                .map_err(|e| format!("Failed to write error event: {e}"))?;
                continue;
            }
        };

        let response = match command {
            Command::SignIn { timeout_ms } => {
                while browser_rx.try_recv().is_ok() {}
                broker.sign_in();
                wait_for_browser_event(
                    &broker,
                    &browser_rx,
                    &store,
                    Duration::from_millis(timeout_ms),
                )
            }
            Command::SignUp { timeout_ms } => {
                while browser_rx.try_recv().is_ok() {}
                broker.sign_up();
                wait_for_browser_event(
                    &broker,
                    &browser_rx,
                    &store,
                    Duration::from_millis(timeout_ms),
                )
            }
            Command::WaitAuthenticated { timeout_ms } => {
                let (snapshot, completed) =
                    wait_until(&broker, Duration::from_millis(timeout_ms), |s| {
                        s.status == Status::Authenticated
                            || (s.error.is_some()
                                && !matches!(
                                    s.status,
                                    Status::SigningIn | Status::Refreshing | Status::Restoring
                                ))
                    });
                json!({
                    "event": "state",
                    "timed_out": !completed,
                    "state": state_json(&snapshot, &store),
                })
            }
            Command::Restore { timeout_ms } => {
                broker.restore();
                let (snapshot, completed) =
                    wait_until(&broker, Duration::from_millis(timeout_ms), |s| {
                        !matches!(s.status, Status::Restoring | Status::Refreshing)
                    });
                json!({
                    "event": "state",
                    "timed_out": !completed,
                    "state": state_json(&snapshot, &store),
                })
            }
            Command::SignOut { timeout_ms } => {
                broker.sign_out();
                let (snapshot, completed) =
                    wait_until(&broker, Duration::from_millis(timeout_ms), |s| {
                        s.status != Status::SigningOut
                    });
                json!({
                    "event": "state",
                    "timed_out": !completed,
                    "state": state_json(&snapshot, &store),
                })
            }
            Command::ReadState => {
                let snapshot = broker.subscribe().borrow().clone();
                json!({
                    "event": "state",
                    "state": state_json(&snapshot, &store),
                })
            }
            Command::Quit => {
                broker.shutdown();
                let _ = emit(&mut out, &json!({ "event": "bye" }));
                break;
            }
        };

        emit(&mut out, &response).map_err(|e| format!("Failed to write response: {e}"))?;
    }

    broker.shutdown();
    Ok(())
}
