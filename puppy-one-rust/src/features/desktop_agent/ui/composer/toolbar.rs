//! `AgentComposerToolbar`: the composer's attach, session trigger and
//! send/stop controls, each a 28px control with the product's control radius.
//! The row reads `[+] … [session trigger][send]`.
use super::super::agent_theme::AgentTheme;
use super::super::pickers::session_menu::{COMPOSER_ACTION, composer_action_well};
use super::{ComposerEvent, ComposerInput, ComposerView};
use crate::features::desktop_agent::domain::agent_session_controls::AgentSessionControlId;
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::theme;
use crate::theme::metric;
use crate::ui::components::{Icon, IconButton, tooltip};
use gpui::{prelude::*, *};
use gpui_kit::base::{Disableable as _, h_flex};
use gpui_kit::component::Sizable as _;

impl ComposerView {
    /// Leading `+`: attaches files from this computer (the system file
    /// picker). Project files come in by `@` mention or drag.
    pub(super) fn render_attach(
        &self,
        view: &ComposerInput,
        a: &AgentTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        IconButton::new(
            "agent-panel-attach",
            Icon::new("plus").with_size(px(16.)).stroke(1.75),
        )
        .label(t("agent.reference.addFromComputer"))
        .with_size(px(COMPOSER_ACTION))
        .size(px(COMPOSER_ACTION))
        .rounded(px(metric::CONTROL_RADIUS))
        .color(a.text_subtle)
        .disabled(!view.accepts_files || view.composer_disabled)
        .on_click(cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::PickFiles)))
        .into_any_element()
    }

    /// Trailing send/stop action: a quiet well when there is nothing to send,
    /// the high-contrast well when ready or running.
    pub(super) fn render_primary_action(
        &self,
        view: &ComposerInput,
        a: &AgentTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let runtime_label = view.runtime_label.clone();
        let running = view.running;
        let stopping = view.stopping;
        let submitting = view.submitting;
        let submittable = view.submittable;
        let action_label = if running {
            tf(
                if stopping {
                    "agent.composer.stopping"
                } else {
                    "agent.composer.stop"
                },
                &[("agent", Arg::Text(bidi_isolate(&runtime_label)))],
            )
        } else {
            t("agent.composer.send").to_owned()
        };
        let disabled = if running { stopping } else { !submittable };
        let busy = if running { stopping } else { submitting };
        let (surface, glyph_color) = if running || !disabled {
            (a.text, a.canvas)
        } else {
            (a.action_disabled_surface, a.action_disabled_text)
        };
        let glyph: AnyElement = if busy {
            Icon::new("loader-circle")
                .with_size(px(14.))
                .color(glyph_color)
                .into_any_element()
        } else if running {
            div()
                .size(px(10. * 18. / 24.))
                .rounded(px(10. * 2. / 24.))
                .bg(glyph_color)
                .into_any_element()
        } else {
            Icon::new("arrow-up")
                .with_size(px(14.))
                .stroke(2.)
                .color(glyph_color)
                .into_any_element()
        };
        gpui_kit::base::Button::new("agent-panel-primary")
            .debug_selector(|| "agent-composer-action".into())
            .accessibility_label(action_label.clone())
            .disabled(disabled)
            .flex_none()
            .size(px(COMPOSER_ACTION))
            .opacity(if stopping { 0.52 } else { 1. })
            .child(composer_action_well(surface).child(glyph))
            .when(!disabled, |b| {
                b.cursor(theme::clickable_cursor())
                    .hover(|s| s.opacity(0.86))
            })
            .tooltip(tooltip(action_label))
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.emit(if running {
                    ComposerEvent::Stop
                } else {
                    ComposerEvent::Submit
                });
            }))
            .into_any_element()
    }

    /// The session trigger in the composer's bottom row (model, reasoning,
    /// mode), opening the shared session menu.
    pub(super) fn render_unified_control(
        &mut self,
        view: &ComposerInput,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if view.session_controls.is_empty() {
            return None;
        }
        let controls = view.session_controls.clone();
        let runtime = view.runtime_label.clone();
        let icon_key = view.runtime_icon_key.clone();
        let disabled = view.configuration_disabled;
        let pill = self.pickers.update(cx, |p, cx| {
            p.unified_picker(&controls, &runtime, icon_key.as_deref(), disabled, cx)
        });
        Some(
            div()
                .min_w_0()
                .flex_shrink(1.)
                .child(pill)
                .into_any_element(),
        )
    }

    #[allow(dead_code)]
    pub(super) fn render_controls_row(
        &mut self,
        view: &ComposerInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if view.session_controls.is_empty() {
            return None;
        }
        let viewport = f32::from(window.viewport_size().width);
        let mut controls = h_flex()
            .w_full()
            .min_w_0()
            .mt(px(5.))
            .pl(px(2.))
            .gap(px(4.))
            .overflow_hidden();
        for control in &view.session_controls {
            let width = match control.id {
                AgentSessionControlId::Model => 160f32.min(viewport * 0.42),
                AgentSessionControlId::Effort => 84f32.min(viewport * 0.24),
                AgentSessionControlId::Mode => 96f32.min(viewport * 0.26),
            };
            let disabled = view.configuration_disabled;
            let picker = self
                .pickers
                .update(cx, |p, cx| p.picker(control, width, disabled, cx));
            controls = controls.child(div().min_w_0().flex_shrink(1.).child(picker));
        }
        Some(controls.into_any_element())
    }
}
