//! Map a Server advertisement to the same provider catalog on the launcher
//! and in a conversation. No connection, preferences or machine policy here.
use crate::agent::contract::dto::{
    Model, ModelCapabilities, RuntimeCatalogEntry, RuntimeDescriptor, RuntimeInspection,
    RuntimeReadiness,
};
use crate::agent::contract::session_port::{MachineCapabilities, ProviderCapability};

/// Project only the requested runtime's options. The caller supplies the
/// capabilities applicable to this particular session.
pub fn runtime_inventory(
    caps: &MachineCapabilities,
    selected_runtime_id: Option<&str>,
) -> RuntimeInspection {
    let runtimes: Vec<RuntimeCatalogEntry> = caps
        .providers
        .iter()
        .map(|p| RuntimeCatalogEntry {
            descriptor: RuntimeDescriptor {
                id: p.id.clone(),
                display_name: p.display_name.clone(),
                icon_key: p.icon_key.clone(),
                ..RuntimeDescriptor::default()
            },
            readiness: RuntimeReadiness {
                runtime_id: Some(p.id.clone()),
                provider: p.id.clone(),
                status: "ready".into(),
                code: "READY".into(),
                selectable: Some(true),
                ..RuntimeReadiness::default()
            },
        })
        .collect();
    // An asked runtime is that runtime or nothing: never another Agent's
    // models under its name.
    let active = match selected_runtime_id {
        Some(id) => caps.providers.iter().find(|p| p.id == id),
        None => caps.providers.first(),
    };
    let (runtime, readiness, models, modes) = if let Some(provider) = active {
        let descriptor = RuntimeDescriptor {
            id: provider.id.clone(),
            display_name: provider.display_name.clone(),
            icon_key: provider.icon_key.clone(),
            ..RuntimeDescriptor::default()
        };
        let readiness = RuntimeReadiness {
            runtime_id: Some(provider.id.clone()),
            provider: provider.id.clone(),
            status: "ready".into(),
            code: "READY".into(),
            selectable: Some(true),
            ..RuntimeReadiness::default()
        };
        let models = provider_models(provider);
        let modes = if provider.modes.is_empty() {
            None
        } else {
            Some(
                provider
                    .modes
                    .iter()
                    .enumerate()
                    .map(|(idx, mode_id)| crate::agent::contract::dto::Mode {
                        id: mode_id.clone(),
                        display_name: mode_id.clone(),
                        description: String::new(),
                        is_default: idx == 0,
                    })
                    .collect(),
            )
        };
        (Some(descriptor), Some(readiness), models, modes)
    } else {
        // The Server's word on why the asked runtime has no provider here.
        let readiness = caps
            .runtime_readiness
            .as_deref()
            .filter(|r| {
                r.runtime_id
                    .as_deref()
                    .is_none_or(|id| Some(id) == selected_runtime_id)
            })
            .filter(|_| selected_runtime_id.is_some())
            .cloned();
        (None, readiness, Vec::new(), None)
    };
    RuntimeInspection {
        runtimes: Some(runtimes),
        selected_runtime_id: active.map(|p| p.id.clone()),
        runtime,
        readiness,
        models,
        modes,
        ..RuntimeInspection::default()
    }
}

fn provider_models(provider: &ProviderCapability) -> Vec<Model> {
    provider
        .resolved_models()
        .into_iter()
        .map(|info| Model {
            id: info.id.clone(),
            model: info.id.clone(),
            display_name: info.display_name.unwrap_or_else(|| info.id.clone()),
            description: info.description.unwrap_or_default(),
            is_default: info.is_default,
            provider_id: Some(provider.id.clone()),
            model_id: Some(info.id),
            variants: (!info.reasoning_efforts.is_empty()).then_some(info.reasoning_efforts),
            default_variant: info.default_reasoning_effort,
            model_capabilities: Some(ModelCapabilities {
                text: "supported".into(),
                tools: "supported".into(),
                images: "supported".into(),
                reasoning: Some("supported".into()),
            }),
            ..Model::default()
        })
        .collect()
}
