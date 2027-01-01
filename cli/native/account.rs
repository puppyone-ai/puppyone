use super::Action;
use po_client::{
    application::computers::access::ComputerAccess,
    cloud_access::account::{
        Broker, BrowserEvent, Environment, Snapshot, Status, deployment::DeploymentCapabilities,
    },
    server_access::connections::ServerConnections,
};
use po_platform::platform::{desktop, fs};
use std::{
    fs::{File, TryLockError},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

// Only the sign-in / refresh / sign-out transaction owns the process lock.
async fn acquire(path: &Path) -> Result<File, String> {
    let lock = fs::open_path_nofollow_private_write(&path.join("session.lock"))
        .map_err(|e| e.to_string())?;
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(lock),
                Err(TryLockError::WouldBlock) => {
                    tokio::time::sleep(Duration::from_millis(50)).await
                }
                Err(TryLockError::Error(e)) => return Err(e.to_string()),
            }
        }
    })
    .await
    .map_err(|_| "Timed out waiting for Computer sign-in.")?
}

// A random, non-secret login generation. Logout invalidates existing
// commands even if the same user signs in again before their next check.
struct Generation(PathBuf);
impl Generation {
    fn read(&self) -> std::io::Result<[u8; 16]> {
        let mut id = [0; 16];
        fs::open_path_nofollow_read(&self.0)?.read_exact(&mut id)?;
        Ok(id)
    }
    fn current(&self) -> std::io::Result<[u8; 16]> {
        match self.read() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let id = *uuid::Uuid::new_v4().as_bytes();
                fs::open_private_create_new(&self.0)?.write_all(&id)?;
                Ok(id)
            }
            other => other,
        }
    }
    fn revoke(&self) -> Result<(), String> {
        match std::fs::remove_file(&self.0) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

pub(super) struct Session {
    broker: Arc<Broker>,
    capabilities: fn(&Environment) -> DeploymentCapabilities,
    browser: async_channel::Receiver<BrowserEvent>,
    // Do not let concurrent processes race a rotating refresh credential.
    lock: Option<File>,
    generation: Generation,
    id: Option<[u8; 16]>,
}

impl Session {
    pub(super) async fn open() -> Result<Self, String> {
        let environment = Environment::configured().map_err(|e| e.to_string())?;
        let path = Broker::computer_directory(&environment);
        fs::create_private_dir_all(&path).map_err(|e| e.to_string())?;
        let lock = acquire(&path).await?;
        let (broker, browser) = Broker::native_computer(environment).map_err(|e| e.to_string())?;
        Ok(Self {
            broker,
            capabilities: po_client::application::deployment::Deployment::probe_once,
            browser,
            lock: Some(lock),
            generation: Generation(path.join("login.id")),
            id: None,
        })
    }

    async fn settled(&self) -> Result<Snapshot, String> {
        let mut updates = self.broker.subscribe();
        let state = updates
            .wait_for(|state| {
                matches!(
                    state.status,
                    Status::Authenticated
                        | Status::SignedOut
                        | Status::Offline
                        | Status::StorageBlocked
                )
            })
            .await
            .map_err(|_| "Login closed.")?
            .clone();
        Ok(state)
    }

    async fn login(&self) -> Result<Snapshot, String> {
        let thread = self.broker.sign_in_tracked().map_err(|e| e.to_string())?;
        let mut completed = tokio::task::spawn_blocking(move || thread.join().is_ok());
        tokio::select! {
            event = self.browser.recv() => {
                let event = event.map_err(|_| "Login closed.")?;
                if !self.broker.browser_current(&event) || desktop::open_url(&event.url).is_err() {
                    self.broker.cancel();
                    return Err("Could not open the sign-in page.".into());
                }
                eprintln!("Complete sign-in in your browser.");
                if !completed.await.unwrap_or(false) {
                    return Err("Sign-in failed.".into());
                }
            }
            done = &mut completed => {
                if !done.unwrap_or(false) {
                    return Err("Sign-in failed.".into());
                }
            }
        }
        self.settled().await
    }

    pub(super) async fn authorize(
        &mut self,
        action: &Action<'_>,
    ) -> Result<Option<Arc<ServerConnections>>, String> {
        if self.lock.is_none() {
            return Err("Computer login is already in use.".into());
        }
        if matches!(action, Action::Logout) {
            self.generation.revoke()?;
        }
        self.broker.restore();
        let mut state = self.settled().await?;
        if matches!(action, Action::Logout) {
            self.broker.sign_out();
            let result = self.settled().await?;
            if let Some(error) = result.error {
                return Err(error.to_string());
            }
            eprintln!("Signed out of PuppyOne CLI.");
            return Ok(None);
        }
        if matches!(action, Action::Login) && state.status == Status::SignedOut {
            self.generation.revoke()?;
            state = self.login().await?;
        }
        if let Some(error) = state.error {
            return Err(error.to_string());
        }
        let account = state
            .account
            .filter(|_| state.status == Status::Authenticated)
            .ok_or("not_authenticated: Run 'puppyone account login' to sign in.")?;
        if let Action::Whoami { json } = action {
            if *json {
                println!("{}", serde_json::json!({"email": account.email}));
            } else {
                println!("{:?}", account.email);
            }
            return Ok(None);
        }
        if matches!(action, Action::Login) {
            eprintln!("Signed in as {:?}.", account.email);
            return Ok(None);
        }
        // Personal CLI mode only. Chat delegation uses the Server's existing grant.
        let environment = state.environment;
        let discover = self.capabilities;
        let caps = tokio::task::spawn_blocking(move || discover(&environment))
            .await
            .map_err(|_| "Could not read deployment capabilities.".to_string())?;
        if !caps.personal_computers {
            return Err(
                "unavailable: Personal computers are unavailable on this deployment.".into(),
            );
        }
        self.id = Some(self.generation.current().map_err(|e| e.to_string())?);
        self.broker
            .pin_computer_access(&account.binding)
            .map_err(|e| e.to_string())?;
        self.lock.take();
        ComputerAccess::command_connections(self.broker.clone(), account.binding)
            .map(Some)
            .ok_or_else(|| "Account changed. Retry the command.".into())
    }

    pub(super) fn current(&self) -> bool {
        self.id
            .is_some_and(|id| self.generation.read().ok() == Some(id))
    }

    pub(super) async fn revoked(&self) {
        while self.current() {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    pub(super) async fn close(&self) -> Result<(), String> {
        if self.lock.is_none() {
            self.broker.shutdown();
            return Ok(());
        }
        self.broker
            .shutdown_and_drain()
            .recv()
            .await
            .map_err(|_| "Could not close the CLI login.")?
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[path = "../../tests/regression/computers/integration/po_app/computer_account.rs"]
mod integration_tests;
