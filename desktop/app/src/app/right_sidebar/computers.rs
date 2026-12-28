//! The right side as a look at the computers (`sidebar_computers`). The left
//! sidebar chooses the chat, this side chooses the computer, and neither moves
//! the other. Files, previews and Settings stay the ordinary drawer: they
//! belong to the folder the window has open, so only the chat's own computer
//! offers them.
use super::{RightSidebar, SidebarEvent, Surface};
use crate::app::sessions::Machine;
use crate::features::{flags, settings::ComputersPanel};
use gpui::{AnyElement, App, Context};

/// What this side was pointed at.
#[derive(Clone, Debug, PartialEq, Eq)]
enum At {
    Computer(Machine),
    Phone,
}

/// Kept for as long as the mode is on; opening and closing the side does not
/// forget it.
pub(super) struct Computers {
    style: ComputersPanel,
    /// None: every computer (two levels), or the chat's own (one page).
    at: Option<At>,
    /// The Files tab of a computer that is not the chat's.
    files: bool,
    wide: bool,
}

/// What this side shows now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) enum Look {
    Wall,
    Screen(Machine),
    /// A computer whose files this window does not have open.
    Files(Machine),
    /// The ordinary drawer of the chat's own computer.
    Drawer(Machine),
    Phone,
}

impl Look {
    pub(in crate::app) fn machine(&self) -> Option<&Machine> {
        match self {
            Self::Screen(m) | Self::Files(m) | Self::Drawer(m) => Some(m),
            Self::Wall | Self::Phone => None,
        }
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
        match machine {
            Machine::Local => false,
            Machine::Remote(_) => flags::personal_screen_offered(cx),
            Machine::Cloud(_) => flags::cloud_screen_enabled(&self.preferences, cx),
        }
    }

    pub(in crate::app) fn look(&self, cx: &App) -> Option<Look> {
        let c = self.computers.as_ref()?;
        if self.surface != Surface::Screen {
            return Some(Look::Drawer(self.own_machine(cx)));
        }
        let machine = match &c.at {
            Some(At::Phone) => return Some(Look::Phone),
            Some(At::Computer(machine)) => machine.clone(),
            None if c.style == ComputersPanel::TwoLevels => return Some(Look::Wall),
            None => self.own_machine(cx),
        };
        Some(if c.files || !self.has_screen_tab(&machine, cx) {
            Look::Files(machine)
        } else {
            Look::Screen(machine)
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
        if self.computers_panel() == style {
            return;
        }
        match (style, &mut self.computers) {
            (Some(style), Some(c)) => {
                c.style = style;
                c.wide = false;
            }
            (Some(style), None) => {
                self.computers = Some(Computers {
                    style,
                    // An open drawer keeps showing its computer.
                    at: (self.surface == Surface::Screen)
                        .then(|| At::Computer(self.own_machine(cx))),
                    files: false,
                    wide: false,
                });
                self.navigation.forget_screens();
            }
            (None, _) => {
                self.computers = None;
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
        self.sync_shells(cx);
        self.sync_screen_visibility(cx);
        cx.notify();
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
        let own = self.own_machine(cx) == machine;
        let screen = self.has_screen_tab(&machine, cx);
        let Some(c) = &mut self.computers else {
            return;
        };
        c.at = Some(At::Computer(machine));
        c.files = false;
        // Going inside a computer is for using it.
        if c.style == ComputersPanel::TwoLevels {
            c.wide = true;
        }
        if own && !screen {
            return self.open_files(cx);
        }
        self.show_look(cx);
    }

    /// Show what `computers` points at instead of the ordinary drawer.
    fn show_look(&mut self, cx: &mut Context<Self>) {
        self.set_surface(Surface::Screen, cx);
        self.set_open(true, cx);
        cx.notify();
    }

    /// The Files tab. Only the chat's computer has its folder open here.
    pub(in crate::app) fn look_at_files(&mut self, cx: &mut Context<Self>) {
        let Some(machine) = self.look(cx).and_then(|l| l.machine().cloned()) else {
            return;
        };
        if machine == self.own_machine(cx) {
            return self.open_files(cx);
        }
        if let Some(c) = &mut self.computers {
            c.files = true;
        }
        cx.notify();
    }

    pub(in crate::app) fn look_at_phone(&mut self, cx: &mut Context<Self>) {
        if self.look(cx) == Some(Look::Phone) && self.context_drawer.read(cx).showing_phone() {
            return;
        }
        let Some(c) = &mut self.computers else {
            return;
        };
        c.at = Some(At::Phone);
        c.files = false;
        self.show_look(cx);
        self.context_drawer.update(cx, |d, cx| d.select_phone(cx));
        self.settle_phone(cx);
    }

    /// The phone went away (disconnected, or mirroring turned off): the
    /// computer it is connected to takes its place.
    pub(super) fn settle_phone(&mut self, cx: &mut Context<Self>) {
        let gone = self
            .computers
            .as_ref()
            .is_some_and(|c| c.at == Some(At::Phone))
            && self.panes.read(cx).right().open
            && !self.context_drawer.read(cx).showing_phone();
        if !gone {
            return;
        }
        let own = self.own_machine(cx).is_local();
        if let Some(c) = &mut self.computers {
            c.at = Some(At::Computer(Machine::Local));
        }
        if own && self.surface == Surface::Screen {
            self.set_surface(Surface::Files, cx);
        }
        cx.notify();
    }

    pub(in crate::app) fn phone_view(&self, cx: &App) -> Option<AnyElement> {
        self.context_drawer.read(cx).phone_view()
    }

    pub(in crate::app) fn disconnect_phone(&mut self, cx: &mut Context<Self>) {
        self.context_drawer.update(cx, |d, cx| {
            let added = d.has_phone(cx);
            d.leave_phone(added, cx);
        });
    }

    /// Back to every computer (two levels).
    pub(in crate::app) fn show_wall(&mut self, cx: &mut Context<Self>) {
        let Some(c) = &mut self.computers else {
            return;
        };
        c.at = None;
        c.files = false;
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
            Some(At::Phone) => self.look_at_phone(cx),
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

    /// The computer this side was pointed at, when it can go away.
    pub(in crate::app) fn chosen_computer(&self) -> Option<&Machine> {
        match &self.computers.as_ref()?.at {
            Some(At::Computer(machine)) if !machine.is_local() => Some(machine),
            _ => None,
        }
    }

    /// It left the catalog: it cannot stay on this side.
    pub(in crate::app) fn forget_computer(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = &mut self.computers {
            c.at = None;
            c.files = false;
            c.wide = false;
            cx.notify();
        }
    }

    /// The chat is on another computer (`from` the one it left) or in another
    /// folder. This side stays where it is; only files close with their folder.
    pub(super) fn chat_moved(&mut self, from: Option<Machine>, cx: &mut Context<Self>) {
        let open = self.panes.read(cx).right().open;
        let own = self.own_machine(cx);
        let screen = from.as_ref().is_some_and(|m| self.has_screen_tab(m, cx));
        let drawer = self.surface != Surface::Screen;
        let Some(c) = &mut self.computers else {
            return;
        };
        if let Some(from) = from
            && (!open || drawer)
        {
            // The computer whose files were open shows its screen instead. With
            // no screen, or nobody looking, start at the chat's computer.
            c.at = (open && screen).then_some(At::Computer(from));
            c.files = false;
            if c.at.is_none() && c.style == ComputersPanel::TwoLevels && open {
                c.at = Some(At::Computer(own.clone()));
            }
            self.settings = None;
            self.surface = Surface::Screen;
        }
        // The computer in view now has its folder open in this window.
        if self.look(cx) == Some(Look::Files(own)) {
            self.surface = Surface::Files;
            if open && self.context_drawer.read(cx).remote_device(cx).is_none() {
                cx.emit(SidebarEvent::ComputeSurfaceOpened);
            }
        }
        self.agent_surface = self.surface;
        self.sync_shells(cx);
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
