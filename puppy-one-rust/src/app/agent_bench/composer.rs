//! L1 hero prompt composer card and its session trigger. The menu the
//! trigger opens is the shared session menu ([`super::provider_popover`]).
use super::*;
use crate::features::desktop_agent::AgentTheme;
use crate::features::desktop_agent::session_menu::{
    COMPOSER_ACTION, composer_action_well, composer_frame, composer_prompt, composer_toolbar,
    loading_session_trigger, session_trigger,
};
use crate::localization::t as tr;
use crate::theme::{self, metric};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, IconButton, Menu, PopoverMenu, tooltip};
use crate::ui::resource_drag::ResourceDrag;
use gpui_kit::base::{Disableable as _, h_flex};
use gpui_kit::component::Sizable as _;

impl AgentBenchLauncher {
    /// The L1 hero composer card: the prompt over `[+] … [session trigger][send]`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_hero_composer(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        active: Option<&Installation>,
        visible: &[Installation],
        chats: bool,
        terminals: bool,
        cloud: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let a = AgentTheme::new(&t);
        let key_id = slot.element_key();

        let input = self.ensure_page_input(slot, group, tab, window, cx);
        let focused = input.focus_handle(cx).contains_focused(window, cx);
        let has_text = !input.read(cx).current_text(cx).trim().is_empty();
        let has_attachments = !cloud && self.has_attachments(slot);
        let can_send = (has_text || has_attachments) && chats && active.is_some();
        let picker_open = self.is_picker_open(slot);
        let visual = (!cloud)
            .then(|| self.render_visual_attachments(slot, cx))
            .flatten();
        let has_visual = visual.is_some();

        // Leading `+` (local mode only): files from this computer, through
        // the system file picker. In Cloud mode, offer a compact toggle to
        // start either a Private thread or a project-shared Team Channel.
        let hosted_shared = self.hosted_shared;
        let attach = if !cloud {
            Some(
                div()
                    .debug_selector(|| "launcher-attach-trigger".into())
                    .child(
                        IconButton::new(
                            ("launcher-attach-trigger", key_id),
                            Icon::new("plus").with_size(px(16.)).stroke(1.75),
                        )
                        .label(tr("agent.reference.addFromComputer"))
                        .with_size(px(COMPOSER_ACTION))
                        .size(px(COMPOSER_ACTION))
                        .rounded(px(metric::CONTROL_RADIUS))
                        .color(a.text_subtle)
                        .disabled(!chats)
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.pick_external_files(slot, group, tab, w, cx);
                        })),
                    )
                    .into_any_element(),
            )
        } else {
            let fg = if hosted_shared { a.text } else { a.text_muted };
            let bg = if hosted_shared {
                a.user_message_surface
            } else {
                theme::fade(t.hover, 0.)
            };
            let icon = if hosted_shared {
                "users"
            } else {
                "lock-keyhole"
            };
            let label = tr(if hosted_shared {
                "cloud.agent.channel.team"
            } else {
                "cloud.agent.channel.private"
            });
            Some(
                h_flex()
                    .id(("launcher-cloud-team-toggle", key_id))
                    .debug_selector(|| "launcher-cloud-team-toggle".into())
                    .h(px(COMPOSER_ACTION))
                    .px(px(8.))
                    .gap(px(5.))
                    .items_center()
                    .rounded(px(metric::CONTROL_RADIUS))
                    .bg(bg)
                    .border_1()
                    .border_color(if hosted_shared {
                        a.border_subtle
                    } else {
                        theme::fade(a.border_subtle, 0.)
                    })
                    .text_size(px(theme::ty().left.meta))
                    .text_color(fg)
                    .when(hosted_shared, |d| d.font_weight(FontWeight::MEDIUM))
                    .cursor(theme::clickable_cursor())
                    .hover(move |s| s.bg(a.user_message_surface).text_color(a.text))
                    .tooltip(tooltip(tr("cloud.agent.channel.teamHint")))
                    .child(Icon::new(icon).with_size(px(13.)).color(fg))
                    .child(label)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.set_hosted_shared(!hosted_shared, cx);
                    }))
                    .into_any_element(),
            )
        };

        // `[mark] Model  Effort ⌄`, or `[spinner] Loading models… ⌄` while
        // local Agents or models are still loading, opening the shared session
        // menu.
        let discovering = !cloud && self.discovery_label().is_some();
        let loading_models = !cloud
            && (discovering
                || (self.is_inspecting_active() && self.active_controls(cx).is_empty()));
        let trigger = if loading_models {
            loading_session_trigger(
                ("launcher-agent-picker", key_id),
                "launcher-agent-picker",
                ElementId::NamedInteger("launcher-scanning".into(), key_id),
                discovering.then_some("launcher-discovery"),
                picker_open,
                false,
                cx,
            )
        } else {
            session_trigger(
                ("launcher-agent-picker", key_id),
                "launcher-agent-picker",
                active.map(|inst| inst.runtime.icon_key()),
                self.trigger_summary(active, cloud, cx),
                picker_open,
                false,
                cx,
            )
        };

        let host_toggle = cx.weak_entity();
        let host_content = cx.weak_entity();
        let active_cloned = active.cloned();
        let visible_cloned = visible.to_vec();
        // The trigger sits beside send, so its menu hangs from its right edge.
        let agent_pill = PopoverMenu::new(("launcher-agent-popover-menu", key_id))
            .anchor(Anchor::TopRight)
            .open(picker_open)
            .on_open_change(move |opened, _w, cx| {
                let _ = host_toggle.update(cx, |s, cx| {
                    s.set_picker_open(slot, *opened, cx);
                });
            })
            .trigger(trigger)
            .content(move |dismiss, window, cx| {
                let menu = Menu::new(("launcher-agent-menu", key_id))
                    .on_dismiss(move |window, cx| dismiss(window, cx));
                let menu = match host_content.update(cx, |s, cx| {
                    s.session_menu(
                        slot,
                        active_cloned.as_ref(),
                        &visible_cloned,
                        chats,
                        terminals,
                        cloud,
                        window,
                        cx,
                    )
                }) {
                    Ok(spec) => spec.build(menu, cx),
                    Err(_) => menu,
                };
                div()
                    .debug_selector(|| "launcher-agent-popover".into())
                    .child(menu)
            });

        // Send: the same square well as every other composer control.
        let (send_bg, send_fg) = if can_send {
            (a.text, a.canvas)
        } else {
            (a.action_disabled_surface, a.action_disabled_text)
        };
        let send_button = gpui_kit::base::Button::new(("launcher-send", key_id))
            .debug_selector(|| "launcher-send".into())
            .accessibility_label(tr("agent.composer.send"))
            .disabled(!can_send)
            .flex_none()
            .size(px(COMPOSER_ACTION))
            .child(
                composer_action_well(send_bg).child(
                    Icon::new("arrow-up")
                        .with_size(px(14.))
                        .stroke(2.)
                        .color(send_fg),
                ),
            )
            .when(can_send, |b| {
                b.cursor(theme::clickable_cursor())
                    .hover(|s| s.opacity(0.86))
            })
            .tooltip(tooltip(tr("agent.composer.send")))
            .on_click(cx.listener(move |s, _, w, cx| s.submit_hero(slot, group, tab, w, cx)));

        let drop_border = a.accent;
        let drop_surface = theme::mix(a.accent, a.composer_surface, 0.06);
        composer_frame(&a, focused)
            .when(!cloud, |card| {
                card.drag_over::<ResourceDrag>(move |s, _, _, _| {
                    s.border_color(drop_border).bg(drop_surface)
                })
                .drag_over::<ExternalPaths>(move |s, _, _, _| {
                    s.border_color(drop_border).bg(drop_surface)
                })
            })
            .children(visual)
            .child(
                composer_prompt(has_visual)
                    .debug_selector(|| "launcher-composer-input".into())
                    .child(input),
            )
            .child(
                composer_toolbar()
                    .children(attach)
                    .child(div().flex_1())
                    .child(div().min_w_0().flex_shrink(1.).child(agent_pill))
                    .child(send_button),
            )
            .into_any_element()
    }
}
