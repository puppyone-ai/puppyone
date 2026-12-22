//! Arc changes only where the grid picker lives and how it can be traversed.
//! Always use the resolved, visible order and the tile's normal activation path.
use super::{model::MachineDescriptor, *};
use crate::app::space_swipe::SpaceSwipeGesture;
use crate::ui::motion::{Timeline, cubic_bezier};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Dock {
    pub(super) scroll: ScrollHandle,
    swipe: SpaceSwipeGesture,
    selected: Option<Machine>,
    slide: Option<(Timeline, f32)>,
}

impl Dock {
    /// Animate only a committed change. A remote project chooser can leave the
    /// previous machine active until the user has actually picked a project.
    pub(super) fn offset(
        &mut self,
        machines: &[MachineDescriptor],
        active: &Machine,
        window: &mut Window,
        cx: &App,
    ) -> f32 {
        let index = |machine: &Machine| machines.iter().position(|m| &m.machine == machine);
        if self.selected.as_ref() != Some(active) {
            let previous = self.selected.replace(active.clone());
            self.slide = None;
            if let Some(to) = index(active) {
                self.scroll.scroll_to_item(to);
                if let Some(from) = previous.as_ref().and_then(index) {
                    self.slide = Some((
                        Timeline::start(Duration::from_millis(190)),
                        if to > from { 1. } else { -1. },
                    ));
                }
            }
        }
        if cx.reduce_motion() {
            self.slide = None;
            return 0.;
        }
        let preview = self.swipe.preview_offset();
        if let Some((timeline, direction)) = self.slide {
            if !timeline.finished() {
                window.request_animation_frame();
                let eased = cubic_bezier(0.22, 1., 0.36, 1., timeline.time());
                return preview + direction * 48. * (1. - eased);
            }
            self.slide = None;
        }
        preview
    }
}

impl AgentSidebar {
    fn step_dock(
        &mut self,
        direction: isize,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let machines = &self.layout.rail_machines;
        let active = self.sessions.read(cx).active_machine();
        let Some(mut i) = machines.iter().position(|m| m.machine == active) else {
            return;
        };
        while let Some(next) = i
            .checked_add_signed(direction)
            .filter(|&n| n < machines.len())
        {
            i = next;
            if !machines[i].creating {
                self.select_rail_machine(machines[i].machine.clone(), at, window, cx);
                return;
            }
        }
    }

    pub(super) fn on_dock_swipe(
        &mut self,
        event: &ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dock) = &mut self.dock else { return };
        if self.menu.is_some()
            || self.account_menu_open
            || self.customizing.is_some()
            || self.history.is_some()
            || self.renaming.is_some()
            || cx.has_active_drag()
            || event.modifiers != Modifiers::none()
        {
            dock.swipe = SpaceSwipeGesture::default();
            return;
        }
        let (step, redraw) = dock
            .swipe
            .on_wheel(event.touch_phase, event.delta, Instant::now());
        if let Some(direction) = step {
            self.step_dock(direction, event.position, window, cx);
            cx.stop_propagation();
        }
        if redraw && !cx.reduce_motion() {
            cx.notify();
        }
    }

    // Listen only while the dock has keyboard focus. The composer and the
    // sidebar's search and rename inputs retain their ordinary cursor keys.
    pub(super) fn on_dock_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dock) = &self.dock else { return };
        if event.keystroke.modifiers != Modifiers::none() {
            return;
        }
        let direction = match event.keystroke.key.as_str() {
            "left" => -1,
            "right" => 1,
            _ => return,
        };
        self.step_dock(direction, dock.scroll.bounds().center(), window, cx);
        cx.stop_propagation();
    }
}
