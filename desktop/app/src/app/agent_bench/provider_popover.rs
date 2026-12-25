//! The hero composer's session menu: the launcher's Agents, the active
//! Agent's models, reasoning effort and mode, fed into the shared
//! [`session_menu`] so the launcher and an open conversation offer the same
//! menu. Opening the Agent in a terminal is the first screen's own switch.
//!
//! Agents one install away (their app is on this computer, their CLI is not)
//! sit greyed at the foot of the rail; choosing one shows its install in the
//! models' place, and the Agent in use stays (`local-agent-picker/v1.2.html`).
//! Whatever an Agent needs first (an install, a sign-in, a look at why its
//! models can't be read) is said there in one centred block.
use super::*;
use crate::features::chat_session::session_menu::{
    self, AgentChoice, SessionMenu, SessionMenuNotice, SessionMenuSetup, SetupLink, SetupStep,
};
use crate::features::cloud::{cloud_session_menu, cloud_trigger_summary, global_computer_agents};
use crate::features::local_agents::{Offer, recheck_install, start_install, stop_install};
use crate::localization::{Arg, t as tr, tf};
use crate::platform::local_agent_setup::{
    self as setup,
    activation::{Status, StepState},
};
use std::rc::Rc;

impl AgentBenchLauncher {
    /// The trigger's words: the chosen model, else the Agent's name, and the
    /// reasoning effort.
    pub(super) fn trigger_summary(
        &self,
        active: Option<&Installation>,
        cloud_project: Option<&str>,
        controls: &[AgentSessionControl],
        cx: &mut App,
    ) -> (String, Option<String>) {
        if let Some(project_id) = cloud_project {
            let store = global_computer_agents(cx);
            let (_, label, effort) = cloud_trigger_summary(store.read(cx), project_id);
            return (label, effort);
        }
        let fallback = active
            .map(|i| i.label.clone())
            .unwrap_or_else(|| tr("terminal.launcher.title").to_owned());
        session_menu::trigger_summary(controls, &fallback)
    }

    /// Whether `runtime_id` wears the "!": it needs a sign-in, or its models
    /// could not be read last time.
    pub(super) fn needs_attention(&self, runtime_id: &str, cx: &App) -> bool {
        matches!(
            self.book.read(cx).access(runtime_id),
            Some(AgentAccess::NeedsSignIn | AgentAccess::Unavailable)
        )
    }

    fn is_unavailable(&self, runtime_id: &str, cx: &App) -> bool {
        self.book.read(cx).access(runtime_id) == Some(AgentAccess::Unavailable)
    }

    /// The Agents one install away on this computer (none on a cloud one).
    fn offers(&mut self, cx: &mut Context<Self>) -> Vec<Offer> {
        if self.is_cloud_target() {
            return Vec::new();
        }
        self.setup
            .clone()
            .map(|section| section.update(cx, |s, cx| s.offers(cx)))
            .unwrap_or_default()
    }

    /// What `slot`'s session menu shows; its choices update the launcher.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn session_menu(
        &mut self,
        slot: LauncherSlot,
        group: Id,
        tab: Option<Id>,
        active: Option<&Installation>,
        visible: &[Installation],
        chats: bool,
        terminals: bool,
        cloud_project: Option<&str>,
        cx: &mut Context<Self>,
    ) -> SessionMenu {
        if let Some(draft) = self.remote_draft(slot) {
            return self.remote_session_menu(slot, draft, chats, cx);
        }
        if let Some(project_id) = cloud_project {
            let store = global_computer_agents(cx);
            let focus_handles: std::collections::HashMap<&'static str, FocusHandle> = visible
                .iter()
                .map(|inst| (inst.id, self.row_focus(slot, inst.id, cx)))
                .collect();
            return cloud_session_menu(
                "launcher",
                project_id.to_owned(),
                store,
                !chats,
                |id, _| focus_handles.get(id).cloned(),
                cx,
            );
        }
        // Detected Agents first, then the bundled ones.
        let agents = visible
            .iter()
            .filter(|i| !i.bundled())
            .chain(visible.iter().filter(|i| i.bundled()))
            .map(|inst| {
                let runtime_id = agent_chat_runtime_id(inst);
                AgentChoice {
                    id: inst.id.to_owned(),
                    label: inst.label.clone().into(),
                    icon_key: inst.runtime.icon_key().to_owned(),
                    available: if inst.chat { chats } else { terminals },
                    focus: Some(self.row_focus(slot, inst.id, cx)),
                    attention: self.needs_attention(&runtime_id, cx),
                    note: self
                        .is_unavailable(&runtime_id, cx)
                        .then(|| tr("puppytwo.picker.cantReadModels").into()),
                }
            })
            .collect::<Vec<_>>();
        let offers = self.offers(cx);
        let installable = offers
            .iter()
            .map(|offer| AgentChoice {
                id: offer.setup_id.to_owned(),
                label: offer.display_name.into(),
                icon_key: offer_icon_key(offer),
                available: true,
                focus: Some(self.row_focus(slot, offer.setup_id, cx)),
                attention: false,
                note: None,
            })
            .collect::<Vec<_>>();
        let preview = self
            .pages
            .get(&slot)
            .and_then(|p| p.install_preview)
            .and_then(|id| offers.iter().find(|o| o.setup_id == id));
        let notice = match (preview, active) {
            (Some(offer), _) => Some(self.install_notice(slot, offer, cx)),
            (None, Some(inst)) if self.needs_sign_in(&agent_chat_runtime_id(inst), cx) => {
                Some(self.sign_in_notice(group, tab, inst, cx))
            }
            (None, Some(inst)) if self.is_unavailable(&agent_chat_runtime_id(inst), cx) => {
                Some(self.unavailable_notice(group, tab, inst, terminals, cx))
            }
            _ => None,
        };
        let controls = if preview.is_some() {
            Vec::new()
        } else {
            self.active_controls(cx)
        };
        let footnote = active.filter(|_| only_default(&controls)).map(|inst| {
            tf(
                "puppytwo.picker.onlyDefault",
                &[("agent", Arg::Text(inst.label.clone()))],
            )
            .into()
        });
        let host = cx.weak_entity();
        let on_agent: session_menu::ChooseAgent = Rc::new(move |id, _, cx| {
            let _ = host.update(cx, |s, cx| s.choose_in_rail(slot, id, cx));
        });
        let host = cx.weak_entity();
        SessionMenu {
            prefix: "launcher",
            agents,
            installable,
            current_agent: preview
                .map(|offer| offer.setup_id.to_owned())
                .or_else(|| active.map(|i| i.id.to_owned())),
            on_agent: Some(on_agent),
            controls,
            loading: preview.is_none()
                && (self.is_checking_active(cx) || self.discovery_label().is_some()),
            on_control: Rc::new(move |id, value, _, cx| {
                let _ = host.update(cx, |s, cx| s.select_control(slot, id, value, cx));
            }),
            disabled: !chats,
            notice,
            footnote,
        }
    }

    /// A mark of the rail was chosen: an Agent one install away shows its
    /// install in the models' place; any other becomes the Agent in use.
    fn choose_in_rail(&mut self, slot: LauncherSlot, id: String, cx: &mut Context<Self>) {
        if let Some(offer) = self.offers(cx).into_iter().find(|o| o.setup_id == id) {
            self.page_mut(slot, cx).install_preview = Some(offer.setup_id);
            cx.notify();
            return;
        }
        self.page_mut(slot, cx).install_preview = None;
        // The person chose another Agent: a finished install no longer
        // takes this page over.
        if self.install_follow.is_some_and(|(s, _)| s == slot) {
            self.install_follow = None;
        }
        self.select_agent_live(slot, id, cx);
    }

    /// Dev captures: the setup ids the rail offers.
    #[cfg(feature = "dev-capture")]
    pub(super) fn offers_for_capture(&mut self, cx: &mut Context<Self>) -> Vec<&'static str> {
        self.offers(cx).into_iter().map(|o| o.setup_id).collect()
    }

    /// Dev captures: the rail's `setup_id` chosen, and its Install pressed
    /// with `install`.
    #[cfg(feature = "dev-capture")]
    pub(super) fn choose_in_rail_for_capture(
        &mut self,
        slot: LauncherSlot,
        setup_id: &str,
        install: bool,
        cx: &mut Context<Self>,
    ) {
        self.choose_in_rail(slot, setup_id.to_owned(), cx);
        if let Some(id) = self.pages.get(&slot).and_then(|p| p.install_preview)
            && install
        {
            self.install_offer(slot, id, cx);
        }
    }

    /// Installs `setup_id` from `slot`'s session menu; once discovery finds
    /// it, it becomes that page's Agent ([`Self::follow_install`]).
    fn install_offer(
        &mut self,
        slot: LauncherSlot,
        setup_id: &'static str,
        cx: &mut Context<Self>,
    ) {
        let surface = if self.chat_mode {
            setup::Surface::Chat
        } else {
            setup::Surface::Terminal
        };
        self.install_follow = Some((slot, setup_id));
        self.install_refused = None;
        let task = start_install(self.owner.clone(), setup_id.to_owned(), surface, cx);
        cx.spawn(async move |this, cx| {
            if let Err(code) = task.await {
                let _ = this.update(cx, |s, cx| {
                    s.install_refused = Some((setup_id, code));
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// Discovery found the Agent this launcher installed: it becomes the
    /// Agent of the page that asked for it, and its models are read.
    pub(super) fn follow_install(&mut self, cx: &mut Context<Self>) {
        let Some((slot, id)) = self.install_follow else {
            return;
        };
        if self.scanning || !self.visible_installations().iter().any(|i| i.id == id) {
            return;
        }
        self.install_follow = None;
        if let Some(page) = self.pages.get_mut(&slot)
            && page.install_preview == Some(id)
        {
            page.install_preview = None;
        }
        self.select_agent_live(slot, id.to_owned(), cx);
    }

    /// Opens the active Agent itself in a new terminal tab of `group`, where
    /// it says in its own words what keeps its models from being read.
    fn open_agent_terminal(
        &mut self,
        group: Id,
        tab: Option<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(installation) = self
            .active_installation()
            .filter(|_| !self.is_cloud_target())
        else {
            return;
        };
        let Some(workbench) = self.workbench.upgrade() else {
            return;
        };
        let root = {
            let w = workbench.read(cx);
            tab.and_then(|t| w.tab_root(t).cloned())
                .or_else(|| w.root().cloned())
                .filter(|root| w.can_create_for(root, ItemKind::Terminal))
        };
        let Some(root) = root.filter(|r| r.is_dir()) else {
            return;
        };
        let item: Rc<dyn AgentBenchItem> =
            Rc::new(TerminalItem::launch(root, Some(installation), window, cx));
        workbench.update(cx, |w, cx| w.place(group, None, item, cx));
        cx.notify();
    }

    /// The install of an Agent one install away: what to do, or how far its
    /// install got, or why it stopped.
    fn install_notice(
        &self,
        slot: LauncherSlot,
        offer: &Offer,
        cx: &Context<Self>,
    ) -> SessionMenuNotice {
        let id = offer.setup_id;
        let args = [("agent", Arg::Text(offer.display_name.to_owned()))];
        let route = setup::route(id);
        let guide_url = route.map_or("", |r| r.guide_url);
        let automatic = route.is_some_and(|r| r.recipe(setup::platform(), setup::arch()).is_some());
        let following = self.install_follow.is_some_and(|(_, f)| f == id);
        let host = cx.weak_entity();
        let install: session_menu::MenuAction = Rc::new(move |_, cx| {
            let _ = host.update(cx, |s, cx| s.install_offer(slot, id, cx));
        });
        let open_guide: session_menu::MenuAction = Rc::new(move |_, cx| cx.open_url(guide_url));
        let guide = || SetupLink {
            label: tr("puppytwo.picker.installYourself").into(),
            external: true,
            on_action: open_guide.clone(),
            dismiss: true,
            disabled: guide_url.is_empty(),
        };
        let title = || tf("puppytwo.picker.installTitle", &args);
        // A stopped install, or a finished one this window did not start
        // (its CLI has gone since), offers the install again.
        let operation = offer.operation.as_ref().filter(|o| match o.status {
            Status::Cancelled => false,
            Status::Ready => following,
            _ => true,
        });
        let refused = self
            .install_refused
            .filter(|(refused, _)| *refused == id)
            .map(|(_, code)| code);
        let failed = |error: Option<setup::activation::ErrorCode>| {
            let reason = error.map_or_else(
                || tr("settings.activation.error.installation").to_owned(),
                |code| tr(&format!("settings.activation.error.{}", code.key())).to_owned(),
            );
            (
                "launcher-install-failed",
                SessionMenuSetup::new(
                    tf("puppytwo.picker.installFailedTitle", &args),
                    reason,
                    tr("puppytwo.picker.tryAgain"),
                    install.clone(),
                )
                .keep_open()
                .link(guide()),
            )
        };
        let (selector, setup) = match operation {
            Some(op) if op.status == Status::SetupRequired => {
                let op_id = op.operation_id.clone();
                (
                    "launcher-install",
                    SessionMenuSetup::new(
                        title(),
                        tr("puppytwo.picker.installBody"),
                        tr("puppytwo.picker.checkAgain"),
                        Rc::new(move |_, cx| recheck_install(op_id.clone(), cx)),
                    )
                    .keep_open()
                    .link(guide()),
                )
            }
            Some(op) if op.status.active() || op.status == Status::Ready => {
                let op_id = op.operation_id.clone();
                let steps = if op.status == Status::Ready {
                    [SetupStep::Done; 3]
                } else {
                    op.steps.map(|step| match step {
                        StepState::Complete | StepState::Skipped => SetupStep::Done,
                        StepState::Running => SetupStep::Running,
                        StepState::Pending | StepState::Failed => SetupStep::Pending,
                    })
                };
                (
                    "launcher-installing",
                    SessionMenuSetup::new(
                        tf("puppytwo.picker.installingTitle", &args),
                        "",
                        "",
                        Rc::new(|_, _| {}),
                    )
                    .steps(steps)
                    .link(SetupLink {
                        label: tr("puppytwo.picker.stopInstall").into(),
                        external: false,
                        on_action: Rc::new(move |_, cx| stop_install(op_id.clone(), cx)),
                        dismiss: false,
                        disabled: matches!(op.status, Status::Cancelling | Status::Ready),
                    }),
                )
            }
            Some(op) => failed(op.error),
            None if refused.is_some() => failed(refused),
            None if !automatic => (
                "launcher-install",
                SessionMenuSetup::new(
                    title(),
                    tr("puppytwo.picker.installBody"),
                    tr("puppytwo.picker.installYourself"),
                    open_guide.clone(),
                ),
            ),
            None => (
                "launcher-install",
                SessionMenuSetup::new(
                    title(),
                    tr("puppytwo.picker.installBody"),
                    tr("puppytwo.picker.install"),
                    install.clone(),
                )
                .keep_open()
                .link(guide()),
            ),
        };
        SessionMenuNotice {
            setup: Some(setup.mark(offer_icon_key(offer), false)),
            selector,
            ..Default::default()
        }
    }

    /// The block shown instead of the models of an Agent that needs the person
    /// to sign in: one button that opens the Agent's own sign-in in a terminal
    /// beside this tab (`cursor-agent login`), or, for an Agent without one we
    /// can run, that checks again once the person signed in there.
    fn sign_in_notice(
        &self,
        group: Id,
        tab: Option<Id>,
        installation: &Installation,
        cx: &Context<Self>,
    ) -> SessionMenuNotice {
        let agent = installation.label.clone();
        let args = || [("agent", Arg::Text(agent.clone()))];
        let opened = self.sign_in_opened();
        let checking = self.is_checking_active(cx);
        let runnable =
            crate::features::local_agents::sign_in_args(installation.id).is_some() && !opened;
        let body: SharedString = if checking {
            tr("puppytwo.picker.signInChecking").into()
        } else if opened {
            tr("puppytwo.picker.signInFinish").into()
        } else if runnable {
            tf("puppytwo.picker.signInBody", &args()).into()
        } else {
            tf("puppytwo.picker.signInElsewhere", &args()).into()
        };
        let action_label: SharedString = if runnable {
            tr("puppytwo.picker.signInAction").into()
        } else {
            tr("puppytwo.picker.checkAgain").into()
        };
        let host = cx.weak_entity();
        let setup = SessionMenuSetup::new(
            tf("puppytwo.picker.signInTitle", &args()),
            body,
            action_label,
            Rc::new(move |window, cx| {
                let _ = host.update(cx, |s, cx| s.sign_in_active(group, tab, window, cx));
            }),
        )
        .mark(installation.runtime.icon_key(), true)
        .busy(checking);
        SessionMenuNotice {
            // Checking again stays to show what the check finds.
            setup: Some(if runnable { setup } else { setup.keep_open() }),
            selector: "launcher-sign-in",
            ..Default::default()
        }
    }

    /// The block shown instead of the models of an Agent whose models could
    /// not be read: why, in its own words, a check again, and the Agent
    /// itself in a terminal (a bundled Agent has no command line to open).
    fn unavailable_notice(
        &self,
        group: Id,
        tab: Option<Id>,
        installation: &Installation,
        terminals: bool,
        cx: &Context<Self>,
    ) -> SessionMenuNotice {
        let runtime_id = agent_chat_runtime_id(installation);
        let checking = self.is_checking_active(cx);
        let reason = self
            .book
            .read(cx)
            .message(&runtime_id)
            .and_then(|m| m.lines().map(str::trim).find(|l| !l.is_empty()))
            .map(str::to_owned);
        let body: SharedString = if checking {
            tr("puppytwo.picker.loadingModels").into()
        } else {
            reason
                .unwrap_or_else(|| tr("puppytwo.picker.unavailableBody").to_owned())
                .into()
        };
        let check = cx.weak_entity();
        let open = cx.weak_entity();
        let setup = SessionMenuSetup::new(
            tf(
                "puppytwo.picker.unavailableTitle",
                &[("agent", Arg::Text(installation.label.clone()))],
            ),
            body,
            tr("puppytwo.picker.checkAgain"),
            Rc::new(move |_, cx| {
                let _ = check.update(cx, |s, cx| {
                    s.check_active_models(ModelCheck::Refresh, cx);
                    cx.notify();
                });
            }),
        )
        .mark(installation.runtime.icon_key(), true)
        .keep_open()
        .busy(checking);
        let setup = if installation.bundled() {
            setup
        } else {
            setup.link(SetupLink {
                label: tr("puppytwo.picker.openInTerminal").into(),
                external: false,
                on_action: Rc::new(move |window, cx| {
                    let _ = open.update(cx, |s, cx| s.open_agent_terminal(group, tab, window, cx));
                }),
                dismiss: true,
                disabled: !terminals,
            })
        };
        SessionMenuNotice {
            setup: Some(setup),
            selector: "launcher-unavailable",
            ..Default::default()
        }
    }
}

/// The brand mark of an Agent one install away.
fn offer_icon_key(offer: &Offer) -> String {
    agents::runtime_for(offer.setup_id)
        .map(|runtime| runtime.icon_key().to_string())
        .unwrap_or_default()
}

/// The Agent offers its default model only (Claude Code with an
/// `availableModels` setting that names none of its own).
fn only_default(controls: &[AgentSessionControl]) -> bool {
    controls
        .iter()
        .find(|c| c.id == AgentSessionControlId::Model)
        .is_some_and(|c| c.options.len() == 1 && c.options[0].value.eq_ignore_ascii_case("default"))
}
