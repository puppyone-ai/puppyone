//! The active signed-in account owns its route pool. Views, directory
//! refreshes and Agent sessions borrow it, but do not own its lifetime.
use crate::{
    cloud_access::{
        account::{Broker, Cancellation, model::Binding},
        gateway::CloudGateway,
    },
    server_access::connections::ServerConnections,
};
use std::sync::Arc;

#[derive(Default)]
pub struct ComputerAccess {
    login: Option<(Binding, Arc<ServerConnections>)>,
    #[cfg(any(test, feature = "test-support"))]
    fixture: Option<Arc<dyn crate::cloud_access::gateway::AccessGateway>>,
}

impl ComputerAccess {
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture(gateway: Arc<dyn crate::cloud_access::gateway::AccessGateway>) -> Self {
        Self {
            login: None,
            fixture: Some(gateway),
        }
    }

    pub fn binding(&self) -> Option<&Binding> {
        self.login.as_ref().map(|(owner, _)| owner)
    }

    /// An operation queued by a previous login cannot displace today's pool.
    /// Binding includes the deployment, user, login instance AND generation.
    pub fn connections(
        &mut self,
        broker: &Arc<Broker>,
        binding: &Binding,
    ) -> Option<Arc<ServerConnections>> {
        if broker.signed_in_binding().as_ref() != Some(binding) {
            return None;
        }
        if let Some((owner, pool)) = &self.login
            && owner == binding
        {
            return Some(pool.clone());
        }
        self.clear();
        let cancel = Cancellation::default();
        let gateway = CloudGateway {
            broker: broker.clone(),
            binding: binding.clone(),
            cancel: cancel.clone(),
        };
        let gateway: Arc<dyn crate::cloud_access::gateway::AccessGateway> = Arc::new(gateway);
        #[cfg(any(test, feature = "test-support"))]
        let gateway = self.fixture.clone().unwrap_or(gateway);
        let servers = ServerConnections::scoped(gateway, cancel, super::directory::load_inventory);
        self.login = Some((binding.clone(), servers.clone()));
        Some(servers)
    }

    /// A command has already pinned the broker's login. It owns this pool
    /// until it exits and does not replace an interactive client's pool.
    pub fn command_connections(
        broker: Arc<Broker>,
        binding: Binding,
    ) -> Option<Arc<ServerConnections>> {
        if broker.signed_in_binding().as_ref() != Some(&binding) {
            return None;
        }
        let cancel = Cancellation::default();
        let gateway = Arc::new(CloudGateway {
            broker,
            binding,
            cancel: cancel.clone(),
        });
        Some(ServerConnections::scoped(
            gateway,
            cancel,
            super::directory::load_inventory,
        ))
    }

    /// Retire even if a task still holds a clone of the previous pool.
    pub fn clear(&mut self) {
        if let Some((_, servers)) = self.login.take() {
            servers.retire();
        }
    }
}

// Test gateways supply only transport. Use the production inventory policy
// for loopback SSH, CLI and provider tests, too.
#[cfg(any(test, feature = "test-support"))]
impl ServerConnections {
    pub fn new(gateway: Arc<dyn crate::cloud_access::gateway::AccessGateway>) -> Arc<Self> {
        Self::scoped(
            gateway,
            Cancellation::default(),
            super::directory::load_inventory,
        )
    }
}

impl Drop for ComputerAccess {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/integration/po_client/application/computers/access.rs"]
mod integration_tests;

// Both local IPC and an admitted remote folder use this adapter. Chat
// directory policy depends only on DirectoryPort, never on the connector.
mod directory {
    use crate::agent::contract::{
        chat_directory::{ChatKey, DirectoryChanges, ProjectDirectory, ProjectEdit},
        session_port::SessionPortError,
    };
    use crate::application::chat::directory::{DirectoryPort, DirectorySession};
    use crate::server_access::agent::AgentClient;
    use tokio::sync::watch::Receiver;

    impl<'a> From<&'a AgentClient> for DirectorySession<'a> {
        fn from(client: &'a AgentClient) -> Self {
            Self(client)
        }
    }

    impl DirectoryPort for AgentClient {
        fn subscribe_projects(
            &self,
            home: bool,
            edits: Vec<ProjectEdit>,
        ) -> Result<(ProjectDirectory, Receiver<()>), SessionPortError> {
            self.projects_for_grant(home, edits)
        }

        fn membership(
            &self,
            edits: Vec<(ChatKey, bool)>,
            revision: i64,
        ) -> Result<DirectoryChanges, SessionPortError> {
            self.sync_local_directory(edits, revision)
        }
    }
}
