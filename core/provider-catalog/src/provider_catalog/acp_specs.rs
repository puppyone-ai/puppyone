//! Pure-data loader turning bundled `assets/agents/acp/<id>/agent.json` entries
//! into [`ProviderSpec`] metadata without pulling in any runtime adapter or
//! engine crate.
use po_contracts::agent::contract::provider_catalog::{
    ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities, ProviderId, ProviderSpec,
};
use serde::Deserialize;
use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};

#[derive(Deserialize)]
struct MinimalAcpEntry {
    id: String,
    name: String,
    #[serde(default)]
    icon: Option<String>,
}

fn relative_inside(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    let mut normalized = PathBuf::new();
    for component in Path::new(trimmed).components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => normalized.push(part),
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!normalized.as_os_str().is_empty()).then_some(normalized)
}

/// Builds [`ProviderSpec`] entries for all data-defined ACP agents bundled in
/// `po_contracts::acp_agents::builtin_acp_agents()`.
pub fn builtin_acp_specs() -> Vec<ProviderSpec> {
    po_contracts::acp_agents::builtin_acp_agents()
        .iter()
        .filter_map(|agent| {
            let json = agent.agent_json()?;
            let entry: MinimalAcpEntry = serde_json::from_str(json).ok()?;
            let asset_dir = agent.asset_dir();
            let icon = entry
                .icon
                .as_deref()
                .and_then(relative_inside)
                .map(|rel| Path::new(&asset_dir).join(rel).to_string_lossy().into_owned())
                .unwrap_or_default();
            Some(ProviderSpec {
                id: ProviderId::new(agent.id),
                registry_id: Some(Cow::Owned(entry.id)),
                display_name: Cow::Owned(entry.name.clone()),
                icon_key: Cow::Owned(agent.id.to_owned()),
                billing: ProviderBillingMode::BringOwn,
                capabilities: ProviderCapabilities {
                    chat: true,
                    ..Default::default()
                },
                brand: ProviderBrandSpec {
                    light_asset: Cow::Owned(icon),
                    brand_display_name: Some(Cow::Owned(entry.name)),
                    ..Default::default()
                },
                ..Default::default()
            })
        })
        .collect()
}
