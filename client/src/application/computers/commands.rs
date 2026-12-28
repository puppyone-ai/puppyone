//! Explicit command destinations for a private local chat. A saved selection
//! limits a fresh decision. It cannot grant a command or authorize file reads.
use crate::agent::contract::session_port::ChatComputer;
pub use crate::server_access::execute::Target;

/// Stable across reconnects. Live execution additionally checks the login
/// generation, registration, command purpose and current capability.
pub fn account_key(api: &str, user: &str) -> String {
    let key = serde_json::json!([api, user]);
    blake3::hash(key.to_string().as_bytes())
        .to_hex()
        .to_string()
}

#[derive(Clone, PartialEq, Eq)]
pub struct CommandChoice {
    account: String,
    registration: String,
    pub alias: String,
    pub device: String,
    pub targets: Vec<Target>,
}

impl CommandChoice {
    /// Rebuild from current capabilities, never from a saved folder name.
    pub fn live(
        account: &str,
        device: &str,
        registration: &str,
        alias: &str,
        targets: impl IntoIterator<Item = Target>,
    ) -> Self {
        Self {
            account: account.into(),
            device: device.into(),
            registration: registration.into(),
            alias: alias.into(),
            targets: targets
                .into_iter()
                .filter(|t| t.command_for(device, registration))
                .collect(),
        }
    }

    pub fn snapshot(&self) -> ChatComputer {
        ChatComputer {
            account: self.account.clone(),
            device: self.device.clone(),
            registration: self.registration.clone(),
            alias: self.alias.clone(),
            reads: vec![],
            commands: self.targets.iter().map(Target::folder_revision).collect(),
        }
    }

    pub fn contains(&self, requested: &Self) -> bool {
        !requested.targets.is_empty()
            && self.account == requested.account
            && self.device == requested.device
            && self.registration == requested.registration
            && self.alias == requested.alias
            && requested
                .targets
                .iter()
                .all(|target| self.targets.contains(target))
    }

    /// Require a one-to-one match. A duplicate live entry must never compensate
    /// for a missing grant; a new folder never joins a previously selected set.
    pub fn restore(mut self, saved: &ChatComputer) -> Option<Self> {
        if !saved.valid()
            || saved.commands.is_empty()
            || self.account != saved.account
            || self.device != saved.device
            || self.registration != saved.registration
            || self.alias != saved.alias
        {
            return None;
        }
        let mut expected = std::collections::HashMap::new();
        for (id, revision) in &saved.commands {
            if expected.insert(id.as_str(), *revision).is_some() {
                return None;
            }
        }
        let mut selected = Vec::with_capacity(expected.len());
        for target in self.targets {
            let (id, revision) = target.folder_revision();
            if expected.get(id.as_str()) == Some(&revision) {
                selected.push(target);
                expected.remove(id.as_str());
            }
        }
        self.targets = selected;
        expected.is_empty().then_some(self)
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/computers/unit/po_client/application/computers/commands.rs"]
mod unit_tests;
