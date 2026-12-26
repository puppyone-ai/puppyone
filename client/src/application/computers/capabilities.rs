//! Passive projection for one catalog snapshot. Never open a connection during discovery.
use crate::{
    application::computers::{Device, Folder},
    server_access::protocol::Capability,
};
pub use po_contracts::computer::{Availability, Module, Operation};

impl Device {
    pub fn availability(&self, op: Operation<'_>) -> Availability {
        use Availability::*;
        use Operation::*;
        if self.managed_by.is_some() || self.id.starts_with("vm:") {
            return WrongTarget;
        }
        if self
            .client_disabled
            .iter()
            .any(|k| k == op.module().key() || op == Control && k == "screen.control")
        {
            return Disabled;
        }
        if self.paused() || self.inbound_paused == Some(true) {
            return Paused;
        }
        if !self.online || self.state != "active" {
            return Offline;
        }
        let (id, need) = match op {
            View | Control => return ProbeRequired,
            DeviceExec => {
                return if self.exec_grant.as_deref().is_some_and(|id| {
                    uuid::Uuid::parse_str(id).is_ok_and(|u| !u.is_nil() && u.to_string() == id)
                }) {
                    Ready
                } else {
                    NotGranted
                };
            }
            Read(id) => (id, Capability::Read),
            Write(id) => (id, Capability::Write),
            Agent(id) => (id, Capability::Agent),
            Git(id) => (id, Capability::Git),
            Terminal(id) | ProjectExec(id) => (id, Capability::Shell),
        };
        let Some(folder) = self.exact_folder(id) else {
            return Unavailable;
        };
        if matches!(op, ProjectExec(_)) && folder.is_home {
            return NotGranted;
        }
        if folder.access().allows(need) {
            Ready
        } else {
            NotGranted
        }
    }

    pub(crate) fn exact_folder(&self, id: &str) -> Option<&Folder> {
        let mut matches = self
            .folders
            .iter()
            .filter(|f| !id.is_empty() && f.id.eq_ignore_ascii_case(id));
        let folder = matches.next()?;
        (matches.next().is_none() && folder.state == "active").then_some(folder)
    }

    /// A probe is still required. No folder access, Agent, or shell is implied.
    pub fn screen_registration(&self) -> Option<&str> {
        (self.availability(Operation::View) == Availability::ProbeRequired)
            .then(|| self.registration())
    }
}
