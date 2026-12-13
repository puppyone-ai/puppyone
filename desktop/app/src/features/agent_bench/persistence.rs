use super::item::ItemKind;
use super::layout::{Id, Layout};
use crate::agent::contract::provider_catalog::{
    self, ProviderId, is_registered_provider, resolve_provider_id_or_keep,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

fn deserialize_provider_id<'de, D>(deserializer: D) -> Result<ProviderId, D::Error>
where
    D: Deserializer<'de>,
{
    po_provider_catalog::install();
    let raw = String::deserialize(deserializer)?;
    Ok(resolve_provider_id_or_keep(&raw))
}

fn deserialize_opt_provider_id<'de, D>(deserializer: D) -> Result<Option<ProviderId>, D::Error>
where
    D: Deserializer<'de>,
{
    po_provider_catalog::install();
    let raw = Option::<String>::deserialize(deserializer)?;
    Ok(raw.map(|value| resolve_provider_id_or_keep(&value)))
}

/// What a project's saved workbench keeps of a tab.
///
/// Persists canonical [`ProviderId`] strings; reading legacy layouts accepts
/// former `Runtime` enum names (e.g. `"Codex"`, `"WorkBuddy"`) and preserves
/// unrecognized IDs without error so removed products render as "Removed Agent".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RetainedItem {
    Panel {
        package: String,
        panel: String,
        instance: String,
    },
    Launcher,
    Chat {
        #[serde(alias = "provider_id", deserialize_with = "deserialize_provider_id")]
        runtime: ProviderId,
        thread: Option<String>,
        title: String,
        /// The Agent runtime of a chat on the Agent service; `None` for a
        /// native-harness chat.
        #[serde(default)]
        runtime_id: Option<String>,
    },
    Terminal {
        title: String,
        /// CLI launched in the terminal (`launcherId`); `None` for the shell.
        #[serde(
            default,
            alias = "provider_id",
            deserialize_with = "deserialize_opt_provider_id"
        )]
        runtime: Option<ProviderId>,
    },
}

impl RetainedItem {
    /// The contribution whose item this was.
    pub fn kind(&self) -> Option<ItemKind> {
        match self {
            Self::Launcher => None,
            Self::Chat { .. } => Some(ItemKind::Chat),
            Self::Panel { .. } => Some(ItemKind::Panel),
            Self::Terminal { .. } => Some(ItemKind::Terminal),
        }
    }

    /// Whether this retained chat belongs to a provider that is no longer
    /// registered in [`provider_catalog`].
    pub fn is_removed_provider(&self) -> bool {
        po_provider_catalog::install();
        match self {
            Self::Chat { runtime, .. } => !is_registered_provider(runtime.as_str()),
            Self::Launcher | Self::Panel { .. } | Self::Terminal { .. } => false,
        }
    }

    /// Canonical icon key for a retained chat or terminal tab, if its provider
    /// is currently registered.
    pub fn provider_icon_key(&self) -> Option<String> {
        po_provider_catalog::install();
        match self {
            Self::Chat { runtime, .. } => provider_catalog::canonical_icon_key(runtime.as_str()),
            Self::Terminal { runtime, .. } => runtime
                .as_ref()
                .and_then(|id| provider_catalog::canonical_icon_key(id.as_str())),
            Self::Launcher | Self::Panel { .. } => None,
        }
    }

    pub fn title(&self) -> String {
        match self {
            Self::Launcher => crate::localization::t("workspace.workbench.newTab").into(),
            Self::Chat { title, .. } if self.is_removed_provider() => {
                if title.trim().is_empty() {
                    crate::localization::t("native.agent.removed").into()
                } else {
                    title.clone()
                }
            }
            Self::Chat { title, .. } | Self::Terminal { title, .. } => title.clone(),
            Self::Panel { package, panel, .. } => format!("{package} / {panel}"),
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct StoredProject {
    pub version: u8,
    pub layout: Layout,
    pub items: BTreeMap<Id, RetainedItem>,
}

impl StoredProject {
    /// The project's saved state, when it is a valid one.
    pub fn read(saved: serde_json::Value) -> Option<Self> {
        po_provider_catalog::install();
        serde_json::from_value::<Self>(saved)
            .ok()
            .filter(Self::validate)
    }
    /// The state to save.
    pub fn to_saved(&self) -> Option<serde_json::Value> {
        serde_json::to_value(self).ok()
    }
    pub fn validate(&self) -> bool {
        self.version == 1
            && self.layout.valid()
            && self.items.len() <= 64
            && self
                .layout
                .groups
                .values()
                .flat_map(|g| &g.tabs)
                .all(|id| self.items.contains_key(id))
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stored_layout_rejects_orphan_tabs() {
        let mut layout = Layout::default();
        layout.add(0);
        let mut state = StoredProject {
            version: 1,
            layout,
            items: BTreeMap::new(),
        };
        assert!(!state.validate());
        state.items.insert(
            1,
            RetainedItem::Terminal {
                title: "shell".into(),
                runtime: None,
            },
        );
        assert!(state.validate());
    }

    #[test]
    fn stored_project_serialization_is_deterministic_across_multiple_items() {
        let mut layout = Layout::default();
        let a = layout.add(0);
        let b = layout.add(0);
        let c = layout.add(0);
        let build = || StoredProject {
            version: 1,
            layout: layout.clone(),
            items: BTreeMap::from([
                (c, RetainedItem::Launcher),
                (
                    a,
                    RetainedItem::Terminal {
                        title: "t0".into(),
                        runtime: None,
                    },
                ),
                (
                    b,
                    RetainedItem::Terminal {
                        title: "t1".into(),
                        runtime: None,
                    },
                ),
            ]),
        };
        let first = build().to_saved().unwrap().to_string();
        let second = build().to_saved().unwrap().to_string();
        assert_eq!(first, second);
    }

    #[test]
    fn legacy_enum_layout_fixtures_load_to_canonical_provider_ids() {
        let cases = [
            ("PuppyOne", "puppyone-agent"),
            ("Codex", "codex"),
            ("Claude", "claude"),
            ("Cursor", "cursor"),
            ("Hermes", "hermes"),
            ("OpenCode", "opencode"),
            ("Pi", "pi"),
            ("WorkBuddy", "workbuddy"),
            ("Copilot", "github-copilot"),
        ];
        for (legacy_enum, canonical_id) in cases {
            let mut layout = Layout::default();
            let tab = layout.add(0);
            let saved = json!({
                "version": 1,
                "layout": layout,
                "items": {
                    tab.to_string(): {
                        "Chat": {
                            "runtime": legacy_enum,
                            "thread": null,
                            "title": format!("Legacy {legacy_enum}"),
                            "runtime_id": null
                        }
                    }
                }
            });
            let loaded = StoredProject::read(saved)
                .unwrap_or_else(|| panic!("legacy fixture for {legacy_enum} failed to load"));
            match loaded.items.get(&tab).unwrap() {
                RetainedItem::Chat { runtime, .. } => {
                    assert_eq!(runtime.as_str(), canonical_id, "{legacy_enum}");
                }
                other => panic!("expected Chat for {legacy_enum}, got {other:?}"),
            }
            // Re-saving persists canonical string IDs rather than legacy enum names.
            let resaved = loaded.to_saved().unwrap();
            assert_eq!(
                resaved["items"][tab.to_string()]["Chat"]["runtime"],
                json!(canonical_id)
            );
        }
    }

    #[test]
    fn unknown_provider_id_loads_without_error_and_marks_removed_agent() {
        let mut layout = Layout::default();
        let tab = layout.add(0);
        let saved = json!({
            "version": 1,
            "layout": layout,
            "items": {
                tab.to_string(): {
                    "Chat": {
                        "runtime": "RetiredAgent",
                        "thread": "t-1",
                        "title": "",
                        "runtime_id": "retired-agent"
                    }
                }
            }
        });
        let loaded = StoredProject::read(saved).expect("unknown provider layout must load");
        let item = loaded.items.get(&tab).unwrap();
        assert!(item.is_removed_provider());
        assert_eq!(item.title(), crate::localization::t("native.agent.removed"));
    }
}
