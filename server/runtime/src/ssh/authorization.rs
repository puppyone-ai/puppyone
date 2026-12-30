//! Bound once after SSH certificate verification. Neither the actor nor the
//! represented account can be supplied by a model, command or file request.
use super::super::files::Grant;
use super::{Capability, Connection, ServerIdentity, ServerSsh, Scope};

#[derive(Clone)]
enum Principal {
    Apps {
        expires: u64,
    },
    Desktop {
        account: String,
    },
    Computer {
        on_behalf_of: String,
        action: Capability,
        expires: u64,
    },
}

#[derive(Clone)]
pub(super) struct Authority {
    principal: Principal,
    device: String,
    folder: String,
}

impl Authority {
    pub(super) fn verified(identity: &ServerIdentity, folder: &str, scope: Scope) -> Self {
        let account = identity.account.clone();
        let principal = match scope {
            Scope::Apps { expires } => Principal::Apps { expires },
            Scope::Desktop => Principal::Desktop { account },
            Scope::Read { expires } => Principal::Computer {
                on_behalf_of: account,
                action: Capability::Read,
                expires,
            },
            Scope::ExecuteInFolder { expires } | Scope::ExecuteOnComputer { expires } => {
                Principal::Computer {
                    on_behalf_of: account,
                    action: Capability::Shell,
                    expires,
                }
            }
        };
        Self {
            principal,
            device: identity.device.clone(),
            folder: folder.to_owned(),
        }
    }

    pub(super) fn apps_expiry(&self) -> Option<u64> {
        match self.principal {
            Principal::Apps { expires } if Connection::now() < expires => Some(expires),
            _ => None,
        }
    }
    pub(super) fn desktop(&self) -> bool {
        matches!(self.principal, Principal::Desktop { .. })
    }

    pub(super) fn authorize(
        &self,
        server: &ServerSsh,
        folder: &str,
        action: Capability,
    ) -> Option<Grant> {
        if self.device != server.identity.device || self.folder != folder {
            return None;
        }
        let owner = match &self.principal {
            Principal::Apps { .. } => return None,
            Principal::Desktop { account } => account,
            Principal::Computer {
                on_behalf_of,
                action: permitted,
                expires,
            } => {
                if *permitted != action || Connection::now() >= *expires {
                    return None;
                }
                on_behalf_of
            }
        };
        if owner != &server.identity.account {
            return None;
        }
        server
            .folders
            .resolve(folder)
            .filter(|grant| grant.allows(action))
    }
}
