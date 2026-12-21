//! Only the selected monitor may borrow the window's existing connection.
//! Re-entering Home validates each bookmark independently; no transport or
//! permission is stored in a bookmark.
use super::*;
use crate::{
    cloud::auth::Cancellation,
    features::{
        cloud::{CloudScreen, account},
        flags,
        settings::PreferencesStore,
    },
    workspace::cloud::{Target, opening, sandbox::SandboxTarget},
};

pub(super) struct Lookup {
    cancel: Cancellation,
    _task: Task<()>,
}

impl Drop for Lookup {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl AgentCore {
    pub(in crate::app) fn restore_home_selection(&mut self, window: &mut Window, cx: &mut App) {
        let available = |machine: &Machine| self.sidebar.read(cx).overview_available(machine, cx);
        if self
            .overview
            .focused_machine()
            .is_some_and(|m| !available(m))
        {
            self.overview.back_to_grid();
        }
        let Some((machine, id)) = self.overview.chat().cloned() else {
            return;
        };
        let sessions = self.sessions.read(cx);
        let listed = sessions
            .library()
            .card(&id)
            .is_some_and(|card| sessions.listed(card));
        let allowed = available(&machine)
            && (!listed
                || self
                    .sidebar
                    .read(cx)
                    .overview_cards(sessions, &machine, cx)
                    .iter()
                    .any(|card| card.id == id));
        let generation = sessions.context().generation();
        if !allowed
            || !self
                .sessions
                .update(cx, |s, cx| s.restore_card(&machine, &id, window, cx))
        {
            self.overview.set_chat(None);
        } else {
            let restored = self.sessions.read(cx).context().generation();
            self.overview.restoring_generation = (generation != restored).then_some(restored);
        }
    }
}

impl Overview {
    pub(in crate::app) fn bind_monitor(
        &mut self,
        screen: &Entity<CloudScreen>,
        preferences: &Entity<PreferencesStore>,
        workspace: Option<SandboxTarget>,
        cx: &mut Context<Shell>,
    ) {
        let Some(machine) = self.focused_machine().cloned() else {
            return;
        };
        screen.update(cx, |s, cx| {
            s.release_control(cx);
            s.set_expanded(false, cx);
            s.set_pending_cloud_project(None, cx);
            s.set_local_workspace(None, cx);
        });
        match &machine {
            Machine::Local => screen.update(cx, |s, cx| s.close(cx)),
            Machine::Remote(device) => {
                screen.update(cx, |s, cx| {
                    s.bind_personal(Some(device.clone()), cx);
                    if s.bound_machine().as_ref() == Some(&machine) {
                        s.show(cx);
                    }
                });
            }
            Machine::Cloud(project) => {
                screen.update(cx, |s, cx| s.bind_personal(None, cx));
                if !flags::cloud_screen_enabled(preferences, cx) {
                    screen.update(cx, |s, cx| s.close(cx));
                } else if screen.read(cx).bound_machine().as_ref() == Some(&machine) {
                    screen.update(cx, |s, cx| s.show(cx));
                } else if let Some(target) = workspace.filter(|t| t.project_id() == project) {
                    screen.update(cx, |s, cx| {
                        s.set_target(Some(target), cx);
                        s.show(cx);
                    });
                } else {
                    screen.update(cx, |s, cx| {
                        s.close(cx);
                        s.set_target(None, cx);
                    });
                    self.lookup_screen(project.clone(), false, preferences, cx);
                }
            }
        }
    }

    /// Merely selecting a screen must never call `opening::prepare`.
    pub(in crate::app) fn lookup_screen(
        &mut self,
        project: String,
        wake: bool,
        preferences: &Entity<PreferencesStore>,
        cx: &mut Context<Shell>,
    ) {
        let machine = Machine::Cloud(project.clone());
        if self.focused_machine() != Some(&machine) || !flags::cloud_screen_enabled(preferences, cx)
        {
            return;
        }
        let Some((broker, binding)) = account::broker_and_binding(cx) else {
            return;
        };
        self.cancel_cloud_lookup();
        let cancel = Cancellation::default();
        let request = cancel.clone();
        let task = cx.spawn(async move |this, cx| {
            let expected = binding.clone();
            let worker = request.clone();
            let target = cx
                .background_spawn(async move {
                    if wake {
                        opening::prepare(
                            broker.clone(),
                            binding.clone(),
                            Target::ProjectRoot {
                                project_id: project.clone(),
                            },
                            &worker,
                            false,
                            |_| {},
                        )
                        .ok()?;
                    }
                    SandboxTarget::fetch(broker, binding, project, &worker).ok()
                })
                .await;
            let _ = this.update(cx, |shell, cx| {
                // A → B → A must not accept the first A, even for the same account.
                if request.check().is_err()
                    || shell.agent.overview.focused_machine() != Some(&machine)
                {
                    return;
                }
                shell.agent.overview.lookup = None;
                if !account::broker_and_binding(cx).is_some_and(|(_, b)| b == expected)
                    || !flags::cloud_screen_enabled(&shell.prefs.store, cx)
                    || !shell
                        .agent
                        .sidebar
                        .read(cx)
                        .overview_available(&machine, cx)
                {
                    cx.notify();
                    return;
                }
                if let Some(target) = target {
                    let screen = shell.cloud.read(cx).screen.clone();
                    screen.update(cx, |s, cx| {
                        s.set_target(Some(target), cx);
                        s.show(cx);
                    });
                } else {
                    shell.agent.overview.lookup_failed = true;
                }
                cx.notify();
            });
        });
        self.lookup = Some(Lookup {
            cancel,
            _task: task,
        });
        cx.notify();
    }
}
