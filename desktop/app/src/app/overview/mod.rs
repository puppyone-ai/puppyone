//! ADE Home. The sidebar experiment uses a full-window device wall and
//! opens a computer workspace on selection. The split overview fixture
//! keeps chat and screen focus inside Home.
pub(super) mod backdrop;
mod connection;
mod device_wall;
mod focus;
mod grid;
mod motion;
mod panel;
mod wall;

use super::{
    Shell,
    agent_bench::AgentCore,
    agent_sidebar::{AgentSidebar, device_presence::DevicePresence},
    at, chrome, panes,
    right_sidebar::{AttachedCard, RightSidebar},
    sessions::{Machine, Mark},
    views,
    window_cloud::WindowCloud,
};
use crate::{
    geometry::Rect,
    localization::{t as tr, tf},
    theme::{self, visuals},
    ui::{
        appearance::ActiveAppearance,
        components::{ComputerIdentity, ComputerMark, Icon, ProductIcon, ResizeHandle, tooltip},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

fn presence_dot(id: String, presence: DevicePresence, cx: &App) -> impl IntoElement {
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .flex_none()
        .rounded_full()
        .size(px(visuals::sidebar().led_core))
        .bg(presence.ink(&cx.palette()))
        .aria_label(presence.label())
        .tooltip(tooltip(presence.label()))
}

pub(super) const ASPECT: f32 = 16. / 10.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::app) enum GridLayout {
    #[default]
    Auto,
    Stack,
}

pub(super) struct Activity {
    pub icon: Option<String>,
    pub card: String,
    pub title: SharedString,
    pub mark: Option<Mark>,
    pub updated_at_ms: Option<i64>,
}

pub(super) struct Computer {
    pub presence: DevicePresence,
    pub machine: Machine,
    pub key: String,
    pub identity: ComputerIdentity,
    pub title: SharedString,
    /// `darwin`, `win32` or `linux`, as the computer reported it.
    pub system: Option<String>,
    /// What its screen shows until somebody has opened it.
    pub backdrop: Option<&'static str>,
    pub offline: bool,
    /// Asleep or out of reach, by the same signal as its dot in the sidebar.
    pub away: Option<&'static str>,
    pub creating: bool,
    pub connecting: bool,
    pub waiting: bool,
    pub activities: Vec<Activity>,
    /// When it last worked, beside an idle computer's name. For one that is
    /// offline, when it was last online.
    pub last_active: Option<String>,
}

/// Elements produced by Home (`Overview`) for the current ADE frame.
pub(super) struct OverviewLayers {
    /// Full-width Home computers surface (when no Chat is open in Home).
    pub main: Option<AnyElement>,
    /// The right pane, when it shows computers instead of the drawer.
    pub end: Option<EndSurface>,
    /// Resizable center/right divider when Home shows Chat beside computers.
    pub sash: Vec<AnyElement>,
    /// Shared screen transition flight when explicitly entering/leaving a machine.
    pub flight: Option<AnyElement>,
}

/// What takes the ordinary drawer's place in the right pane.
pub(super) struct EndSurface {
    pub content: AnyElement,
    /// Home's half of the window, beside the chat it opened.
    pub home: bool,
    /// The drawer is mounted inside it, with its own notices.
    pub drawer: bool,
}

/// Borrow the same handles as the regular ADE shell, never a second bench or
/// a second connection. The grid, focused screen and flying glass use one path.
struct Scene<'a> {
    agent: &'a mut AgentCore,
    sidebar: &'a Entity<RightSidebar>,
    chrome: &'a Entity<chrome::WindowChrome>,
    cloud: &'a Entity<WindowCloud>,
}

pub(super) fn layers(
    shell: &mut Shell,
    frame: &views::ViewFrame<'_>,
    window: &mut Window,
    cx: &Context<Shell>,
) -> OverviewLayers {
    let mut scene = Scene {
        agent: &mut shell.agent,
        chrome: &shell.chrome,
        sidebar: &shell.sidebar,
        cloud: &shell.cloud,
    };
    let flight = scene.overview_flight(frame, window, cx);
    let (main, end) = scene.overview_surface(frame, window, cx);
    let sash = scene.split_sash(frame, window, cx);
    OverviewLayers {
        main,
        end,
        sash,
        flight,
    }
}

#[derive(Default)]
pub(super) struct Overview {
    /// A keyboard cursor is not a page, a chat route, or a screen binding.
    pub selected: Option<Machine>,
    visible: bool,
    /// Window-local bookmarks only. Sessions owns tabs, drafts and the execution context.
    chat: Option<(Machine, String)>,
    focused: Option<Machine>,
    /// The computer whose screen the right side shows beside the chat.
    beside: Option<Machine>,
    authority: Option<String>,
    pub restoring_generation: Option<u64>,
    pub layout_mode: GridLayout,
    /// Right-pane share `[0.24, 0.72]` while showing a chat (independent of
    /// single-computer `PaneLayout.right`).
    split_ratio: Option<f32>,
    dragging_split: bool,
    split_focus: Option<FocusHandle>,
    lookup: Option<connection::Lookup>,
    lookup_error: Option<po_client::cloud_access::computers::sandbox::SandboxError>,
    pub cycling: bool,
    scroll: ScrollHandle,
    // Keep the drawer's position when a device replaces the wall, independent of Home.
    panel_scroll: ScrollHandle,
    wall_grid: wall::WallGrid,
    reveal: bool,
    columns: usize,
    tiles: Rc<RefCell<HashMap<Machine, Rect>>>,
    flight: Option<motion::Flight>,
    reflow: Option<motion::Reflow>,
}

impl Overview {
    pub fn open(&self) -> bool {
        self.visible
    }

    pub fn showing_chat(&self) -> bool {
        self.open() && self.chat.is_some()
    }

    pub fn chat(&self) -> Option<&(Machine, String)> {
        self.chat.as_ref()
    }

    pub fn set_chat(&mut self, card: Option<(Machine, String)>) {
        if card.is_none() {
            self.end_split_drag();
        }
        if self.chat.is_some() != card.is_some() {
            self.reflow = None;
        }
        self.chat = card;
    }

    pub fn focus_screen(&mut self, machine: Machine) {
        self.cancel_flight();
        self.cancel_cloud_lookup();
        self.selected = Some(machine.clone());
        self.focused = Some(machine);
    }

    pub fn back_to_grid(&mut self) {
        self.cancel_cloud_lookup();
        self.focused = None;
        self.reveal = true;
    }

    pub fn sync_authority(&mut self, authority: Option<String>) -> bool {
        if self.authority == authority {
            return false;
        }
        self.authority = authority;
        if self.chat.as_ref().is_some_and(|(m, _)| !m.is_local()) {
            self.set_chat(None);
        }
        if self.focused.as_ref().is_some_and(|m| !m.is_local()) {
            self.back_to_grid();
        }
        self.beside = None;
        self.selected = None;
        self.reflow = None;
        self.tiles.borrow_mut().clear();
        self.restoring_generation = None;
        self.cancel_flight();
        true
    }

    pub fn focused_machine(&self) -> Option<&Machine> {
        if self.open() {
            self.focused.as_ref()
        } else {
            self.beside.as_ref()
        }
    }

    /// Point the monitor beside the chat at another computer. Returns whether
    /// it has to be bound again.
    pub fn set_beside(&mut self, machine: Option<Machine>) -> bool {
        if self.beside == machine {
            return false;
        }
        self.cancel_cloud_lookup();
        self.beside = machine;
        true
    }

    /// True while Home is zoomed into a non-local computer, or the right side
    /// looks at one, and therefore owns `MachineScreen` target binding and
    /// stage placement.
    pub fn owns_screen(&self) -> bool {
        self.focused_machine().is_some_and(|m| !m.is_local())
    }

    /// The preview is the shared motion. Lay out the destination immediately
    /// so the ordinary edge slide cannot clip its header or reflow the chat.
    pub fn flying_in(&self) -> bool {
        !self.open() && self.flight.is_some()
    }

    pub fn cancel_flight(&mut self) {
        self.flight = None;
    }

    pub fn cancel_cloud_lookup(&mut self) {
        self.lookup = None;
        self.lookup_error = None;
    }

    pub fn show(&mut self, current: Machine, returning: Option<Computer>) {
        self.tiles.borrow_mut().clear();
        self.cancel_cloud_lookup();
        self.dragging_split = false;
        self.visible = true;
        self.flight = returning
            .filter(|_| self.chat.is_none() && self.focused.is_none())
            .map(|m| motion::Flight::new(m, true));
        self.selected = Some(self.focused.clone().unwrap_or(current));
        self.reveal = true;
    }

    pub fn fly_in(&mut self, m: Computer) {
        if self.focused.is_none() && self.tiles.borrow().contains_key(&m.machine) {
            self.flight = Some(motion::Flight::new(m, false));
        }
    }

    pub fn leave(&mut self) {
        self.visible = false;
        self.reflow = None;
        self.selected = None;
        self.dragging_split = false;
        self.cycling = false;
        self.restoring_generation = None;
        self.cancel_cloud_lookup();
        self.cancel_flight();
    }

    pub fn set_layout_mode(&mut self, mode: GridLayout) {
        self.layout_mode = mode;
    }

    pub fn set_split_ratio(&mut self, ratio: Option<f32>) {
        self.split_ratio = ratio.map(|r| r.clamp(0.24, 0.72));
    }

    #[cfg(test)]
    pub fn split_ratio(&self) -> Option<f32> {
        self.split_ratio
    }

    pub fn begin_split_drag(&mut self) {
        self.dragging_split = true;
    }

    pub fn end_split_drag(&mut self) -> bool {
        std::mem::take(&mut self.dragging_split)
    }

    pub fn update_split_from_pointer(&mut self, x: f32, start_x: f32, total_w: f32) -> bool {
        if !self.dragging_split || !self.showing_chat() {
            return false;
        }
        let avail = (total_w - start_x).max(1.);
        let chat_w = (x - start_x).clamp(
            theme::pane::MIN_MAIN_PANE_WIDTH.min(avail * 0.5),
            (avail - theme::pane::MIN_RIGHT_SIDEBAR_WIDTH.min(avail * 0.5)).max(0.),
        );
        let right_share = ((avail - chat_w) / avail).clamp(0.24, 0.72);
        self.split_ratio = Some(right_share);
        true
    }

    pub fn step_split(&mut self, delta_px: f32, avail: f32) {
        if !self.showing_chat() || avail <= 1. {
            return;
        }
        let current = self.split_ratio.unwrap_or(0.5);
        // Moving the divider left grows the right computers pane.
        let next = current - delta_px / avail;
        self.set_split_ratio(Some(next));
    }

    /// Computes Home's pane layout without disturbing `PaneLayout.right`:
    /// - Without Chat: computers fill the entire canvas right of the sidebar.
    /// - With Chat: splits `[editor.x .. width]` between Chat (`editor`) and
    ///   Home Computers (`auxiliary` / `panes.end`), keeping `PaneLayout.right`
    ///   and its stored drawer preferences untouched.
    pub fn arrange(&self, panes: &mut panes::PaneFrames, width: f32, device_home: bool) {
        if !self.open() {
            return;
        }
        if device_home {
            // Hide the column for this frame only. Preserve the user's pane
            // width and visibility for the workspace they return to.
            panes.start = None;
            panes.start_phase = panes::PanePhase::Closed;
            panes.layout.editor.x = 0.;
        }
        let x0 = panes.layout.editor.x;
        let avail = (width - x0).max(0.);
        if !self.showing_chat() {
            panes.end = None;
            panes.end_hidden = true;
            panes.end_phase = panes::PanePhase::Closed;
            panes.layout.editor.w = avail;
            return;
        }
        let min_chat = theme::pane::MIN_MAIN_PANE_WIDTH;
        let min_right = theme::pane::MIN_RIGHT_SIDEBAR_WIDTH;
        let right_w = if avail <= min_chat + min_right {
            (avail * 0.5).round()
        } else {
            let max_right = (avail - min_chat).max(min_right);
            let desired = (avail * self.split_ratio.unwrap_or(0.5)).round();
            desired.clamp(min_right, max_right)
        };
        let chat_w = (avail - right_w).max(0.);
        let y = panes.layout.editor.y;
        let h = panes.layout.editor.h;
        let right_rect = Rect::new(x0 + chat_w, y, right_w, h);
        panes.layout.editor.w = chat_w;
        panes.layout.auxiliary = right_rect;
        panes.end = Some(right_rect);
        // Suppress PaneLayout's own ContextDrawer sash; Overview renders its
        // dedicated Home split sash instead.
        panes.end_hidden = true;
        panes.end_phase = panes::PanePhase::Open;
    }

    pub fn move_highlight(&mut self, key: &str, computers: &[Computer]) {
        if computers.is_empty() {
            return;
        }
        let index = computers
            .iter()
            .position(|m| Some(&m.machine) == self.selected.as_ref())
            .unwrap_or(0);
        let cols = self.columns.max(1);
        let next = match key {
            "cycle" => (1..=computers.len())
                .map(|n| (n + index) % computers.len())
                .find(|&n| !computers[n].offline && !computers[n].creating),
            "left" => index.checked_sub(1),
            "right" => Some(index + 1),
            "up" => index.checked_sub(cols),
            "down" => Some(index + cols),
            _ => None,
        };
        if let Some(i) = next
            && let Some(m) = computers.get(i)
        {
            self.selected = Some(m.machine.clone());
            self.scroll.scroll_to_item(i / cols);
        }
    }
}

impl Scene<'_> {
    fn overview_surface(
        &mut self,
        frame: &views::ViewFrame<'_>,
        window: &Window,
        cx: &Context<Shell>,
    ) -> (Option<AnyElement>, Option<EndSurface>) {
        if !self.agent.overview.open() {
            return (None, self.computers_panel(frame, window, cx));
        }
        let home = |content| EndSurface {
            content,
            home: true,
            drawer: false,
        };
        let in_end = self.agent.overview.showing_chat();
        if in_end && self.sidebar.read(cx).home_detail() {
            self.agent.overview.reflow = None;
            return (None, Some(home(self.sidebar.clone().into_any_element())));
        }
        let panel = if in_end {
            frame.layout.auxiliary
        } else {
            frame.layout.editor
        };
        let computers = self.agent.sidebar.read(cx).computers(cx);
        if self.agent.sidebar.read(cx).sidebar_computers(cx) {
            return (
                Some(self.device_wall(computers, panel, frame, window, cx)),
                None,
            );
        }
        let t = cx.palette();
        let ground = if in_end { t.auxiliary() } else { t.canvas };
        let transition = self.screen_reflow(
            &computers,
            ground,
            theme::HEADER,
            |scene, m, fade, cx| scene.transition_glass(m, true, fade, cx),
            window,
            cx,
        );
        let content = if self.agent.overview.focused.is_some() {
            self.overview_focus(computers, panel, in_end, frame, window, cx)
        } else {
            self.overview_grid(computers, panel, in_end, frame, window, cx)
        };
        let content = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(content)
            .children(transition)
            .into_any_element();
        if in_end {
            (None, Some(home(content)))
        } else {
            (Some(content), None)
        }
    }

    fn split_sash(
        &mut self,
        frame: &views::ViewFrame<'_>,
        window: &Window,
        cx: &Context<Shell>,
    ) -> Vec<AnyElement> {
        if !self.agent.overview.showing_chat() || self.cloud.read(cx).screen_expanded(cx) {
            return Vec::new();
        }
        let editor = frame.layout.editor;
        let right = frame.layout.auxiliary;
        if right.w <= 0.5 {
            return Vec::new();
        }
        let t = cx.palette();
        let half = theme::metric::PANE_SASH / 2.;
        let left = (editor.right() - half).max(editor.x);
        let seam = editor.right() - left;
        let focus = self
            .agent
            .overview
            .split_focus
            .get_or_insert_with(|| cx.focus_handle().tab_stop(true))
            .clone();
        let dragging = self.agent.overview.dragging_split;
        let start_x = editor.x;
        let total_w = frame.w;
        let avail = (total_w - start_x).max(1.);
        let shell_start = cx.weak_entity();
        let shell_key = cx.weak_entity();
        let shell_track = cx.weak_entity();

        let handle = ResizeHandle::new("ade-overview-sash", Axis::Horizontal)
            .debug_selector(|| "ade-overview-sash".into())
            .divider(t.divider)
            .divider_at(seam)
            .divider_width(theme::metric::PEER_DIVIDER_WIDTH)
            .divider_selector("ade-overview-sash-divider")
            .stroke_at(seam)
            .resizing(dragging)
            .focused(focus.is_focused(window))
            .focus_ring()
            .on_drag_start(move |e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                let dbl = e.click_count >= 2;
                let _ = shell_start.update(cx, |s, cx| {
                    if dbl {
                        s.agent.overview.set_split_ratio(None);
                        s.agent.overview.end_split_drag();
                    } else {
                        s.agent.overview.begin_split_drag();
                    }
                    cx.notify();
                });
            })
            .track_focus(&focus)
            .on_key_down(move |e: &KeyDownEvent, _, cx| {
                let step = if e.keystroke.modifiers.shift {
                    32.
                } else {
                    16.
                };
                let delta = match e.keystroke.key.as_str() {
                    "left" => Some(-step),
                    "right" => Some(step),
                    _ => None,
                };
                if let Some(delta) = delta {
                    cx.stop_propagation();
                    let _ = shell_key.update(cx, |s, cx| {
                        s.agent.overview.step_split(delta, avail);
                        cx.notify();
                    });
                }
            })
            .absolute()
            .left(px(left))
            .top(px(editor.y))
            .w(px(theme::metric::PANE_SASH))
            .h(px(editor.h))
            .into_any_element();

        let tracking = canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let moves = shell_track.clone();
                window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        let _ = moves.update(cx, |s, cx| {
                            if s.agent.overview.update_split_from_pointer(
                                f32::from(e.position.x),
                                start_x,
                                total_w,
                            ) {
                                cx.notify();
                            }
                        });
                    }
                });
                let releases = shell_track.clone();
                window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble && e.button == MouseButton::Left {
                        let _ = releases.update(cx, |s, cx| {
                            if s.agent.overview.end_split_drag() {
                                cx.notify();
                            }
                        });
                    }
                });
            },
        )
        .absolute()
        .size_0()
        .into_any_element();

        vec![handle, tracking]
    }
}
