//! The window's dialog layer: every dialog that takes the whole window, in
//! the order it opened. The top one answers Escape; while any is open the
//! editor and the Explorer's create commands are gated, and while a task
//! dialog (Settings, Help) is open the shell's other commands are held back.
//!
//! [`DialogLayer`] is an entity the shell paints above everything else. It
//! renders the window's own dialogs (the task dialogs, the create form, a
//! notice, the quit and close questions, the running sessions, a project
//! that could not open) and asks the shell to act on their buttons
//! ([`DialogEvent`]). A feature's dialog ([`Owned`]) is the feature's: it
//! hands the layer how to render it and how to dismiss it, and keeps its
//! state itself.
//!
//! The Documents error is not on the stack: it is live save status that
//! clears itself when a retry succeeds. The shell hands it over
//! ([`DialogLayer::set_status`]) and the layer shows it above every dialog
//! for as long as it is set.
mod builtin;
pub(in crate::app) mod phone_setup;
#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/component/po_app/app/dialogs/tests.rs"]
mod component_tests;
mod create_entry;
pub(super) mod question;
mod rename;

use super::Command;
use crate::features::create_new::CreateEntryDialog;
use crate::features::feedback::Feedback;
use crate::features::settings::{PreferencesStore, SettingsWorkspaceSurface};
use crate::localization::t as tr;
use crate::model::Node;
use crate::ui::components::ButtonVariant;
use crate::workspace::Workspace;
#[cfg(feature = "dev-capture")]
pub(crate) use builtin::{settings_dialog, task_backdrop};
use gpui::{prelude::*, *};
use std::{path::PathBuf, rc::Rc, sync::Arc};

/// The task dialogs share one slot: opening one replaces the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// `SettingsDialog`.
    Settings,
    /// Help & feedback; its drafts live in [`Feedback`].
    Feedback,
}

/// Which feature dialog an [`Owned`] dialog is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DialogKey {
    /// `DesktopNodeRenameDialog`: rename or change the type of an entry.
    Rename,
    /// The homepage's "Create a project".
    CreateProject,
    /// `AgentProjectStartDialog`: have one of this computer's Agents start a project.
    AgentStart,
    /// `TemplateImportCard`: a template store link and "Get a copy".
    TemplateImport,
    /// `OnboardingImportDialog`: clone a repository into a new project.
    ImportRepository,
    /// `ProjectEntryLauncherDialog`: create, open a folder, or import.
    ProjectEntry,
    /// `ProjectRowActions` rename: a folder's shown name or a Cloud
    /// project's name.
    RenameProject,
    /// `ProjectRowConfirmDialog`: unlink a folder or delete a Cloud project.
    ConfirmProject,
    /// `CloudLinkDisconnectDialog`: end the open folder's Cloud link.
    CloudDisconnect,
    /// `CloudWorkspaceRecovery` for a Cloud opening that failed.
    CloudRecovery,
    /// `CloudWorkspaceAgentsDialog`: who is in a hosted project.
    Agents,
    /// `SharedFoldersDialog`: a folder here, for my other computers.
    ComputerSharing,
    /// `CreateTeamDialog`: start a space.
    CreateSpace,
    /// ADE View's "New cloud machine" sheet (`ade-new-machine/v1.html`).
    NewCloudMachine,
    AddDevice,
    Billing,
    AppearancePicker,
    AccessDialog,
    /// `CloudSignInDialog`: explains what signing in unlocks before browser OAuth.
    SignIn,
    /// A project's folder that cannot be opened (`UnavailableProjectDialog`,
    /// the confirmation of a different folder).
    ProjectFolder,
    /// A viewer's question (`HtmlFolderAccessDialog`).
    Question,
    /// `GitOperationErrorDialog`: a Changes operation failed.
    GitFailure,
}

type RenderDialog = Rc<dyn Fn(Size<Pixels>, &mut Window, &mut App) -> AnyElement>;
type DismissDialog = Rc<dyn Fn(&mut Window, &mut App)>;

/// A feature's dialog on the layer: how to paint it in a window of a size,
/// and what Escape does. Its state is the feature's.
pub(super) struct Owned {
    pub key: DialogKey,
    render: RenderDialog,
    dismiss: DismissDialog,
}

pub(super) enum Modal {
    Task(Task),
    /// `DesktopCreateEntryDialog`: a new file or folder in the workspace.
    CreateEntry(Entity<CreateEntryDialog>),
    /// `ProjectNavigationFailure`: a local Project that could not open, and
    /// why; Retry opens it again.
    ProjectFailure {
        path: PathBuf,
        message: String,
    },
    /// Quit while Agent or terminal processes still run.
    ConfirmQuit,
    /// Some document changes could not be saved for a close.
    CloseAnyway,
    /// `createItemLifecycleManager`: running Agent/terminal hosts of this
    /// window, listed from the host budget (not from their tabs).
    Executions,
    /// A notice; a later one replaces it.
    Error(String),
    /// A feature's dialog.
    Owned(Owned),
}

/// What the layer asks of the shell.
pub(super) enum DialogEvent {
    Computer(crate::features::settings::ComputerAction),
    ReplayOnboarding,
    RequestSignIn,
    DesignStyle(PathBuf, String),
    /// A dialog's button: the shell runs the command.
    Command(Command),
    /// Settings › Other app imports: the import dialog.
    OpenImport,
    OpenSlack(String),
    /// Settings › Computer access: a shared folder's settings, over it.
    AddSharedFolder,
    FolderSharing {
        folder: String,
        name: String,
    },
    /// A dialog closed itself: the window takes the focus back.
    Closed,
    /// The create form made an entry in `workspace` (`nodes` is `parent`
    /// listed again).
    Created {
        workspace: Arc<Workspace>,
        parent: PathBuf,
        path: PathBuf,
        folder: bool,
        nodes: Result<Vec<Node>, String>,
    },
    /// The rename dialog's answer: `path` takes `name`.
    Rename {
        path: PathBuf,
        name: String,
    },
    /// A dialog's answer the shell shows as a notice.
    Error(String),
    /// Settings forgot a project (`onUnlinkWorkspace`).
    ForgetProject(PathBuf),
    /// Settings changed the model connections: Agents read them again.
    ModelConfigurationChanged,
    /// Settings › Computer updated a Cloud project's sandbox configuration.
    CloudSandboxChanged {
        project: String,
        sandbox: po_client::cloud_access::computers::sandbox::CloudSandbox,
    },
    /// Settings › Computer updated a Cloud Computer's composer banner.
    CloudComputerBannerChanged {
        project: String,
        banner: crate::ui::components::ComputerBanner,
    },
    /// Settings' scope switcher asked for a new space.
    CreateSpace,
}

pub(super) struct DialogLayer {
    /// Open dialogs, bottom to top.
    stack: Vec<Modal>,
    /// The layer's focus: dialogs keep the keyboard while they are open.
    focus: FocusHandle,
    /// `SettingsDialog`'s content, kept while it is closed.
    pub settings: Entity<SettingsWorkspaceSurface>,
    /// Help → Feedback (`DesktopHelpLauncher`), with its draft.
    pub feedback: Entity<Feedback>,
    /// This window's task owner (`ownerId`): whose running sessions show.
    owner: String,
    /// The Documents error, above every dialog.
    status: Option<String>,
    /// The failed file operation behind a notice can run again.
    can_retry: bool,
    /// An `Untitled` file is being made ([`DialogLayer::create_untitled`]): `(parent, kind)`.
    creating_untitled: Option<(PathBuf, crate::features::create_new::Entry)>,
}
impl EventEmitter<DialogEvent> for DialogLayer {}

impl DialogLayer {
    pub fn new(
        preferences: Entity<PreferencesStore>,
        owner: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let feedback = cx.new(|cx| Feedback::new(window, cx));
        // Its close button is the only way out; the draft is already gone.
        cx.subscribe(
            &feedback,
            |s, _, _: &crate::features::feedback::Close, cx| s.close_tasks(cx),
        )
        .detach();
        let settings = cx.new(|cx| SettingsWorkspaceSurface::new(preferences, window, cx));
        cx.observe(&settings, |s, _, cx| {
            if s.contains(DialogKey::Billing)
                || s.contains(DialogKey::AppearancePicker)
                || s.contains(DialogKey::AccessDialog)
            {
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&settings, |s, settings, event, cx| {
            use crate::features::settings::SettingsEvent;
            match event {
                SettingsEvent::AppearancePicker(true) => {
                    s.open_for(
                        DialogKey::AppearancePicker,
                        settings.downgrade(),
                        |s, _, w, cx| s.appearance_dialog(w, cx),
                        |s, _, _, cx| s.dismiss_appearance_picker(cx),
                        cx,
                    );
                }
                SettingsEvent::AppearancePicker(false) => {
                    s.close(DialogKey::AppearancePicker, cx);
                }
                SettingsEvent::AccessDialog(true) => {
                    s.open_for(
                        DialogKey::AccessDialog,
                        settings.downgrade(),
                        |s, _, w, cx| s.render_access_dialog(w, cx),
                        |s, _, _, cx| s.dismiss_access_dialog(cx),
                        cx,
                    );
                }
                SettingsEvent::AccessDialog(false) => {
                    s.close(DialogKey::AccessDialog, cx);
                }
                SettingsEvent::Billing(true) => {
                    s.open_for(
                        DialogKey::Billing,
                        settings.downgrade(),
                        |s, _, w, cx| s.billing_dialog(w, cx),
                        |s, _, _, cx| s.dismiss_billing(cx),
                        cx,
                    );
                }
                SettingsEvent::Billing(false) => {
                    s.close(DialogKey::Billing, cx);
                }
                SettingsEvent::ComparePlans => {
                    s.close(DialogKey::Billing, cx);
                    s.open(Modal::Task(Task::Settings), cx);
                }
                SettingsEvent::ReplayOnboarding => {
                    s.close_tasks(cx);
                    cx.emit(DialogEvent::ReplayOnboarding);
                }
                SettingsEvent::DesignStyle(path, prompt) => {
                    s.close_tasks(cx);
                    cx.emit(DialogEvent::DesignStyle(path.clone(), prompt.clone()));
                }
                SettingsEvent::Close => s.close_tasks(cx),
                SettingsEvent::ModelConfigurationChanged => {
                    cx.emit(DialogEvent::ModelConfigurationChanged)
                }
                SettingsEvent::ForgetProject(path) => {
                    s.close_tasks(cx);
                    cx.emit(DialogEvent::ForgetProject(path.clone()));
                }
                SettingsEvent::OpenSlack(id) => {
                    s.close_tasks(cx);
                    cx.emit(DialogEvent::OpenSlack(id.clone()));
                }
                SettingsEvent::OpenImport => {
                    s.close_tasks(cx);
                    cx.emit(DialogEvent::OpenImport);
                }
                SettingsEvent::RequestSignIn => cx.emit(DialogEvent::RequestSignIn),
                SettingsEvent::Computer(action) => {
                    use crate::features::settings::ComputerAction;
                    if matches!(
                        action,
                        ComputerAction::AddCloud
                            | ComputerAction::AddPersonal
                            | ComputerAction::DeleteCloud { .. }
                    ) {
                        s.close_tasks(cx);
                    }
                    cx.emit(DialogEvent::Computer(action.clone()));
                }
                SettingsEvent::AddSharedFolder => cx.emit(DialogEvent::AddSharedFolder),
                SettingsEvent::FolderSharing { folder, name } => {
                    cx.emit(DialogEvent::FolderSharing {
                        folder: folder.clone(),
                        name: name.clone(),
                    });
                }
                SettingsEvent::CloudSandboxChanged { project, sandbox } => {
                    cx.emit(DialogEvent::CloudSandboxChanged {
                        project: project.clone(),
                        sandbox: sandbox.clone(),
                    });
                }
                SettingsEvent::CloudComputerBannerChanged { project, banner } => {
                    cx.emit(DialogEvent::CloudComputerBannerChanged {
                        project: project.clone(),
                        banner: *banner,
                    });
                }
                // The window's dialog makes the space; once made, Settings
                // opens again on its Members.
                SettingsEvent::CreateSpace => {
                    s.close_tasks(cx);
                    cx.emit(DialogEvent::CreateSpace);
                }
            }
        })
        .detach();
        Self {
            stack: Vec::new(),
            focus: cx.focus_handle(),
            settings,
            feedback,
            owner,
            status: None,
            can_retry: false,
            creating_untitled: None,
        }
    }
    /// The layer's focus handle, for dialogs that trap the keyboard.
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    // ---------------------------------------------------------------- stack
    /// Opens `modal` on top. A task replaces the open task, an error the
    /// open error, a feature dialog the same feature dialog.
    pub fn open(&mut self, modal: Modal, cx: &mut Context<Self>) {
        match &modal {
            Modal::Task(_) => {
                self.remove(|m| matches!(m, Modal::Task(_)), cx);
            }
            Modal::Error(_) => {
                self.remove(|m| matches!(m, Modal::Error(_)), cx);
            }
            Modal::Owned(owned) => {
                let key = owned.key;
                self.close(key, cx);
            }
            _ => {}
        }
        self.stack.push(modal);
        cx.notify();
    }
    /// Opens a feature's dialog: `render` paints it, `dismiss` answers
    /// Escape.
    pub fn open_owned(
        &mut self,
        key: DialogKey,
        render: impl Fn(Size<Pixels>, &mut Window, &mut App) -> AnyElement + 'static,
        dismiss: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.open(
            Modal::Owned(Owned {
                key,
                render: Rc::new(render),
                dismiss: Rc::new(dismiss),
            }),
            cx,
        );
    }
    /// Opens `key` for `owner`, which keeps the dialog's state: `render`
    /// draws it from that state and `dismiss` answers Escape.
    pub fn open_for<T: 'static>(
        &mut self,
        key: DialogKey,
        owner: WeakEntity<T>,
        render: fn(&mut T, DialogKey, &mut Window, &mut Context<T>) -> AnyElement,
        dismiss: fn(&mut T, DialogKey, &mut Window, &mut Context<T>),
        cx: &mut Context<Self>,
    ) {
        let dismissed = owner.clone();
        self.open_owned(
            key,
            move |_, window, cx| {
                owner
                    .update(cx, |owner, cx| render(owner, key, window, cx))
                    .unwrap_or_else(|_| Empty.into_any_element())
            },
            move |window, cx| {
                let _ = dismissed.update(cx, |owner, cx| dismiss(owner, key, window, cx));
            },
            cx,
        );
    }
    /// Closes the topmost dialog that matches.
    pub fn remove(
        &mut self,
        matches: impl Fn(&Modal) -> bool,
        cx: &mut Context<Self>,
    ) -> Option<Modal> {
        let index = self.stack.iter().rposition(matches)?;
        cx.notify();
        Some(self.stack.remove(index))
    }
    /// Closes the feature dialog `key`; `false` when it was not open.
    pub fn close(&mut self, key: DialogKey, cx: &mut Context<Self>) -> bool {
        self.remove(|m| matches!(m, Modal::Owned(o) if o.key == key), cx)
            .is_some()
    }
    pub fn contains(&self, key: DialogKey) -> bool {
        self.stack
            .iter()
            .any(|m| matches!(m, Modal::Owned(o) if o.key == key))
    }
    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }
    /// Bottom to top, the order they paint in.
    pub fn iter(&self) -> impl Iterator<Item = &Modal> {
        self.stack.iter()
    }
    pub fn task(&self) -> Option<Task> {
        self.stack.iter().find_map(|m| match m {
            Modal::Task(task) => Some(*task),
            _ => None,
        })
    }
    pub fn create_form(&self) -> Option<&Entity<CreateEntryDialog>> {
        self.stack.iter().find_map(|m| match m {
            Modal::CreateEntry(form) => Some(form),
            _ => None,
        })
    }
    /// The project that could not open, while its failure shows.
    pub fn failed_project(&self) -> Option<PathBuf> {
        self.stack.iter().find_map(|m| match m {
            Modal::ProjectFailure { path, .. } => Some(path.clone()),
            _ => None,
        })
    }
    /// The project that could not open and why, while its failure shows.
    #[cfg(test)]
    pub fn project_failure(&self) -> Option<(PathBuf, String)> {
        self.stack.iter().find_map(|m| match m {
            Modal::ProjectFailure { path, message } => Some((path.clone(), message.clone())),
            _ => None,
        })
    }
    /// A notice over everything else; a later one replaces it.
    pub fn show_error(&mut self, error: impl Into<String>, cx: &mut Context<Self>) {
        self.open(Modal::Error(error.into()), cx);
    }
    /// Closes Settings or Help; Help's draft goes with it.
    pub fn close_tasks(&mut self, cx: &mut Context<Self>) {
        if self.close(DialogKey::AccessDialog, cx) {
            self.settings
                .update(cx, |s, cx| s.dismiss_access_dialog(cx));
        }
        if self.close(DialogKey::AppearancePicker, cx) {
            self.settings
                .update(cx, |s, cx| s.dismiss_appearance_picker(cx));
        }
        if self.task() == Some(Task::Feedback) {
            self.feedback.update(cx, |f, cx| f.reset(cx));
        }
        self.remove(|m| matches!(m, Modal::Task(_)), cx);
        cx.emit(DialogEvent::Closed);
    }
    /// Escape on the topmost dialog, each with its own cancel. Help →
    /// Feedback leaves only by its close button; creating an entry is not
    /// abandoned midway.
    pub fn dismiss_top(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let closed = match self.stack.last() {
            None | Some(Modal::Task(Task::Feedback)) => false,
            Some(Modal::Task(_)) => {
                self.close_tasks(cx);
                false
            }
            Some(Modal::CreateEntry(form)) => !form.read(cx).busy(),
            // Escape must cancel the application quit (including a pending
            // update restart), just like the explicit Keep working button.
            Some(Modal::CloseAnyway | Modal::ConfirmQuit) => {
                super::windows::cancel_quit(cx);
                true
            }
            Some(Modal::Executions | Modal::ProjectFailure { .. } | Modal::Error(_)) => true,
            Some(Modal::Owned(owned)) => {
                let dismiss = owned.dismiss.clone();
                // The owner may close it (or keep it while busy), once the
                // layer is free again.
                window.defer(cx, move |window, cx| dismiss(window, cx));
                false
            }
        };
        if closed {
            let refocus = matches!(self.stack.last(), Some(Modal::CreateEntry(_)));
            self.stack.pop();
            if refocus {
                cx.emit(DialogEvent::Closed);
            }
            cx.notify();
        }
    }

    /// The project root the Settings page reads (`Project` settings).
    pub fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        self.settings.update(cx, |s, cx| s.set_root(root, cx));
    }
    /// The hosted Cloud project the Settings page reads (`Computer` settings).
    pub fn set_cloud_project(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        self.settings
            .update(cx, |s, cx| s.set_cloud_project(project, cx));
    }
    /// Active Cloud Computer label & visual identity for Settings › Cloud Computer.
    pub fn set_cloud_computer_identity(
        &mut self,
        label: Option<String>,
        identity: Option<crate::ui::components::ComputerIdentity>,
        cx: &mut Context<Self>,
    ) {
        self.settings.update(cx, |s, cx| {
            s.set_cloud_computer_identity(label, identity, cx)
        });
    }
    /// The Documents error over everything (`None` when it cleared), and
    /// whether the failed file operation behind a notice can run again.
    pub fn set_status(&mut self, status: Option<String>, can_retry: bool, cx: &mut Context<Self>) {
        if self.status != status || self.can_retry != can_retry {
            self.status = status;
            self.can_retry = can_retry;
            cx.notify();
        }
    }
    /// The topmost feature dialog, while it is on top.
    pub fn top_key(&self) -> Option<DialogKey> {
        match self.stack.last() {
            Some(Modal::Owned(owned)) => Some(owned.key),
            _ => None,
        }
    }
}

impl Render for DialogLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.stack.is_empty() && self.status.is_none() {
            return div();
        }
        let size = window.viewport_size();
        let (w, h) = (f32::from(size.width), f32::from(size.height));
        let mut layers = Vec::with_capacity(self.stack.len() + 1);
        for modal in &self.stack {
            layers.push(match modal {
                Modal::Task(Task::Settings) => self.settings_view(w, h, cx).into_any_element(),
                Modal::Task(Task::Feedback) => self.feedback.clone().into_any_element(),
                Modal::CreateEntry(form) => self
                    .create_entry_view(form.clone(), w, h, cx)
                    .into_any_element(),
                Modal::ProjectFailure { message, .. } => {
                    self.project_failure_dialog(message, cx).into_any_element()
                }
                Modal::ConfirmQuit => self
                    .simple_modal(
                        tr("native.quit.title"),
                        tr("native.quit.detail"),
                        Command::CancelProcessQuit,
                        vec![
                            (
                                tr("native.quit.cancel"),
                                Command::CancelProcessQuit,
                                ButtonVariant::Secondary,
                            ),
                            (
                                tr("native.quit.confirm"),
                                Command::QuitWithProcesses,
                                ButtonVariant::SolidDanger,
                            ),
                        ],
                        cx,
                    )
                    .into_any_element(),
                Modal::CloseAnyway => self
                    .simple_modal(
                        tr("native.documentClose.message"),
                        tr("native.documentClose.detail"),
                        Command::KeepWindowOpen,
                        vec![
                            (
                                tr("native.documentClose.closeAnyway"),
                                Command::CloseAnyway,
                                ButtonVariant::Secondary,
                            ),
                            (
                                tr("native.documentClose.keepOpen"),
                                Command::KeepWindowOpen,
                                ButtonVariant::Solid,
                            ),
                        ],
                        cx,
                    )
                    .into_any_element(),
                Modal::Executions => self.executions_dialog(cx).into_any_element(),
                Modal::Error(message) => self.error_dialog(message, cx).into_any_element(),
                Modal::Owned(owned) => (owned.render)(size, window, cx),
            });
        }
        if let Some(message) = &self.status {
            layers.push(self.error_dialog(message, cx).into_any_element());
        }
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .children(layers)
    }
}
