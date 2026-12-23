//! A root panel belongs to a visible window mount, never to a bench tab.
use super::*;
use po_ui_templates::ui::{Input, State};
use std::{cell::RefCell, collections::BTreeMap};

/// One registry per shell. GPUI normally scopes element state to the parent
/// path. A responsive layout can move a panel to another parent in one frame.
/// Weak references let that new path reuse the view, but never keep it alive.
#[derive(Clone, Default)]
pub(crate) struct WindowPanels(Rc<RefCell<BTreeMap<String, WeakEntity<PanelView>>>>);

impl WindowPanels {
    pub fn mounts<'a>(
        &self,
        package: &'static str,
        names: impl Iterator<Item = &'a String>,
        input: &Input,
        new_chat: OpenChat,
    ) -> BTreeMap<String, AnyElement> {
        let counts = CardActivity {
            running: input.sessions.iter().filter(|s| s.is_running()).count(),
            waiting: input
                .sessions
                .iter()
                .filter(|s| s.state() == State::Waiting)
                .count(),
        };
        names
            .map(|name| {
                let panel = WindowPanel {
                    package,
                    panel: name.clone(),
                    counts,
                    new_chat: new_chat.clone(),
                    registry: self.clone(),
                };
                (name.clone(), panel.into_any_element())
            })
            .collect()
    }
}

/// Construct a view only for children the author actually renders.
#[derive(IntoElement)]
struct WindowPanel {
    package: &'static str,
    panel: String,
    counts: CardActivity,
    new_chat: OpenChat,
    registry: WindowPanels,
}

impl RenderOnce for WindowPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let key = SharedString::from(format!("window-panel-{}/{}", self.package, self.panel));
        // Only the currently drawn GPUI element holds a strong reference.
        let view = window.with_global_id(key.clone().into(), |id, window| {
            window.with_element_state(id, |previous: Option<Entity<PanelView>>, _| {
                let view = previous.unwrap_or_else(|| {
                    let mut slots = self.registry.0.borrow_mut();
                    if let Some(live) = slots.get(&self.panel).and_then(WeakEntity::upgrade) {
                        return live;
                    }
                    let view = cx.new(|cx| {
                        PanelView::new(
                            self.package.into(),
                            self.panel.clone(),
                            Some(self.new_chat),
                            true,
                            self.counts,
                            cx,
                        )
                    });
                    slots.insert(self.panel, view.downgrade());
                    view
                });
                (view.clone(), view)
            })
        });
        if view.read(cx).counts != self.counts {
            view.update(cx, |s, cx| {
                s.counts = self.counts;
                cx.notify();
            });
        }
        div()
            .id(key.clone())
            .debug_selector(move || key.to_string())
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(view)
    }
}
