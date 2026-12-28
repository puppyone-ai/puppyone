//! One transfer entity per window. A dialog captures the admitted
//! workspace and resource at click time, never the current selection at reply.
use super::{
    agent_sidebar::AgentSidebar,
    cloud_authority,
    explorer::ExplorerSession,
    right_sidebar::{FilesBrowser, RightSidebar},
    session::DocumentSession,
    sessions::Machine,
};
use po_client::{
    cloud_access::account::Cancellation,
    application::computers::cloud::project::CloudProject,
    server_access::files as device,
    application::computers::WorkspaceTarget,
};
use crate::{
    features::{cloud::account, computers},
    localization::t as tr,
    model::Node,
    workspace::{
        Error, ErrorKind, ResourceId, Result, Workspace,
        transfer::{File, MAX_BYTES},
    },
};
use gpui::{prelude::*, *};
use std::{path::PathBuf, sync::Arc, time::Duration};
mod destinations;
mod picker;
mod view;
use picker::Picker;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Download,
    Upload,
    UploadFolder,
    Copy,
    Move,
}
impl Action {
    fn uploading(self) -> bool {
        matches!(self, Self::Upload | Self::UploadFolder)
    }

    pub(super) fn label(self) -> &'static str {
        tr(match self {
            Self::Download => "ade.transfer.download",
            Self::Upload => "ade.transfer.upload",
            Self::UploadFolder => "ade.transfer.uploadFolder",
            Self::Copy => "ade.transfer.copy",
            Self::Move => "ade.transfer.move",
        })
    }
    fn confirm(self) -> &'static str {
        tr(match self {
            Self::Move => "ade.transfer.moveHere",
            Self::Copy => "ade.transfer.copyHere",
            Self::Download => "ade.transfer.saveHere",
            Self::UploadFolder => "ade.transfer.uploadFolder",
            Self::Upload => "ade.transfer.upload",
        })
    }
}

pub(super) struct Transfers {
    session: Entity<ExplorerSession>,
    docs: Entity<DocumentSession>,
    sidebar: Entity<AgentSidebar>,
    browser: Entity<FilesBrowser>,
    transfer: Option<Panel>,
}

pub(super) struct Failure(pub &'static str);
impl EventEmitter<Failure> for Transfers {}

struct Panel {
    // A Cloud workspace inherits this cancellation. Confirming dismisses
    // the picker, but the destination must stay live through publication.
    cancel: Cancellation,
    folder: bool,
    ws: Arc<Workspace>,
    path: PathBuf,
    action: Action,
    account: Option<String>,
    stage: Stage,
}

enum Stage {
    Choose(Box<Picker>),
    Native,
    Running,
    Done(Option<PathBuf>, Task<()>),
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Panel {
    fn active(&self, session: &ExplorerSession, cx: &App) -> bool {
        self.account == cloud_authority::account_key(cx)
            && session
                .workspace()
                .is_some_and(|ws| Arc::ptr_eq(ws, &self.ws))
            && !session.busy()
            && !self.ws.lost()
    }
}

impl Transfers {
    pub(super) fn attach(
        session: &Entity<ExplorerSession>,
        docs: &Entity<DocumentSession>,
        sidebar: &Entity<AgentSidebar>,
        drawer: &Entity<RightSidebar>,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| Self {
            session: session.clone(),
            docs: docs.clone(),
            sidebar: sidebar.clone(),
            browser: drawer.read(cx).files_presentation(cx),
            transfer: None,
        })
    }

    pub(super) fn choosing(&self) -> bool {
        matches!(
            self.transfer.as_ref().map(|p| &p.stage),
            Some(Stage::Choose(_) | Stage::Native)
        )
    }

    #[cfg(test)]
    pub(super) fn idle(&self) -> bool {
        self.transfer.is_none()
    }

    pub(super) fn start_transfer(
        &mut self,
        action: Action,
        id: &ResourceId,
        cx: &mut Context<Self>,
    ) {
        if self
            .transfer
            .as_ref()
            .is_some_and(|p| !matches!(p.stage, Stage::Done(..)))
        {
            return;
        }
        let session = self.session.read(cx);
        let Some(ws) = session.workspace().cloned() else {
            return;
        };
        let path = id.path.as_path().to_owned();
        if (!action.uploading() && path.file_name().is_none())
            || session.busy()
            || ws.resource_id(&path).as_ref() != Ok(id)
            || ws.lost()
        {
            self.transfer_error(tr("ade.transfer.changed"), cx);
            return;
        }
        let caps = ws.capabilities();
        if !(match action {
            Action::Upload | Action::UploadFolder => caps.create && caps.write,
            Action::Download => caps.read && ws.local_root().is_none(),
            Action::Move => caps.move_entry || ws.can_move_out(),
            Action::Copy => caps.read,
        }) {
            self.transfer_error(tr("ade.transfer.unavailable"), cx);
            return;
        }
        let too_large = !action.uploading()
            && session
                .tree()
                .find(&path)
                .and_then(|n| n.size)
                .is_some_and(|size| size > MAX_BYTES);
        if too_large && action != Action::Move {
            self.transfer_error(tr("ade.transfer.large"), cx);
            return;
        }
        let folder =
            action == Action::UploadFolder || (!action.uploading() && session.is_folder(&path));
        let stage = match action {
            Action::Download | Action::Upload | Action::UploadFolder => Stage::Native,
            Action::Copy | Action::Move => Stage::Choose(Box::new(Picker::new(
                self.sidebar.read(cx).transfer_machines(cx),
                self.browser.read(cx).view_mode(cx),
                &ws,
                action,
                too_large,
                folder,
                cx,
            ))),
        };
        self.transfer = Some(Panel {
            cancel: Cancellation::default(),
            folder,
            ws,
            path,
            action,
            account: cloud_authority::account_key(cx),
            stage,
        });
        if matches!(
            action,
            Action::Download | Action::Upload | Action::UploadFolder
        ) {
            self.pick_native(cx);
        }
        cx.notify();
    }

    fn pick_native(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = &mut self.transfer else {
            return;
        };
        let action = panel.action;
        panel.stage = Stage::Native;
        if action == Action::Download && !panel.folder {
            let Some(name) = panel.path.file_name().and_then(|n| n.to_str()) else {
                self.transfer_error(tr("ade.transfer.failed"), cx);
                return;
            };
            let prompt = cx.prompt_for_new_path(&crate::platform::paths::home_dir(), Some(name));
            cx.spawn(async move |this, cx| {
                let choice = prompt.await.ok().and_then(|p| p.ok());
                let _ = this.update(cx, |s, cx| s.native_result(choice, cx));
            })
            .detach();
        } else {
            let upload = action == Action::Upload;
            let prompt = cx.prompt_for_paths(PathPromptOptions {
                files: upload,
                directories: !upload,
                multiple: false,
                prompt: Some(action.confirm().into()),
            });
            cx.spawn(async move |this, cx| {
                let choice = prompt
                    .await
                    .ok()
                    .and_then(|p| p.ok())
                    .map(|p| p.and_then(|mut paths| paths.pop()));
                let _ = this.update(cx, |s, cx| s.native_result(choice, cx));
            })
            .detach();
        }
        cx.notify();
    }

    fn native_result(&mut self, choice: Option<Option<PathBuf>>, cx: &mut Context<Self>) {
        let Some(panel) = &self.transfer else { return };
        if !matches!(panel.stage, Stage::Native) {
            return;
        }
        let Some(choice) = choice else {
            self.transfer_error(tr("ade.transfer.failed"), cx);
            return;
        };
        let Some(picked) = choice else {
            self.transfer = None;
            cx.notify();
            return;
        };
        if panel.action.uploading() {
            let Some(name) = picked.file_name() else {
                self.transfer_error(tr("ade.transfer.failed"), cx);
                return;
            };
            let path = panel.path.join(name);
            let dest = panel.ws.transfer_file(&path);
            self.dispatch_transfer(Ok(File::picked(picked)), dest, None, Some(path), cx);
            return;
        }
        if panel.action != Action::Download
            && let Some(root) = panel.ws.local_root()
            && let Ok(folder) = picked.strip_prefix(root)
        {
            self.choose_folder(panel.ws.clone(), folder.to_owned(), cx);
            return;
        }
        let dest = if panel.action == Action::Download && !panel.folder {
            picked
        } else {
            picked.join(panel.path.file_name().expect("file"))
        };
        self.dispatch_transfer(
            panel.ws.transfer_file(&panel.path),
            Ok(File::picked(dest.clone())),
            Some(dest),
            None,
            cx,
        );
    }

    fn choose_folder(&mut self, dest: Arc<Workspace>, folder: PathBuf, cx: &mut Context<Self>) {
        let Some(panel) = &self.transfer else { return };
        if !panel.active(self.session.read(cx), cx) {
            self.transfer_error(tr("ade.transfer.changed"), cx);
            return;
        }
        if panel.action == Action::Move && Arc::ptr_eq(&dest, &panel.ws) {
            if panel.path.parent() == Some(&folder) {
                self.transfer_error(tr("ade.transfer.exists"), cx);
                return;
            }
            let path = panel.path.clone();
            self.transfer = None;
            self.session
                .update(cx, |s, cx| s.move_into(&[path], &folder, cx));
            cx.notify();
            return;
        }
        let path = folder.join(panel.path.file_name().expect("file"));
        let reveal = dest.local_root().map(|root| root.join(&path));
        self.dispatch_transfer(
            panel.ws.transfer_file(&panel.path),
            dest.transfer_file(&path),
            reveal,
            Arc::ptr_eq(&dest, &panel.ws).then_some(path),
            cx,
        );
    }

    fn safe_to_remove(&self, panel: &Panel, cx: &App) -> bool {
        let docs = self.docs.read(cx);
        !docs.is_quitting()
            && !docs.is_preparing()
            && !docs
                .retained_slots()
                .into_iter()
                .filter_map(|slot| docs.slot(slot))
                .any(|doc| {
                    doc.workspace
                        .as_ref()
                        .is_some_and(|ws| Arc::ptr_eq(ws, &panel.ws))
                        && doc.opened().is_some_and(|(_, path)| {
                            path == panel.path || (panel.folder && path.starts_with(&panel.path))
                        })
                        && (doc.dirty
                            || doc.saving()
                            || doc.busy()
                            || doc.has_unflushable_draft()
                            || doc.cloud_conflict())
                })
    }

    fn dispatch_transfer(
        &mut self,
        source: Result<File>,
        target: Result<File>,
        reveal: Option<PathBuf>,
        destination_entry: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = &self.transfer else { return };
        let moving = panel.action == Action::Move;
        let folder = panel.folder;
        if !panel.active(self.session.read(cx), cx) || (moving && !self.safe_to_remove(panel, cx)) {
            self.transfer_error(tr("ade.transfer.changed"), cx);
            return;
        }
        self.transfer.as_mut().unwrap().stage = Stage::Running;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    if folder {
                        source?.transfer_folder(target?, moving)
                    } else if moving {
                        source?.begin_move(target?).map(Some)
                    } else {
                        source?.copy_to(target?).map(|_| None)
                    }
                })
                .await;
            let result = match result {
                Err(error) => Err(transfer_error(&error)),
                Ok(None) => Ok(()),
                Ok(Some(pending)) => {
                    let ready = this
                        .update(cx, |s, cx| {
                            s.transfer.as_ref().is_some_and(|p| {
                                p.active(s.session.read(cx), cx)
                                    && matches!(p.stage, Stage::Running)
                                    && s.safe_to_remove(p, cx)
                            })
                        })
                        .unwrap_or(false);
                    if !ready {
                        Err(tr("ade.transfer.retained"))
                    } else {
                        cx.background_spawn(async move { pending.finish() })
                            .await
                            .map_err(|error| {
                                if folder || error.kind == ErrorKind::OutcomeUnknown {
                                    tr("ade.transfer.removeUnknown")
                                } else {
                                    tr("ade.transfer.retained")
                                }
                            })
                    }
                }
            };
            let _ = this.update(cx, |s, cx| {
                let Some(panel) = s.transfer.as_mut() else {
                    return;
                };
                let changed = if moving {
                    Some(&panel.path)
                } else {
                    destination_entry.as_ref()
                };
                if let Some(path) = changed
                    && s.session
                        .read(cx)
                        .workspace()
                        .is_some_and(|ws| Arc::ptr_eq(ws, &panel.ws))
                {
                    s.session
                        .update(cx, |session, cx| session.refresh_entry(path, cx));
                }
                if let Err(message) = result {
                    s.transfer_error(message, cx);
                } else {
                    let timeout = cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(Duration::from_secs(5)).await;
                        let _ = this.update(cx, |s, cx| {
                            s.transfer = None;
                            cx.notify();
                        });
                    });
                    panel.stage = Stage::Done(reveal, timeout);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn transfer_error(&mut self, message: &'static str, cx: &mut Context<Self>) {
        self.transfer = None;
        cx.emit(Failure(message));
        cx.notify();
    }
}

fn transfer_error(error: &Error) -> &'static str {
    match error.kind {
        ErrorKind::AlreadyExists => tr("ade.transfer.exists"),
        ErrorKind::OutcomeUnknown => tr("ade.transfer.unknown"),
        ErrorKind::StaleLease | ErrorKind::ForeignResource => tr("ade.transfer.changed"),
        ErrorKind::PermissionDenied | ErrorKind::NotFound => tr("ade.transfer.unavailable"),
        _ if error.detail == tr("native.workspace.fileTooLarge") || error.detail == "too_large" => {
            tr("ade.transfer.large")
        }
        _ if error.detail == tr("native.workspace.moveIntoSelf") => {
            tr("native.workspace.moveIntoSelf")
        }
        _ if error.detail == "too_many_entries" => tr("ade.transfer.tooMany"),
        ErrorKind::Unsupported => tr("ade.transfer.unsupported"),
        _ => tr("ade.transfer.failed"),
    }
}
