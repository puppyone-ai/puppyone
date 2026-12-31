//! The same capability rules govern the picker and the remote session port.
use crate::agent::contract::session_port::{
    MachineCapabilities, ProviderCapability, SessionPortError,
};

/// IDs are opaque Server values. Never derive an execution target from a display label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteSelection {
    pub provider: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
}

impl RemoteSelection {
    /// Only a fresh draft may take an unambiguous default. A disappearing
    /// selection is not a request to run a different Agent.
    pub fn sole_default(caps: &MachineCapabilities) -> Option<Self> {
        let [provider] = caps.providers.as_slice() else {
            return None;
        };
        Self::from_provider(provider, false)
    }

    fn from_provider(provider: &ProviderCapability, prefer_model: bool) -> Option<Self> {
        if provider.id.trim().is_empty() {
            return None;
        }
        let models = provider.resolved_models();
        let model = models
            .iter()
            .find(|m| m.is_default)
            .or_else(|| if prefer_model { models.first() } else { None });
        Some(Self {
            provider: provider.id.clone(),
            effort: model.and_then(|m| m.effective_default_effort().map(str::to_owned)),
            model: model.map(|m| m.id.clone()),
            mode: None,
        })
    }

    pub fn validate(&self, caps: &MachineCapabilities) -> Result<(), SessionPortError> {
        let provider = caps
            .providers
            .iter()
            .find(|p| !p.id.trim().is_empty() && p.id == self.provider)
            .ok_or_else(|| {
                SessionPortError::invalid_input(
                    "This Agent is no longer available. Choose an Agent again.",
                )
            })?;
        if self
            .mode
            .as_ref()
            .is_some_and(|mode| !provider.modes.contains(mode))
        {
            return Err(SessionPortError::invalid_input(
                "Choose a supported Agent mode.",
            ));
        }
        if let Some(model) = &self.model {
            let models = provider.resolved_models();
            let selected = models.iter().find(|m| &m.id == model).ok_or_else(|| {
                SessionPortError::invalid_input(
                    "This model is no longer available. Choose another model.",
                )
            })?;
            if self
                .effort
                .as_ref()
                .is_some_and(|e| !selected.reasoning_efforts.contains(e))
            {
                return Err(SessionPortError::invalid_input(
                    "Choose a supported reasoning effort.",
                ));
            }
        } else if self.effort.is_some() {
            return Err(SessionPortError::invalid_input(
                "Choose a model before setting reasoning effort.",
            ));
        }
        Ok(())
    }
}

/// Presentation may request a specific first suggestion. Neither preference
/// can reassign a draft after the person has seen a different selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StarterPreference {
    SoleProvider,
    PreferModel,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerDraft {
    pub choice: Option<RemoteSelection>,
    pub needs_selection: bool,
}

impl ServerDraft {
    pub fn reconcile(
        self,
        caps: &MachineCapabilities,
        checking_logins: bool,
        preference: StarterPreference,
    ) -> Self {
        if let Some(choice) = self.choice {
            return if choice.validate(caps).is_ok() {
                Self {
                    choice: Some(choice),
                    needs_selection: false,
                }
            } else {
                Self {
                    choice: None,
                    needs_selection: true,
                }
            };
        }
        if self.needs_selection || checking_logins {
            return self;
        }
        let choice = match preference {
            StarterPreference::SoleProvider => RemoteSelection::sole_default(caps),
            StarterPreference::PreferModel => {
                let mut first = None;
                for provider in &caps.providers {
                    let Some(choice) = RemoteSelection::from_provider(provider, true) else {
                        continue;
                    };
                    if choice.model.is_some() {
                        return Self {
                            choice: Some(choice),
                            needs_selection: false,
                        };
                    }
                    first.get_or_insert(choice);
                }
                first
            }
        };
        Self {
            choice,
            needs_selection: false,
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/chat/unit/po_client/server_access/agent/remote/selection.rs"]
mod unit_tests;
