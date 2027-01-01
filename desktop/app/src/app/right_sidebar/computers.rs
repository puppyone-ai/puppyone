//! The right side as a look at the computers (`sidebar_computers`). The left
//! sidebar chooses the chat, this side chooses the computer, and neither moves
//! the other. Files, previews and Settings stay the ordinary drawer, opened on
//! a computer and folder this side keeps for itself.
use super::{RightSidebar, SidebarEvent, Surface};
use crate::app::{active_context::WorkspaceTarget, sessions::Machine};
use crate::features::{
    computers::PreviewTarget,
    flags,
    settings::{ComputersPanel, PreferencesStore},
};
use gpui::{AnyElement, App, Context, Entity};
use std::collections::HashMap;

/// A computer, and the folder open on it. A computer can share none.
pub(in crate::app) type Place = (Machine, Option<WorkspaceTarget>);

/// What outlives a look: the folder last open here on each computer, and this
/// side's own place while the IDE view shows the same folder its own way.
#[derive(Default)]
pub(super) struct Kept {
    folders: HashMap<Machine, WorkspaceTarget>,
    parked: Option<Place>,
}

impl Kept {
    /// Another account's computers are not this one's.
    pub(super) fn forget_account(&mut self) {
        self.folders.retain(|machine, _| machine.is_local());
        self.parked.take_if(|(machine, _)| !machine.is_local());
    }
}

/// Folders can be written two ways: through a link, or as what it points to.
fn same_folder(a: &WorkspaceTarget, b: &WorkspaceTarget) -> bool {
    use crate::platform::paths::canonical_user_path_or_self as real;
    a == b
        || a.local_root()
            .zip(b.local_root())
            .is_some_and(|(a, b)| real(a) == real(b))
}

/// What this side was pointed at.
#[derive(Clone, PartialEq, Eq)]
enum At {
    Computer(Machine),
    Attachment(PreviewTarget),
}

/// Kept for as long as the mode is on; opening and closing the side does not
/// forget it.
pub(super) struct Computers {
    style: ComputersPanel,
    /// None: every computer (two levels), or the one with its folder open here
    /// (one page).
    at: Option<At>,
    wide: bool,
}

/// What this side shows now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) enum Look {
    Wall,
    Screen(Machine),
    /// The ordinary drawer: files, a preview or Settings of one computer.
    Drawer(Machine),
    Phone,
}

impl Look {
    pub(in crate::app) fn machine(&self) -> Option<&Machine> {
        match self {
            Self::Screen(m) | Self::Drawer(m) => Some(m),
            Self::Wall | Self::Phone => None,
        }
    }
}

/// Whether PuppyOne can show the screen of `machine` here.
pub(in crate::app) fn screen_offered(
    machine: &Machine,
    preferences: &Entity<PreferencesStore>,
    cx: &App,
) -> bool {
    match machine {
        Machine::Local => false,
        Machine::Remote(_) => flags::personal_screen_offered(cx),
        Machine::Cloud(_) => flags::cloud_screen_enabled(preferences, cx),
    }
}

impl RightSidebar {
    /// The way the computers are shown here, while this side shows them.
    pub(in crate::app) fn computers_panel(&self) -> Option<ComputersPanel> {
        self.computers.as_ref().map(|c| c.style)
    }

    pub(super) fn own_machine(&self, cx: &App) -> Machine {
        self.context_drawer
            .read(cx)
            .active_machine(cx)
            .unwrap_or(Machine::Local)
    }

    /// The display in front of the person is not a screen to look at.
    pub(in crate::app) fn has_screen_tab(&self, machine: &Machine, cx: &App) -> bool {
        screen_offered(machine, &self.preferences, cx)
    }

    pub(in crate::app) fn look(&self, cx: &App) -> Option<Look> {
        let c = self.computers.as_ref()?;
        if self.surface != Surface::Screen {
            return Some(Look::Drawer(self.own_machine(cx)));
        }
        Some(match &c.at {
            Some(At::Attachment(_)) => Look::Phone,
            Some(At::Computer(machine)) => Look::Screen(machine.clone()),
            None if c.style == ComputersPanel::TwoLevels => Look::Wall,
            None => Look::Screen(self.own_machine(cx)),
        })
    }

    /// The one computer whose screen may stream now.
    pub(in crate::app) fn looked_screen(&self, cx: &App) -> Option<Machine> {
        if self.home_pane.is_some() || self.home_visible || !self.panes.read(cx).right().open {
            return None;
        }
        match self.look(cx)? {
            Look::Screen(machine) => Some(machine),
            _ => None,
        }
    }

    pub(in crate::app) fn wide(&self) -> bool {
        self.computers.as_ref().is_some_and(|c| c.wide)
    }

    /// Follow the switch in Settings. The ordinary drawer owns this side again
    /// as soon as the mode is off.
    pub(in crate::app) fn set_computers(
        &mut self,
        style: Option<ComputersPanel>,
        cx: &mut Context<Self>,
    ) {
        let on = self
            .preferences
            .read(cx)
            .state
            .experimental
            .sidebar_computers;
        if !on {
            self.follow_chat(cx);
        }
        if self.computers_panel() == style {
            return;
        }
        match (style, &mut self.computers) {
            (Some(style), Some(c)) => {
                c.style = style;
                c.wide = false;
            }
            (Some(style), None) => {
                if let Some(place) = self.kept.parked.take() {
                    self.set_place(Some(place), cx);
                }
                self.computers = Some(Computers {
                    style,
                    // An open drawer keeps showing its computer.
                    at: (self.surface == Surface::Screen)
                        .then(|| At::Computer(self.own_machine(cx))),
                    wide: false,
                });
                self.navigation.forget_screens();
            }
            (None, _) => {
                self.computers = None;
                self.kept.parked = self.host.update(cx, |host, _| host.own.take());
                if self.surface == Surface::Screen && !self.screen_tab_available(cx) {
                    self.surface = if self.is_agent_shell() {
                        Surface::Files
                    } else {
                        Surface::Agent
                    };
                }
                if self.agent_surface == Surface::Screen {
                    self.agent_surface = Surface::Files;
                }
            }
        }
        self.leave_phone(cx);
        self.present_monitor(cx);
        self.sync_destination(cx);
        self.sync_shells(cx);
        self.sync_screen_visibility(cx);
        cx.notify();
    }

    // ------------------------------------------------- a folder of its own

    fn set_place(&mut self, place: Option<Place>, cx: &mut Context<Self>) {
        let project = place
            .as_ref()
            .and_then(|(_, folder)| folder.as_ref()?.cloud_project().map(str::to_owned));
        self.host.update(cx, |host, cx| {
            if host.own != place {
                host.own = place;
                host.project = project;
                cx.notify();
            }
        });
    }

    /// The computer and folder this side has open for itself, whether it shows
    /// them now or the IDE view does.
    pub(in crate::app) fn own_place<'a>(&'a self, cx: &'a App) -> Option<&'a Place> {
        self.host
            .read(cx)
            .own
            .as_ref()
            .or(self.kept.parked.as_ref())
    }

    /// What is open here: its own place, the chat's until it has one.
    pub(in crate::app) fn place(&self, cx: &App) -> Option<Place> {
        self.context_drawer.read(cx).destination(cx)
    }

    /// Whether this side stays on another folder than `target`.
    pub(in crate::app) fn keeps_another(&self, target: &WorkspaceTarget, cx: &App) -> bool {
        self.host
            .read(cx)
            .own
            .as_ref()
            .is_some_and(|(_, folder)| !folder.as_ref().is_some_and(|f| same_folder(f, target)))
    }

    /// The folder last open here on `machine`.
    pub(in crate::app) fn kept_folder(&self, machine: &Machine) -> Option<&WorkspaceTarget> {
        self.kept.folders.get(machine)
    }

    /// Next time `machine` opens here, it opens `folder`.
    pub(in crate::app) fn remember_folder(&mut self, folder: WorkspaceTarget) {
        self.kept.folders.insert(folder.machine(), folder);
    }

    /// This side is on `machine` now. The chat is not asked.
    pub(in crate::app) fn keep_place(&mut self, place: Place, cx: &mut Context<Self>) {
        if self.computers.is_none() {
            return;
        }
        if let Some(folder) = &place.1 {
            self.remember_folder(folder.clone());
        }
        self.set_place(Some(place), cx);
        self.sync_destination(cx);
        cx.notify();
    }

    /// Once open, this side stays on what it shows. Until then the window
    /// opens the chat's folder, so the first look starts there.
    pub(super) fn settle_place(&mut self, cx: &mut Context<Self>) {
        if self.computers.is_none()
            || self.home_pane.is_some()
            || self.host.read(cx).own.is_some()
            || !self.panes.read(cx).right().open
        {
            return;
        }
        if let Some(place) = self
            .place(cx)
            .filter(|(machine, folder)| folder.is_some() || machine.is_remote())
        {
            if let Some(folder) = &place.1 {
                self.remember_folder(folder.clone());
            }
            self.set_place(Some(place), cx);
        }
    }

    /// The window has `target` open. Whether the chat goes there too: not when
    /// this side opened it for itself.
    pub(in crate::app) fn folder_entered(
        &mut self,
        target: &WorkspaceTarget,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.computers.is_none() {
            self.kept.parked = None;
            return true;
        }
        if self.host.read(cx).own.is_none() {
            return true;
        }
        let elsewhere = self.keeps_another(target, cx);
        self.keep_place((target.machine(), Some(target.clone())), cx);
        elsewhere
    }

    fn follow_chat(&mut self, cx: &mut Context<Self>) {
        let own = self.host.update(cx, |host, _| host.own.take());
        let kept = std::mem::take(&mut self.kept);
        if own.is_some() || kept.parked.is_some() {
            cx.emit(SidebarEvent::FollowChat);
        }
    }

    /// The account changed: its computers leave this side.
    pub(super) fn leave_account(&mut self, cx: &mut Context<Self>) {
        self.kept.forget_account();
        if let Some((machine, _)) = self.host.read(cx).own.clone()
            && !machine.is_local()
        {
            self.forget_computer(&machine, cx);
        }
    }

    /// Home and this side both place the monitor inline and choose its target;
    /// the ordinary drawer binds it to the chat's computer.
    pub(super) fn present_monitor(&self, cx: &mut App) {
        let inline = self.home_pane.is_some() || self.computers.is_some();
        self.context.machine_screen.update(cx, |s, cx| {
            if inline != s.in_home() {
                s.present_in_home(inline, cx);
            }
        });
    }

    /// Look at `machine`. This Mac shows its files, every other computer its
    /// screen; the chat stays where it is.
    pub(in crate::app) fn look_at(&mut self, machine: Machine, cx: &mut Context<Self>) {
        if !self.has_screen_tab(&machine, cx) {
            return self.look_at_files(machine, cx);
        }
        let Some(c) = &mut self.computers else {
            return;
        };
        c.at = Some(At::Computer(machine));
        // Going inside a computer is for using it.
        if c.style == ComputersPanel::TwoLevels {
            c.wide = true;
        }
        self.show_look(cx);
    }

    /// Show what `computers` points at instead of the ordinary drawer.
    fn show_look(&mut self, cx: &mut Context<Self>) {
        self.set_surface(Surface::Screen, cx);
        self.set_open(true, cx);
        cx.notify();
    }

    /// The files of any computer. The window opens them, for this side only.
    pub(in crate::app) fn look_at_files(&mut self, machine: Machine, cx: &mut Context<Self>) {
        let Some(c) = &mut self.computers else {
            return;
        };
        c.at = Some(At::Computer(machine.clone()));
        cx.emit(SidebarEvent::OpenComputerFiles {
            machine,
            show: true,
        });
    }

    /// Its screen can be turned off in Settings while it is in view.
    pub(super) fn guard_look(&mut self, cx: &mut Context<Self>) {
        if self.home_pane.is_none()
            && self.panes.read(cx).right().open
            && let Some(Look::Screen(machine)) = self.look(cx)
            && !self.has_screen_tab(&machine, cx)
        {
            self.look_at_files(machine, cx);
        }
    }

    pub(in crate::app) fn open_attachment(
        &mut self,
        target: PreviewTarget,
        cx: &mut Context<Self>,
    ) {
        if self.active_attachment(cx) == Some(target) || !self.can_open_attachment(target, cx) {
            return;
        }
        let Some(c) = &mut self.computers else { return };
        c.at = Some(At::Attachment(target));
        c.wide = false;
        self.show_look(cx);
        self.context_drawer.update(cx, |d, cx| {
            if target.apple() {
                d.select_phone(cx);
            } else {
                d.open_android(target, cx);
            }
        });
        self.settle_phone(cx);
    }

    pub(in crate::app) fn look_at_phone(&mut self, cx: &mut Context<Self>) {
        if let Some(target) = self.preview_target(cx) {
            self.open_attachment(target, cx);
        }
    }

    /// Move the wizard's existing stream into the drawer. Starting a second
    /// capture here would compete for the single Apple window.
    pub(in crate::app) fn show_paired_phone(
        &mut self,
        preview: gpui::Entity<super::PhonePreview>,
        cx: &mut Context<Self>,
    ) {
        if let Some(c) = &mut self.computers {
            c.at = None;
            c.wide = false;
            self.show_look(cx);
        } else {
            self.set_open(true, cx);
        }
        self.context_drawer
            .update(cx, |d, cx| d.attach_phone(preview, cx));
        if let Some(target) = self.active_attachment(cx)
            && let Some(c) = &mut self.computers
        {
            c.at = Some(At::Attachment(target));
        }
        self.settle_phone(cx);
    }

    /// The phone went away (disconnected, or mirroring turned off): the
    /// computer it is connected to takes its place.
    pub(super) fn settle_phone(&mut self, cx: &mut Context<Self>) {
        let gone = self
            .computers
            .as_ref()
            .is_some_and(|c| matches!(c.at, Some(At::Attachment(_))))
            && self.panes.read(cx).right().open
            && !self.context_drawer.read(cx).showing_phone();
        if !gone {
            return;
        }
        self.look_at_files(Machine::Local, cx);
        cx.notify();
    }

    pub(in crate::app) fn phone_view(&self, cx: &App) -> Option<AnyElement> {
        self.context_drawer.read(cx).phone_view()
    }

    /// What the phone last showed here, and when.
    pub(in crate::app) fn phone_last<'a>(
        &self,
        cx: &'a App,
    ) -> Option<&'a (crate::platform::views::screen::ScreenSurface, i64)> {
        self.context_drawer.read(cx).phone_last()
    }

    #[cfg(any(test, feature = "dev-capture"))]
    pub(in crate::app) fn lab_phone(&mut self, picture: Option<&[u8]>, cx: &mut Context<Self>) {
        self.context_drawer
            .update(cx, |d, cx| d.lab_phone(picture, cx));
        cx.notify();
    }

    pub(in crate::app) fn disconnect_phone(&mut self, cx: &mut Context<Self>) {
        self.context_drawer
            .update(cx, |d, cx| d.disconnect_phone(cx));
    }

    /// Back to every computer (two levels).
    pub(in crate::app) fn show_wall(&mut self, cx: &mut Context<Self>) {
        let Some(c) = &mut self.computers else {
            return;
        };
        c.at = None;
        c.wide = false;
        self.show_look(cx);
    }

    pub(in crate::app) fn set_wide(&mut self, wide: bool, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.computers
            && c.wide != wide
        {
            c.wide = wide;
            cx.notify();
        }
    }

    /// The button, the shortcut and a pull on the window edge. One page always
    /// has a computer to show; two levels start with all of them.
    pub(super) fn open_computers(&mut self, cx: &mut Context<Self>) {
        let Some(c) = &self.computers else { return };
        match c.at.clone() {
            Some(At::Attachment(target)) if self.can_open_attachment(target, cx) => {
                self.open_attachment(target, cx);
            }
            Some(At::Attachment(_)) if c.style == ComputersPanel::TwoLevels => self.show_wall(cx),
            Some(At::Attachment(_)) => self.look_at(self.own_machine(cx), cx),
            Some(At::Computer(machine)) => self.look_at(machine, cx),
            None if c.style == ComputersPanel::TwoLevels => self.show_wall(cx),
            None => self.look_at(self.own_machine(cx), cx),
        }
    }

    /// Whether Escape has something to undo here: the width, then the computer.
    pub(in crate::app) fn can_step_back(&self, cx: &App) -> bool {
        self.home_pane.is_none()
            && self.open(cx)
            && match self.computers_panel() {
                Some(ComputersPanel::OnePage) => self.wide() && self.looked_screen(cx).is_some(),
                Some(ComputersPanel::TwoLevels) => self.look(cx) != Some(Look::Wall),
                None => false,
            }
    }

    /// The computers this side points at that can go away.
    pub(in crate::app) fn chosen_computers(&self, cx: &App) -> Vec<Machine> {
        let at = self.computers.as_ref().and_then(|c| match &c.at {
            Some(At::Computer(machine)) => Some(machine.clone()),
            _ => None,
        });
        let own = self.host.read(cx).own.as_ref().map(|(m, _)| m.clone());
        at.into_iter()
            .chain(own)
            .filter(|machine| !machine.is_local())
            .collect()
    }

    /// It left the catalog: it cannot stay on this side.
    pub(in crate::app) fn forget_computer(&mut self, machine: &Machine, cx: &mut Context<Self>) {
        self.kept.folders.remove(machine);
        let open = self.panes.read(cx).right().open;
        let files = self.surface != Surface::Screen;
        let own = self
            .host
            .read(cx)
            .own
            .as_ref()
            .is_some_and(|(m, _)| m == machine);
        let Some(c) = &mut self.computers else {
            return;
        };
        let at = c.at == Some(At::Computer(machine.clone()));
        let page = c.style == ComputersPanel::OnePage;
        if at {
            c.at = None;
            c.wide = false;
        }
        if own {
            self.set_place(None, cx);
            // This Mac is always there. The window lets go of the other folder.
            cx.emit(SidebarEvent::OpenComputerFiles {
                machine: Machine::Local,
                show: open && (files || (at && page)),
            });
            if files {
                self.settings = None;
                self.surface = Surface::Files;
                self.agent_surface = Surface::Files;
                self.sync_shells(cx);
            }
        } else if at && open && !files {
            self.open_computers(cx);
        }
        cx.notify();
    }

    /// The shared header, for what is not the ordinary drawer.
    pub(in crate::app) fn panel_header(
        &self,
        header: super::context_drawer::PanelHeader,
        cx: &App,
    ) -> AnyElement {
        self.context_drawer.read(cx).panel_header(header, cx)
    }
}
