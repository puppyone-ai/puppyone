//! The window's commands: what each [`Command`] does to the window and
//! the owners it routes to.
use super::super::*;

impl Shell {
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
        self.agent.overview.clear();
        self.agent
            .sidebar
            .update(cx, |s, cx| s.set_overview(false, false, cx));
        self.sidebar
            .update(cx, |s, cx| s.set_overview_open(false, cx));
        self.sync_session_view(cx);
        cx.notify();
    }

    pub(in crate::app) fn open_overview_chat(&mut self, cx: &mut Context<Self>) {
        if !self.agent.overview.open() {
            return;
        }
        self.agent.overview.chat_open = true;
        self.agent
            .sidebar
            .update(cx, |s, cx| s.set_overview(true, true, cx));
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
        self.agent.overview.chat_open = false;
        self.agent.overview.end_split_drag();
        self.agent
            .sidebar
            .update(cx, |s, cx| s.set_overview(true, false, cx));
        self.frame.focus.focus(window, cx);
        cx.notify();
    }

    /// Opens a chat card inside Home's left/center Chat pane without leaving
    /// Home or disturbing the right computers panel.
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
        self.agent
            .sidebar
            .update(cx, |side, cx| side.show_card(card, None, window, cx));
        self.open_overview_chat(cx);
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
        self.agent.overview.selected = Some(machine.clone());
        self.agent.overview.focused = Some(machine.clone());
        self.agent.overview.cancel_flight();
        self.agent.overview.cancel_cloud_lookup();
        self.cloud.update(cx, |cloud, cx| {
            cloud.release_screen_control(cx);
            cloud.set_screen_expanded(false, cx);
        });
        match machine {
            sessions::Machine::Local => {
                // Physical computer: never captures or binds a screen stream.
                let screen = self.cloud.read(cx).screen.clone();
                screen.update(cx, |s, cx| {
                    if s.is_shown(cx) {
                        s.close(cx);
                    }
                });
            }
            sessions::Machine::Remote(device_id) => {
                let device_id = device_id.clone();
                let screen = self.cloud.read(cx).screen.clone();
                screen.update(cx, |s, cx| {
                    s.bind_personal(Some(device_id), cx);
                    s.show(cx);
                });
            }
            sessions::Machine::Cloud(project_id) => {
                let project_id = project_id.clone();
                let cloud_screen_enabled =
                    crate::features::flags::cloud_screen_enabled(&self.prefs.store, cx);
                let screen = self.cloud.read(cx).screen.clone();
                screen.update(cx, |s, cx| s.bind_personal(None, cx));
                if !cloud_screen_enabled {
                    screen.update(cx, |s, cx| {
                        if s.is_shown(cx) {
                            s.close(cx);
                        }
                    });
                    cx.notify();
                    return;
                }
                let already_bound = screen.read(cx).bound_machine()
                    == Some(sessions::Machine::Cloud(project_id.clone()))
                    && screen.read(cx).has_target();
                if already_bound {
                    screen.update(cx, |s, cx| {
                        if s.entry_available(cx) {
                            s.show(cx);
                        }
                    });
                } else if let Some(target) = self
                    .files(cx)
                    .workspace
                    .as_ref()
                    .and_then(|ws| ws.sandbox_target())
                    .filter(|t| t.project_id() == project_id)
                {
                    screen.update(cx, |s, cx| {
                        s.set_target(Some(target), cx);
                        if s.entry_available(cx) {
                            s.show(cx);
                        }
                    });
                } else if let Some((broker, binding)) =
                    crate::features::cloud::account::broker_and_binding(cx)
                {
                    screen.update(cx, |s, cx| {
                        if s.is_shown(cx) {
                            s.close(cx);
                        }
                        s.set_target(None, cx);
                    });
                    self.agent.overview.cloud_connecting = Some(project_id.clone());
                    let lookup_id = project_id.clone();
                    let task = cx.spawn(async move |this, cx| {
                        let cancel = crate::cloud::auth::Cancellation::default();
                        let pid = lookup_id.clone();
                        let fetched = cx
                            .background_executor()
                            .spawn(async move {
                                crate::workspace::cloud::sandbox::SandboxTarget::fetch(
                                    broker, binding, pid, &cancel,
                                )
                            })
                            .await;
                        let _ = this.update(cx, |s, cx| {
                            if s.agent.overview.focused.as_ref()
                                != Some(&sessions::Machine::Cloud(lookup_id.clone()))
                            {
                                return;
                            }
                            s.agent.overview.cloud_connecting = None;
                            s.agent.overview.cloud_lookup = None;
                            if let Ok(target) = fetched {
                                let screen = s.cloud.read(cx).screen.clone();
                                screen.update(cx, |sc, cx| {
                                    sc.set_target(Some(target), cx);
                                    if sc.entry_available(cx) {
                                        sc.show(cx);
                                    }
                                });
                            }
                            cx.notify();
                        });
                    });
                    self.agent.overview.cloud_lookup = Some((project_id, task));
                }
            }
        }
        cx.notify();
    }

    pub(in crate::app) fn clear_overview_focus(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.agent.overview.focused.take().is_none() {
            return;
        }
        self.agent.overview.cancel_cloud_lookup();
        self.cloud.update(cx, |cloud, cx| {
            cloud.release_screen_control(cx);
            cloud.set_screen_expanded(false, cx);
        });
        if !self.agent.overview.chat_open {
            self.frame.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(in crate::app) fn step_overview_focus(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self.agent.overview.focused.clone() else {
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
        let machine = self.agent.sessions.read(cx).active_machine();
        self.focus_overview_computer(&machine, window, cx);
    }

    /// Wakes a sleeping Cloud Computer that is currently zoomed inside Home
    /// without switching `ActiveContext` or the active Chat on the left.
    pub(in crate::app) fn wake_overview_cloud_computer(
        &mut self,
        project_id: String,
        cx: &mut Context<Self>,
    ) {
        let Some((broker, binding)) = crate::features::cloud::account::broker_and_binding(cx)
        else {
            return;
        };
        self.agent.overview.cancel_cloud_lookup();
        self.agent.overview.cloud_connecting = Some(project_id.clone());
        let lookup_id = project_id.clone();
        let task = cx.spawn(async move |this, cx| {
            let cancel = crate::cloud::auth::Cancellation::default();
            let pid = lookup_id.clone();
            let woke = cx
                .background_executor()
                .spawn(async move {
                    let target = crate::workspace::cloud::Target::ProjectRoot {
                        project_id: pid.clone(),
                    };
                    let _ = crate::workspace::cloud::opening::prepare(
                        broker.clone(),
                        binding.clone(),
                        target,
                        &cancel,
                        false,
                        |_| {},
                    );
                    crate::workspace::cloud::sandbox::SandboxTarget::fetch(
                        broker, binding, pid, &cancel,
                    )
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.agent.overview.focused.as_ref()
                    != Some(&sessions::Machine::Cloud(lookup_id.clone()))
                {
                    return;
                }
                s.agent.overview.cloud_connecting = None;
                s.agent.overview.cloud_lookup = None;
                if let Ok(target) = woke {
                    let screen = s.cloud.read(cx).screen.clone();
                    screen.update(cx, |sc, cx| {
                        sc.set_target(Some(target), cx);
                        if sc.entry_available(cx) {
                            sc.show(cx);
                        }
                    });
                }
                cx.notify();
            });
        });
        self.agent.overview.cloud_lookup = Some((project_id, task));
        cx.notify();
    }

    /// Resolves the live `MachineScreen` stage rectangle for this frame across
    /// IDE View, ADE single-computer drawer, and ADE Home's zoomed computer panel.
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
            if !self.agent.overview.owns_screen() {
                return None;
            }
            let screen = self.cloud.read(cx).screen.read(cx);
            if screen.bound_machine().as_ref() != self.agent.overview.focused_machine()
                || !screen.is_shown(cx)
            {
                return None;
            }
            if screen_expanded {
                return Some(Rect::new(0., 0., w, h));
            }
            return self
                .agent
                .overview
                .live_screen_stage(&self.frame.layout, headerless, window, cx);
        }
        if screen_expanded {
            return Some(Rect::new(0., 0., w, h));
        }
        chrome::seam::screen_stage(
            is_agent,
            panes.end.is_some() && self.right_shows(Surface::Screen, cx),
            editor_body,
            self.frame.layout.auxiliary,
            headerless,
            right_sidebar::INSPECTOR_HEADER_HEIGHT,
            window,
            cx,
        )
    }

    pub(in crate::app) fn unwind_overview(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.agent.overview.focused.is_some() {
            self.clear_overview_focus(window, cx);
        } else if self.agent.overview.chat_open {
            self.close_overview_chat(window, cx);
        } else {
            self.toggle_overview(window, cx);
        }
    }

    pub(in crate::app) fn toggle_overview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_agent_view(cx)
            || self.file_mode()
            || self.modal(cx)
            || self.agent.bench.read(cx).dialog_open()
        {
            return;
        }
        if self.agent.overview.open() {
            if self.agent.overview.focused.is_some() {
                self.clear_overview_focus(window, cx);
                return;
            }
            if self.agent.overview.chat_open {
                self.close_overview_chat(window, cx);
                return;
            }
            let focus = self.agent.overview.return_focus.take();
            self.dismiss_overview(cx);
            if let Some(focus) = focus {
                focus.focus(window, cx);
            }
            return;
        }
        let current = self.agent.sessions.read(cx).active_machine();
        self.agent.overview.return_focus = window.focused(cx);
        self.set_popover(None, cx);
        self.cloud.update(cx, |cloud, cx| {
            cloud.release_screen_control(cx);
            cloud.set_screen_expanded(false, cx);
        });
        let returning = (!cx.reduce_motion() && self.right_shows(Surface::Screen, cx))
            .then(|| {
                self.agent
                    .sidebar
                    .read(cx)
                    .computers(cx)
                    .into_iter()
                    .find(|m| m.machine == current)
            })
            .flatten();
        self.sidebar
            .update(cx, |s, cx| s.set_overview_open(true, cx));
        self.agent.overview.show(current, returning);
        self.agent
            .sidebar
            .update(cx, |s, cx| s.set_overview(true, false, cx));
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
        self.dismiss_overview(cx);
        if self.agent.sessions.read(cx).active_machine() != *machine {
            self.agent_sidebar_event(
                &AgentSidebarEvent::InspectComputer {
                    machine: machine.clone(),
                    surface: InspectComputerSurface::Screen,
                },
                window,
                cx,
            );
        } else {
            // Keep this exact draft, workspace and stream when returning.
            if !self.right_shows(Surface::Screen, cx) {
                self.sidebar.update(cx, |s, cx| s.open_screen(cx));
            }
            if self.agent.sessions.read(cx).shown().is_some() {
                self.agent
                    .bench
                    .update(cx, |b, cx| b.focus_active(window, cx));
            }
        }
        if !cx.reduce_motion()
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
        if cycle {
            if !self.agent.overview.open() {
                self.toggle_overview(window, cx);
            } else {
                self.clear_overview_focus(window, cx);
            }
            self.agent.overview.cycling = true;
        } else if !self.frame.focus.is_focused(window) {
            return;
        }
        if !cycle && self.agent.overview.focused.is_some() {
            match k.key.as_str() {
                "escape" => self.clear_overview_focus(window, cx),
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
                    self.enter_computer(&m, window, cx);
                }
            }
            digit if matches!(digit.as_bytes(), [b'1'..=b'9']) => {
                let index = usize::from(k.key.as_bytes()[0] - b'1');
                if let Some(m) = self.agent.sidebar.read(cx).computers(cx).get(index) {
                    self.enter_computer(&m.machine, window, cx);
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
            self.enter_computer(&m, window, cx);
        }
    }

    pub fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        crate::platform::watchdog::activity("shell.command");
        if command == Command::QuitApp {
            windows::quit_all(cx);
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
                    | Command::FocusOverviewActiveComputer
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
            self.dismiss_overview(cx);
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
                        d.outgoing.push(crate::documents::HostMessage::History {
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
            Command::ToggleOverview => self.toggle_overview(window, cx),
            Command::CloseOverviewChat => self.close_overview_chat(window, cx),
            Command::FocusOverviewActiveComputer => {
                self.focus_overview_active_computer(window, cx)
            }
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
                if !self.is_agent_view(cx) {
                    let next = crate::features::settings::WorkspaceView::Agent;
                    self.prefs
                        .store
                        .update(cx, |store, cx| store.change(|p| p.workspace_view = next, cx));
                    self.apply_workspace_view(next, window, cx);
                }
                if !self.agent.overview.open() {
                    self.cloud.update(cx, |c, cx| c.close_screen(cx));
                }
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
                self.prefs
                    .store
                    .update(cx, |store, cx| store.change(|p| p.workspace_view = next, cx));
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
                self.prefs
                    .store
                    .update(cx, |store, cx| store.change(|p| p.workspace_view = next, cx));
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
            // With no dialog open, Escape unwinds Home step-by-step (focused screen -> chat split -> exit),
            // or closes a menu, external drop prompt, or Cloud conflict comparison.
            Command::Escape if self.agent.overview.open() => self.unwind_overview(window, cx),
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
                self.context
                    .cloud_history
                    .update(cx, |h, cx| h.back(cx));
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
                    crate::features::ui_templates::global(cx)
                        .update(cx, |s, cx| s.stop_preview(cx));
                    self.prefs.store.update(cx, |p, cx| {
                        p.change(
                            |p| {
                                p.experimental.workbench_template = Some("official".into());
                                p.experimental.left_sidebar_template = None;
                            },
                            cx,
                        )
                    });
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
                    let history = self
                        .context
                        .cloud_history
                        .read(cx)
                        .focus_handle()
                        .clone();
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
