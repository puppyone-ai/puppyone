//! Pure-data loader turning bundled `assets/agents/acp/<id>/agent.json` entries
//! into [`ProviderSpec`] metadata without pulling in any runtime adapter or
//! engine crate.
use po_contracts::agent::contract::provider_catalog::{
    ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities, ProviderId, ProviderSpec,
};
use serde::Deserialize;
use std::borrow::Cow;
use std::path::{Component, Path};

#[derive(Deserialize)]
struct MinimalAcpEntry {
    id: String,
    name: String,
    #[serde(default)]
    icon: Option<String>,
}

fn relative_inside_posix(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    let mut parts = Vec::new();
    for component in Path::new(trimmed).components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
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
                .and_then(relative_inside_posix)
                .map(|rel| format!("{asset_dir}/{rel}"))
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

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn builtin_acp_specs_use_forward_slash_asset_paths_that_resolve_on_every_os() {
        let specs = builtin_acp_specs();
        assert!(!specs.is_empty(), "expected at least one bundled ACP agent");
        for spec in &specs {
            let icon = spec.brand.light_asset.as_ref();
            assert!(!icon.is_empty(), "missing icon for {}", spec.id);
            assert!(
                !icon.contains('\\'),
                "bundled ACP asset path must use POSIX '/' separators, got {icon:?}"
            );
            assert!(
                po_contracts::acp_agents::asset(icon).is_some(),
                "bundled ACP icon {icon:?} must resolve in po_contracts::acp_agents::asset"
            );
        }
    }
}
