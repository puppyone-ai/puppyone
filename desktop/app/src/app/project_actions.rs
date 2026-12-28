//! `ProjectRowActions` and `ProjectMenuHeader`: what can be done to one
//! project entry, and the dialogs behind it. A folder and its Cloud project
//! are two projects (ADR-001), so each menu speaks for its own entry: a
//! folder's menu leads with Copy path (the raw path is not printed), then
//! Rename, who can open it ([`super::audience`]) and Unlink (the files
//! stay); a Cloud project offers Rename and Delete, and only what this
//! account may do.
//!
//! [`ProjectActions`] is one entity per window: the Homepage's rows, the
//! project rail and the Header's project menu open it beside their entry.
//! It draws the menu, owns the rename and confirm dialogs (on the dialog
//! layer) and tells the window what changed ([`ActionsEvent`]).
use super::dialogs::{DialogKey, DialogLayer};
use crate::features::cloud::{CloudCatalog, Management};
use crate::features::settings::PreferencesStore;
use crate::localization::t as tr;
use crate::localization::tf;
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::AnchoredMenu;
use crate::ui::components::Button;
use crate::ui::components::ButtonVariant;
use crate::ui::components::Dialog;
use crate::ui::components::Menu;
use crate::ui::components::MenuItem;
use crate::ui::form_input::InputEvent;
use crate::ui::form_input::TextInput;
use gpui::{prelude::*, *};
use gpui_kit::base::{Disableable as _, v_flex};
use po_client::cloud_access::catalog::Item;
use std::path::PathBuf;

/// `PROJECT_ACTION_MENU_WIDTH`: compact width for Copy path, Rename,
/// `Move to ▸` and Unlink.
const MENU_WIDTH_LOCAL: f32 = 204.;
const MENU_WIDTH_CLOUD: f32 = 184.;
/// `PROJECT_NAME_MAX_LENGTH`.
const NAME_MAX_LOCAL: usize = 120;
const NAME_MAX_CLOUD: usize = 200;
/// `SIDEBAR_ACTION_MENU_GAP` and its viewport margin.
const MENU_GAP: f32 = 4.;
const MENU_MARGIN: f32 = 12.;
/// `PROJECT_ACTION_MENU_ESTIMATED_HEIGHT`.
const MENU_ESTIMATED_HEIGHT: f32 = 180.;

/// One entry's changes.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum Target {
    Local {
        path: PathBuf,
        name: String,
    },
    Cloud {
        project: String,
        name: String,
        rename: bool,
        delete: bool,
    },
}
impl Target {
    /// `offeredProjectChanges`; `None` when nothing is offered.
    pub fn of(item: &Item) -> Option<Self> {
        let name = super::home::item_name_or(item, tr("onboarding.projects.untitled"));
        if let Some(path) = &item.local_path {
            return Some(Self::Local {
                path: PathBuf::from(path),
                name,
            });
        }
        let actions = item.actions.unwrap_or_default();
        let project = item.cloud_project.clone()?;
        (actions.rename || actions.delete).then_some(Self::Cloud {
            project,
            name,
            rename: actions.rename,
            delete: actions.delete,
        })
    }
    pub fn name(&self) -> &str {
        match self {
            Self::Local { name, .. } | Self::Cloud { name, .. } => name,
        }
    }
    fn width(&self) -> f32 {
        match self {
            Self::Local { .. } => MENU_WIDTH_LOCAL,
            Self::Cloud { .. } => MENU_WIDTH_CLOUD,
        }
    }
}

/// Local folders do not require a Cloud login. A Cloud dialog keeps the
/// exact access that opened the menu, including the active organization.
#[derive(Clone, Debug, PartialEq)]
enum Scope {
    Local,
    Cloud(Management),
}

impl Scope {
    fn current(&self, catalog: &CloudCatalog, cx: &App) -> bool {
        match self {
            Self::Local => true,
            Self::Cloud(access) => {
                catalog.management(access.project(), cx).as_ref() == Some(access)
            }
        }
    }
}

/// `"menu" | "rename" | "unlink" | "delete"` for one entry.
pub(in crate::app) struct ProjectRename {
    pub target: Target,
    scope: Scope,
    pub input: Entity<TextInput>,
    pub pending: bool,
    pub error: Option<String>,
}
/// Unlinking a folder or deleting a Cloud project, confirmed.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct ProjectConfirm {
    pub target: Target,
    scope: Scope,
    /// When `true` (ADE View), frame the confirmation copy around deleting a
    /// Cloud Computer rather than a generic IDE project.
    pub computer_copy: bool,
    pub pending: bool,
    pub error: Option<String>,
}
/// The open actions menu: its entry, where it hangs, and whether Copy path
/// just copied.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct ActionsMenu {
    pub target: Target,
    scope: Scope,
    pub position: Point<Pixels>,
    pub copied: Option<bool>,
    /// The Homepage entry it opened from (that entry stays lit).
    pub item: Option<String>,
    /// Who can open the project, and the way to change it, as the Header's
    /// place menu says.
    pub audience: Option<super::audience::ProjectAudience>,
}

/// What the window does about a change made here.
pub(in crate::app) enum ActionsEvent {
    /// The menu opened: the Header's popovers give way.
    Opened,
    /// A folder took a new shown name.
    Renamed { path: PathBuf, name: String },
    /// A row of "Who can open it" asks for this.
    Audience(super::audience::AudienceAction),
    /// The project was unlinked or deleted.
    Removed,
    /// A Cloud project / Cloud Computer was permanently deleted on the server.
    CloudDeleted { project: String },
}

pub(in crate::app) struct ProjectActions {
    preferences: Entity<PreferencesStore>,
    catalog: Entity<CloudCatalog>,
    dialogs: WeakEntity<DialogLayer>,
    /// The dialog layer's focus, which the dialogs here keep.
    dialog_focus: FocusHandle,
    /// The window's own focus, which takes the keyboard back.
    window_focus: FocusHandle,
    weak: WeakEntity<Self>,
    pub(in crate::app) menu: Option<ActionsMenu>,
    pub(in crate::app) rename: Option<ProjectRename>,
    pub(in crate::app) confirm: Option<ProjectConfirm>,
    /// What had focus when the menu opened (its trigger): Escape, Tab, a
    /// chosen row and a closed dialog from the menu return there.
    return_focus: Option<FocusHandle>,
}
impl EventEmitter<ActionsEvent> for ProjectActions {}

/// `resolveDesktopActionMenuPositionBeside`: to the right of the trigger,
/// else under (or over) it, inside a 12px margin.
pub(in crate::app) fn beside(
    trigger: Bounds<Pixels>,
    width: f32,
    viewport: Size<Pixels>,
) -> Point<Pixels> {
    let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
    let max_left = (vw - width - MENU_MARGIN).max(MENU_MARGIN);
    let max_top = (vh - MENU_ESTIMATED_HEIGHT - MENU_MARGIN).max(MENU_MARGIN);
    let clamp = |v: f32, lo: f32, hi: f32| v.max(lo).min(hi);
    let right = f32::from(trigger.right());
    let next_to = right + MENU_GAP;
    if next_to <= max_left {
        return point(
            px(next_to),
            px(clamp(f32::from(trigger.top()), MENU_MARGIN, max_top)),
        );
    }
    let below = f32::from(trigger.bottom()) + MENU_GAP;
    let above = f32::from(trigger.top()) - MENU_GAP - MENU_ESTIMATED_HEIGHT;
    point(
        px(clamp(right - width, MENU_MARGIN, max_left)),
        px(clamp(
            if below <= max_top { below } else { above },
            MENU_MARGIN,
            max_top,
        )),
    )
}

impl ProjectActions {
    pub fn new(
        preferences: Entity<PreferencesStore>,
        catalog: Entity<CloudCatalog>,
        dialogs: &Entity<DialogLayer>,
        window_focus: FocusHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&catalog, |s, _, cx| s.discard_expired(cx))
            .detach();
        let organizations = crate::features::cloud::global_machines(cx);
        cx.observe(&organizations, |s, _, cx| s.discard_expired(cx))
            .detach();
        Self {
            preferences,
            catalog,
            dialogs: dialogs.downgrade(),
            dialog_focus: dialogs.read(cx).focus_handle().clone(),
            window_focus,
            weak: cx.weak_entity(),
            menu: None,
            rename: None,
            confirm: None,
            return_focus: None,
        }
    }
    fn bind(&self, target: &Target, cx: &App) -> Option<Scope> {
        match target {
            Target::Local { .. } => Some(Scope::Local),
            Target::Cloud { project, .. } => self
                .catalog
                .read(cx)
                .management(project, cx)
                .map(Scope::Cloud),
        }
    }

    fn discard_expired(&mut self, cx: &mut Context<Self>) {
        if self
            .menu
            .as_ref()
            .is_some_and(|m| !m.scope.current(self.catalog.read(cx), cx))
        {
            self.close(cx);
        }
        if self
            .rename
            .as_ref()
            .is_some_and(|r| !r.scope.current(self.catalog.read(cx), cx))
        {
            self.rename = None;
            self.close_dialog(DialogKey::RenameProject, cx);
            cx.notify();
        }
        if self
            .confirm
            .as_ref()
            .is_some_and(|c| !c.scope.current(self.catalog.read(cx), cx))
        {
            self.confirm = None;
            self.close_dialog(DialogKey::ConfirmProject, cx);
            cx.notify();
        }
    }

    /// Opens `target`'s actions; `trigger` is the control it hangs beside,
    /// or the pointer of a right click; `item` is the Homepage entry. The
    /// keyboard moves into the menu and comes back to what had focus.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::app) fn open(
        &mut self,
        target: Target,
        trigger: Bounds<Pixels>,
        beside: bool,
        viewport: Size<Pixels>,
        item: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(scope) = self.bind(&target, cx) else {
            self.close(cx);
            return;
        };
        self.return_focus = window.focused(cx);
        let position = if beside {
            self::beside(trigger, target.width(), viewport)
        } else {
            trigger.origin
        };
        self.menu = Some(ActionsMenu {
            target,
            scope,
            position,
            copied: None,
            item,
            audience: None,
        });
        cx.emit(ActionsEvent::Opened);
        cx.notify();
    }
    /// Who can open the project the open menu is for.
    pub(in crate::app) fn set_audience(
        &mut self,
        audience: Option<super::audience::ProjectAudience>,
        cx: &mut Context<Self>,
    ) {
        if let Some(menu) = &mut self.menu {
            menu.audience = audience.filter(|a| a.any());
            cx.notify();
        }
    }
    pub(in crate::app) fn close(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }
    /// What had focus when the menu opened.
    #[cfg(test)]
    pub(in crate::app) fn return_focus(&self) -> Option<FocusHandle> {
        self.return_focus.clone()
    }
    /// Closes the menu from the keyboard or a chosen row: focus goes back
    /// to its trigger. A press elsewhere ([`Self::close`]) leaves focus there.
    fn close_to_trigger(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            if let Some(focus) = self.return_focus.take() {
                focus.focus(window, cx);
            }
            cx.notify();
        }
    }
    /// The Homepage entry whose actions are open.
    pub(in crate::app) fn item(&self) -> Option<&str> {
        self.menu.as_ref()?.item.as_deref()
    }
    fn open_dialog(&mut self, key: DialogKey, cx: &mut Context<Self>) {
        let owner = self.weak.clone();
        let _ = self.dialogs.update(cx, |d, cx| {
            d.open_for(key, owner, Self::render_dialog, Self::dismiss_dialog, cx)
        });
    }
    fn close_dialog(&mut self, key: DialogKey, cx: &mut Context<Self>) {
        let _ = self.dialogs.update(cx, |d, cx| d.close(key, cx));
    }
    fn render_dialog(
        &mut self,
        key: DialogKey,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match key {
            DialogKey::RenameProject => self
                .rename
                .as_ref()
                .map(|r| self.project_rename_dialog(r, cx).into_any_element()),
            _ => self
                .confirm
                .as_ref()
                .map(|c| self.project_confirm_dialog(c, cx).into_any_element()),
        }
        .unwrap_or_else(|| Empty.into_any_element())
    }
    fn dismiss_dialog(&mut self, _: DialogKey, window: &mut Window, cx: &mut Context<Self>) {
        self.close_project_dialog(window, cx);
    }
    fn project_actions_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.menu.clone()?;
        let t = cx.palette();
        let host = self.weak.clone();
        let target = open.target.clone();
        let mut menu = Menu::new("project-actions")
            .variant(crate::ui::components::MenuVariant::SidebarAction)
            .w(px(target.width()));
        let (can_rename, can_unlink, can_delete) = match &target {
            Target::Local { .. } => (true, true, false),
            Target::Cloud { rename, delete, .. } => {
                let Scope::Cloud(access) = &open.scope else {
                    return None;
                };
                (
                    *rename && access.can_rename(),
                    false,
                    *delete && access.can_delete(),
                )
            }
        };
        if let Target::Local { path, .. } = &target {
            // `ProjectMenuHeader`: Copy path, first; the path itself is not
            // printed.
            let copied = open.copied;
            let full = path.to_string_lossy().into_owned();
            let host = host.clone();
            menu = menu.item(
                MenuItem::new(tr(if copied == Some(true) {
                    "common.action.copied"
                } else {
                    "shell.workspaceSwitcher.copyPath"
                }))
                .icon(if copied == Some(true) {
                    "check"
                } else {
                    "copy"
                })
                .stay_open()
                .on_click(move |_, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(full.clone()));
                    let _ = host.update(cx, |s, cx| {
                        if let Some(open) = &mut s.menu {
                            open.copied = Some(true);
                        }
                        cx.notify();
                    });
                }),
            );
            if copied == Some(false) {
                menu = menu.child_element(
                    div()
                        .px(px(9.))
                        .text_size(px(theme::ty().left.meta))
                        .text_color(t.danger)
                        .child(tr("shell.workspaceSwitcher.copyPathFailed")),
                );
            }
        }
        if can_rename {
            let host = host.clone();
            let intent = open.clone();
            menu = menu.item(
                MenuItem::new(tr("shell.workspaceSwitcher.renameProject"))
                    .icon("pencil")
                    .on_click(move |w, cx| {
                        let _ = host.update(cx, |s, cx| {
                            if s.menu.as_ref() == Some(&intent) {
                                s.begin_project_rename(intent.target.clone(), w, cx);
                            }
                        });
                    }),
            );
        }
        let audience = open.audience.clone();
        if let Some(audience) = &audience {
            let host = host.clone();
            menu = super::audience::rows(
                menu.separator(),
                audience,
                move |action, _, cx| {
                    let _ = host.update(cx, |s, cx| {
                        s.close(cx);
                        cx.emit(ActionsEvent::Audience(action));
                    });
                },
                t,
            );
        }
        if (can_rename || audience.is_some()) && (can_unlink || can_delete) {
            menu = menu.separator();
        }
        if can_unlink || can_delete {
            let host = host.clone();
            let intent = open.clone();
            menu = menu.item(
                MenuItem::new(tr(if can_unlink {
                    "shell.workspaceSwitcher.unlinkProject"
                } else {
                    "shell.workspaceSwitcher.deleteProject"
                }))
                .icon(if can_unlink { "unlink" } else { "trash-2" })
                .danger()
                .on_click(move |w, cx| {
                    let _ = host.update(cx, |s, cx| {
                        if s.menu.as_ref() == Some(&intent) {
                            s.ask_confirm(intent.target.clone(), w, cx);
                        }
                    });
                }),
            );
        }
        let (dismiss, escape) = (host.clone(), host.clone());
        let menu = menu
            .keyboard_navigation()
            .on_escape(move |w, cx| {
                let _ = escape.update(cx, |s, cx| s.close_to_trigger(w, cx));
            })
            .on_dismiss(move |w, cx| {
                let _ = dismiss.update(cx, |s, cx| s.close_to_trigger(w, cx));
            });
        Some(
            AnchoredMenu::new("project-actions-menu", open.position, menu)
                .on_dismiss(move |_, cx| {
                    let _ = host.update(cx, |s, cx| s.close(cx));
                })
                .into_any_element(),
        )
    }
    /// `ProjectRowConfirmDialog` for `target`'s unlink or delete.
    pub(in crate::app) fn ask_confirm(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.confirm_removal(target, false, window, cx);
    }

    fn confirm_removal(
        &mut self,
        target: Target,
        computer_copy: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(scope) = self.bind(&target, cx) else {
            return;
        };
        if matches!(&scope, Scope::Cloud(access) if !access.can_delete())
            || self
                .menu
                .as_ref()
                .is_some_and(|m| !computer_copy && (m.scope != scope || m.target != target))
            || self.confirm.as_ref().is_some_and(|c| c.pending)
        {
            return;
        }
        self.menu = None;
        self.confirm = Some(ProjectConfirm {
            target,
            scope,
            computer_copy,
            pending: false,
            error: None,
        });
        self.open_dialog(DialogKey::ConfirmProject, cx);
        self.dialog_focus.focus(window, cx);
        cx.notify();
    }
    /// Confirmation dialog for permanently deleting a Cloud Computer from ADE View.
    pub(in crate::app) fn ask_confirm_cloud_computer(
        &mut self,
        management: Management,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = management.project();
        if self.catalog.read(cx).management(project, cx).as_ref() != Some(&management) {
            return;
        }
        self.confirm_removal(
            Target::Cloud {
                project: project.to_owned(),
                name,
                rename: false,
                delete: true,
            },
            true,
            window,
            cx,
        );
    }

    pub(in crate::app) fn begin_project_rename(
        &mut self,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(scope) = self.bind(&target, cx) else {
            return;
        };
        if matches!(&scope, Scope::Cloud(access) if !access.can_rename())
            || self
                .menu
                .as_ref()
                .is_some_and(|m| m.scope != scope || m.target != target)
            || self.rename.as_ref().is_some_and(|r| r.pending)
        {
            return;
        }
        self.menu = None;
        let max = match target {
            Target::Local { .. } => NAME_MAX_LOCAL,
            Target::Cloud { .. } => NAME_MAX_CLOUD,
        };
        let name = target.name().to_owned();
        let input = cx.new(|cx| {
            let mut input = TextInput::new("", false, max, window, cx);
            input.submit_on_enter = true;
            input.set_text(name.clone(), cx);
            input
        });
        cx.subscribe_in(&input, window, |s, _, event, w, cx| {
            if matches!(event, InputEvent::Submit) {
                s.submit_project_rename(w, cx)
            } else {
                // Save follows the edited name; an error clears with an edit.
                if let Some(rename) = s.rename.as_mut() {
                    rename.error = None;
                }
                cx.notify();
            }
        })
        .detach();
        input.read(cx).focus_handle(cx).focus(window, cx);
        self.rename = Some(ProjectRename {
            target,
            scope,
            input,
            pending: false,
            error: None,
        });
        self.open_dialog(DialogKey::RenameProject, cx);
        cx.notify();
    }
    /// `renameProject` (the shown name; the folder keeps its own) or
    /// `renameCloudProject` (the Project's name, for everyone).
    pub(in crate::app) fn submit_project_rename(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(rename) = self.rename.as_ref() else {
            return;
        };
        if rename.pending {
            return;
        }
        let name = rename.input.read(cx).text().trim().to_owned();
        if !crate::features::settings::supported_project_name(&name) || name == rename.target.name()
        {
            return;
        }
        match rename.target.clone() {
            Target::Local { path, .. } => {
                self.rename = None;
                self.close_dialog(DialogKey::RenameProject, cx);
                self.preferences
                    .update(cx, |p, cx| p.change(|p| p.rename_project(&path, &name), cx));
                cx.emit(ActionsEvent::Renamed { path, name });
                self.window_focus.focus(window, cx);
            }
            Target::Cloud { project, .. } => {
                let Scope::Cloud(access) = &rename.scope else {
                    return;
                };
                if !rename.scope.current(self.catalog.read(cx), cx) {
                    self.discard_expired(cx);
                    return;
                }
                let access = access.clone();
                let worker = access.clone();
                if let Some(rename) = self.rename.as_mut() {
                    rename.pending = true;
                }
                let task = cx
                    .background_executor()
                    .spawn(async move { worker.rename(name) });
                cx.spawn_in(window, async move |this, cx| {
                    let result = task.await;
                    let _ = this.update_in(cx, |s, w, cx| {
                        s.discard_expired(cx);
                        if !s
                            .rename
                            .as_ref()
                            .is_some_and(|d| d.pending && d.scope == Scope::Cloud(access))
                        {
                            return;
                        }
                        match result {
                            Ok(updated) => {
                                s.rename = None;
                                s.close_dialog(DialogKey::RenameProject, cx);
                                let catalog = s.catalog.clone();
                                catalog.update(cx, |c, cx| c.apply_rename(&project, &updated, cx));
                                s.window_focus.focus(w, cx);
                            }
                            Err(error) => {
                                if let Some(rename) = s.rename.as_mut() {
                                    rename.pending = false;
                                    rename.error = Some(project_change_error(&error));
                                }
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }
    pub(in crate::app) fn close_project_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A change on its way cannot be dismissed (`onClose` is withheld).
        if self.rename.as_ref().is_some_and(|r| !r.pending) {
            self.rename = None;
            self.close_dialog(DialogKey::RenameProject, cx);
        }
        if self.confirm.as_ref().is_some_and(|c| !c.pending) {
            self.confirm = None;
            self.close_dialog(DialogKey::ConfirmProject, cx);
        }
        self.menu = None;
        // Back to the control the menu opened from, else the window.
        self.return_focus
            .take()
            .unwrap_or_else(|| self.window_focus.clone())
            .focus(window, cx);
        cx.notify();
    }
    pub(in crate::app) fn project_rename_dialog(
        &self,
        rename: &ProjectRename,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let t = cx.palette();
        let host = self.weak.clone();
        let text = rename.input.read(cx).text().trim().to_owned();
        let unchanged = !crate::features::settings::supported_project_name(&text)
            || text == rename.target.name();
        let pending = rename.pending;
        Dialog::new("project-rename")
            .width(420.)
            .title(tr("shell.workspaceSwitcher.renameProjectTitle"))
            .on_close(move |w, cx| {
                let _ = host.update(cx, |s, cx| s.close_project_dialog(w, cx));
            })
            .child(
                v_flex()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_size(px(theme::ty().ui.meta))
                            .text_color(t.subtle)
                            .child(tr("shell.workspaceSwitcher.projectName")),
                    )
                    .child(rename.input.clone())
                    .child(
                        div()
                            .pt(px(6.))
                            .text_size(px(theme::ty().ui.meta))
                            .text_color(t.muted)
                            .child(tr(match rename.target {
                                Target::Local { .. } => {
                                    "shell.workspaceSwitcher.renameProjectDescription"
                                }
                                Target::Cloud { .. } => {
                                    "shell.workspaceSwitcher.renameCloudProjectDescription"
                                }
                            })),
                    )
                    .children(rename.error.clone().map(|error| {
                        div()
                            .text_size(px(theme::ty().ui.meta))
                            .text_color(t.danger)
                            .child(error)
                    })),
            )
            .footer(
                Button::new("project-rename-cancel")
                    .variant(ButtonVariant::Secondary)
                    .label(tr("common.action.cancel"))
                    .disabled(pending)
                    .on_click(cx.listener(|s, _, w, cx| s.close_project_dialog(w, cx))),
            )
            .footer(
                Button::new("project-rename-save")
                    .variant(ButtonVariant::Solid)
                    .label(tr(if pending {
                        "shell.workspaceSwitcher.renameProjectProgress"
                    } else {
                        "common.action.save"
                    }))
                    .disabled(unchanged || pending)
                    .on_click(cx.listener(|s, _, w, cx| s.submit_project_rename(w, cx))),
            )
    }
    /// `ProjectRowConfirmDialog`: Cancel holds the focus; neither unlinking
    /// nor deleting is one Enter away.
    pub(in crate::app) fn project_confirm_dialog(
        &self,
        confirm: &ProjectConfirm,
        cx: &mut Context<Self>,
    ) -> Dialog {
        let t = cx.palette();
        let host = self.weak.clone();
        let unlink = matches!(confirm.target, Target::Local { .. });
        let key = |part: &str| {
            format!(
                "shell.workspaceSwitcher.{}Project{part}",
                if unlink { "unlink" } else { "delete" }
            )
        };
        let pending = confirm.pending;
        let (title, description, action_label) = if !unlink && confirm.computer_copy {
            (
                tr("puppytwo.computer.deleteTitle").to_owned(),
                tf(
                    "puppytwo.computer.deleteDescription",
                    &[("computer", confirm.target.name().to_owned().into())],
                ),
                tr(if pending {
                    "puppytwo.computer.deleting"
                } else {
                    "puppytwo.computer.deleteAction"
                })
                .to_owned(),
            )
        } else {
            (
                tr(&key("Title")).to_owned(),
                tf(
                    &key("Description"),
                    &[("project", confirm.target.name().to_owned().into())],
                ),
                tr(&key(if pending { "Progress" } else { "Action" })).to_owned(),
            )
        };
        Dialog::new("project-confirm")
            .width(420.)
            .title(title)
            .on_close(move |w, cx| {
                let _ = host.update(cx, |s, cx| s.close_project_dialog(w, cx));
            })
            .child(
                v_flex()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(theme::ty().ui.body))
                            .line_height(relative(1.5))
                            .text_color(t.muted)
                            .child(description),
                    )
                    .children(confirm.error.clone().map(|error| {
                        div()
                            .text_size(px(theme::ty().ui.meta))
                            .text_color(t.danger)
                            .child(error)
                    })),
            )
            .footer(
                Button::new("project-confirm-cancel")
                    .variant(ButtonVariant::Secondary)
                    .label(tr("common.action.cancel"))
                    .disabled(pending)
                    .track_focus(&self.dialog_focus)
                    .on_click(cx.listener(|s, _, w, cx| s.close_project_dialog(w, cx))),
            )
            .footer(
                Button::new("project-confirm-run")
                    .variant(ButtonVariant::SolidDanger)
                    .label(action_label)
                    .disabled(pending)
                    .on_click(cx.listener(|s, _, w, cx| s.confirm_project_change(w, cx))),
            )
    }
    /// Unlink forgets the folder (its files stay); Delete removes the Cloud
    /// project for everyone. The dialog stays, with the reason, when the
    /// project refuses.
    pub(in crate::app) fn confirm_project_change(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(confirm) = self.confirm.as_ref() else {
            return;
        };
        if confirm.pending {
            return;
        }
        match confirm.target.clone() {
            Target::Local { path, .. } => {
                self.confirm = None;
                self.close_dialog(DialogKey::ConfirmProject, cx);
                self.preferences
                    .update(cx, |p, cx| p.change(|p| p.forget_project(&path), cx));
                self.window_focus.focus(window, cx);
                cx.emit(ActionsEvent::Removed);
            }
            Target::Cloud { project, .. } => {
                let Scope::Cloud(access) = &confirm.scope else {
                    return;
                };
                if !confirm.scope.current(self.catalog.read(cx), cx) {
                    self.discard_expired(cx);
                    return;
                }
                let access = access.clone();
                let worker = access.clone();
                if let Some(confirm) = self.confirm.as_mut() {
                    confirm.pending = true;
                    confirm.error = None;
                }
                let task = cx
                    .background_executor()
                    .spawn(async move { worker.delete() });
                cx.spawn_in(window, async move |this, cx| {
                    let result = task.await;
                    let _ = this.update_in(cx, |s, w, cx| {
                        s.discard_expired(cx);
                        if !s
                            .confirm
                            .as_ref()
                            .is_some_and(|d| d.pending && d.scope == Scope::Cloud(access))
                        {
                            return;
                        }
                        match result {
                            Ok(()) => {
                                s.confirm = None;
                                s.close_dialog(DialogKey::ConfirmProject, cx);
                                let catalog = s.catalog.clone();
                                catalog.update(cx, |c, cx| c.apply_delete(&project, cx));
                                s.window_focus.focus(w, cx);
                                cx.emit(ActionsEvent::Removed);
                                cx.emit(ActionsEvent::CloudDeleted { project });
                            }
                            Err(error) => {
                                if let Some(confirm) = s.confirm.as_mut() {
                                    confirm.pending = false;
                                    confirm.error = Some(project_change_error(&error));
                                }
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }
}

impl Render for ProjectActions {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().children(self.project_actions_menu(cx))
    }
}

/// The reason a Cloud project refused a change, as the dialog states it.
fn project_change_error(error: &po_client::cloud_access::services::Error) -> String {
    use po_client::cloud_access::services::Error;
    match error {
        Error::Status(403) => tr("cloud.message.project-access-denied").into(),
        Error::Status(404) => tr("cloud.message.project-unavailable").into(),
        Error::Unavailable | Error::Unknown => tr("cloud.message.connection-unreachable").into(),
        _ => tr("cloud.message.update-config-failed").into(),
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/workbench/unit/po_app/app/project_actions.rs"]
mod unit_tests;
