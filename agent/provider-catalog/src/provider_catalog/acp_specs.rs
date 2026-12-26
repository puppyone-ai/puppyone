//! Pure-data loader turning bundled `assets/agents/acp/<id>/agent.json` entries
//! into [`ProviderSpec`] metadata without pulling in any runtime adapter or
//! engine crate.
use po_contracts::acp_agents::{BuiltinAcpAgent, builtin_acp_agents};
use po_contracts::agent::contract::local_installation::{LocalAgent, Locator};
use po_contracts::agent::contract::provider_catalog::{
    ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities, ProviderId, ProviderSpec,
};
use po_contracts::agent::contract::runtime::Runtime;
use serde::Deserialize;
use std::borrow::Cow;
use std::path::{Component, Path};
use std::sync::LazyLock;

#[derive(Deserialize)]
struct MinimalAcpEntry<'a> {
    id: String,
    name: String,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    icon_aliases: Vec<String>,
    #[serde(borrow)]
    distribution: Distribution<'a>,
}

#[derive(Deserialize)]
struct Distribution<'a> {
    #[serde(borrow)]
    command: Option<Command<'a>>,
}

#[derive(Deserialize)]
struct Command<'a> {
    cmd: &'a str,
    #[serde(default, borrow, rename = "signInArgs")]
    sign_in_args: Vec<&'a str>,
}

/// Metadata shared by offline clients and the Server. Only a bundled command
/// identifies an installed CLI. Finding npx or uvx does not identify an agent.
pub struct BuiltinAcpProduct {
    pub agent: &'static BuiltinAcpAgent,
    pub spec: ProviderSpec,
    pub local_agent: Option<LocalAgent>,
}

/// A bare program name for a `PATH` lookup: no directories, no spaces.
pub fn valid_program_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !name.starts_with('.')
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

pub fn builtin_acp_specs() -> Vec<ProviderSpec> {
    builtin_acp_products().map(|product| product.spec).collect()
}

/// Parse shipped metadata once so the static inventory and sign-in recipes
/// borrow from the same entry for the lifetime of the process.
pub fn builtin_acp_products() -> impl Iterator<Item = BuiltinAcpProduct> {
    static ENTRIES: LazyLock<Vec<(&BuiltinAcpAgent, MinimalAcpEntry<'static>)>> =
        LazyLock::new(|| {
            builtin_acp_agents()
                .iter()
                .filter_map(|agent| Some((agent, serde_json::from_str(agent.agent_json()?).ok()?)))
                .collect()
        });
    ENTRIES.iter().map(|&(agent, ref entry)| {
        let command = entry
            .distribution
            .command
            .as_ref()
            .filter(|cmd| valid_program_name(cmd.cmd));
        let local_agent = command.map(|cmd| LocalAgent {
            id: agent.id,
            label: &entry.name,
            runtime: Runtime::from_static(agent.id),
            locator: Locator::Path(std::slice::from_ref(&cmd.cmd)),
        });
        let icon = entry
            .icon
            .as_deref()
            .and_then(relative_inside_posix)
            .map(|rel| format!("{}/{rel}", agent.asset_dir()))
            .unwrap_or_default();
        let spec = ProviderSpec {
            id: ProviderId::new(agent.id),
            registry_id: Some(Cow::Borrowed(&entry.id)),
            display_name: Cow::Borrowed(&entry.name),
            icon_key: Cow::Borrowed(agent.id),
            billing: ProviderBillingMode::BringOwn,
            capabilities: ProviderCapabilities {
                chat: true,
                local_install: local_agent.is_some(),
                ..Default::default()
            },
            sign_in_args: command.map_or(&[], |cmd| cmd.sign_in_args.as_slice()),
            brand: ProviderBrandSpec {
                icon_aliases: Cow::Owned(
                    entry
                        .icon_aliases
                        .iter()
                        .map(|key| Cow::Borrowed(key.as_str()))
                        .collect(),
                ),
                light_asset: Cow::Owned(icon),
                // A solid silhouette avoids inheriting opacity from a colour logo's filters.
                monochrome_svg: agent
                    .file("monochrome.svg")
                    .map(|_| Cow::Owned(format!("{}/monochrome.svg", agent.asset_dir()))),
                brand_display_name: Some(Cow::Borrowed(&entry.name)),
                ..Default::default()
            },
            ..Default::default()
        };
        BuiltinAcpProduct {
            agent,
            spec,
            local_agent,
        }
    })
}

#[cfg(test)]
#[path = "../../../../tests/regression/agent/unit/po_provider_catalog/provider_catalog/acp_specs.rs"]
mod unit_tests;
