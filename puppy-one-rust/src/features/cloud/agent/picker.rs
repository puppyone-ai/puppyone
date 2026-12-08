//! Attaches Cloud Computer's custom Hosted + Personal BYO switcher popover,
//! draft runtime preview, and pre-submit BYO port upgrade onto a shared
//! [`UnifiedChatConversation`], keeping `features/chat_session` 100% Cloud-free.
use super::byo_port_adapter::{ByoExecContext, CloudByoSessionPort};
use super::controller::{Hub, LABEL};
use super::session_port_adapter::HOSTED_ICON_KEY;
use crate::features::chat_session::{AgentSessionControlId, session_menu::session_trigger};
use crate::features::chat_session::{
    BeforeSubmitOutcome, UnifiedChatConversation, UnifiedSessionController,
};
use crate::features::cloud::account;
use crate::features::cloud::agent_compute::{
    cli_icon_key, cli_label, cloud_pinned_byo_session_menu, cloud_pinned_byo_trigger_summary,
    cloud_session_menu, cloud_trigger_summary, global_personal_agent, reasoning_effort_from_str,
    try_selected_agent,
};
use crate::features::cloud::clients::personal_agent_client;
use crate::localization::t;
use crate::ui::{
    components::{Menu, PopoverMenu},
    form_input::TextInput,
};
use gpui::{prelude::*, *};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// A send reached a CLI that is not signed in on this computer: start the
/// sign-in (wake, install, open the page) and say what it waits on.
fn start_sign_in_notice(
    store: &Entity<crate::features::cloud::agent_compute::PersonalAgentStore>,
    project_id: &str,
    cli: crate::workspace::cloud::agent_compute_api::CliAgentId,
    cx: &mut App,
) -> String {
    store.update(cx, |s, cx| s.request_sign_in(project_id, cli, cx));
    let computer = crate::features::cloud::agent_compute::cloud_computer_name(project_id, cx);
    store.read(cx).readiness_notice(project_id, cli, &computer)
}

/// Captures live Cloud credentials & Personal VM running state on the GPUI
/// foreground thread for [`CloudByoSessionPort`].
pub(super) fn capture_byo_exec_context(project_id: &str, cx: &App) -> ByoExecContext {
    let vm_known_running = crate::features::cloud::agent_compute::try_is_vm_running(cx, project_id);
    ByoExecContext {
        broker_and_binding: account::broker_and_binding(cx),
        client: personal_agent_client(cx),
        vm_known_running,
    }
}

/// Wires Cloud's custom Hosted + Personal BYO picker and pre-submit upgrade
/// hook onto `conv` (whether initially backed by `CloudHostedSessionPort` or a
/// restored/pinned `CloudByoSessionPort`).
pub(super) fn attach_cloud_picker(
    conv: &mut UnifiedChatConversation,
    hub: Arc<Hub>,
    initial_byo: Option<Arc<CloudByoSessionPort>>,
    window: &mut Window,
    cx: &mut Context<UnifiedChatConversation>,
) {
    let project_id = hub.project().to_owned();
    let byo_slot: Arc<Mutex<Option<Arc<CloudByoSessionPort>>>> = Arc::new(Mutex::new(initial_byo));
    let picker_open = Rc::new(Cell::new(false));
    let byo_query = cx.new(|cx| {
        let mut input = TextInput::new(t("puppytwo.picker.searchModels"), false, 120, window, cx);
        input.appearance = false;
        input
    });
    cx.observe(&byo_query, |_, _, cx| cx.notify()).detach();

    let personal_store = global_personal_agent(cx);
    cx.observe_in(&personal_store, window, |s, _, window, cx| {
        s.refresh_view(window, cx);
    })
    .detach();

    // 1. Draft runtime preview for unstarted Hosted drafts when user picks a BYO CLI.
    {
        let pid = project_id.clone();
        let slot = byo_slot.clone();
        conv.set_draft_runtime_override(Some(Rc::new(move |snap, cx| {
            if slot.lock().unwrap().is_some()
                || snap.session_id.is_some()
                || !snap.is_empty_conversation()
            {
                return None;
            }
            let cli = try_selected_agent(cx, &pid)?;
            Some((
                cli_label(cli).to_owned(),
                cli_icon_key(cli).to_owned(),
                true, // suppress Hosted compute pre-warm while typing for BYO
            ))
        })));
    }

    // 2. Pre-submit hook: refreshes BYO credentials or switches an unstarted
    //    Hosted draft cleanly to `CloudByoSessionPort` before first send.
    {
        let pid = project_id.clone();
        let hub_for_submit = hub.clone();
        let slot = byo_slot.clone();
        let open_flag = picker_open.clone();
        conv.set_before_submit_hook(Some(Rc::new(move |snap, _window, cx| {
            let store = global_personal_agent(cx);
            if let Some(byo_port) = slot.lock().unwrap().clone() {
                let cli = byo_port.cli();
                let explicitly_logged_out = store
                    .read(cx)
                    .project(&pid)
                    .is_some_and(|p| p.discovered && !p.is_cli_logged_in(cli));
                if explicitly_logged_out {
                    return BeforeSubmitOutcome::Block(Some(start_sign_in_notice(
                        &store, &pid, cli, cx,
                    )));
                }
                byo_port.update_exec_context(capture_byo_exec_context(&pid, cx));
                return BeforeSubmitOutcome::Proceed;
            }
            // Only unstarted Hosted drafts can switch into Personal BYO.
            if snap.session_id.is_some() || !snap.is_empty_conversation() {
                return BeforeSubmitOutcome::Proceed;
            }
            let Some(selection) = store.read(cx).active_selection(&pid) else {
                return BeforeSubmitOutcome::Proceed;
            };
            if !store.read(cx).is_cli_logged_in(&pid, selection.agent_id) {
                let notice = start_sign_in_notice(&store, &pid, selection.agent_id, cx);
                return BeforeSubmitOutcome::Block(Some(notice));
            }
            let exec_ctx = capture_byo_exec_context(&pid, cx);
            match CloudByoSessionPort::new_fresh(
                hub_for_submit.clone(),
                selection.agent_id,
                selection.model,
                selection.reasoning_effort,
                exec_ctx,
            ) {
                Ok(port) => {
                    let port = Arc::new(port);
                    *slot.lock().unwrap() = Some(port.clone());
                    open_flag.set(false);
                    BeforeSubmitOutcome::SwitchPort(port)
                }
                Err(err) => BeforeSubmitOutcome::Block(Some(err)),
            }
        })));
    }

    // 3. Custom composer picker popover (Hosted + Personal BYO switcher / pinned BYO controls).
    let conv_weak = cx.weak_entity();
    let ctrl: UnifiedSessionController = conv.controller().clone();
    let store_for_picker = personal_store;
    let query_for_picker = byo_query;
    conv.set_custom_picker(
        Some(Rc::new(move |_window, cx| {
            let snap = ctrl.snapshot();
            let byo_port = byo_slot.lock().unwrap().clone();
            let open = picker_open.get();
            let disabled = snap.is_teammate_readonly() || snap.running() || snap.submitting;
            let hosted_started = byo_port.is_none() && snap.session_id.is_some();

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

            let pinned = byo_port.as_ref().map(|p| p.selection());
            let (icon_key, label, effort) =
                if let Some((cli, ref saved_model, saved_effort)) = pinned {
                    cloud_pinned_byo_trigger_summary(
                        store_for_picker.read(cx),
                        &project_id,
                        cli,
                        saved_model.as_deref(),
                        saved_effort,
                    )
                } else {
                    cloud_trigger_summary(store_for_picker.read(cx), &project_id)
                };
            let selector = SharedString::from(format!("cloud-chat-agent-picker:{label}"));
            let trigger = session_trigger(
                "cloud-chat-agent-picker-trigger",
                selector,
                icon_key,
                (label, effort),
                open,
                disabled,
                cx,
            );

            let open_toggle = picker_open.clone();
            let query_toggle = query_for_picker.clone();
            let conv_toggle = conv_weak.clone();
            let store_toggle = store_for_picker.clone();
            let pid_toggle = project_id.clone();

            let store_menu = store_for_picker.clone();
            let pid_menu = project_id.clone();
            let query_menu = query_for_picker.clone();
            let ctrl_menu = ctrl.clone();

            PopoverMenu::new("cloud-chat-agent-popover-menu")
                .anchor(Anchor::BottomRight)
                .open(open)
                .on_open_change(move |opened, _, cx| {
                    if *opened {
                        store_toggle.update(cx, |s, cx| s.probe_status(&pid_toggle, cx));
                    }
                    open_toggle.set(*opened);
                    if !*opened {
                        query_toggle.update(cx, |q, cx| q.clear(cx));
                    }
                    let _ = conv_toggle.update(cx, |_, cx| cx.notify());
                })
                .trigger(trigger)
                .content(move |dismiss, _, cx| {
                    let menu = Menu::new("cloud-chat-agent-menu")
                        .on_dismiss(move |window, cx| dismiss(window, cx));
                    let spec = if let Some((cli, saved_model, saved_effort)) = pinned.clone() {
                        let ctrl_cb = ctrl_menu.clone();
                        cloud_pinned_byo_session_menu(
                            "cloud-chat",
                            pid_menu.clone(),
                            cli,
                            saved_model,
                            saved_effort,
                            store_menu.clone(),
                            Some(query_menu.clone()),
                            disabled,
                            Rc::new(move |id, value, _window, _cx| match id {
                                AgentSessionControlId::Model => {
                                    ctrl_cb.set_controls(Some(value), None, None)
                                }
                                AgentSessionControlId::Effort => {
                                    let _ = reasoning_effort_from_str(&value);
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
                            Some(query_menu.clone()),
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
