//! The window's commands: what each [`Command`] does to the window and
//! the owners it routes to.
use super::super::*;
use crate::{features::settings::ComputersPanel, platform::tray::DeviceAction};
use agent_sidebar::{AgentSidebarEvent, InspectComputerSurface};
use background::{overview::Thread, visit::Target};
use right_sidebar::Look;
use sessions::Machine;

impl Shell {
    pub(in crate::app) fn sidebar_computers(&self, cx: &App) -> bool {
        self.prefs
            .store
            .read(cx)
            .state
            .experimental
            .sidebar_computers
    }

    pub(in crate::app) fn preview_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.intro.play(true, window, cx);
        self.frame.focus.focus(window, cx);
    }

    pub(in crate::app) fn intro_message(
        &mut self,
        id: EntityId,
        body: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        ade_intro::handle_message(self, id, body, w, cx);
    }

    pub(in crate::app) fn close_intro_login(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let ade_intro::Intro::Playing { login, .. } = &mut self.intro
            && let Some((runtime, _)) = login.take()
        {
            self.frame.focus.focus(w, cx);
            self.agent
                .launcher
                .update(cx, |l, cx| l.check_intro_runtime(runtime, cx));
            cx.notify();
        }
    }

    pub(in crate::app) fn finish_intro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let preview = match self.intro {
            ade_intro::Intro::Playing { preview, .. } | ade_intro::Intro::Native { preview, .. } => {
                preview
            }
            _ => return,
        };
        self.intro = ade_intro::Intro::Done;
        if !preview {
            self.prefs.store.update(cx, |s, cx| {
                s.change(|p| p.ade_onboarding_completed = true, cx)
            });
        }
        cx.notify();
        cx.defer_in(window, move |s, w, cx| {
            if s.modal(cx) {
                s.focus_dialogs(w, cx);
            } else if s.is_agent_view(cx) && !s.intro.active() {
                s.agent
                    .bench
                    .update(cx, |bench, cx| bench.focus_active(w, cx));
            }
        });
    }

    pub(in crate::app) fn navigate_intro(
        &mut self,
        back: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &mut self.intro {
            ade_intro::Intro::Playing { board, .. } => {
                board.read(cx).evaluate(if back {
                    "window.navigateIntro?.(true)"
                } else {
                    "window.navigateIntro?.(false)"
                });
            }
            ade_intro::Intro::Native { step, .. } => {
                if back {
                    *step = step.saturating_sub(1);
                } else if *step + 1 < window_cloud::sign_in::MOMENTS.len() {
                    *step += 1;
                } else {
                    return self.finish_intro(w, cx);
                }
                // The button that initiated this turn may disappear on the next page.
                self.frame.focus.focus(w, cx);
                cx.notify();
            }
            _ => {}
        }
    }

    pub(in crate::app) fn intro_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if cfg!(debug_assertions) && ade_intro::replay_key(key) {
            self.intro.play(self.intro.previewing(), window, cx);
        } else if key.modifiers == Modifiers::none() {
            match key.key.as_str() {
                "escape" if self.intro.previewing() => self.finish_intro(window, cx),
                "enter" | "space"
                    if matches!(self.intro, ade_intro::Intro::Native { .. })
                        && !self.frame.focus.is_focused(window) => return,
                "enter" | "space" | "right" | "left" => {
                    self.navigate_intro(key.key == "left", window, cx);
                }
                _ => return,
            }
        } else {
            return;
        }
        cx.stop_propagation();
    }

    /// Escape on the topmost dialog, each with its own cancel: the Documents
    /// error, then the top of the dialog layer.
    pub(in crate::app) fn dismiss_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.files(cx).cloud_conflict()
            && self
                .session
                .docs
                .update(cx, |d, _| d.error.take())
                .is_some()
        {
            return;
        }
        self.dialogs.update(cx, |d, cx| d.dismiss_top(window, cx));
    }
    pub(in crate::app) fn pick_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.project.update(cx, |p, cx| p.pick(window, cx)) {
            self.push_explorer_host(window, cx);
        }
    }
    pub(in crate::app) fn dismiss_overview(&mut self, cx: &mut Context<Self>) {
        if !self.agent.overview.open() {
            return;
        }
        self.agent.overview.leave();
        self.sync_home_visibility(cx);
        self.sync_session_view(cx);
        cx.notify();
    }

    /// Project one presentation into the borrowed views, never the other way around.
    pub(in crate::app) fn sync_home_visibility(&mut self, cx: &mut Context<Self>) {
        let home = self.agent.overview.open();
        let chat = self.agent.overview.showing_chat();
        self.agent
            .sidebar
            .update(cx, |s, cx| s.set_overview(home, chat, cx));
        self.sidebar
            .update(cx, |s, cx| s.set_overview(home, chat, cx));
        self.agent
            .sessions
            .update(cx, |s, cx| s.set_chat_hidden(home && !chat, cx));
        self.sync_computers(cx);
    }

    /// Chats and computers live in the Agent view, and a screen that fills the
    /// window would hide them.
    pub(in crate::app) fn show_agent_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_agent_view(cx) {
            let next = crate::features::settings::WorkspaceView::Agent;
            self.prefs.store.update(cx, |store, cx| {
                store.change(|p| p.workspace_view = next, cx)
            });
            self.apply_workspace_view(next, window, cx);
        }
        if !self.agent.overview.open() {
            self.cloud.update(cx, |c, cx| c.close_screen(cx));
        }
    }

    pub(in crate::app) fn open_overview_chat(&mut self, cx: &mut Context<Self>) {
        // Session restoration may finish behind the device home. Only an
        // explicit navigation should take the user into a conversation.
        if self.sidebar_computers(cx) {
            return;
        }
        let sessions = self.agent.sessions.read(cx);
        let Some(id) = sessions.shown() else { return };
        self.agent
            .overview
            .set_chat(Some((sessions.active_machine(), id.to_owned())));
        self.sync_home_visibility(cx);
        cx.notify();
    }

    pub(in crate::app) fn close_overview_chat(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.agent.overview.showing_chat() {
            return;
        }
        self.agent.overview.set_chat(None);
        self.sync_home_visibility(cx);
        self.frame.focus.focus(window, cx);
        cx.notify();
    }

    pub(in crate::app) fn new_device_chat(
        &mut self,
        machine: &sessions::Machine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app::sessions::Machine;
        if !self.agent.overview.open()
            || self.modal(cx)
            || !self.agent.sidebar.read(cx).overview_available(machine, cx)
        {
            return;
        }
        // A remote chat requires a shared Agent folder. Let the regular
        // project chooser resolve ambiguous or read-only shares.
        if let Machine::Remote(id) = machine
            && self
                .agent
                .sessions
                .read(cx)
                .remote_chat_folder(id, cx)
                .is_none()
        {
            self.enter_computer(machine, window, cx);
            return;
        }
        self.dismiss_overview(cx);
        self.agent.sidebar.update(cx, |side, cx| {
            side.new_chat_on_machine(machine.clone(), window, cx)
        });
    }

    /// Device home opens a workspace. The split overview fixture keeps the
    /// selected chat next to the computer grid.
    pub(in crate::app) fn open_overview_card(
        &mut self,
        machine: &sessions::Machine,
        card: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.agent.overview.open() || self.modal(cx) {
            return;
        }
        if !self
            .agent
            .sidebar
            .read(cx)
            .overview_cards(self.agent.sessions.read(cx), machine, cx)
            .iter()
            .any(|c| c.id == card)
        {
            return;
        }
        if self.sidebar_computers(cx) {
            if !self.agent.sidebar.read(cx).overview_available(machine, cx) {
                return;
            }
            self.dismiss_overview(cx);
        }
        self.agent
            .sidebar
            .update(cx, |side, cx| side.show_card(card, None, window, cx));
        // Only a successful Sessions activation may expose the selected chat.
    }

    /// Zooms only Home's computers surface into `machine` without changing
    /// `ActiveContext`, touching the active Chat, or leaving Home.
    pub(in crate::app) fn focus_overview_computer(
        &mut self,
        machine: &sessions::Machine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use agent_sidebar::AgentSidebarEvent;
        if !self.agent.overview.open() || self.modal(cx) {
            return;
        }
        if self.sidebar_computers(cx) {
            self.enter_computer(machine, window, cx);
            if !self.agent.overview.open()
                && self.agent.sessions.read(cx).active_machine() == *machine
            {
                self.sidebar
                    .update(cx, |drawer, cx| drawer.reveal_screen(cx));
            }
            return;
        }
        let Some(m) = self
            .agent
            .sidebar
            .read(cx)
            .computers(cx)
            .into_iter()
            .find(|m| &m.machine == machine)
        else {
            return;
        };
        if m.creating {
            self.agent_sidebar_event(&AgentSidebarEvent::ShowCreatingMachineStatus, window, cx);
            return;
        }
        if m.offline {
            return;
        }
        if self.agent.overview.focused_machine() == Some(machine) {
            return;
        }
        self.agent.overview.begin_reflow(machine, cx);
        self.agent.overview.focus_screen(machine.clone());
        self.bind_home_monitor(cx);
        self.frame.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn bind_home_monitor(&mut self, cx: &mut Context<Self>) {
        let workspace = self
            .files(cx)
            .workspace
            .as_ref()
            .and_then(|ws| ws.sandbox_target());
        let screen = self.cloud.read(cx).screen.clone();
        self.agent
            .overview
            .bind_monitor(&screen, &self.prefs.store, workspace, cx);
    }

    pub(in crate::app) fn clear_overview_focus(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(machine) = self.agent.overview.focused_machine().cloned() else {
            return;
        };
        self.agent.overview.begin_reflow(&machine, cx);
        self.agent.overview.back_to_grid();
        self.cloud.update(cx, |cloud, cx| {
            cloud.release_screen_control(cx);
            cloud.set_screen_expanded(false, cx);
        });
        self.frame.focus.focus(window, cx);
        cx.notify();
    }

    pub(in crate::app) fn step_overview_focus(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.agent.overview.focused_machine().cloned() else {
            return;
        };
        let computers: Vec<_> = self
            .agent
            .sidebar
            .read(cx)
            .computers(cx)
            .into_iter()
            .filter(|c| !c.offline && !c.creating)
            .collect();
        if computers.len() <= 1 {
            return;
        }
        let pos = computers
            .iter()
            .position(|c| c.machine == current)
            .unwrap_or(0);
        let len = computers.len() as isize;
        let next = ((pos as isize + delta).rem_euclid(len)) as usize;
        let machine = computers[next].machine.clone();
        self.focus_overview_computer(&machine, window, cx);
    }

    pub(in crate::app) fn focus_overview_active_computer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.agent.overview.open() {
            return;
        }
        self.sidebar.update(cx, |s, cx| s.close_home_detail(cx));
        let machine = self.agent.sessions.read(cx).active_machine();
        self.focus_overview_computer(&machine, window, cx);
    }

    /// Home mounts its own measured inline viewport. Only fullscreen is an overlay.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::app) fn active_screen_stage(
        &self,
        is_agent: bool,
        panes: &panes::PaneFrames,
        editor_body: Rect,
        headerless: bool,
        w: f32,
        h: f32,
        window: &Window,
        cx: &App,
    ) -> Option<Rect> {
        let screen_expanded = self.cloud.read(cx).screen_expanded(cx);
        if self.agent.overview.open() {
            let screen = self.cloud.read(cx).screen.read(cx);
            return (screen_expanded
                && self.agent.overview.owns_screen()
                && screen.bound_machine().as_ref() == self.agent.overview.focused_machine())
            .then(|| Rect::new(0., 0., w, h));
        }
        if screen_expanded {
            return Some(Rect::new(0., 0., w, h));
        }
        // The right side mounts the monitor of the computer it looks at.
        if self.computers_shown(cx) {
            return None;
        }
        chrome::seam::screen_stage(
            is_agent,
            panes.end.is_some() && self.right_shows(Surface::Screen, cx),
            editor_body,
            self.frame.layout.auxiliary,
            headerless,
            self.sidebar.read(cx).header_height(cx),
            window,
            cx,
        )
    }

    pub(in crate::app) fn unwind_overview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cloud.read(cx).screen_interactive(cx) {
            self.cloud.update(cx, |c, cx| c.release_screen_control(cx));
        } else if self.cloud.read(cx).screen_expanded(cx) {
            self.cloud
                .update(cx, |c, cx| c.set_screen_expanded(false, cx));
        } else if self.sidebar.read(cx).home_detail() {
            self.sidebar.update(cx, |s, cx| s.close_home_detail(cx));
            self.frame.focus.focus(window, cx);
            cx.notify();
        } else if self.agent.overview.focused_machine().is_some() {
            self.clear_overview_focus(window, cx);
        } else if self.agent.overview.showing_chat() {
            self.close_overview_chat(window, cx);
        } else if self.sidebar_computers(cx) {
            self.dismiss_overview(cx);
            self.agent
                .bench
                .update(cx, |b, cx| b.focus_active(window, cx));
        }
    }

    pub(in crate::app) fn show_overview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // With the computers in the left sidebar they are looked at on the
        // right. Nothing covers the window.
        if self.sidebar_computers(cx)
            || !crate::features::flags::ade_overview_enabled(&self.prefs.store, cx)
            || !self.is_agent_view(cx)
            || self.file_mode()
            || self.modal(cx)
            || self.agent.bench.read(cx).dialog_open()
        {
            return;
        }
        if self.agent.overview.open() {
            return;
        }
        let current = self.agent.sessions.read(cx).active_machine();
        self.agent
            .overview
            .sync_authority(cloud_authority::account_key(cx));
        self.set_popover(None, cx);
        let returning = (!self.sidebar_computers(cx)
            && !cx.reduce_motion() && self.right_shows(Surface::Screen, cx))
            .then(|| {
                self.agent
                    .sidebar
                    .read(cx)
                    .computers(cx)
                    .into_iter()
                    .find(|m| m.machine == current)
            })
            .flatten();
        self.agent.overview.show(current, returning);
        if !self.sidebar_computers(cx) {
            self.agent.restore_home_selection(window, cx);
        }
        self.sync_home_visibility(cx);
        if self.agent.overview.focused_machine().is_some() {
            self.bind_home_monitor(cx);
        }
        self.frame.focus.focus(window, cx);
        cx.notify();
    }

    pub(in crate::app) fn enter_computer(
        &mut self,
        machine: &sessions::Machine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use agent_sidebar::{AgentSidebarEvent, InspectComputerSurface};
        if !self.agent.overview.open() || self.modal(cx) {
            return;
        }
        // Re-resolve on activation: the catalog or the account may have
        // changed since the key press or before a pointer click arrived.
        let Some(m) = self
            .agent
            .sidebar
            .read(cx)
            .computers(cx)
            .into_iter()
            .find(|m| &m.machine == machine)
        else {
            return;
        };
        if m.creating {
            self.agent_sidebar_event(&AgentSidebarEvent::ShowCreatingMachineStatus, window, cx);
            return;
        }
        if m.offline {
            return;
        }
        let screen = self.cloud.read(cx).screen.read(cx);
        let handoff = self.sidebar.read(cx).will_show_screen(machine, cx)
            && screen.home_monitor_ready(cx)
            && screen.bound_machine().as_ref() == Some(machine);
        if handoff {
            // Do not bind the old chat's workspace between Home and the
            // destination drawer, even if Chat A was beside Screen B.
            self.agent.overview.leave();
            self.sync_home_visibility(cx);
        } else {
            self.dismiss_overview(cx);
        }
        if self.agent.sessions.read(cx).active_machine() != *machine {
            self.agent_sidebar_event(
                &AgentSidebarEvent::InspectComputer {
                    machine: machine.clone(),
                    surface: InspectComputerSurface::Switch,
                },
                window,
                cx,
            );
        } else {
            // Keep this exact draft, workspace and stream when returning.
            if self.agent.sessions.read(cx).shown().is_some() {
                self.agent
                    .bench
                    .update(cx, |b, cx| b.focus_active(window, cx));
            }
        }
        if handoff {
            self.sync_session_view(cx);
        }
        if !cx.reduce_motion()
            && !self.computers_shown(cx)
            && self.agent.sessions.read(cx).active_machine() == *machine
            && self.sidebar.read(cx).viewing_screen(cx)
        {
            self.agent.overview.fly_in(m);
        }
        cx.notify();
    }

    pub(in crate::app) fn overview_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = &e.keystroke;
        let mods = k.modifiers;
        if cfg!(debug_assertions)
            && ade_intro::replay_key(k)
            && self.is_agent_view(cx)
            && !self.modal(cx)
            && !self.agent.bench.read(cx).dialog_open()
            && !self.cloud.read(cx).screen_interactive(cx)
        {
            self.preview_onboarding(window, cx);
            cx.stop_propagation();
            return;
        }
        let cycle = mods.alt && k.key == "s";
        if (!cycle && !self.agent.overview.open())
            || mods.platform
            || mods.control
            || mods.shift
            || !self.is_agent_view(cx)
            || self.file_mode()
            || self.modal(cx)
            || self.cloud.read(cx).screen_interactive(cx)
            || self.agent.bench.read(cx).dialog_open()
        {
            return;
        }
        if cycle && !self.agent.overview.open() && self.computers_shown(cx) {
            self.next_computer(window, cx);
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if cycle {
            if crate::features::flags::ade_overview_enabled(&self.prefs.store, cx) {
                if !self.agent.overview.open() {
                    self.show_overview(window, cx);
                }
                self.sidebar.update(cx, |s, cx| s.close_home_detail(cx));
                self.clear_overview_focus(window, cx);
            } else if !self.agent.overview.cycling {
                // Option-S can still cycle machines without opening Home.
                self.agent.overview.selected = Some(self.agent.sessions.read(cx).active_machine());
            }
            self.agent.overview.cycling = true;
        } else if !self.frame.focus.is_focused(window) || mods.alt {
            return;
        }
        if !cycle && self.sidebar.read(cx).home_detail() && k.key != "escape" {
            return;
        }
        if !cycle && self.agent.overview.focused_machine().is_some() {
            match k.key.as_str() {
                "escape" => self.unwind_overview(window, cx),
                "left" => self.step_overview_focus(-1, window, cx),
                "right" => self.step_overview_focus(1, window, cx),
                _ => return,
            }
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        match if cycle { "cycle" } else { k.key.as_str() } {
            "escape" => self.unwind_overview(window, cx),
            key @ ("cycle" | "left" | "right" | "up" | "down") => {
                self.agent
                    .overview
                    .move_highlight(key, &self.agent.sidebar.read(cx).computers(cx));
                cx.notify();
            }
            "enter" => {
                if let Some(m) = self.agent.overview.selected.clone() {
                    self.focus_overview_computer(&m, window, cx);
                }
            }
            digit if matches!(digit.as_bytes(), [b'1'..=b'9']) => {
                let index = usize::from(k.key.as_bytes()[0] - b'1');
                if let Some(m) = self.agent.sidebar.read(cx).computers(cx).get(index) {
                    self.focus_overview_computer(&m.machine, window, cx);
                }
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(in crate::app) fn overview_modifiers(
        &mut self,
        e: &ModifiersChangedEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !e.modifiers.alt
            && std::mem::take(&mut self.agent.overview.cycling)
            && let Some(m) = self.agent.overview.selected.clone()
        {
            if self.agent.overview.open() {
                self.enter_computer(&m, window, cx);
            } else {
                self.agent.overview.selected = None;
                if !self.modal(cx)
                    && self.is_agent_view(cx)
                    && !self.file_mode()
                    && self.agent.sessions.read(cx).active_machine() != m
                    && self.agent.sidebar.read(cx).overview_available(&m, cx)
                {
                    self.agent_sidebar_event(
                        &agent_sidebar::AgentSidebarEvent::InspectComputer {
                            machine: m,
                            surface: agent_sidebar::InspectComputerSurface::Switch,
                        },
                        window,
                        cx,
                    );
                }
            }
        }
    }

    pub fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        crate::platform::watchdog::activity("shell.command");
        if command == Command::QuitApp {
            windows::quit_all(cx);
            return;
        }
        // A live agent or terminal still needs its window-owned session.
        if command == Command::Quit
            && !windows::quitting(cx)
            && crate::app::background::enabled(cx) == Some(true)
            && self.agent.bench.read(cx).has_running(cx)
        {
            window.minimize_window();
            return;
        }
        // Menu commands also arrive without a focused view. Never pass them
        // through the opening scene to the workspace being restored.
        if self.intro.active() {
            match command {
                Command::Quit | Command::CloseEditorOrWindow => {
                    // Keep the normal close barrier without acknowledging the intro.
                    self.intro = ade_intro::Intro::Done;
                    self.command(Command::Quit, window, cx);
                }
                Command::Minimize => window.minimize_window(),
                Command::Zoom => window.zoom_window(),
                Command::Escape
                    if matches!(self.intro, ade_intro::Intro::Playing { login: Some(_), .. }) =>
                {
                    self.close_intro_login(window, cx)
                }
                Command::Escape if self.intro.previewing() => self.finish_intro(window, cx),
                _ => {}
            }
            return;
        }
        // A file window has no project to leave, browse or share, and
        // `FileModeApp` takes no Settings or Help request; its one file is
        // never closed out of it.
        if self.file_mode()
            && matches!(
                command,
                Command::Home
                    | Command::ToggleExplorer
                    | Command::ToggleOverview
                    | Command::CloseOverviewChat
                    | Command::ToggleRightSidebar
                    | Command::ToggleFiles
                    | Command::TogglePreview
                    | Command::NewThread
                    | Command::SearchSessions
                    | Command::SetWorkspaceView(_)
                    | Command::ToggleWorkspaceView
                    | Command::Changes
                    | Command::CloudHistory
                    | Command::OpenFolder
                    | Command::CreateNew
                    | Command::Settings
                    | Command::Feedback
                    | Command::CloseFile
                    | Command::OpenExternal
                    | Command::CloseBackgroundProject
            )
        {
            return;
        }
        // Nor its menus (only tests and captures open them as commands).
        #[cfg(any(test, feature = "dev-capture"))]
        {
            if self.file_mode() && matches!(command, Command::ProjectMenu | Command::LocationMenu) {
                return;
            }
        }
        if self.agent.overview.open()
            && matches!(
                command,
                Command::ToggleFiles
                    | Command::ToggleRightSidebar
                    | Command::TogglePreview
                    | Command::Changes
                    | Command::CloudHistory
            )
        {
            // A resource is a temporary look inside the *chat's* workspace.
            // Never expose a hidden drawer or navigate to the preview computer.
            if !self.agent.overview.showing_chat() {
                return;
            }
            if command == Command::ToggleRightSidebar {
                self.sidebar.update(cx, |s, cx| {
                    if s.home_detail() {
                        s.close_home_detail(cx)
                    } else {
                        s.open_files(cx)
                    }
                });
                cx.notify();
                return;
            }
        }
        match command {
            Command::Minimize => {
                window.minimize_window();
                return;
            }
            // Before any dialog's own handling: a dialog takes no ⌘W.
            Command::CloseEditorOrWindow => {
                if self.cloud.read(cx).screen_shown(cx) {
                    self.cloud.update(cx, |c, cx| c.close_screen(cx));
                    self.gate_editors(window, cx);
                    cx.notify();
                    return;
                }
                if self.open_editors(cx).is_some() {
                    self.session
                        .docs
                        .update(cx, |d, _| d.begin(Intent::CloseFile));
                    self.receive(window, cx);
                    cx.notify();
                } else {
                    self.command(Command::Quit, window, cx);
                }
                return;
            }
            Command::Zoom => {
                if !crate::platform::window::toggle_maximize(window) {
                    window.zoom_window();
                }
                return;
            }
            // `role: "about"`: the system's About panel.
            Command::About => {
                crate::platform::desktop::show_about_panel();
                return;
            }
            // `checkForUpdatesFromNativeMenu`.
            Command::CheckForUpdates => {
                let handle = window.window_handle();
                cx.defer(move |cx| {
                    crate::features::updates::check_from_menu(
                        handle,
                        windows::application_name(),
                        cx,
                    )
                });
                return;
            }
            _ => {}
        }
        if command == Command::NewWindow {
            cx.defer(|cx| {
                let _ = windows::open(None, cx);
            });
            return;
        }
        if command == Command::Quit {
            self.editor.update(cx, |e, cx| e.end_resize(false, cx));
        }
        match command {
            Command::Quit if self.agent.bench.read(cx).has_running(cx) => {
                self.open_modal(Modal::ConfirmQuit, cx);
                self.frame.focus.focus(window, cx);
                cx.notify();
                return;
            }
            Command::QuitWithProcesses => {
                self.close_modal(|m| matches!(m, Modal::ConfirmQuit), cx);
                self.session.docs.update(cx, |d, _| d.begin(Intent::Quit));
                self.receive(window, cx);
                cx.notify();
                return;
            }
            Command::CancelProcessQuit => {
                self.close_modal(|m| matches!(m, Modal::ConfirmQuit), cx);
                windows::cancel_quit(cx);
                cx.notify();
                return;
            }
            Command::KeepWindowOpen => {
                self.close_modal(|m| matches!(m, Modal::CloseAnyway), cx);
                windows::cancel_quit(cx);
                self.frame.focus.focus(window, cx);
                cx.notify();
                return;
            }
            Command::CloseAnyway => {
                self.close_modal(|m| matches!(m, Modal::CloseAnyway), cx);
                self.session.docs.update(cx, |d, _| d.abandon_unsaved());
                self.receive(window, cx);
                cx.notify();
                return;
            }
            // Escape answers the topmost dialog (Help → Feedback ignores it,
            // `dismiss_modal`).
            Command::Escape if self.modal(cx) => {
                self.dismiss_modal(window, cx);
                self.receive(window, cx);
                cx.notify();
                return;
            }
            _ => {}
        }
        // While a task dialog is open the shell's other commands wait;
        // ⌘, toggles Settings (from Help, it switches and drops the draft).
        if let Some(task) = self.dialogs.read(cx).task() {
            match command {
                Command::Settings if task == Task::Settings => self.close_tasks(cx),
                Command::Settings => self.show_settings(None, None, false, window, cx),
                Command::Quit => self.session.docs.update(cx, |d, _| d.begin(Intent::Quit)),
                _ => {}
            }
            self.receive(window, cx);
            cx.notify();
            return;
        }
        match command {
            Command::Undo | Command::Redo => {
                if !self.modal(cx)
                    && !self.cloud.read(cx).screen_shown(cx)
                    && !self.files(cx).busy()
                    && let Some(id) = self.files(cx).document.as_ref().map(|doc| doc.id.clone())
                {
                    self.session.docs.update(cx, |d, _| {
                        if command == Command::Undo {
                            d.dismiss_local_overwrite_notice();
                        }
                        d.outgoing.push(crate::documents::ServerMessage::History {
                            id,
                            redo: command == Command::Redo,
                        })
                    });
                }
            }
            Command::Save => self.session.docs.update(cx, |d, _| d.begin(Intent::Save)),
            Command::Reload => self.session.docs.update(cx, |d, _| d.begin(Intent::Reload)),
            Command::CloseFile => {
                if self.cloud.read(cx).screen_shown(cx) {
                    self.cloud.update(cx, |c, cx| c.close_screen(cx));
                } else {
                    self.session
                        .docs
                        .update(cx, |d, _| d.begin(Intent::CloseFile));
                }
            }
            // Pane menu "Open in default app" (`EditorPaneActionsMenu`).
            Command::OpenExternal => {
                if let (Some(ws), Some((_, relative))) =
                    (&self.files(cx).workspace, self.files(cx).opened())
                {
                    match ws.absolute(relative) {
                        Ok(path) => {
                            let shell = cx.weak_entity();
                            let failed = move |e: String, cx: &mut App| {
                                let _ = shell.update(cx, |s, cx| s.show_error(e, cx));
                            };
                            crate::file_bench::question::open_external(
                                Some(window.window_handle()),
                                path,
                                failed,
                                cx,
                            );
                        }
                        Err(e) => self.show_error(e.to_string(), cx),
                    }
                }
            }
            Command::Quit => self.session.docs.update(cx, |d, _| d.begin(Intent::Quit)),
            Command::OpenFolder => self.pick_workspace(window, cx),
            Command::CreateNew => self.home.update(cx, |h, cx| h.open_project_entry(cx)),
            Command::RetryProjectOpen => {
                let failed = self.dialogs.read(cx).failed_project();
                self.close_modal(|m| matches!(m, Modal::ProjectFailure { .. }), cx);
                if let Some(path) = failed {
                    self.open_project(path, window, cx);
                }
            }
            Command::CloseProjectFailure => {
                self.close_modal(|m| matches!(m, Modal::ProjectFailure { .. }), cx);
            }
            Command::ToggleOverview
                if self.computers_shown(cx) && !self.agent.overview.open() =>
            {
                return self.command(Command::ToggleRightSidebar, window, cx);
            }
            Command::ToggleOverview => self.show_overview(window, cx),
            Command::CloseOverviewChat => self.close_overview_chat(window, cx),
            Command::ToggleExplorer => {
                self.panes.update(cx, |p, cx| p.toggle_explorer(cx));
            }
            Command::ToggleRightSidebar => {
                if self.is_agent_view(cx) {
                    self.sidebar.update(cx, |s, cx| s.toggle_agent(cx));
                    self.gate_editors(window, cx);
                    self.push_explorer_host(window, cx);
                } else {
                    self.sidebar.update(cx, |s, cx| {
                        s.toggle_agent(cx);
                        s.focus_active(window, cx);
                    });
                }
            }
            Command::ToggleFiles => {
                if self.is_agent_view(cx) {
                    self.sidebar.update(cx, |s, cx| s.toggle_files(cx));
                    self.gate_editors(window, cx);
                    self.push_explorer_host(window, cx);
                } else {
                    self.panes.update(cx, |p, cx| p.toggle_explorer(cx));
                }
            }
            Command::TogglePreview => {
                if self.is_agent_view(cx) {
                    self.sidebar.update(cx, |s, cx| s.toggle_preview(cx));
                    self.gate_editors(window, cx);
                    self.push_explorer_host(window, cx);
                }
            }
            Command::NewThread => {
                if self.sidebar_computers(cx) {
                    self.dismiss_overview(cx);
                }
                // Capture the visible file tree before switching views. A
                // previously shown local chat must not take this request.
                let from_folder = (!self.is_agent_view(cx) && !self.home_visible(cx))
                    .then(|| self.files(cx).workspace.as_ref()?.target())
                    .flatten();
                if let Some((device, folder)) = from_folder.as_ref().and_then(|t| t.remote_target())
                    && self
                        .agent
                        .sessions
                        .read(cx)
                        .remote_chat_folder(device, cx)
                        .as_deref()
                        != Some(folder)
                {
                    self.show_error(
                        crate::localization::t("hosts.folder.denied").to_string(),
                        cx,
                    );
                    return;
                }
                self.show_agent_view(window, cx);
                self.agent.sidebar.update(cx, |s, cx| {
                    if let Some((device, folder)) =
                        from_folder.as_ref().and_then(|t| t.remote_target())
                    {
                        s.new_chat_in_folder(device, folder, window, cx);
                    } else {
                        s.new_chat_in_active_machine(window, cx);
                    }
                });
            }
            Command::SearchSessions => {
                if self.is_agent_view(cx) {
                    if self.sidebar_computers(cx) {
                        self.dismiss_overview(cx);
                    }
                    if !self.panes.read(cx).explorer().open {
                        self.panes.update(cx, |p, cx| p.toggle_explorer(cx));
                    }
                    self.agent
                        .sidebar
                        .update(cx, |s, cx| s.focus_search(window, cx));
                }
            }
            Command::SetWorkspaceView(next) => {
                self.set_popover(None, cx);
                self.prefs.store.update(cx, |store, cx| {
                    store.change(|p| p.workspace_view = next, cx)
                });
                self.apply_workspace_view(next, window, cx);
            }
            Command::ToggleWorkspaceView => {
                let next = match self.workspace_view(cx) {
                    crate::features::settings::WorkspaceView::Files => {
                        crate::features::settings::WorkspaceView::Agent
                    }
                    crate::features::settings::WorkspaceView::Agent => {
                        crate::features::settings::WorkspaceView::Files
                    }
                };
                self.set_popover(None, cx);
                self.prefs.store.update(cx, |store, cx| {
                    store.change(|p| p.workspace_view = next, cx)
                });
                self.apply_workspace_view(next, window, cx);
            }
            Command::Settings => self.show_settings(None, None, false, window, cx),
            Command::Feedback => {
                self.set_popover(None, cx);
                self.explorer.view.update(cx, |e, cx| e.dismiss_menu(cx));
                self.open_modal(Modal::Task(Task::Feedback), cx);
                let feedback = self.dialogs.read(cx).feedback.clone();
                let message = feedback.read(cx).message.focus_handle(cx);
                message.focus(window, cx);
            }
            #[cfg(any(test, feature = "dev-capture"))]
            Command::ProjectMenu => {
                if self.is_agent_view(cx) {
                    return;
                }
                let open = self.chrome.read(cx).popover;
                let next = (open != Some(Popover::Project)).then_some(Popover::Project);
                self.set_popover(next, cx);
                let focus = self.chrome.read(cx).project_focus.clone();
                focus.focus(window, cx);
            }
            #[cfg(any(test, feature = "dev-capture"))]
            Command::LocationMenu => {
                if self.is_agent_view(cx) {
                    return;
                }
                let open = self.chrome.read(cx).popover;
                let next = (open != Some(Popover::Place)).then_some(Popover::Place);
                self.set_popover(next, cx);
            }
            // A late IDE action must not leave a device or arm Home in ADE.
            Command::Home if self.is_agent_view(cx) => return,
            Command::Home => {
                self.set_popover(None, cx);
                self.explorer.view.update(cx, |e, cx| e.dismiss_menu(cx));
                if !self.home_visible(cx) {
                    self.home.update(cx, |h, cx| h.hold_list(cx));
                }
                self.dialogs
                    .update(cx, |d, cx| d.set_cloud_project(None, cx));
                self.session.project.update(cx, |p, cx| {
                    p.leave_device(cx);
                    p.home = true;
                });
            }
            // Menus and dialogs take precedence over the Home pane underneath.
            Command::Escape
                if self.agent.overview.open() && !self.sidebar.read(cx).home_detail() =>
            {
                self.unwind_overview(window, cx)
            }
            Command::Escape if self.editor.read(cx).open_pane_menu(cx).is_some() => {
                if let Some(editor) = self.editor.read(cx).open_pane_menu(cx) {
                    editor.update(cx, |e, cx| e.dismiss_pane_menu(window, cx));
                }
            }
            Command::Escape if self.editor.read(cx).pending_external_drop.is_some() => {
                self.editor.update(cx, |e, cx| e.dismiss_external_drop(cx));
            }
            Command::Escape if self.editor.read(cx).comparing_conflict => {
                self.editor
                    .update(cx, |e, cx| e.close_conflict_comparison(cx));
            }
            // Escape closes the Header's Agents list.
            Command::Escape if self.cloud.read(cx).agents_panel => {
                self.cloud.update(cx, |c, cx| {
                    c.close_agents_panel(cx);
                });
            }
            // Escape cancels a Cloud opening; whatever showed stays.
            Command::Escape if self.files(cx).cloud_opening().is_some() => {
                self.session.docs.update(cx, |d, _| d.cancel_cloud());
            }
            // Escape inside History goes back (`CloudWorkspaceHistorySidebar`).
            Command::Escape
                if self.right_shows(Surface::CloudHistory, cx)
                    && self
                        .context
                        .cloud_history
                        .read(cx)
                        .focus_handle()
                        .contains_focused(window, cx) =>
            {
                self.context.cloud_history.update(cx, |h, cx| h.back(cx));
            }
            Command::Escape
                if self.right_shows(Surface::ComputerSettings, cx)
                    && self.chrome.read(cx).popover.is_none() =>
            {
                self.sidebar.update(cx, |s, cx| s.back_from_settings(cx));
            }
            Command::Escape if self.can_step_back_computers(window, cx) => {
                self.step_back_computers(window, cx)
            }
            Command::Escape if self.sidebar.read(cx).home_detail() => {
                if !self.explorer.view.update(cx, |e, cx| e.dismiss_menu(cx)) {
                    self.unwind_overview(window, cx);
                }
            }
            Command::Escape => {
                let closed_file = self
                    .file
                    .as_ref()
                    .cloned()
                    .is_some_and(|f| f.update(cx, |f, cx| f.dismiss_escape(window, cx)));
                if !closed_file {
                    let closed = self.explorer.view.update(cx, |e, cx| e.dismiss_menu(cx));
                    if !closed && self.chrome.read(cx).popover.is_some() {
                        self.set_popover(None, cx);
                        let focus = self.chrome.read(cx).project_focus.clone();
                        focus.focus(window, cx);
                    } else if !closed && self.cloud.read(cx).screen_interactive(cx) {
                        self.cloud.update(cx, |c, cx| c.release_screen_control(cx));
                    } else if !closed && self.cloud.read(cx).screen_expanded(cx) {
                        self.cloud
                            .update(cx, |c, cx| c.set_screen_expanded(false, cx));
                    }
                }
            }
            Command::RestoreOfficialTemplate => {
                if self.is_agent_view(cx) {
                    crate::features::ui_templates::wear_style("official", &self.prefs.store, cx);
                    cx.notify();
                }
            }
            Command::PasteTemplateLink => {
                if !self.modal(cx) && !self.file_mode() {
                    let text = cx
                        .read_from_clipboard()
                        .and_then(|item| item.text())
                        .unwrap_or_default();
                    if crate::platform::templates::link::looks_like(&text) {
                        let url = text.trim().to_owned();
                        self.home
                            .update(cx, |h, cx| h.open_template_link(url, window, cx));
                    }
                }
            }
            // Only Markdown's viewer takes the shortcut (`MarkdownViewer`'s
            // `enableModeToggleShortcut`).
            Command::ToggleMarkdownSource => {
                let front = self.editor.read(cx).front.clone();
                let markdown = front.read(cx).viewer_id() == Some("markdown");
                if markdown
                    && !self.files(cx).busy()
                    && !self.modal(cx)
                    && !self.home_visible(cx)
                    && !self.cloud.read(cx).screen_shown(cx)
                {
                    front.update(cx, |s, cx| s.command("source", window, cx));
                }
            }
            Command::NextEditor | Command::PreviousEditor => {
                if let Some((editors, active)) = self.open_editors(cx) {
                    let step = if command == Command::NextEditor {
                        1
                    } else {
                        editors.len() - 1
                    };
                    let next = (active + step) % editors.len();
                    self.session.docs.update(cx, |d, _| {
                        let wake = d.wake().clone();
                        d.activate_with_wake(&editors[next], &wake);
                    });
                    self.sync_editor(window, cx);
                }
            }
            Command::CloseBackgroundProject => {
                self.session.docs.update(cx, |d, _| {
                    let wake = d.wake().clone();
                    let _ = d.close_oldest_background_project(&wake);
                });
            }
            Command::ToggleFullScreen => window.toggle_fullscreen(),
            Command::RetryFileOperation => {
                self.close_modal(|m| matches!(m, Modal::Error(_)), cx);
                self.session.docs.update(cx, |d, _| d.error = None);
                self.session.docs.update(cx, |d, _| d.retry_operation());
            }
            Command::ClearError => {
                self.close_modal(|m| matches!(m, Modal::Error(_)), cx);
                self.session.docs.update(cx, |d, _| d.error = None);
            }
            Command::CloudHistory => {
                let Some(project) = self.hosted_project(cx) else {
                    return;
                };
                self.set_popover(None, cx);
                let open = self
                    .sidebar
                    .update(cx, |s, cx| s.toggle_cloud_history(&project, cx));
                if open {
                    let history = self.context.cloud_history.read(cx).focus_handle().clone();
                    history.focus(window, cx);
                } else {
                    self.frame.focus.focus(window, cx);
                }
            }
            Command::CompareCloudConflict => {
                self.editor
                    .update(cx, |e, cx| e.open_conflict_comparison(cx));
            }
            Command::KeepLocalCloudDraft => {
                self.editor
                    .update(cx, |e, cx| e.close_conflict_comparison(cx));
                self.session.docs.update(cx, |d, _| {
                    let wake = d.wake().clone();
                    d.keep_local_cloud_draft(&wake);
                });
                self.receive(window, cx);
            }
            Command::ReloadCloudBaseline => {
                self.editor
                    .update(cx, |e, cx| e.close_conflict_comparison(cx));
                self.session
                    .docs
                    .update(cx, |d, _| d.reload_cloud_baseline());
                self.receive(window, cx);
            }
            Command::SaveConflictCopy => {
                self.editor
                    .update(cx, |e, cx| e.close_conflict_comparison(cx));
                self.session.docs.update(cx, |d, _| {
                    let wake = d.wake().clone();
                    d.save_conflict_copy(&wake);
                });
                self.receive(window, cx);
            }
            Command::NormalizeLineEndings => {
                self.session.docs.update(cx, |d, _| {
                    let wake = d.wake().clone();
                    d.normalize_open_line_endings(&wake);
                });
                self.receive(window, cx);
            }
            Command::ManageExecutions => {
                self.set_popover(None, cx);
                self.close_modal(|m| matches!(m, Modal::Executions), cx);
                self.open_modal(Modal::Executions, cx);
                self.focus_dialogs(window, cx);
            }
            Command::CloseExecutions => {
                self.close_modal(|m| matches!(m, Modal::Executions), cx);
                self.frame.focus.focus(window, cx);
            }
            Command::Changes => {
                if self.files(cx).workspace.is_none() {
                    return;
                }
                self.sidebar.update(cx, |s, cx| s.toggle_git(cx));
                self.frame.focus.focus(window, cx);
            }
            _ => {}
        }
        self.receive(window, cx);
        cx.notify();
    }
    /// Closes Settings or Help; Help's draft goes with it, and the window
    /// takes the focus back ([`DialogEvent::Closed`]).
    pub(in crate::app) fn close_tasks(&mut self, cx: &mut Context<Self>) {
        self.dialogs.update(cx, |d, cx| d.close_tasks(cx));
    }
    /// A project's editor tabs and the active one's index, while they show
    /// (`activeView === "data"` with editors): what ⌘W and ⌃Tab act on.
    pub(in crate::app) fn open_editors(&self, cx: &App) -> Option<(Vec<String>, usize)> {
        if self.file_mode() || self.home_visible(cx) || self.cloud.read(cx).screen_shown(cx) {
            return None;
        }
        let catalog = &self.files(cx).state()?.catalog;
        let editors: Vec<String> = catalog.editors.iter().map(|e| e.id.clone()).collect();
        let active = editors
            .iter()
            .position(|id| Some(id) == catalog.active.as_ref())?;
        Some((editors, active))
    }
}

/// The right side's look at the computers (`sidebar_computers`): which screen
/// this window streams for it, and what its buttons do. The chat in the middle
/// changes only when a button names one.
impl Shell {
    pub(in crate::app) fn computers_shown(&self, cx: &App) -> bool {
        self.sidebar.read(cx).computers_panel().is_some()
    }

    fn computers_style(&self, cx: &App) -> Option<ComputersPanel> {
        let experimental = &self.prefs.store.read(cx).state.experimental;
        (experimental.sidebar_computers && self.is_agent_view(cx) && !self.file_mode())
            .then_some(experimental.computers_panel)
    }

    /// Bring the right side, its width and the one stream in line with the
    /// switch, the catalog and what is in view. Safe to call at any time.
    pub(in crate::app) fn sync_computers(&mut self, cx: &mut Context<Self>) {
        let style = self.computers_style(cx);
        let before = self.sidebar.read(cx).computers_panel();
        self.sidebar.update(cx, |s, cx| s.set_computers(style, cx));
        if style.is_none() {
            if before.is_some() {
                self.agent.overview.set_beside(None);
                self.panes.update(cx, |p, cx| p.set_right_wide(false, cx));
                self.sync_session_view(cx);
            }
            return;
        }
        let gone: Vec<_> = self
            .sidebar
            .read(cx)
            .chosen_computers(cx)
            .into_iter()
            .filter(|machine| self.agent.sidebar.read(cx).computer_gone(machine, cx))
            .collect();
        for machine in gone {
            self.sidebar
                .update(cx, |s, cx| s.forget_computer(&machine, cx));
        }
        if self.agent.overview.open() {
            // Home chooses its own screen until it closes.
            self.agent.overview.set_beside(None);
            return;
        }
        let target = self.sidebar.read(cx).looked_screen(cx).filter(|machine| {
            !machine.is_local() && self.agent.sidebar.read(cx).overview_available(machine, cx)
        });
        let wide = target.is_some() && self.sidebar.read(cx).wide();
        self.panes.update(cx, |p, cx| p.set_right_wide(wide, cx));
        let streams = target.is_some();
        if !self.agent.overview.set_beside(target) {
            return;
        }
        if streams {
            self.bind_home_monitor(cx);
        } else {
            let screen = self.cloud.read(cx).screen.clone();
            screen.update(cx, |s, cx| {
                s.release_control(cx);
                s.set_expanded(false, cx);
                s.close(cx);
            });
        }
        cx.notify();
    }

    /// A screen can belong to a different computer than the chat, so the
    /// workspace's authority guard alone cannot retire a removed monitor.
    pub(in crate::app) fn retire_removed_screen(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.agent.overview.focused_machine()
            && !target.is_local()
            && !self.agent.sidebar.read(cx).overview_available(target, cx)
        {
            let screen = self.cloud.read(cx).screen.clone();
            screen.update(cx, |screen, cx| screen.retire_home_monitor(target, cx));
            if self.agent.overview.open() {
                self.agent.overview.back_to_grid();
            }
            cx.notify();
        }
        self.sync_computers(cx);
    }

    /// Look at a device on the right. The left side and the chat stay.
    pub(in crate::app) fn look_at_computer(
        &mut self,
        machine: &Machine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let creating = self
            .agent
            .sidebar
            .read(cx)
            .computers(cx)
            .into_iter()
            .find(|c| c.machine == *machine)
            .map(|c| c.creating);
        match creating {
            None => return,
            Some(true) => {
                return self.agent_sidebar_event(
                    &AgentSidebarEvent::ShowCreatingMachineStatus,
                    window,
                    cx,
                );
            }
            Some(false) => {}
        }
        if self.sidebar.read(cx).has_screen_tab(machine, cx) {
            self.agent.overview.begin_reflow(machine, cx);
        }
        self.sidebar
            .update(cx, |s, cx| s.look_at(machine.clone(), cx));
        self.frame.focus.focus(window, cx);
        cx.notify();
    }

    /// The computer named beside the chat's title.
    pub(in crate::app) fn look_at_chat_computer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.computers_shown(cx) && !self.modal(cx) {
            let context = self.agent.sessions.read(cx).context();
            let (machine, folder) = (context.machine().clone(), context.workspace().cloned());
            if let Some(folder) = folder {
                self.sidebar.update(cx, |s, _| s.remember_folder(folder));
            }
            self.look_at_computer(&machine, window, cx);
        }
    }

    pub(in crate::app) fn add_device(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        dialogs::phone_setup::present(self, dialogs::phone_setup::Stage::Kinds, w, cx);
    }

    pub(in crate::app) fn add_android(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        dialogs::phone_setup::present(self, dialogs::phone_setup::Stage::Android, w, cx);
    }

    pub(in crate::app) fn open_attachment(
        &mut self,
        target: crate::features::computers::PreviewTarget,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.sidebar.read(cx).can_open_attachment(target, cx) {
            return;
        }
        self.sidebar
            .update(cx, |s, cx| s.open_attachment(target, cx));
        self.frame.focus.focus(w, cx);
        cx.notify();
    }

    pub(in crate::app) fn add_iphone(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        dialogs::phone_setup::present(self, dialogs::phone_setup::Stage::Mac, w, cx);
    }

    pub(in crate::app) fn resume_iphone_setup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        // The restart intent was scoped to this account on this Mac.
        dialogs::phone_setup::present(self, dialogs::phone_setup::Stage::Finding, w, cx);
    }

    pub(in crate::app) fn look_at_phone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sidebar.read(cx).has_local_phone(cx) {
            self.add_iphone(window, cx);
            return;
        }
        self.sidebar.update(cx, |s, cx| s.look_at_phone(cx));
        self.frame.focus.focus(window, cx);
        cx.notify();
    }

    pub(in crate::app) fn show_all_computers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(machine) = self.agent.overview.focused_machine().cloned() {
            self.agent.overview.begin_reflow(&machine, cx);
        }
        self.cloud
            .update(cx, |c, cx| c.release_screen_control(cx));
        self.sidebar.update(cx, |s, cx| s.show_wall(cx));
        self.frame.focus.focus(window, cx);
        cx.notify();
    }

    pub(in crate::app) fn widen_computer(
        &mut self,
        wide: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !wide {
            self.cloud
                .update(cx, |c, cx| c.release_screen_control(cx));
        }
        self.sidebar.update(cx, |s, cx| s.set_wide(wide, cx));
        self.frame.focus.focus(window, cx);
        cx.notify();
    }

    /// Escape: narrower first, then out of the computer.
    pub(in crate::app) fn step_back_computers(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.sidebar.read(cx).computers_panel() {
            Some(ComputersPanel::OnePage) => self.widen_computer(false, window, cx),
            Some(ComputersPanel::TwoLevels) => self.show_all_computers(window, cx),
            None => {}
        }
    }

    /// Escape typed into the chat belongs to the chat.
    pub(in crate::app) fn can_step_back_computers(&self, window: &Window, cx: &App) -> bool {
        self.sidebar.read(cx).can_step_back(cx)
            && self.chrome.read(cx).popover.is_none()
            && !self.cloud.read(cx).screen_interactive(cx)
            && !self.cloud.read(cx).screen_expanded(cx)
            && (self.frame.focus.is_focused(window)
                || self.cloud.read(cx).screen.read(cx).holds_focus(window, cx))
    }

    /// The next computer on the right, in the order of the left sidebar.
    pub(in crate::app) fn next_computer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.sidebar.read(cx);
        if !side.open(cx) {
            self.sidebar.update(cx, |s, cx| s.toggle_agent(cx));
            return;
        }
        let shown = side.look(cx).as_ref().and_then(Look::machine).cloned();
        let computers: Vec<_> = self
            .agent
            .sidebar
            .read(cx)
            .computers(cx)
            .into_iter()
            .filter(|c| !c.creating && !c.offline)
            .map(|c| c.machine)
            .collect();
        let at = shown.and_then(|m| computers.iter().position(|c| *c == m));
        let next = at.map_or(0, |i| (i + 1) % computers.len().max(1));
        if let Some(machine) = computers.get(next).cloned() {
            self.look_at_computer(&machine, window, cx);
        }
    }

    /// Looking never wakes a computer. This button does.
    pub(in crate::app) fn wake_computer(&mut self, project: &str, cx: &mut Context<Self>) {
        self.agent
            .overview
            .lookup_screen(project.to_owned(), true, &self.prefs.store, cx);
    }

    /// The one thing on the right that changes the middle: it says 去看.
    pub(in crate::app) fn open_computer_chat(
        &mut self,
        machine: &Machine,
        card: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = self.agent.sidebar.read(cx);
        if side.overview_available(machine, cx)
            && side
                .overview_cards(self.agent.sessions.read(cx), machine, cx)
                .iter()
                .any(|c| c.id == card)
        {
            self.agent
                .sidebar
                .update(cx, |side, cx| side.show_card(card, None, window, cx));
        }
    }
}

/// The chats and computers the system menu opens.
impl Shell {
    pub(in crate::app) fn knows(&self, target: &Target, cx: &App) -> bool {
        match target {
            Target::Chat { card, thread } => self.menu_chat(card, thread.as_ref(), cx).is_some(),
            Target::Device(key, _) => self.menu_device(key, cx).is_some(),
            Target::NewChat | Target::Settings | Target::Phone => true,
        }
    }

    fn menu_chat(
        &self,
        card: &str,
        thread: Option<&Thread>,
        cx: &App,
    ) -> Option<(Machine, String)> {
        let sessions = self.agent.sessions.read(cx);
        let card = match sessions.library().card(card) {
            Some(card) => card,
            None => {
                let id = self.agent.sidebar.read(cx).card_of_thread(thread?, cx)?;
                sessions.library().card(&id)?
            }
        };
        self.agent
            .sidebar
            .read(cx)
            .overview_available(&card.machine, cx)
            .then(|| (card.machine.clone(), card.id.clone()))
    }

    fn menu_device(&self, key: &str, cx: &App) -> Option<Machine> {
        let computers = self.agent.sidebar.read(cx).computers(cx);
        let found = computers.into_iter().find(|c| c.key == key)?;
        (!found.offline).then_some(found.machine)
    }

    /// False while this window does not know the target yet. A dialog that
    /// waits for an answer keeps the window, and so does the opening scene.
    pub(in crate::app) fn visit(&mut self, target: &Target, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.intro {
            ade_intro::Intro::Done => {}
            // Preferences decide whether it plays.
            ade_intro::Intro::Waiting => return false,
            ade_intro::Intro::Playing { .. } | ade_intro::Intro::Native { .. } => return true,
        }
        if *target == Target::Settings {
            if self.dialogs.read(cx).task() != Some(dialogs::Task::Settings) {
                self.command(Command::Settings, window, cx);
            }
            return true;
        }
        if !self.agent.sessions.read(cx).loaded() || !self.knows(target, cx) {
            return false;
        }
        if self.dialogs.read(cx).task() == Some(dialogs::Task::Settings) {
            self.close_tasks(cx);
        }
        if self.modal(cx) {
            return true;
        }
        if *target == Target::NewChat {
            // It asks which folder is open before it leaves the Files view.
            self.command(Command::NewThread, window, cx);
            return true;
        }
        self.show_agent_view(window, cx);
        self.sync_computers(cx);
        match target {
            Target::Settings | Target::NewChat => {}
            Target::Chat { card, thread } => {
                if let Some((machine, card)) = self.menu_chat(card, thread.as_ref(), cx) {
                    self.dismiss_overview(cx);
                    self.open_computer_chat(&machine, &card, window, cx);
                }
            }
            Target::Device(key, action) => {
                if let Some(machine) = self.menu_device(key, cx) {
                    self.dismiss_overview(cx);
                    self.visit_device(machine, *action, window, cx);
                }
            }
            Target::Phone => {
                self.dismiss_overview(cx);
                if self.computers_shown(cx) {
                    self.look_at_phone(window, cx);
                } else {
                    self.switch_computer(Machine::Local, window, cx);
                    self.sidebar.update(cx, |s, cx| s.open_phone(cx));
                }
            }
        }
        cx.notify();
        true
    }

    fn visit_device(
        &mut self,
        machine: Machine,
        action: DeviceAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            DeviceAction::NewChat => self.agent.sidebar.update(cx, |side, cx| {
                side.new_chat_on_machine(machine, window, cx);
            }),
            // Looking at a computer leaves the chat in the middle alone.
            DeviceAction::Screen if self.computers_shown(cx) => {
                self.look_at_computer(&machine, window, cx);
            }
            DeviceAction::Files if self.computers_shown(cx) => {
                self.sidebar.update(cx, |s, cx| s.look_at_files(machine, cx));
            }
            DeviceAction::Screen => {
                self.switch_computer(machine, window, cx);
                self.sidebar.update(cx, |s, cx| s.open_screen(cx));
            }
            DeviceAction::Files => {
                self.switch_computer(machine, window, cx);
                self.sidebar.update(cx, |s, cx| s.open_files(cx));
            }
        }
    }

    fn switch_computer(
        &mut self,
        machine: Machine,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.agent.sessions.read(cx).active_machine() != machine {
            self.agent_sidebar_event(
                &AgentSidebarEvent::InspectComputer {
                    machine,
                    surface: InspectComputerSurface::Switch,
                },
                window,
                cx,
            );
        }
    }
}
