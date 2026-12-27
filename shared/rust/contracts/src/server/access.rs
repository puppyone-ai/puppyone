//! A machine's supported operations and a folder's user grants are independent.
//! The catalog is a UI hint. The sharing Server applies the same intersection
//! again whenever it resolves the local folder, including on existing tunnels.
use super::protocol::Capability;
use serde::{Deserialize, Serialize};

/// What may run in a folder for the owner's other computers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Execution {
    #[serde(default)]
    pub terminal: bool,
    #[serde(default)]
    pub git: bool,
    #[serde(default)]
    pub agent: bool,
}

/// The executable chooses its trust boundary. A remote client cannot select it.
/// For either owner mode ServerSsh still verifies the session certificate against
/// this exact device and account and admits only registered folder IDs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentAuthority {
    #[default]
    Guest,
    PersonalOwner,
    CloudOwner,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FolderAccess {
    pub read: bool,
    pub write: bool,
    pub execution: Execution,
}

impl FolderAccess {
    /// Personal devices need a working sandbox for all guest execution.
    pub fn personal(files: bool, sandbox: bool) -> Self {
        let run = files && sandbox;
        Self {
            read: files,
            write: files,
            execution: Execution {
                terminal: run,
                git: run,
                agent: run,
            },
        }
    }

    /// An authenticated owner uses the native Agent runtime. A separate
    /// terminal or Git subprocess continues to need its own execution adapter.
    pub fn for_server(
        files: bool,
        sandbox: bool,
        authority: AgentAuthority,
        channel1: bool,
    ) -> Self {
        let mut access = Self::personal(files || authority == AgentAuthority::CloudOwner, sandbox);
        access.execution.agent =
            access.write && channel1 && (authority != AgentAuthority::Guest || sandbox);
        access
    }

    /// Revoke stale grants even if several features became unavailable together.
    pub fn restrict_execution(self, requested: Execution) -> Execution {
        Execution {
            terminal: requested.terminal && self.allows(Capability::Shell),
            git: requested.git && self.allows(Capability::Git),
            agent: requested.agent && self.allows(Capability::Agent),
        }
    }

    /// Reject inconsistent or partial advertisements. Neither a write grant
    /// alone nor an execution bit without a write grant is sufficient.
    pub fn from_grants(grants: &[Capability]) -> Self {
        let read = grants.contains(&Capability::Read);
        let write = read && grants.contains(&Capability::Write);
        Self {
            read,
            write,
            execution: Execution {
                terminal: write && grants.contains(&Capability::Shell),
                git: write && grants.contains(&Capability::Git),
                agent: write && grants.contains(&Capability::Agent),
            },
        }
    }

    pub fn allows(self, capability: Capability) -> bool {
        self.read
            && match capability {
                Capability::Read => true,
                Capability::Write => self.write,
                Capability::Shell => self.write && self.execution.terminal,
                Capability::Git => self.write && self.execution.git,
                Capability::Agent => self.write && self.execution.agent,
            }
    }

    pub fn capabilities(self) -> Vec<Capability> {
        use Capability::*;
        [Read, Write, Shell, Git, Agent]
            .into_iter()
            .filter(|c| self.allows(*c))
            .collect()
    }

    pub fn permits_execution(self, requested: Execution) -> bool {
        self.restrict_execution(requested) == requested
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/server/unit/po_contracts/server/access.rs"]
mod unit_tests;
