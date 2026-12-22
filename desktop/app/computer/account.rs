use super::Action;
use po_platform::platform::{desktop, fs};
use po_workspace::{
    cloud::auth::{Broker, BrowserEvent, Environment, Snapshot, Status},
    workspace::hosts::remote::{BrokerCloud, Hosts},
};
use std::{fs::File, sync::Arc};

pub(super) struct Session {
    broker: Arc<Broker>,
    browser: async_channel::Receiver<BrowserEvent>,
    // Do not let concurrent processes race a rotating refresh credential.
    _lock: File,
}

impl Session {
    pub(super) fn open() -> Result<Self, String> {
        let environment = Environment::configured().map_err(|e| e.to_string())?;
        let path = Broker::computer_directory(&environment);
        fs::create_private_dir_all(&path).map_err(|e| e.to_string())?;
        let lock = fs::open_path_nofollow_private_write(&path.join("session.lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock()
            .map_err(|_| "Another computer command is using this login.")?;
        let (broker, browser) = Broker::native_computer(environment).map_err(|e| e.to_string())?;
        Ok(Self {
            broker,
            browser,
            _lock: lock,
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

    pub(super) async fn authorize(&self, action: Action<'_>) -> Result<Option<Arc<Hosts>>, String> {
        self.broker.restore();
        let mut state = self.settled().await?;
        if matches!(action, Action::Logout) {
            self.broker.sign_out();
            let result = self.settled().await?;
            if let Some(error) = result.error {
                return Err(error.to_string());
            }
            eprintln!("Signed out of Computer CLI.");
            return Ok(None);
        }
        if matches!(action, Action::Login) && state.status == Status::SignedOut {
            state = self.login().await?;
        }
        if let Some(error) = state.error {
            return Err(error.to_string());
        }
        let account = state
            .account
            .filter(|_| state.status == Status::Authenticated)
            .ok_or("Run 'computer login' to sign in.")?;
        if matches!(action, Action::Login) {
            eprintln!("Signed in as {:?}.", account.email);
            return Ok(None);
        }
        Ok(Some(Hosts::new(Arc::new(BrokerCloud {
            broker: self.broker.clone(),
            binding: account.binding,
            cancel: Default::default(),
        }))))
    }

    pub(super) async fn close(&self) -> Result<(), String> {
        self.broker
            .shutdown_and_drain()
            .recv()
            .await
            .map_err(|_| "Could not close the CLI login.")?
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[path = "../../../tests/regression/hosts/integration/po_app/computer_account.rs"]
mod integration_tests;
