//! A visible personal computer has one history subscription. Read grants
//! serially, then refresh only the grant whose directory changed.
use super::{PersonalHistoryPage, SharedFolder, project_page, unavailable};
use crate::{MachineTarget, MobileError, blocking, runtime};
use po_client::application::chat::directory::{DirectoryGrant, DirectoryRefresh};
use po_client::cloud_access::account::Cancellation;
use po_client::server_access::{agent::AgentClient, protocol::Capability};
use po_contracts::agent::contract::session_port::SessionPortErrorCode;
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::sync::watch;
use tokio::task::JoinSet;

#[derive(uniffi::Enum)]
pub enum PersonalHistoryChange {
    Available {
        page: PersonalHistoryPage,
    },
    /// Forget this grant's Server rows, including open ones.
    Denied,
    /// Preserve the last readable page.
    Unavailable,
}

#[derive(uniffi::Record)]
pub struct PersonalHistoryUpdate {
    pub folder: String,
    pub admission: String,
    pub change: PersonalHistoryChange,
    pub loading: bool,
    /// One successful folder cannot hide another folder's failure.
    pub issue: Option<String>,
}

struct Observation {
    page: PersonalHistoryPage,
    single: bool,
    client: AgentClient,
    changes: watch::Receiver<()>,
}

impl SharedFolder {
    fn observe_history(&self) -> Result<Observation, MobileError> {
        let client = self.agent_client()?;
        let grant = DirectoryGrant::for_share(self.is_home, self.name.clone());
        let result = grant.subscribe(&client, Vec::new());
        self.current(Capability::Agent)?;
        let (snapshot, changes) = result.map_err(|e| match e.code {
            SessionPortErrorCode::Unauthorized | SessionPortErrorCode::PermissionDenied => {
                MobileError::DirectoryDenied { reason: e.message }
            }
            _ => MobileError::Failed { reason: e.message },
        })?;
        Ok(Observation {
            single: snapshot.is_single_folder(),
            page: project_page(&MachineTarget::personal_key(&self.device), snapshot),
            client,
            changes,
        })
    }
}

#[uniffi::export]
impl SharedFolder {
    pub async fn sessions(self: Arc<Self>) -> Result<PersonalHistoryPage, MobileError> {
        blocking(move || self.observe_history().map(|o| o.page)).await
    }
}

type Update = (Arc<SharedFolder>, PersonalHistoryUpdate);

#[derive(uniffi::Object)]
pub struct ServerHistoryFeed {
    updates: async_channel::Receiver<Update>,
    stop: Cancellation,
}

#[uniffi::export]
impl ServerHistoryFeed {
    pub async fn next_history(&self) -> Result<Option<PersonalHistoryUpdate>, MobileError> {
        let (folder, update) = tokio::select! {
            biased;
            _ = self.stop.cancelled() => return Ok(None),
            received = self.updates.recv() => match received {
                Ok(value) => value,
                Err(_) => return Ok(None),
            },
        };
        // Even a buffered result must not outlive its account or admission.
        if self.stop.is_cancelled() {
            return Ok(None);
        }
        folder.current(Capability::Agent)?;
        Ok(Some(update))
    }

    pub fn stop_history(&self) {
        self.stop.cancel();
    }
}

impl Drop for ServerHistoryFeed {
    fn drop(&mut self) {
        self.stop_history();
    }
}

/// A feed cannot combine accounts, machines or two generations of a grant.
/// The caller only supplies the Agent grants of the visible computer.
#[uniffi::export]
pub fn follow_personal_history(
    mut folders: Vec<Arc<SharedFolder>>,
) -> Result<Arc<ServerHistoryFeed>, MobileError> {
    folders.sort_by(|a, b| a.folder.cmp(&b.folder));
    let first = folders.first().ok_or_else(unavailable)?;
    for (index, folder) in folders.iter().enumerate() {
        if !folder.owner.ptr_eq(&first.owner)
            || folder.account != first.account
            || folder.device != first.device
            || folder.registration != first.registration
            || (index != 0 && folders[index - 1].folder == folder.folder)
        {
            return Err(unavailable());
        }
        folder.current(Capability::Agent)?;
    }
    let (tx, updates) = async_channel::bounded(1);
    let stop = Cancellation::default();
    let cancel = stop.clone();
    runtime::get().spawn(async move {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {}
            _ = follow(folders, tx) => {}
        }
    });
    Ok(Arc::new(ServerHistoryFeed { updates, stop }))
}

async fn follow(folders: Vec<Arc<SharedFolder>>, tx: async_channel::Sender<Update>) {
    let mut first = 0..folders.len();
    let mut refresh: Vec<_> = folders
        .iter()
        .map(|_| DirectoryRefresh::default())
        .collect();
    let mut issues = BTreeMap::new();
    // A waiter owns one client's change receiver, never a blocking thread.
    // Dropping this set on cancellation tears down every pending wait.
    let mut wakes = JoinSet::new();
    loop {
        let index = match first.next() {
            Some(index) => index,
            None => match wakes.join_next().await {
                Some(Ok(index)) => index,
                _ => return,
            },
        };
        let folder = &folders[index];
        let Some(admission) = folder.admission.key(Capability::Agent) else {
            return;
        };
        let source = folder.clone();
        let result = blocking(move || source.observe_history()).await;
        let change = match result {
            Ok(Observation {
                page,
                client,
                mut changes,
                single,
            }) => {
                issues.remove(&index);
                let interval = refresh[index].loaded(single);
                wakes.spawn(async move {
                    // Keep the subscribed channel alive through the wait.
                    let _client = client;
                    let resumed = match interval {
                        Some(delay) => tokio::select! {
                            changed = changes.changed() => changed,
                            _ = tokio::time::sleep(delay) => Ok(()),
                        },
                        None => changes.changed().await,
                    };
                    if resumed.is_err() {
                        // Avoid a tight loop on a peer that closes after every response.
                        tokio::time::sleep(DirectoryRefresh::default().retry()).await;
                    }
                    index
                });
                PersonalHistoryChange::Available { page }
            }
            Err(error) => {
                issues.insert(index, error.to_string());
                if matches!(error, MobileError::DirectoryDenied { .. }) {
                    // Require an explicit refresh or renewed admission after denial.
                    PersonalHistoryChange::Denied
                } else {
                    let delay = refresh[index].retry();
                    wakes.spawn(async move {
                        tokio::time::sleep(delay).await;
                        index
                    });
                    PersonalHistoryChange::Unavailable
                }
            }
        };
        let update = PersonalHistoryUpdate {
            folder: folder.folder.clone(),
            admission: admission.to_owned(),
            change,
            loading: !first.is_empty(),
            issue: issues.values().next().cloned(),
        };
        if tx.send((folder.clone(), update)).await.is_err() {
            return;
        }
    }
}
