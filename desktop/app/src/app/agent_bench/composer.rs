//! L1 hero prompt composer card and its session trigger. The menu the
//! trigger opens is the shared session menu ([`super::provider_popover`]).
use super::*;
use crate::features::chat_session::AgentTheme;
use crate::features::chat_session::session_menu::{
    COMPOSER_ACTION, SessionTriggerStyle, composer_frame, composer_prompt, mode_control,
    permission_picker, session_trigger,
};
use crate::features::chat_session::{PrimaryActionState, composer_primary_button};
use crate::localization::t as tr;
use crate::theme::{self, metric};
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, IconButton, Menu, PopoverMenu};
use crate::ui::resource_drag::ResourceDrag;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::Sizable as _;
use po_client::server_access::agent::cloud_computer::{CloudComputerEndpoint, ComputerState};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct DraftAgent {
    pub runtime: String,
    // Unlike a personal computer draft, a cloud slot does not own a bound port yet.
    cloud: Option<(String, CloudComputerEndpoint)>,
}

impl AgentBenchLauncher {
    fn draft_modes(
        &self,
        slot: LauncherSlot,
        cloud_project: Option<&str>,
        local: impl FnOnce() -> Vec<AgentSessionControl>,
        cx: &App,
    ) -> Option<(DraftAgent, AgentSessionControl)> {
        if let Some(project) = cloud_project {
            use crate::agent::contract::session_port::MachineCapabilities;
            use crate::features::cloud::agent_compute::store::GlobalComputerAgents;
            use crate::features::session_ports::inspection_from_capabilities;
            // Read an already reached Server. Rendering never wakes a computer or
            // borrows the local Agent's permissions for an offline catalog row.
            let computer = cx
                .try_global::<GlobalComputerAgents>()?
                .0
                .read(cx)
                .project(project)?;
            let ComputerState::Reached(host) = &computer.state else {
                return None;
            };
            let runtime = computer.selected.as_ref()?;
            let offered = computer.offered(runtime)?;
            if offered.modes.len() < 2 {
                return None;
            }
            let caps = MachineCapabilities::cloud_computer(vec![
                crate::agent::contract::session_port::ProviderCapability {
                    id: offered.id.clone(),
                    modes: offered.modes.clone(),
                    ..Default::default()
                },
            ]);
            let inspection = inspection_from_capabilities(&caps, Some(runtime));
            let controls = resolve_runtime_controls(&inspection, &Default::default());
            let owner = DraftAgent {
                runtime: runtime.clone(),
                cloud: Some((project.to_owned(), host.clone())),
            };
            return Some((owner, mode_control(&controls)?.clone()));
        }
        let (runtime, control) = match &self.pages.get(&slot)?.target {
            DraftTarget::Remote(draft) => (draft.selected()?.id.clone(), draft.modes()?.clone()),
            DraftTarget::Cloud(_) => return None,
            DraftTarget::Local => (self.active_runtime_id()?, mode_control(&local())?.clone()),
        };
        Some((
            DraftAgent {
                runtime,
                cloud: None,
            },
            control,
        ))
    }

    pub(super) fn draft_permission(
        &self,
        slot: LauncherSlot,
        runtime: &str,
        project: Option<&str>,
        cx: &App,
    ) -> Result<Option<String>, ()> {
        let Some((owner, value)) = self.pages.get(&slot).and_then(|p| p.permission.as_ref()) else {
            return Ok(None);
        };
        if owner.runtime != runtime {
            return Ok(None);
        }
        let (active, control) = self
            .draft_modes(slot, project, || self.active_controls(cx), cx)
            .ok_or(())?;
        if &active != owner || !control.options.iter().any(|o| &o.value == value) {
            return Err(());
        }
        Ok(Some(value.clone()))
    }

    pub(super) fn reject_draft_permission(&mut self, slot: LauncherSlot, cx: &mut Context<Self>) {
        self.page_mut(slot, cx).permission = None;
        self.set_launch_error(slot, tr("agent.permissions.unavailable").into(), cx);
        cx.notify();
    }

    fn render_draft_permission(
        &self,
        slot: LauncherSlot,
        chats: bool,
        cloud_project: Option<&str>,
        local: Vec<AgentSessionControl>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (owner, mut modes) = self.draft_modes(slot, cloud_project, || local, cx)?;
        let page = self.pages.get(&slot)?;
        let input = page.input.as_ref()?.entity_id();
        if let Some((selected, value)) = &page.permission
            && selected == &owner
        {
            modes.value = Some(value.clone());
        }
        let host = cx.weak_entity();
        let target = self.remote_draft(slot).map(|draft| draft.port_key());
        Some(permission_picker(
            ("launcher-permission-menu", slot.element_key()),
            "launcher-permission",
            &modes,
            false,
            !chats,
            move |value, cx| {
                let _ = host.update(cx, |s, cx| {
                    let root = s.draft_root(slot, cx);
                    let project = s.slot_cloud_project(slot, root.as_deref());
                    if s.pages
                        .get(&slot)
                        .and_then(|p| p.input.as_ref())
                        .is_some_and(|i| i.entity_id() == input)
                        && let Some((active, control)) =
                            s.draft_modes(slot, project.as_deref(), || s.active_controls(cx), cx)
                        && active == owner
                        && match (s.remote_draft(slot), &target) {
                            (Some(draft), Some(port)) => port.ptr_eq(&draft.port_key()),
                            (None, None) => true,
                            _ => false,
                        }
                        && control.options.iter().any(|o| o.value == value)
                    {
                        s.page_mut(slot, cx).permission = Some((active, value));
                        cx.notify();
                    }
                });
            },
            cx,
        ))
    }

    /// The L1 hero composer card: the prompt over `[+][permissions] … [session trigger][send]`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_hero_composer(
        &mut self,
        skin: &crate::features::ui_templates::Skin,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        active: Option<&Installation>,
        visible: &[Installation],
        chats: bool,
        terminals: bool,
        cloud_project: Option<&str>,
        root: Option<&std::path::Path>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cloud = cloud_project.is_some();
        let t = cx.palette();
        let a = AgentTheme::new(&t);
        let key_id = slot.element_key();

        let input = self.ensure_page_input(slot, group, tab, window, cx);
        let remote = self.remote_draft(slot);
        let placeholder = if let Some(draft) = remote {
            draft.prompt.clone()
        } else if cloud {
            launcher_placeholder(active)
        } else {
            root.filter(|p| ConnectionTarget::from_tab_root(p).is_local())
                .and_then(crate::features::chat_session::local_prompt)
                .unwrap_or_else(|| launcher_placeholder(active))
        };
        if input.read(cx).placeholder() != placeholder {
            input.update(cx, |field, cx| field.set_placeholder(placeholder, cx));
        }
        let focused = input.focus_handle(cx).contains_focused(window, cx);
        let has_text = !input.read(cx).current_text(cx).trim().is_empty();
        let has_attachments = if cloud {
            self.has_cloud_attachments(slot)
        } else {
            self.has_attachments(slot)
        };
        let ready = active.is_some() || remote.is_some_and(|draft| draft.selected().is_some());
        let can_send = (has_text || has_attachments)
            && chats
            && ready
            && !self.pages.get(&slot).is_some_and(|p| p.computer.menu_open());
        let picker_open = self.is_picker_open(slot);
        let visual = self.render_visual_attachments(slot, window, cx);
        let has_visual = visual.is_some();

        // Leading control in the composer toolbar:
        // The plus button opens the native file picker directly.
        let plus_btn = div()
            .debug_selector(|| "launcher-attach-trigger".into())
            .child(
                IconButton::new(
                    ("launcher-attach-trigger", key_id),
                    Icon::new("plus").with_size(px(16.)).stroke(1.75),
                )
                .label(tr("agent.computer.files"))
                .no_tooltip()
                .with_size(px(COMPOSER_ACTION))
                .size(px(COMPOSER_ACTION))
                .rounded(px(metric::CONTROL_RADIUS))
                .color(t.ink_secondary())
                .when_some(
                    skin.root(po_ui_templates::surface::Region::Composer)
                        .find(po_ui_templates::surface::Slot::Attach),
                    |button, node| {
                        node.paint
                            .apply(button, false)
                            .when_some(node.paint.ink().map(rgba), |b, c| b.color(c))
                    },
                )
                .disabled(!chats)
                .on_click(cx.listener(move |s, _, w, cx| {
                    s.page_mut(slot, cx).computer.close_menu();
                    s.focus_page(slot, group, tab, w, cx);
                    s.pick_external_files(slot, group, tab, w, cx);
                    cx.notify();
                })),
            );
        let attach = Some(plus_btn.into_any_element());

        // `[mark] Model  Effort ⌄` from what the Agent offered last time. It
        // never spins: an Agent's models are read only once its menu opens.
        // An Agent whose last check needed a sign-in, or could not read its
        // models, wears a "!".
        let remote = self.remote_draft(slot);
        let local = !cloud && !self.is_remote_slot(slot, root);
        let controls = if local {
            self.active_controls(cx)
        } else {
            Vec::new()
        };
        let summary = remote
            .map(|draft| draft.trigger())
            .unwrap_or_else(|| self.trigger_summary(active, cloud_project, &controls, cx));
        let attention = !cloud
            && active.is_some_and(|inst| self.needs_attention(&agent_chat_runtime_id(inst), cx));
        let icon_key = remote
            .and_then(|draft| draft.selected())
            .and_then(|p| p.icon_key.clone())
            .or_else(|| active.map(|inst| inst.runtime.icon_key()));
        let trigger = session_trigger(
            ("launcher-agent-picker", key_id),
            "launcher-agent-picker",
            icon_key.as_deref(),
            summary,
            picker_open,
            false,
            SessionTriggerStyle::Toolbar { attention },
            cx,
        );

        let host_toggle = cx.weak_entity();
        let host_content = cx.weak_entity();
        let active_cloned = active.cloned();
        let visible_cloned = visible.to_vec();
        let cloud_project_owned = cloud_project.map(str::to_owned);
        // The trigger sits beside send, so its menu hangs from its right edge.
        let model_row = skin.regions.model_row;
        let menu_layout = skin
            .layout(po_ui_templates::surface::Region::SessionMenu)
            .clone();
        let agent_pill = PopoverMenu::new(("launcher-agent-popover-menu", key_id))
            .anchor(Anchor::TopRight)
            .open(picker_open)
            .on_open_change(move |opened, _w, cx| {
                let _ = host_toggle.update(cx, |s, cx| {
                    s.set_picker_open(slot, *opened, cx);
                });
            })
            .trigger(trigger)
            .content(move |dismiss, _, cx| {
                let menu = Menu::new(("launcher-agent-menu", key_id))
                    .on_dismiss(move |window, cx| dismiss(window, cx));
                let menu = match host_content.update(cx, |s, cx| {
                    s.session_menu(
                        slot,
                        group,
                        tab,
                        active_cloned.as_ref(),
                        &visible_cloned,
                        chats,
                        terminals,
                        cloud_project_owned.as_deref(),
                        cx,
                    )
                }) {
                    Ok(spec) => spec.build_with_rows(menu, &menu_layout, model_row, cx),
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
            inline_reply: false,
        };
        let send_button = composer_primary_button(
            ("launcher-send", key_id),
            "launcher-send",
            &send_state,
            &a,
            skin,
        )
        .on_click(cx.listener(move |s, _, w, cx| s.submit_hero(slot, group, tab, w, cx)));

        let drop_border = a.accent;
        let drop_surface = theme::mix(a.accent, a.composer_surface, 0.06);
        let slots = crate::features::chat_session::ComposerSlots {
            inks: crate::features::ui_templates::inks(&t),
            focused,
            launcher: true,
            running: false,
            can_send,
            visual,
            editor: composer_prompt(has_visual, skin)
                .debug_selector(|| "launcher-composer-input".into())
                .child(input)
                .into_any_element(),
            leading: [attach, None, None],
            computers: if local {
                self.computer_controls(slot, &a, cx)
            } else {
                None
            },
            permission: if local || remote.is_some() || cloud {
                self.render_draft_permission(slot, chats, cloud_project, controls, cx)
            } else {
                None
            },
            picker: Some(
                div()
                    .min_w_0()
                    .flex_shrink(1.)
                    .child(agent_pill)
                    .into_any_element(),
            ),
            primary: send_button.into_any_element(),
        };
        slots
            .mount(composer_frame(&a, focused), skin)
            .debug_selector(|| "launcher-composer-card".into())
            .drag_over::<ResourceDrag>(move |s, _, _, _| {
                s.border_color(drop_border).bg(drop_surface)
            })
            .drag_over::<ExternalPaths>(move |s, _, _, _| {
                s.border_color(drop_border).bg(drop_surface)
            })
            .into_any_element()
    }
}
