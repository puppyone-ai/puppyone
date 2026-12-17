//! All computers is a presentation of the current ADE window. Highlighting a
//! tile never changes ActiveContext, opens a workspace, or wakes a machine.
mod grid;
mod motion;

use super::{
    Shell,
    agent_bench::AgentCore,
    agent_sidebar::AgentSidebar,
    at, chrome, panes,
    right_sidebar::RightSidebar,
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
        components::{ComputerIdentity, ComputerMark, Icon, ProductIcon, tooltip},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

pub(super) const ASPECT: f32 = 16. / 10.;

pub(super) struct Activity {
    pub icon: Option<String>,
    pub card: String,
    pub title: SharedString,
    pub mark: Option<Mark>,
}

pub(super) struct Computer {
    pub machine: Machine,
    pub key: String,
    pub identity: ComputerIdentity,
    pub title: SharedString,
    pub offline: bool,
    pub creating: bool,
    pub waiting: bool,
    pub activities: Vec<Activity>,
    /// Without a picture, the tile reads as this computer's latest work.
    pub kind: SharedString,
    pub recent: Vec<Activity>,
    pub last_active: Option<String>,
}

/// Borrow the same handles as the regular ADE shell, never a second bench or
/// a second connection. The grid and the flying glass use one rendering path.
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
) -> (Option<AnyElement>, Option<AnyElement>) {
    let mut scene = Scene {
        agent: &mut shell.agent,
        chrome: &shell.chrome,
        sidebar: &shell.sidebar,
        cloud: &shell.cloud,
    };
    let flight = scene.overview_flight(frame, window, cx);
    (scene.overview_page(frame, window, cx), flight)
}

#[derive(Default)]
pub(super) struct Overview {
    pub selected: Option<Machine>,
    pub cycling: bool,
    pub return_focus: Option<FocusHandle>,
    scroll: ScrollHandle,
    reveal: bool,
    columns: usize,
    tiles: Rc<RefCell<HashMap<Machine, Rect>>>,
    flight: Option<motion::Flight>,
}

impl Overview {
    pub fn open(&self) -> bool {
        self.selected.is_some()
    }
    /// The preview is the shared motion. Lay out the destination immediately
    /// so the ordinary edge slide cannot clip its header or reflow the chat.
    pub fn flying_in(&self) -> bool {
        !self.open() && self.flight.is_some()
    }
    pub fn cancel_flight(&mut self) {
        self.flight = None;
    }
    pub fn show(&mut self, current: Machine, returning: Option<Computer>) {
        self.tiles.borrow_mut().clear();
        self.flight = returning.map(|m| motion::Flight::new(m, true));
        self.selected = Some(current);
        self.reveal = true;
    }
    pub fn fly_in(&mut self, m: Computer) {
        if self.tiles.borrow().contains_key(&m.machine) {
            self.flight = Some(motion::Flight::new(m, false));
        }
    }

    // The right pane keeps its committed width, surface and open state. Only
    // its presentation disappears. Esc restores the exact previous layout.
    pub fn arrange(&self, panes: &mut panes::PaneFrames, width: f32) {
        if self.open() {
            panes.end = None;
            panes.end_hidden = true;
            panes.layout.editor.w = (width - panes.layout.editor.x).max(0.);
        }
    }

    pub fn move_highlight(&mut self, key: &str, computers: &[Computer]) {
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
