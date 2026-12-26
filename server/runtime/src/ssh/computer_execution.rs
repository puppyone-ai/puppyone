//! Separate endpoint for owner-approved, computer-wide SSH exec. The grant
//! UUID is a revocable policy version, never a path or a bearer credential.
use super::super::files::Grant;
use super::*;

struct ComputerExecution {
    current: tokio::sync::watch::Receiver<Option<String>>,
}

impl ServerSsh {
    pub(in super::super) fn set_device_grant(&self, grant: Option<String>) {
        let old = self.device_grant.send_replace(grant);
        if let Some(id) = old {
            // All endpoint clones share the live channel and connection tables.
            for (scope, _, stop) in self.channel_stops.lock().unwrap().values() {
                if scope == &id {
                    let _ = stop.send(true);
                }
            }
            for (scope, stop) in self.connections.lock().unwrap().values() {
                if scope == &id {
                    let _ = stop.send(true);
                }
            }
        }
    }

    pub(in super::super) fn device_endpoint(&self, grant: &str) -> Option<Self> {
        if self.restricted_keys.is_none() || self.device_grant.borrow().as_deref() != Some(grant) {
            return None;
        }
        let policy = Arc::new(ComputerExecution {
            current: self.device_grant.subscribe(),
        });
        let mut server = self.clone();
        server.device_endpoint = true;
        server.folders = policy;
        server.execution = Some(self.device_execution.clone()?);
        server.git = None;
        server.agent_sessions = None;
        server.agent_bridge_dir = None;
        Some(server)
    }
}

impl Folders for ComputerExecution {
    fn resolve(&self, id: &str) -> Option<Grant> {
        // This adapter supplies a working directory to the existing process
        // supervisor only. SSH rejects every scope except single-use SSH exec.
        (self.current.borrow().as_deref() == Some(id)).then(|| Grant {
            root: crate::platform::paths::home_dir(),
            active: true,
            capabilities: vec![Capability::Read, Capability::Write, Capability::Shell],
        })
    }
}
