//! A machine's supported operations and a folder's user grants are independent.
//! The catalog is a UI hint. The sharing Host applies the same intersection
//! again whenever it resolves the local folder, including on existing tunnels.
use super::{protocol::Capability, registry::Execution};
use serde::{Deserialize, Serialize};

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

    /// Managed owners may use their own Agent. This exemption doesn't grant
    /// terminal or Git access, and a missing Agent endpoint always wins.
    pub(super) fn for_host(files: bool, sandbox: bool, cloud_owner: bool, channel1: bool) -> Self {
        let mut access = Self::personal(files || cloud_owner, sandbox);
        access.execution.agent = channel1 && (cloud_owner || access.execution.agent);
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
mod unit_tests {
    use super::*;
    use Capability::*;

    #[test]
    fn explicit_folder_selection_is_strict_while_new_machine_selection_prefers_agent() {
        use super::super::remote::Device;
        let mut device: Device = serde_json::from_value(serde_json::json!({
            "id": "a", "name": "Office", "state": "active", "online": true,
            "folders": [
                {"id": "notes", "name": "Work", "state": "active", "capabilities": ["folder.read"]},
                {"id": "code", "name": "Work", "state": "active",
                 "capabilities": ["folder.read", "folder.write", "folder.agent", "folder.future"]}
            ]
        }))
        .unwrap();
        assert_eq!(device.resolve_folder(None, Read).unwrap().id, "code");
        assert_eq!(
            device.resolve_folder(Some("NOTES"), Read).unwrap().id,
            "notes"
        );
        assert!(device.resolve_folder(Some("notes"), Agent).is_none());
        assert!(device.resolve_folder(Some("gone"), Read).is_none());
        assert!(device.resolve_folder(Some(""), Agent).is_none());
        assert!(device.resolve_folder(Some("code"), Shell).is_none());
        assert_eq!(device.resolve_folder(None, Agent).unwrap().id, "code");
        device.folders[1].state = "paused".into();
        assert!(device.resolve_folder(Some("code"), Read).is_none());
        assert!(device.resolve_folder(None, Agent).is_none());
        assert_eq!(device.resolve_folder(None, Read).unwrap().id, "notes");
        device.state = "paused".into();
        assert!(device.resolve_folder(None, Read).is_none());
        device.state = "active".into();
        device.online = false;
        assert!(device.resolve_folder(Some("notes"), Read).is_none());
    }

    #[test]
    fn only_the_cloud_owner_can_run_an_agent_without_guest_isolation() {
        let managed = FolderAccess::for_host(false, false, true, true);
        assert_eq!(managed.capabilities(), [Read, Write, Agent]);
        assert_eq!(
            FolderAccess::for_host(false, false, true, false).capabilities(),
            [Read, Write]
        );
        assert_eq!(
            FolderAccess::for_host(true, false, false, true).capabilities(),
            [Read, Write]
        );
        assert_eq!(
            FolderAccess::for_host(true, true, false, false).capabilities(),
            [Read, Write, Shell, Git]
        );
        let grants = FolderAccess::personal(true, true).execution;
        assert_eq!(
            managed.restrict_execution(grants),
            Execution {
                agent: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn guest_execution_needs_both_file_grants_and_a_supported_sandbox() {
        for mask in 0..32 {
            let grants: Vec<_> = [Read, Write, Shell, Git, Agent]
                .into_iter()
                .enumerate()
                .filter_map(|(i, cap)| (mask & (1 << i) != 0).then_some(cap))
                .collect();
            let offered = FolderAccess::from_grants(&grants);
            assert_eq!(offered.read, mask & 1 == 1);
            assert_eq!(offered.write, mask & 3 == 3);
            assert_eq!(offered.execution.terminal, mask & 7 == 7);
            assert_eq!(offered.execution.git, mask & 11 == 11);
            assert_eq!(offered.execution.agent, mask & 19 == 19);
            assert_eq!(FolderAccess::from_grants(&offered.capabilities()), offered);
        }
        assert_eq!(
            FolderAccess::personal(true, false).capabilities(),
            [Read, Write]
        );
        assert!(
            FolderAccess::personal(false, true)
                .capabilities()
                .is_empty()
        );
        assert!(
            !FolderAccess::personal(true, false).permits_execution(Execution {
                agent: true,
                ..Default::default()
            })
        );
    }
}
