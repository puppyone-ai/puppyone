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
    pub(crate) fn use_skin(&mut self, next: Arc<Skin>, cx: &mut Context<Self>) {
        // A catalog notification precedes the first successful live frame.
        // Keep the previous editor and decorations together until it arrives.
        if (next.native.is_some() || next.program.is_some())
            && next.scene.is_none()
            && self.skin.scene.is_some()
        {
            return;
        }
        self.pending_skin = (!Arc::ptr_eq(&next, &self.skin)).then_some(next);
        if self.pending_skin.is_some() {
            cx.notify();
        }
    }
    pub(super) fn apply_pending_skin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self.pending_skin.take() else {
            return;
        };
        // Never swap the focused editor's ancestor tree during IME composition
        // or move an active drop target. Coalesce edits to the latest snapshot.
        let editing=self.is_showing_global() && self.content_visible &&
            (self.host.as_ref().is_some_and(|h|h.composing(window,cx))
            ||self.project().is_some_and(|p|p.layout.groups.values().any(|g|{
                matches!(g.active.and_then(|t|p.content.get(&t)),Some(Content::Item{item,..}) if item.composing(window,cx))
            })));
        if editing
            || cx.has_active_drag()
            || self.dragging.is_some()
            || self.drag_split.is_some()
            || self.pane_drop.is_some()
        {
            self.pending_skin = Some(next);
            if !self.skin_retry {
                self.skin_retry = true;
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(100))
                        .await;
                    let _ = this.update(cx, |s, cx| {
                        s.skin_retry = false;
                        if s.pending_skin.is_some() {
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        } else {
            self.skin = next;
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
