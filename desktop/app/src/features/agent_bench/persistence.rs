use super::item::ItemKind;
use super::layout::{Id, Layout};
use crate::agent::connections::legacy_runtime_registry::Runtime;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
/// What a project's saved workbench keeps of a tab.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum RetainedItem {
    Launcher,
    Chat {
        runtime: Runtime,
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
        #[serde(default)]
        runtime: Option<Runtime>,
    },
}
impl RetainedItem {
    /// The contribution whose item this was.
    pub fn kind(&self) -> Option<ItemKind> {
        match self {
            Self::Launcher => None,
            Self::Chat { .. } => Some(ItemKind::Chat),
            Self::Terminal { .. } => Some(ItemKind::Terminal),
        }
    }
    pub fn title(&self) -> String {
        match self {
            Self::Launcher => crate::localization::t("workspace.workbench.newTab").into(),
            Self::Chat { title, .. } | Self::Terminal { title, .. } => title.clone(),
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
}
