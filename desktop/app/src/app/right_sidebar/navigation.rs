//! Window-local resource choices. PaneLayout alone owns visibility and width.
//! The editor and Explorer retain the actual document, directory and scroll state.
use super::{RightSidebar, Surface};
use crate::app::{active_context::WorkspaceTarget, cloud_authority, sessions::Machine};
use gpui::{App, Context};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct DrawerNavigation {
    authority: Option<String>,
    current: Option<(Machine, Option<WorkspaceTarget>)>,
    screens: HashSet<Machine>,
    previews: HashSet<WorkspaceTarget>,
}

impl DrawerNavigation {
    /// Which computer's screen shows is no longer remembered per chat.
    pub(super) fn forget_screens(&mut self) {
        self.screens.clear();
    }
}

impl RightSidebar {
    pub(in crate::app) fn same_destination(&self, host: Option<&str>, cx: &App) -> bool {
        self.is_agent_shell()
            && self.home_pane.is_none()
            && self.hosted_project(cx) == host
            && self.navigation.current.is_some()
            && self.navigation.current == self.context_drawer.read(cx).destination(cx)
            && self.navigation.authority == cloud_authority::account_key(cx)
    }

    pub(in crate::app) fn will_show_screen(&self, machine: &Machine, cx: &App) -> bool {
        self.panes.read(cx).right().open
            && self.navigation.authority == cloud_authority::account_key(cx)
            && self.navigation.screens.contains(machine)
    }

    pub(super) fn remember_resource(&mut self, surface: Surface, cx: &App) {
        if !self.is_agent_shell() || self.home_pane.is_some() {
            return;
        }
        // The computer in view is chosen here, never remembered per chat.
        if self.computers.is_some() && surface == Surface::Screen {
            return;
        }
        let Some((machine, workspace)) = self.context_drawer.read(cx).destination(cx) else {
            return;
        };
        match surface {
            Surface::Screen => {
                self.navigation.screens.insert(machine);
            }
            Surface::Files | Surface::Preview => {
                self.navigation.screens.remove(&machine);
                if let Some(target) = workspace {
                    if surface == Surface::Preview {
                        self.navigation.previews.insert(target);
                    } else {
                        self.navigation.previews.remove(&target);
                    }
                }
            }
            _ => {}
        }
    }

    /// Run both at selection time and when the document runtime attaches.
    /// A warm tree alone cannot authorize showing the previous editor.
    pub(super) fn sync_destination(&mut self, cx: &mut Context<Self>) {
        if !self.is_agent_shell() || self.home_pane.is_some() {
            return;
        }
        let Some(next) = self.context_drawer.read(cx).destination(cx) else {
            return;
        };
        let authority = cloud_authority::account_key(cx);
        let nav = &mut self.navigation;
        if nav.authority != authority {
            nav.authority = authority;
            nav.screens.clear();
            nav.previews
                .retain(|ws| matches!(ws, WorkspaceTarget::Local(_)));
            if !next.0.is_local() {
                nav.current = None;
            }
        }
        let changed = nav.current.as_ref() != Some(&next);
        if self.computers.is_some() {
            let from = nav.current.as_ref().map(|(machine, _)| machine.clone());
            let moved = from.filter(|machine| *machine != next.0);
            if moved.is_some() || self.surface == Surface::Screen {
                nav.current = Some(next);
                if changed {
                    self.chat_moved(moved, cx);
                }
                return;
            }
        }
        let nav = &mut self.navigation;
        let preview_ready = next.1.as_ref().is_some_and(|target| {
            nav.previews.contains(target)
                && self
                    .context
                    .docs
                    .read(cx)
                    .workspace
                    .as_ref()
                    .and_then(|ws| ws.target())
                    .as_ref()
                    == Some(target)
                && self.context_drawer.read(cx).preview_path(cx).is_some()
        });
        let screen =
            nav.screens.contains(&next.0) && self.context_drawer.read(cx).screen_tab_available(cx);
        if !changed && (self.surface != Surface::Files || !(preview_ready || screen)) {
            return;
        }
        nav.current = Some(next);
        if changed {
            // Also applies to switching between two local workspaces while a
            // preview or system picker is open. Keep only the Mac shortcut.
            self.leave_phone(cx);
        }
        let surface = if screen {
            Surface::Screen
        } else if preview_ready {
            Surface::Preview
        } else {
            Surface::Files
        };
        if let Some(visit) = &mut self.settings
            && visit.machine.as_ref()
                == self.navigation.current.as_ref().map(|(machine, _)| machine)
        {
            visit.source = surface;
        } else {
            self.settings = None;
            self.surface = surface;
        }
        self.agent_surface = surface;
        self.sync_shells(cx);
        cx.notify();
    }
}
