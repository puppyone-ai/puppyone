//! What this computer offers a chat, read from the engine's runtime
//! inspection.
use crate::agent::contract::session_port::{
    AgentControllerState, MachineCapabilities, ProviderCapability, ProviderModelInfo,
};

/// Derives unified [`MachineCapabilities`] from the local Agent controller's
/// runtime inspection snapshot — keeping all provider affordances data-driven.
pub fn derive_local_machine_capabilities(state: &AgentControllerState) -> MachineCapabilities {
    let mut providers = Vec::new();
    let mut supports_steer = false;
    let mut supports_questions = false;
    if let Some(inspection) = &state.inspection {
        if let Some(caps) = &inspection.capabilities {
            supports_steer = caps.steer;
            supports_questions = caps.structured_questions;
        }
        let modes: Vec<String> = inspection
            .modes
            .as_ref()
            .map(|list| list.iter().map(|m| m.id.clone()).collect())
            .unwrap_or_default();
        let model_infos: Vec<ProviderModelInfo> = inspection
            .models
            .iter()
            .map(ProviderModelInfo::from_runtime_model)
            .collect();
        let selected_runtime_id = inspection
            .selected_runtime_id
            .as_deref()
            .or_else(|| inspection.runtime.as_ref().map(|r| r.id.as_str()));
        if let Some(catalog) = &inspection.runtimes {
            for entry in catalog {
                let entry_models = if selected_runtime_id == Some(entry.descriptor.id.as_str()) {
                    model_infos.clone()
                } else {
                    Vec::new()
                };
                providers.push(ProviderCapability::from_catalog_with_models(
                    entry.descriptor.id.clone(),
                    entry.descriptor.display_name.clone(),
                    entry.descriptor.icon_key.clone(),
                    entry_models,
                    modes.clone(),
                ));
            }
        } else if let Some(runtime) = &inspection.runtime {
            providers.push(ProviderCapability::from_catalog_with_models(
                runtime.id.clone(),
                runtime.display_name.clone(),
                runtime.icon_key.clone(),
                model_infos,
                modes,
            ));
        }
    }
    let mut capabilities =
        MachineCapabilities::local(providers, supports_steer, supports_questions);
    // The engine keeps the whole session, staged references included.
    capabilities.reports_session_state = true;
    capabilities.attachments.staging = true;
    capabilities
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::agent::contract::dto::{
        Capabilities, Mode, RuntimeCatalogEntry, RuntimeDescriptor, RuntimeInspection,
        RuntimeReadiness,
    };
    use crate::agent::contract::session_port::MachineKind;

    #[test]
    fn local_capabilities_derive_from_inspection_with_multi_provider_support() {
        let state = AgentControllerState {
            inspection: Some(RuntimeInspection {
            runtimes: Some(vec![
                RuntimeCatalogEntry {
                    descriptor: RuntimeDescriptor {
                        id: "provider-a".into(),
                        display_name: "Provider A".into(),
                        ..Default::default()
                    },
                    readiness: RuntimeReadiness::default(),
                },
                RuntimeCatalogEntry {
                    descriptor: RuntimeDescriptor {
                        id: "provider-b".into(),
                        display_name: "Provider B".into(),
                        ..Default::default()
                    },
                    readiness: RuntimeReadiness::default(),
                },
            ]),
            modes: Some(vec![Mode {
                id: "agent".into(),
                display_name: "Agent".into(),
                ..Default::default()
            }]),
            capabilities: Some(Capabilities {
                steer: true,
                structured_questions: true,
                ..Default::default()
            }),
            ..Default::default()
        }),
            ..Default::default()
        };

        let caps = derive_local_machine_capabilities(&state);
        assert_eq!(caps.machine_kind, MachineKind::Local);
        assert!(caps.supports_provider_picker());
        assert!(caps.supports_steer);
        assert!(caps.supports_questions);
        assert!(caps.attachments.images);
        assert!(caps.attachments.files);
        assert!(!caps.collaboration.team_visibility);
    }
}
