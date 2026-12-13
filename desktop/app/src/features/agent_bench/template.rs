//! A bench keeps one immutable skin for the frame. A hidden Files bench always uses the built-in one.
use super::*;
use crate::features::{
    settings::PreferencesStore,
    ui_templates::{self, Skin},
};
use po_ui_templates::surface::Region;
use std::sync::Arc;

impl AgentBench {
    pub(crate) fn bind_templates(
        &mut self,
        prefs: Entity<PreferencesStore>,
        cx: &mut Context<Self>,
    ) {
        let catalog = ui_templates::global(cx);
        self.skin = catalog.read(cx).skin(
            prefs
                .read(cx)
                .state
                .experimental
                .workbench_template
                .as_deref(),
        );
        let settings = prefs.clone();
        cx.observe(&catalog, move |s, store, cx| {
            // Installed panels also change the launcher menu on the official skin.
            cx.notify();
            s.use_skin(
                store.read(cx).skin(
                    settings
                        .read(cx)
                        .state
                        .experimental
                        .workbench_template
                        .as_deref(),
                ),
                cx,
            );
            // Also refresh the launcher panel menu when only the registry changes.
            cx.notify();
        })
        .detach();
        cx.observe(&prefs, move |s, prefs, cx| {
            s.use_skin(
                catalog.read(cx).skin(
                    prefs
                        .read(cx)
                        .state
                        .experimental
                        .workbench_template
                        .as_deref(),
                ),
                cx,
            )
        })
        .detach();
    }
    fn use_skin(&mut self, next: Arc<Skin>, cx: &mut Context<Self>) {
        if self.dragging.is_some() || self.drag_split.is_some() || self.pane_drop.is_some() {
            self.pending_skin = Some(next);
            return;
        }
        if !Arc::ptr_eq(&next, &self.skin) {
            self.skin = next;
            cx.notify();
        }
    }
    pub(super) fn apply_pending_skin(&mut self, cx: &mut Context<Self>) {
        if let Some(next) = self.pending_skin.take() {
            self.use_skin(next, cx)
        }
    }
    pub(super) fn active_skin(&self) -> Arc<Skin> {
        if self.is_showing_global() {
            self.skin.clone()
        } else {
            ui_templates::official()
        }
    }
    pub(super) fn pane_surface(&self, base: Stateful<Div>, theme: &Theme) -> Stateful<Div> {
        let skin = self.active_skin();
        let base = if skin.has_background(Region::Workbench) {
            base
        } else {
            base.bg(theme.agent())
        };
        skin.root(Region::Pane).paint.apply(base, false)
    }
}
