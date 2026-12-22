//! Attaches a Cloud Computer's own picker (the built-in PuppyOne Agent or one
//! of the computer's pinned CLIs), the draft runtime preview, and the
//! pre-submit port switch onto a shared [`UnifiedChatConversation`], keeping
//! `features/chat_session` 100% Cloud-free.
use super::chats::{CLOUD_AGENT_ICON_KEY, CLOUD_AGENT_LABEL};
use crate::features::chat_session::{
    AgentSessionControlId, BeforeSubmitOutcome, UnifiedChatConversation, UnifiedSessionController,
    session_menu::session_trigger,
};
use crate::features::cloud::agent_compute::{
    AgentChoice, CloudComputerSessionPort, ComputerAgentStore, Readiness, agent_icon_key,
    agent_label, built_in_agent, cloud_computer_name, cloud_pinned_session_menu,
    cloud_pinned_trigger_summary, cloud_session_menu, cloud_trigger_summary,
    global_computer_agents, is_built_in_agent, status_row_for, try_selected_agent,
};
use crate::ui::components::{Menu, PopoverMenu};
use gpui::{prelude::*, *};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// A send reached a CLI that is not signed in on this computer: open its
/// sign-in there and say what it waits on.
fn start_sign_in_notice(
    store: &Entity<ComputerAgentStore>,
    project_id: &str,
    agent: &str,
    cx: &mut App,
) -> String {
    store.update(cx, |s, cx| s.request_sign_in(project_id, agent, cx));
    let computer = cloud_computer_name(project_id, cx);
    status_row_for(store.read(cx), project_id, agent, &computer, true)
        .map(|row| row.text)
        .unwrap_or_else(|| {
            crate::localization::tf(
                "cloud.computer.signInNeeded",
                &[("agent", agent_label(agent).into())],
            )
        })
}

/// Wires Cloud's own picker and pre-submit switch onto `conv`.
///
/// Every Cloud Computer conversation runs over a [`CloudComputerSessionPort`].
/// When `pinned` is `false` (an unstarted built-in Agent draft), the picker
/// lets the user switch between the built-in Agent and any pinned CLI before
/// the first message is sent; once started (or restored), the picker stays
/// pinned to that chat's Agent.
pub(super) fn attach_cloud_picker(
    conv: &mut UnifiedChatConversation,
    project_id: String,
    initial: Arc<CloudComputerSessionPort>,
    pinned: bool,
    window: &mut Window,
    cx: &mut Context<UnifiedChatConversation>,
) {
    let slot: Arc<Mutex<Arc<CloudComputerSessionPort>>> = Arc::new(Mutex::new(initial));
    let pinned_flag = Rc::new(Cell::new(pinned));
    let picker_open = Rc::new(Cell::new(false));
    let store = global_computer_agents(cx);
    cx.observe_in(&store, window, |s, _, window, cx| {
        s.refresh_view(window, cx);
    })
    .detach();

    // 1. Draft runtime preview for an unstarted draft whose computer has a CLI
    //    chosen in the picker.
    {
        let pid = project_id.clone();
        let pinned_flag = pinned_flag.clone();
        conv.set_draft_runtime_override(Some(Rc::new(move |snap, cx| {
            if pinned_flag.get() || snap.session_id.is_some() || !snap.is_empty_conversation() {
                return None;
            }
            let agent = try_selected_agent(cx, &pid)?;
            Some((
                agent_label(&agent),
                agent_icon_key(&agent),
                true, // no extra compute pre-warm while typing for a CLI
            ))
        })));
    }

    // 2. Pre-submit hook: a CLI not signed in there opens its sign-in; an
    //    unstarted draft switches port if the user picked another Agent before
    //    sending.
    {
        let pid = project_id.clone();
        let slot = slot.clone();
        let pinned_flag = pinned_flag.clone();
        let open_flag = picker_open.clone();
        conv.set_before_submit_hook(Some(Rc::new(move |snap, _window, cx| {
            let store = global_computer_agents(cx);
            let is_pinned =
                pinned_flag.get() || snap.session_id.is_some() || !snap.is_empty_conversation();
            if is_pinned {
                let port = slot.lock().unwrap().clone();
                let agent = port.agent();
                if !is_built_in_agent(&agent)
                    && store.read(cx).readiness(&pid, &agent) == Readiness::NeedsSignIn
                {
                    return BeforeSubmitOutcome::Block(Some(start_sign_in_notice(
                        &store, &pid, &agent, cx,
                    )));
                }
                return BeforeSubmitOutcome::Proceed;
            }
            let desired = store
                .read(cx)
                .project(&pid)
                .map(|p| p.effective_choice())
                .unwrap_or_else(|| AgentChoice {
                    agent: built_in_agent(),
                    model: None,
                    effort: None,
                });
            if !is_built_in_agent(&desired.agent)
                && store.read(cx).readiness(&pid, &desired.agent) == Readiness::NeedsSignIn
            {
                let notice = start_sign_in_notice(&store, &pid, &desired.agent, cx);
                return BeforeSubmitOutcome::Block(Some(notice));
            }
            let current = slot.lock().unwrap().choice();
            if current.agent != desired.agent {
                match crate::features::cloud::agent_compute::store::computer_port(
                    &store, &pid, desired, cx,
                ) {
                    Ok(port) => {
                        *slot.lock().unwrap() = port.clone();
                        pinned_flag.set(true);
                        open_flag.set(false);
                        return BeforeSubmitOutcome::SwitchPort(port);
                    }
                    Err(err) => return BeforeSubmitOutcome::Block(Some(err)),
                }
            }
            slot.lock().unwrap().choose(desired.model, desired.effort);
            pinned_flag.set(true);
            BeforeSubmitOutcome::Proceed
        })));
    }

    // 3. The composer's picker: the built-in Agent / CLI switcher for unstarted
    //    drafts, or a started chat's own pinned Agent & model choice.
    let conv_weak = cx.weak_entity();
    let ctrl: UnifiedSessionController = conv.controller().clone();
    conv.set_custom_picker(
        Some(Rc::new(move |style, _window, cx| {
            let snap = ctrl.snapshot();
            let port = slot.lock().unwrap().clone();
            let open = picker_open.get();
            let disabled = snap.is_teammate_readonly() || snap.running() || snap.submitting;
            let is_pinned =
                pinned_flag.get() || snap.session_id.is_some() || !snap.is_empty_conversation();
            let choice = port.choice();

            if is_pinned && is_built_in_agent(&choice.agent) {
                let has_models = store.read(cx).project(&project_id).is_some_and(|p| {
                    !p.controls_for(&choice.agent, choice.model.as_deref())
                        .is_empty()
                });
                if !has_models {
                    let selector =
                        SharedString::from(format!("cloud-chat-agent-picker:{CLOUD_AGENT_LABEL}"));
                    return session_trigger(
                        "cloud-chat-agent-picker-trigger",
                        selector,
                        Some(CLOUD_AGENT_ICON_KEY),
                        (CLOUD_AGENT_LABEL.to_owned(), None),
                        false,
                        true,
                        style,
                        cx,
                    )
                    .into_any_element();
                }
            }

            let pinned_choice = is_pinned.then_some((choice.agent, choice.model));
            let (icon_key, label, effort) = match &pinned_choice {
                Some((agent, model)) => cloud_pinned_trigger_summary(
                    store.read(cx),
                    &project_id,
                    agent,
                    model.as_deref(),
                ),
                None => cloud_trigger_summary(store.read(cx), &project_id),
            };
            let selector = SharedString::from(format!("cloud-chat-agent-picker:{label}"));
            let trigger = session_trigger(
                "cloud-chat-agent-picker-trigger",
                selector,
                icon_key.as_deref(),
                (label, effort),
                open,
                disabled,
                style,
                cx,
            );

            let open_toggle = picker_open.clone();
            let conv_toggle = conv_weak.clone();
            let menu_host = conv_weak.clone();
            let store_toggle = store.clone();
            let pid_toggle = project_id.clone();

            let store_menu = store.clone();
            let pid_menu = project_id.clone();
            let ctrl_menu = ctrl.clone();
            let port_menu = port.clone();

            PopoverMenu::new("cloud-chat-agent-popover-menu")
                .anchor(Anchor::BottomRight)
                .open(open)
                .on_open_change(move |opened, _, cx| {
                    if *opened {
                        store_toggle.update(cx, |s, cx| s.probe_status(&pid_toggle, cx));
                    }
                    open_toggle.set(*opened);
                    let _ = conv_toggle.update(cx, |_, cx| cx.notify());
                })
                .trigger(trigger)
                .content(move |dismiss, _, cx| {
                    let skin = menu_host
                        .upgrade()
                        .map(|host| host.read(cx).session_menu_skin())
                        .unwrap_or_else(crate::features::ui_templates::official);
                    let menu = Menu::new("cloud-chat-agent-menu")
                        .on_dismiss(move |window, cx| dismiss(window, cx));
                    let spec = if let Some((agent, model)) = pinned_choice.clone() {
                        let ctrl_cb = ctrl_menu.clone();
                        let port_cb = port_menu.clone();
                        cloud_pinned_session_menu(
                            "cloud-chat",
                            pid_menu.clone(),
                            agent,
                            model,
                            store_menu.clone(),
                            disabled,
                            Rc::new(move |id, value, _window, _cx| match id {
                                AgentSessionControlId::Model => {
                                    port_cb.choose(Some(value.clone()), port_cb.choice().effort);
                                    ctrl_cb.set_controls(Some(value), None, None)
                                }
                                AgentSessionControlId::Effort => {
                                    port_cb.choose(port_cb.choice().model, Some(value.clone()));
                                    ctrl_cb.set_controls(None, Some(value), None)
                                }
                                AgentSessionControlId::Mode => {}
                            }),
                            cx,
                        )
                    } else {
                        cloud_session_menu(
                            "cloud-chat",
                            pid_menu.clone(),
                            store_menu.clone(),
                            disabled,
                            |_, _| None,
                            cx,
                        )
                    };
                    div()
                        .debug_selector(|| "cloud-chat-agent-popover".into())
                        .child(spec.build_with_rows(
                            menu,
                            skin.layout(po_ui_templates::surface::Region::SessionMenu),
                            skin.regions.model_row,
                            cx,
                        ))
                })
                .into_any_element()
        })),
        cx,
    );
}
