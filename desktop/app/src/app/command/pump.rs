//! The documents pump's results routed to their owners, the session's
//! facts handed to the features, and the window's close.
use super::super::*;

/// What one pump of the runtime brought, to the owners that show it,
/// and the window's close once nothing holds it.
impl Shell {
    pub(in crate::app) fn finish_import_opening(
        &mut self,
        path: &std::path::Path,
        opened: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let pending = self.session.project.update(cx, |p, _| {
            if p.record
                .pending_import
                .as_ref()
                .is_some_and(|(root, _)| root == path)
            {
                p.record.pending_import.take()
            } else {
                None
            }
        });
        let Some((_, attempt)) = pending else {
            return false;
        };
        self.home
            .update(cx, |h, cx| h.finish_import_opening(&attempt, opened, cx));
        true
    }
    fn current_cloud_action(&self, project: &str, generation: Option<u64>, cx: &App) -> bool {
        let context = self.active_context(cx);
        generation.is_some_and(|g| context.is_current(g))
            && (!self.is_agent_view(cx)
                || context.matches_cloud(project)
                || self.folder_project(cx).as_deref() == Some(project))
            && self.dialogs.read(cx).top_key().is_none()
    }
    pub(in crate::app) fn route_pumped(
        &mut self,
        pumped: project::Pumped,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((target, message)) = pumped.device_failure
            && let Some((device, folder)) = target.remote_target()
            && let Some((_, Some(open))) = self.sidebar.read(cx).place(cx)
            && open.matches_remote(device, folder)
        {
            self.explorer
                .session
                .update(cx, |e, cx| e.fail_device(device, folder, message, cx));
        }
        if let Some((path, message)) = pumped.failure {
            self.session.project.update(cx, |p, _| {
                if p.record
                    .pending_agent_start
                    .as_ref()
                    .is_some_and(|s| s.root == path)
                {
                    p.record.pending_agent_start = None;
                }
            });
            if !self.finish_import_opening(&path, false, cx) {
                self.close_modal(|m| matches!(m, Modal::ProjectFailure { .. }), cx);
                self.open_modal(Modal::ProjectFailure { path, message }, cx);
            }
        }
        if let Some((project, stage)) = pumped.cloud_boot_stage {
            self.agent
                .launcher
                .update(cx, |l, cx| l.update_cloud_boot_stage(&project, stage, cx));
        }
        // A Cloud opening that failed says why (`ProjectNavigationFailure`).
        if let Some(failed) = pumped.cloud_failure
            && self
                .agent
                .launcher
                .read(cx)
                .accepts_cloud_attempt(&failed.project, failed.attempt)
        {
            let project = failed.project;
            let failure = failed.failure;
            let present = failure.code != "workspace-hours-exhausted"
                || self.current_cloud_action(&project, failed.action_generation, cx);
            // A link's conversation is not shown in a project that failed.
            self.session.project.update(cx, |p, _| {
                if p.record
                    .pending_agent_session
                    .as_ref()
                    .is_some_and(|(pending, _)| *pending == project)
                {
                    p.record.pending_agent_session = None;
                }
                if p.record.pending_new_hosted_chat.as_deref() == Some(project.as_str()) {
                    p.record.pending_new_hosted_chat = None;
                }
            });
            let reason = failure_sentence(failure.code, failure.reason);
            self.explorer
                .session
                .update(cx, |e, cx| e.fail_switch(&project, reason.clone(), cx));
            self.agent
                .launcher
                .update(cx, |l, cx| l.fail_cloud_switch(&project, crate::app::agent_bench::CloudFailure { code: failure.code, message: reason }, cx));
            if present {
                self.cloud
                    .update(cx, |c, cx| c.show_recovery(project, failure, cx));
            }
        }
        // `finishInterceptedClose`: a close a document could not finish
        // asks whether to keep the window or close anyway, instead of the
        // error.
        if pumped.close_refused {
            if !self
                .dialogs
                .read(cx)
                .iter()
                .any(|m| matches!(m, Modal::CloseAnyway))
            {
                self.open_modal(Modal::CloseAnyway, cx);
            }
            self.focus_dialogs(window, cx);
        }
        let explorer = self.explorer.session.clone();
        for (owner, outcome) in pumped.operations {
            explorer.update(cx, |e, cx| e.finish_op(&owner, outcome, cx));
        }
        for project_id in pumped.lost_cloud_projects {
            self.agent
                .launcher
                .update(cx, |l, cx| l.mark_cloud_compute_sleeping(&project_id, cx));
        }
        for failed in pumped.failed_prewarms {
            if !self
                .agent
                .launcher
                .read(cx)
                .accepts_cloud_attempt(&failed.project, failed.attempt)
            {
                continue;
            }
            let project = failed.project;
            if !crate::features::cloud::account::broker_and_binding(cx).is_some_and(|(_, b)| {
                crate::documents::AuthorityKey::from_binding(&b) == failed.authority
            }) {
                continue;
            }
            let failure = failed.failure;
            let reason = failure_sentence(failure.code, failure.reason);
            let handled = self
                .agent
                .launcher
                .update(cx, |l, cx| l.fail_cloud_prewarm(&project, crate::app::agent_bench::CloudFailure { code: failure.code, message: reason }, cx));
            // Only a current submit or the foreground boot sheet is actionable.
            // Neither grants permission to start compute or send the draft again.
            if handled
                && failure.code == "workspace-hours-exhausted"
                && (self.current_cloud_action(&project, failed.action_generation, cx)
                    || self
                        .agent
                        .new_machine
                        .read(cx)
                        .foreground_boot(&project, cx))
                && crate::features::cloud::owner_of(&project, cx).is_some()
            {
                self.open_capacity_billing(
                    crate::features::settings::BillingIntent::Hours(project),
                    cx,
                );
            }
        }
        for (ws, nodes) in pumped.prewarmed {
            if !self.file_mode() {
                explorer.update(cx, |e, _| e.seed_retained(&ws, nodes));
                if self.is_agent_view(cx) {
                    self.agent.enter_workspace(&ws, true, cx);
                }
            }
        }
        if let Some((ws, nodes)) = pumped.entered {
            // What the right side opened for itself never moves the chat. A chat
            // with no folder yet can still take one on its own computer.
            if let Some(target) = ws.target()
                && (self
                    .sidebar
                    .update(cx, |s, cx| s.folder_entered(&target, cx))
                    || (self.active_context(cx).workspace().is_none()
                        && self.agent.sessions.read(cx).active_machine() == target.machine()))
            {
                self.agent
                    .sessions
                    .update(cx, |s, cx| s.browse_workspace(target, cx));
            }
            let chat_here = self.sidebar.read(cx).own_place(cx).is_none()
                || ws.target().as_ref() == self.active_context(cx).workspace();
            if let Some(root) = ws.local_root() {
                self.finish_import_opening(root, true, cx);
            }
            self.editor.update(cx, |e, cx| e.cancel_gestures(cx));
            if !self.file_mode() {
                explorer.update(cx, |e, cx| e.load_workspace(ws.clone(), nodes, cx));
                self.sync_cloud_home_previews(cx);
                if let Some(target) = ws.target() {
                    self.settle_linked_file(&target, cx);
                }
            }
            // A lone file has no Git or Terminal; an HTML file window binds its
            // parent folder only for the on-demand Local Agent Chat drawer.
            if !self.file_mode() {
                let hosted = ws.agent_target().map(|t| t.project.clone());
                if let Some(root) = ws.local_root() {
                    self.context.set_local_root(root.to_owned(), cx);
                }
                if chat_here || ws.local_root().is_none() {
                    self.agent.enter_workspace(&ws, self.is_agent_view(cx), cx);
                }
                self.sidebar.update(cx, |s, cx| s.enter(hosted, cx));
                if let Some(entered_root) = ws.local_root() {
                    let entered_canon =
                        crate::platform::paths::canonical_user_path_or_self(entered_root);
                    let matched = self.session.project.update(cx, |p, _| {
                        let same = p.record.pending_agent_start.as_ref().is_some_and(|s| {
                            let target =
                                crate::platform::paths::canonical_user_path_or_self(&s.root);
                            target == entered_canon
                        });
                        if same {
                            p.record.pending_agent_start.take()
                        } else {
                            None
                        }
                    });
                    if let Some(start) = matched {
                        let runtime_id = start.runtime_id.clone();
                        self.prefs.store.update(cx, |store, cx| {
                            store.change(
                                |prefs| {
                                    prefs.agent_routing =
                                        prefs.agent_routing.select_runtime(Some(&runtime_id));
                                },
                                cx,
                            )
                        });
                        self.sidebar
                            .update(cx, |s, cx| s.reveal_agent_in_files_view(cx));
                        self.agent
                            .launch_agent_start(&start.runtime_id, &start.prompt, window, cx);
                    }
                }
            } else if self.file.as_ref().is_some_and(|f| f.read(cx).is_html())
                && let Some(root) = ws.local_root()
            {
                let root = root.to_path_buf();
                self.explorer
                    .view
                    .update(cx, |e, cx| e.set_embedded_under_header(false, cx));
                self.editor
                    .update(cx, |e, cx| e.set_embedded_under_header(false, cx));
                self.agent.enter_file_mode(root, cx);
                self.sidebar.update(cx, |s, cx| s.enter_file_mode(cx));
            }
            self.close_modal(|m| matches!(m, Modal::Error(_)), cx);
            let root = ws.local_root().map(PathBuf::from);
            let hosted = self.hosted_project(cx);
            // A link's conversation opens in the Project it named, once that
            // Project is in.
            let (session, start_team_chat) = self.session.project.update(cx, |p, _| {
                let session = match (p.record.pending_agent_session.take(), hosted.as_deref()) {
                    (Some((project, session)), Some(open)) if project == open => Some(session),
                    _ => None,
                };
                let start_team_chat = matches!(
                    (p.record.pending_new_hosted_chat.take(), hosted.as_deref()),
                    (Some(project), Some(open)) if project == open
                );
                (session, start_team_chat)
            });
            if let Some(session) = session {
                self.sidebar
                    .update(cx, |s, cx| s.reveal_agent_in_files_view(cx));
                self.agent.open_hosted_session(session, window, cx);
            } else if start_team_chat {
                self.agent.sessions.update(cx, |s, cx| {
                    s.new_hosted_team_chat(hosted.as_deref(), window, cx)
                });
            } else if let Some(open) = hosted.as_deref() {
                self.agent
                    .launcher
                    .update(cx, |l, cx| l.flush_pending_cloud_prompt(open, window, cx));
            }
            let cloud_identity = hosted
                .as_deref()
                .map(|pid| self.resolve_cloud_computer_identity(pid, cx));
            self.dialogs.update(cx, |d, cx| {
                d.set_root(root, cx);
                d.set_cloud_project(hosted, cx);
                let (label, identity) = match cloud_identity {
                    Some((l, id)) => (Some(l), Some(id)),
                    None => (None, None),
                };
                d.set_cloud_computer_identity(label, identity, cx);
            });
            if let Some((kind, parent)) = self
                .session
                .project
                .update(cx, |p, _| p.record.pending_create.take())
            {
                self.start_create(kind, parent, window, cx);
            }
        }
        if let Some((path, result)) = pumped.children {
            explorer.update(cx, |e, cx| e.children_loaded(&path, result, cx));
        }
        if let Some(relative) = pumped.revealed {
            explorer.update(cx, |e, cx| e.reveal(&relative, cx));
        }
    }
    /// The Documents error shows above the dialogs while it is set; a file
    /// of a folder that can't be opened now says so.
    pub(in crate::app) fn sync_dialog_status(&mut self, cx: &mut Context<Self>) {
        let files = &self.files(cx);
        let status = files.error.clone().filter(|_| !files.cloud_conflict());
        let can_retry = files.can_retry_operation();
        let status = status.map(|error| self.home.update(cx, |h, cx| h.file_error(error, cx)));
        self.dialogs
            .update(cx, |d, cx| d.set_status(status, can_retry, cx));
        let creating = self
            .dialogs
            .read(cx)
            .creating_entry()
            .map(|(parent, entry)| (parent.to_path_buf(), entry))
            .or_else(|| {
                self.session
                    .project
                    .read(cx)
                    .record
                    .pending_create
                    .as_ref()
                    .map(|(entry, parent)| (parent.clone(), *entry))
            });
        self.explorer
            .session
            .update(cx, |e, cx| e.set_creating(creating, cx));
    }
    /// A close in flight finishes once no entry is being created, the
    /// preferences drained and the account can let go; the window then
    /// retires its tasks and leaves.
    pub(in crate::app) fn finish_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialogs.read(cx).creating(cx) {
            return;
        }
        if !self.prefs.store.read(cx).drained() {
            if let Some(error) = self.prefs.store.read(cx).error.clone() {
                self.show_error(error, cx);
                self.session.docs.update(cx, |d, _| d.cancel_quit());
                windows::cancel_quit(cx);
                self.sync_editor(window, cx);
            }
            return;
        }
        // The account owner is process-wide: only the app's end drains
        // it; closing one of several windows (or, on macOS, the last
        // one) leaves it running.
        if windows::count(cx) <= 1 && windows::last_close_quits(cx) {
            match crate::features::cloud::account::prepare_close(cx) {
                Ok(true) => {}
                Ok(false) => return,
                Err(error) => {
                    self.session.docs.update(cx, |d, _| d.cancel_quit());
                    windows::cancel_quit(cx);
                    self.sync_editor(window, cx);
                    self.show_error(error.to_string(), cx);
                    return;
                }
            }
        }
        self.agent.shutdown(cx);
        // Window retirement blocks new editor allocations and waits for
        // this window's admitted tasks to confirm their exit.
        let scheduler = crate::platform::tasks::Scheduler::global();
        let _hold = scheduler.hold_admission();
        let _ = scheduler.retire(&self.session.key, None, None);
        windows::unregister(window.window_handle(), cx);
        window.remove_window();
    }
    /// The file's folder is the window's root; only the file shows, and it
    /// saves as it is edited. A file that is gone or too large is never read
    /// (nor one `hold` keeps loading).
    pub(in crate::app) fn bind_file(
        &mut self,
        file: file_mode::FileTarget,
        hold: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session.docs.update(cx, |d, _| d.file_window = true);
        self.session.project.update(cx, |p, _| p.file_window = true);
        self.panes.update(cx, |p, cx| p.configure_file_mode(cx));
        self.agent
            .bench
            .update(cx, |b, cx| b.set_top_chrome(None, cx));
        if file.is_html() {
            let root = file.root.clone();
            self.explorer
                .view
                .update(cx, |e, cx| e.set_embedded_under_header(false, cx));
            self.editor
                .update(cx, |e, cx| e.set_embedded_under_header(false, cx));
            self.agent.enter_file_mode(root, cx);
            self.sidebar.update(cx, |s, cx| s.enter_file_mode(cx));
        }
        if file.admission == file_mode::Admission::Readable && !hold {
            self.session.project.update(cx, |p, _| {
                p.record.open_first = Some(PathBuf::from(&file.name))
            });
            let path = file.path.clone();
            self.session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenSingleFile(path)));
        }
        let (docs, editor, prefs, agent_bench, agent_launcher, sidebar, panes) = (
            self.session.docs.clone(),
            self.editor.clone(),
            self.prefs.store.clone(),
            self.agent.bench.clone(),
            self.agent.launcher.clone(),
            self.sidebar.clone(),
            self.panes.clone(),
        );
        let file = cx.new(|cx| {
            file_mode::FileWindow::new(
                file,
                docs,
                editor,
                prefs,
                agent_bench,
                agent_launcher,
                sidebar,
                panes,
                window,
                cx,
            )
        });
        cx.observe(&file, |_, _, cx| cx.notify()).detach();
        self.file = Some(file);
    }
    /// The other computer's folder on screen hands its tools what that
    /// computer allows now; leaving it closes them.
    pub(in crate::app) fn sync_computer_tools(&mut self, cx: &mut Context<Self>) {
        let target = self
            .session
            .project
            .read(cx)
            .device(cx)
            .as_ref()
            .and_then(|remote| crate::features::computers::current(cx)?.tools_target(remote));
        let gone = target.is_none();
        if gone {
            self.sidebar.update(cx, |s, cx| s.leave_computer_tools(cx));
        }
        self.context
            .computer_tools
            .update(cx, |h, cx| h.set_target(target, cx));
    }
    pub(in crate::app) fn sync_session_view(&mut self, cx: &mut Context<Self>) {
        let files = &self.files(cx);
        let home = self.home_visible(cx);
        let view = session::SessionView {
            home,
            // The IDE space's menu lists this space's projects, so it keeps
            // the shared project list fresh as the Homepage does.
            listing: home
                || (!self.is_agent_view(cx)
                    && self.chrome.read(cx).popover == Some(Popover::Place)),
            workspace: files.workspace.is_some(),
            root: self.workspace_root(cx),
            busy: self.session.project.read(cx).picking
                || files.busy()
                || files.folder_busy
                || files.cloud_opening().is_some(),
            cloud_opening: files.cloud_opening().is_some(),
            restoring: self.restoring(cx),
            name: self.session.project.read(cx).record.name.clone(),
            cloud_project: self.session.project.read(cx).record.cloud.clone(),
            hosted: self.hosted_project(cx),
            device: self.session.project.read(cx).device(cx),
            opening: self.opening(cx),
            file_mode: self.file_mode(),
            home_requested: !self.is_agent_view(cx) && self.session.project.read(cx).home,
            entries: self.session.project.read(cx).record.entries,
            fixture: self.session.project.read(cx).record.fixture,
        };
        self.sync_computer_tools(cx);
        self.home
            .update(cx, |h, cx| h.set_session(view.clone(), cx));
        self.chrome
            .update(cx, |c, cx| c.set_session(view.clone(), cx));
        let hosted_id = view.hosted.clone();
        let opening_cloud = view
            .cloud_opening
            .then(|| view.cloud_project.clone())
            .flatten();
        let active_cloud_name = hosted_id
            .as_ref()
            .map(|_| view.name.clone())
            .filter(|n| !n.trim().is_empty());
        self.agent.sidebar.update(cx, |s, cx| {
            s.set_active_cloud_name(active_cloud_name, cx)
        });
        let sidebar_hosted = if self.is_agent_view(cx) {
            match self.sidebar.read(cx).place(cx) {
                Some((_, Some(folder))) => folder.cloud_project().map(str::to_owned),
                Some(_) if self.sidebar.read(cx).own_place(cx).is_some() => None,
                _ => hosted_id.or_else(|| opening_cloud.clone()),
            }
        } else {
            hosted_id
        };
        self.sidebar
            .update(cx, |s, cx| s.set_window_context(home, sidebar_hosted, cx));
        let popover = self.chrome.read(cx).popover;
        let drawer_project = self.sidebar.read(cx).hosted_project(cx);
        let sandbox = (!home && !self.file_mode())
            .then(|| self.files(cx).workspace.as_ref()?.sandbox_target())
            .flatten()
            .filter(|t| !self.is_agent_view(cx) || drawer_project == Some(t.project_id()));
        // Computer Mode: a local workspace may be one of this computer's
        // computers, whose screen the window shows.
        let local = (!home
            && !self.file_mode()
            && drawer_project.is_none()
            && sandbox.is_none()
            && view.device.is_none())
        .then(|| view.root.clone())
        .flatten();
        // The screen of the computer in view is not the workspace's to choose.
        let in_overview = self.agent.overview.open() || self.computers_shown(cx);
        // A Home monitor can arrive before its file workspace. Until the
        // matching descriptor arrives, don't swap it for a cold/previous one.
        let screen = self.cloud.read(cx).screen.read(cx);
        let keep_monitor = self.is_agent_view(cx)
            && self.sidebar.read(cx).viewing_screen(cx)
            && screen.is_shown(cx)
            && sandbox.is_none()
            && drawer_project.is_some()
            && screen.bound_machine().as_ref() == Some(self.active_context(cx).machine());
        self.cloud.update(cx, |c, cx| {
            c.set_session(view, cx);
            c.set_popover(popover, cx);
            if !in_overview && !keep_monitor {
                c.set_screen_target(sandbox, cx);
                c.set_screen_local(local, cx);
            }
        });
        self.guard_cloud_history(cx);
    }

    /// What the Explorer shows of the shell (`Host`), handed over when it
    /// changes: a document opens or closes, the folder picker opens, a pane
    /// opens or closes, the window resizes. The frame is the Explorer's open
    /// plane, which it keeps while its frame moves.
    pub(in crate::app) fn push_explorer_host(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let size = window.viewport_size();
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let rail = self.active_rail_width(cx);
        let screen_active = self.cloud.read(cx).screen_shown(cx);
        let panes = self.panes.read(cx);
        let (frame, open) = if self.is_agent_view(cx) {
            let mut frame = panes.open_plane(Side::End, w, h, rail);
            let header = self.sidebar.read(cx).header_height(cx);
            frame.y += header;
            frame.h = (frame.h - header).max(0.);
            (frame, self.right_shows(Surface::Files, cx))
        } else {
            (
                panes.open_plane(Side::Start, w, h, rail),
                panes.explorer().open,
            )
        };
        let host = Host {
            frame,
            open,
            opened: (!screen_active)
                .then(|| {
                    self.files(cx)
                        .opened()
                        .map(|(_, relative)| relative.to_path_buf())
                })
                .flatten(),
            open_resources: self.files(cx).open_paths(),
            documents_busy: self.files(cx).busy(),
            folder_busy: self.files(cx).folder_busy,
            picking: self.session.project.read(cx).picking,
            screen_active,
        };
        self.explorer
            .view
            .update(cx, |explorer, cx| explorer.set_host(host, cx));
    }
    /// Store the committed pane layout (`setExplorerWidth`,
    /// `setSidebarCollapsed`, `setRightSidebarWidth`).
    pub(in crate::app) fn persist_panes(
        &mut self,
        change: crate::app::panes::PaneChange,
        cx: &mut Context<Self>,
    ) {
        use crate::app::panes::{PaneChange, Side};
        if self.file_mode() {
            return;
        }
        let stored = self.panes.read(cx).stored();
        self.prefs.store.update(cx, |store, cx| {
            store.change(
                |p| match change {
                    PaneChange::Toggle => p.sidebar_collapsed = stored.explorer_collapsed,
                    PaneChange::Resize(Side::Start) => {
                        p.sidebar_collapsed = stored.explorer_collapsed;
                        p.explorer_width = Some(stored.explorer_width);
                    }
                    PaneChange::Resize(Side::End) if p.workspace_view == WorkspaceView::Agent => {
                        p.ade_drawer_width = Some(stored.right_width);
                    }
                    PaneChange::Resize(Side::End) => p.right_sidebar_width = stored.right_width,
                },
                cx,
            )
        });
    }
}

/// What a person reads about a failed Cloud opening: the product's sentence
/// for its code (`cloud.message.workspace-access-denied`), not the allowlisted
/// diagnostic beside it (`workbench_access_denied`). A code with no sentence
/// falls back to the diagnostic.
fn failure_sentence(code: &str, reason: Option<&str>) -> String {
    let key = format!("cloud.message.{code}");
    let message = crate::localization::t(&key);
    if message == key {
        reason.unwrap_or(code).to_owned()
    } else {
        message.to_owned()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/command/pump.rs"]
mod unit_tests;
