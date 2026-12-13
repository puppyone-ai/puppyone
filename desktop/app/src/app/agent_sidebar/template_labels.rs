//! Display metadata stays local, even when a Wasm view positions it.
use super::{AgentSidebar, card_mark::inline_agent_glyph, model::format_compact_time};
use crate::{app::template_view::opaque, ui::appearance::ActiveAppearance};
use gpui::{prelude::*, *};
use po_ui_templates::ui::{Kind, SessionId, View};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(in crate::app) struct Labels {
    name: Option<SharedString>,
    cards: HashMap<SessionId, (Option<String>, Option<String>)>,
}

impl AgentSidebar {
    pub(in crate::app) fn template_labels(&self, window: u64, root: &View, cx: &App) -> Labels {
        fn collect(v: &View, ids: &mut HashSet<SessionId>) {
            if let Kind::SessionIcon(id) | Kind::SessionAge(id) | Kind::SessionAgent(id) = v.kind {
                ids.insert(id);
            }
            for child in &v.children {
                collect(child, ids);
            }
        }
        let mut labels = Labels::default();
        let s = self.sessions.read(cx);
        let active = s.active_machine();
        if root.has(&Kind::ComputerName) {
            let cloud = self.visible_cloud_entries(s, cx);
            labels.name = self
                .resolve_machines(s, &cloud, cx)
                .into_iter()
                .find(|m| m.machine == active)
                .map(|m| m.display_name);
        }
        let mut ids = HashSet::new();
        collect(root, &mut ids);
        if !ids.is_empty() {
            for c in s
                .library()
                .cards
                .iter()
                .filter(|c| c.machine == active && s.listed(c))
            {
                let id = opaque(window, &c.id);
                if !ids.remove(&id) {
                    continue;
                }
                let key = s
                    .focused(c)
                    .or(c.sessions.first())
                    .and_then(|front| s.icon_key(front, cx));
                labels
                    .cards
                    .insert(id, (key, format_compact_time(c.updated_at_ms())));
                if ids.is_empty() {
                    break;
                }
            }
        }
        labels
    }
}
impl Labels {
    pub(in crate::app) fn element(&self, kind: &Kind, cx: &App) -> Option<AnyElement> {
        Some(match kind {
            Kind::ComputerName => self.name.clone()?.into_any_element(),
            Kind::SessionIcon(id) => {
                inline_agent_glyph(self.cards.get(id)?.0.as_deref(), 16., &cx.palette())
                    .into_any_element()
            }
            Kind::SessionAgent(id) => {
                crate::agent::contract::provider_catalog::canonical_display_name(
                    self.cards.get(id)?.0.as_deref()?,
                )?
                .into_any_element()
            }
            Kind::SessionAge(id) => self.cards.get(id)?.1.clone()?.into_any_element(),
            _ => return None,
        })
    }
}
