//! Attaches a Cloud Computer's own picker (the hosted PuppyOne Agent or one
//! of the computer's CLIs), the draft runtime preview, and the pre-submit
//! switch to a CLI chat onto a shared [`UnifiedChatConversation`], keeping
//! `features/chat_session` 100% Cloud-free.
use crate::features::chat_session::{AgentSessionControlId, session_menu::session_trigger};
use crate::features::chat_session::{
    BeforeSubmitOutcome, UnifiedChatConversation, UnifiedSessionController,
};
use crate::features::cloud::agent_compute::{
    CloudComputerSessionPort, ComputerAgentStore, Readiness, agent_icon_key, agent_label,
    cloud_computer_name, cloud_pinned_session_menu, cloud_pinned_trigger_summary,
    cloud_session_menu, cloud_trigger_summary, global_computer_agents, status_row_for,
    try_selected_agent,
};
use crate::features::session_ports::HOSTED_AGENT_LABEL as LABEL;
use crate::features::session_ports::HOSTED_ICON_KEY;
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

/// Wires Cloud's own picker and pre-submit switch onto `conv` (whether it
/// starts as a hosted chat or a restored chat of one of the computer's CLIs,
/// `initial`).
pub(super) fn attach_cloud_picker(
    conv: &mut UnifiedChatConversation,
    project_id: String,
    initial: Option<Arc<CloudComputerSessionPort>>,
    window: &mut Window,
    cx: &mut Context<UnifiedChatConversation>,
) {
    let slot: Arc<Mutex<Option<Arc<CloudComputerSessionPort>>>> = Arc::new(Mutex::new(initial));
    let picker_open = Rc::new(Cell::new(false));
    let store = global_computer_agents(cx);
    cx.observe_in(&store, window, |s, _, window, cx| {
        s.refresh_view(window, cx);
    })
    .detach();

    // 1. Draft runtime preview for an unstarted hosted draft whose computer
    //    has a CLI chosen.
    {
        let pid = project_id.clone();
        let slot = slot.clone();
        conv.set_draft_runtime_override(Some(Rc::new(move |snap, cx| {
            if slot.lock().unwrap().is_some()
                || snap.session_id.is_some()
                || !snap.is_empty_conversation()
            {
                return None;
            }
            let agent = try_selected_agent(cx, &pid)?;
            Some((
                agent_label(&agent),
                agent_icon_key(&agent),
                true, // no hosted compute pre-warm while typing for a CLI
            ))
        })));
    }

    // 2. Pre-submit hook: a CLI not signed in there opens its sign-in; an
    //    unstarted hosted draft switches to a chat of the chosen CLI.
    {
        let pid = project_id.clone();
        let slot = slot.clone();
        let open_flag = picker_open.clone();
        conv.set_before_submit_hook(Some(Rc::new(move |snap, _window, cx| {
            let store = global_computer_agents(cx);
            if let Some(port) = slot.lock().unwrap().clone() {
                let agent = port.agent();
                if store.read(cx).readiness(&pid, &agent) == Readiness::NeedsSignIn {
                    return BeforeSubmitOutcome::Block(Some(start_sign_in_notice(
                        &store, &pid, &agent, cx,
                    )));
                }
                return BeforeSubmitOutcome::Proceed;
            }
            // Only unstarted hosted drafts switch to a CLI.
            if snap.session_id.is_some() || !snap.is_empty_conversation() {
                return BeforeSubmitOutcome::Proceed;
            }
            let Some(choice) = store.read(cx).active_selection(&pid) else {
                return BeforeSubmitOutcome::Proceed;
            };
            if store.read(cx).readiness(&pid, &choice.agent) == Readiness::NeedsSignIn {
                let notice = start_sign_in_notice(&store, &pid, &choice.agent, cx);
                return BeforeSubmitOutcome::Block(Some(notice));
            }
            match crate::features::cloud::agent_compute::store::computer_port(
                &store, &pid, choice, cx,
            ) {
                Ok(port) => {
                    *slot.lock().unwrap() = Some(port.clone());
                    open_flag.set(false);
                    BeforeSubmitOutcome::SwitchPort(port)
                }
                Err(err) => BeforeSubmitOutcome::Block(Some(err)),
            }
        })));
    }

    // 3. The composer's picker: the hosted Agent / CLI switcher, or a started
    //    CLI chat's own model choice.
    let conv_weak = cx.weak_entity();
    let ctrl: UnifiedSessionController = conv.controller().clone();
    conv.set_custom_picker(
        Some(Rc::new(move |_window, cx| {
            let snap = ctrl.snapshot();
            let port = slot.lock().unwrap().clone();
            let open = picker_open.get();
            let disabled = snap.is_teammate_readonly() || snap.running() || snap.submitting;
            let hosted_started = port.is_none() && snap.session_id.is_some();

            if hosted_started {
                let selector = SharedString::from(format!("cloud-chat-agent-picker:{LABEL}"));
                return session_trigger(
                    "cloud-chat-agent-picker-trigger",
                    selector,
                    Some(HOSTED_ICON_KEY),
                    (LABEL.to_owned(), None),
                    false,
                    true,
                    cx,
                )
                .into_any_element();
            }

            let pinned = port.as_ref().map(|p| {
                let choice = p.choice();
                (choice.agent, choice.model)
            });
            let (icon_key, label, effort) = match &pinned {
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
                cx,
            );

            let open_toggle = picker_open.clone();
            let conv_toggle = conv_weak.clone();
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
                    let menu = Menu::new("cloud-chat-agent-menu")
                        .on_dismiss(move |window, cx| dismiss(window, cx));
                    let spec = if let Some((agent, model)) = pinned.clone() {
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
                                    if let Some(port) = &port_cb {
                                        port.choose(Some(value.clone()), port.choice().effort);
                                    }
                                    ctrl_cb.set_controls(Some(value), None, None)
                                }
                                AgentSessionControlId::Effort => {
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
                        .child(spec.build(menu, cx))
                })
                .into_any_element()
        })),
        cx,
    );
}
