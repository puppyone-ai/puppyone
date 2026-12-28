//! `AgentComposerToolbar`: capability-driven bottom row of the composer card
//! (`[leading capability slot] … [session picker | runtime badge][send/stop]`),
//! backed by the shared primitives in [`crate::features::chat_session::composer`].
use super::super::pickers::PickerEvent;
use super::super::pickers::session_menu::{
    COMPOSER_ACTION, SessionTriggerStyle, mode_control, permission_picker,
};
use super::super::theme::AgentTheme;
use super::{ComposerEvent, ComposerInput, ComposerView};
use crate::features::chat_session::domain::session_controls::AgentSessionControlId;
use crate::features::chat_session::{
    ChatSyncToggle, PrimaryActionState, VisibilityToggle, composer_primary_button,
    composer_runtime_badge,
};
use crate::localization::{Arg, bidi_isolate, t, tf};
use crate::theme::metric;
use crate::theme::visuals;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, IconButton};
use gpui::{prelude::*, *};
use gpui_kit::base::{Disableable as _, h_flex};
use gpui_kit::component::Sizable as _;

impl ComposerView {
    /// Capability-driven leading slot:
    /// - Runtimes that accept files (`accepts_files`): `+` file picker trigger.
    /// - Empty Team Cloud drafts (`team_visibility = Some(is_shared)`): shared
    ///   [`VisibilityToggle`] (`团队可见 | 只有我`), identical to the Launcher.
    /// - Otherwise: `None` (no dead disabled `+` button).
    pub(super) fn render_leading(
        &self,
        view: &ComposerInput,
        reply_edge: Option<Rgba>,
        cx: &mut Context<Self>,
    ) -> [Option<AnyElement>; 3] {
        let mut items = [None, None, None];
        if view.accepts_files {
            items[0] = Some(
                IconButton::new(
                    "agent-panel-attach",
                    Icon::new("plus").with_size(px(16.)).stroke(1.75),
                )
                .debug_selector(|| "agent-template-attach".into())
                .label(t("agent.computer.files"))
                .no_tooltip()
                .with_size(px(COMPOSER_ACTION))
                .size(px(COMPOSER_ACTION))
                .rounded(px(metric::CONTROL_RADIUS))
                .color(reply_edge.unwrap_or_else(|| cx.palette().ink_secondary()))
                .when_some(
                    self.skin
                        .root(po_ui_templates::surface::Region::Composer)
                        .find(po_ui_templates::surface::Slot::Attach),
                    |button, node| {
                        node.paint
                            .apply(button, false)
                            .when_some(node.paint.ink().map(rgba), |b, c| b.color(c))
                    },
                )
                .disabled(view.composer_disabled)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::PickFiles)))
                .into_any_element(),
            );
        }
        if let Some(is_shared) = view.team_visibility {
            let weak = cx.weak_entity();
            items[1] = Some(
                VisibilityToggle::new(is_shared, move |shared, _, cx| {
                    let _ = weak.update(cx, |_, cx| cx.emit(ComposerEvent::SetShared(shared)));
                })
                .into_any_element(),
            );
        }
        if let Some(chat_sync) = view
            .chat_sync
            .clone()
            .filter(|s| s.platform_wire != "slack")
        {
            let weak = cx.weak_entity();
            items[2] = Some(
                ChatSyncToggle::new(chat_sync, move |synced, _, cx| {
                    let _ = weak.update(cx, |_, cx| cx.emit(ComposerEvent::SetChatSync(synced)));
                })
                .into_any_element(),
            );
        }
        items
    }

    pub(super) fn render_permission(
        &self,
        view: &ComposerInput,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let control = mode_control(&view.session_controls)?;
        let runtime = view.runtime_id.clone()?;
        let host = cx.weak_entity();
        Some(permission_picker(
            "agent-permission-menu",
            "agent-permission",
            control,
            view.is_reply,
            view.configuration_disabled || view.stopping || view.submitting,
            move |value, cx| {
                let _ = host.update(cx, |s, cx| {
                    let data = &s.data;
                    if data.runtime_id.as_ref() == Some(&runtime)
                        && !data.configuration_disabled
                        && !data.stopping
                        && !data.submitting
                        && mode_control(&data.session_controls)
                            .is_some_and(|c| c.options.iter().any(|o| o.value == value))
                    {
                        s.pickers.update(cx, |_, cx| {
                            cx.emit(PickerEvent::Select {
                                id: AgentSessionControlId::Mode,
                                value,
                            })
                        });
                    }
                });
            },
            cx,
        ))
    }

    /// Trailing send/stop action via the shared [`composer_primary_button`].
    pub(super) fn render_primary_action(
        &self,
        view: &ComposerInput,
        a: &AgentTheme,
        reply_edge: Option<Rgba>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Keep Stop for an empty draft. An accepted follow-up always asks
        // for a new turn; never silently steer or interrupt the current one.
        let running = view.running && !view.submittable;
        let action_label = if running {
            tf(
                if view.stopping {
                    "agent.composer.stopping"
                } else {
                    "agent.composer.stop"
                },
                &[("agent", Arg::Text(bidi_isolate(&view.runtime_label)))],
            )
        } else {
            t("agent.composer.send").to_owned()
        };
        let state = PrimaryActionState {
            label: action_label,
            running,
            stopping: view.stopping,
            submitting: view.submitting,
            submittable: view.submittable,
            reply_edge,
        };
        composer_primary_button(
            "agent-panel-primary",
            "agent-composer-action",
            &state,
            a,
            &self.skin,
        )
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
    /// mode), or a quiet fixed-runtime badge when `show_runtime_badge` is set.
    pub(super) fn render_unified_control(
        &mut self,
        view: &ComposerInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let style = if self.inline_reply() {
            SessionTriggerStyle::Reply
        } else {
            SessionTriggerStyle::Toolbar { attention: false }
        };
        if let Some(picker) = self.custom_picker.clone() {
            let pill = picker(style, window, cx);
            return Some(
                div()
                    .min_w_0()
                    .flex_shrink(1.)
                    .child(pill)
                    .into_any_element(),
            );
        }
        // A host with an Agent rail must remain reachable even when the
        // current Agent has no selectable models (for example, signed out).
        let has_rail = self.pickers.read(cx).has_agent_rail();
        if has_rail
            || view
                .session_controls
                .iter()
                .any(|c| c.id != AgentSessionControlId::Mode)
        {
            let disabled =
                view.configuration_disabled || (has_rail && (view.running || view.stopping));
            let pill = self.pickers.update(cx, |p, cx| {
                p.unified_picker(view, style, disabled, self.skin.clone(), cx)
            });
            return Some(
                div()
                    .min_w_0()
                    .flex_shrink(1.)
                    .child(pill)
                    .into_any_element(),
            );
        }
        if view.show_runtime_badge && !view.runtime_label.is_empty() {
            return Some(composer_runtime_badge(
                view.runtime_icon_key.as_deref(),
                &view.runtime_label,
                self.inline_reply(),
                cx,
            ));
        }
        None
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
            .mt(px(visuals::spacing().compact))
            .pl(px(visuals::spacing().micro))
            .gap(px(visuals::spacing().tight))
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
