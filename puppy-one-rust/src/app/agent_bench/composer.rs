//! L1 hero prompt composer card and its session trigger. The menu the
//! trigger opens is the shared session menu ([`super::provider_popover`]).
use super::*;
use crate::features::chat_session::{
    PrimaryActionState, VisibilityToggle, composer_primary_button,
};
use crate::features::desktop_agent::AgentTheme;
use crate::features::desktop_agent::session_menu::{
    COMPOSER_ACTION, composer_frame, composer_prompt, composer_toolbar, loading_session_trigger,
    session_trigger,
};
use crate::localization::t as tr;
use crate::theme::{self, metric};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, IconButton, Menu, PopoverMenu};
use crate::ui::resource_drag::ResourceDrag;
use gpui_kit::base::Disableable as _;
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
        cloud_project: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cloud = cloud_project.is_some();
        let is_team_cloud = cloud_project.is_some_and(|pid| self.is_team_cloud_project(pid, cx));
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

        // Leading control in the composer toolbar:
        // - Local (`This Mac`): `+` to attach files from this computer.
        // - Team Cloud Computer: compact segmented toggle (`团队可见 | 只有我`),
        //   defaulting to team-visible (`!self.hosted_locked`).
        // - Personal Cloud Computer: nothing (tasks are always private, no lock).
        let hosted_locked = self.hosted_locked;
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
                        .color(t.muted)
                        .disabled(!chats)
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.pick_external_files(slot, group, tab, w, cx);
                        })),
                    )
                    .into_any_element(),
            )
        } else if is_team_cloud {
            let weak = cx.weak_entity();
            Some(
                VisibilityToggle::new(!hosted_locked, move |shared, _, cx| {
                    let _ = weak.update(cx, |s, cx| s.set_hosted_locked(!shared, cx));
                })
                .id_salt(key_id)
                .selectors(
                    "launcher-cloud-team-toggle",
                    "launcher-cloud-team-visible",
                    "launcher-cloud-only-me",
                )
                .into_any_element(),
            )
        } else {
            None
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

        // Send: shared square action button (`chat_session::composer_primary_button`).
        let send_state = PrimaryActionState {
            label: tr("agent.composer.send").to_owned(),
            running: false,
            stopping: false,
            submitting: false,
            submittable: can_send,
        };
        let send_button =
            composer_primary_button(("launcher-send", key_id), "launcher-send", &send_state, &a)
                .on_click(cx.listener(move |s, _, w, cx| s.submit_hero(slot, group, tab, w, cx)));

        let drop_border = a.accent;
        let drop_surface = theme::mix(a.accent, a.composer_surface, 0.06);
        composer_frame(&a, focused)
            .drag_over::<ResourceDrag>(move |s, _, _, _| {
                s.border_color(drop_border).bg(drop_surface)
            })
            .when(!cloud, |card| {
                card.drag_over::<ExternalPaths>(move |s, _, _, _| {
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
