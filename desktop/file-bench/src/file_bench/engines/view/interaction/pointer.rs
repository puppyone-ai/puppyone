//! Pointer selection (click, shift-click, double/triple click, drag by
//! granularity), plugin pointer hooks, and wheel scrolling.
use super::super::{
    editor::{Drag, EditorView, Granularity},
    extension::plugins::{PluginDropOutcome, PluginPointerCx, PluginPointerOutcome},
};
use crate::file_bench::engines::text::{
    selection::Selection,
    state::{Annotation, Transaction},
    words,
};
use gpui::*;

pub(in crate::file_bench::engines::view) struct LinkPress {
    activation: super::super::extension::LinkActivation,
    position: Point<Pixels>,
    revision: u64,
    anchor: usize,
}

impl EditorView {
    fn link_for(
        &mut self,
        position: Point<Pixels>,
        release: bool,
    ) -> Option<super::super::extension::LinkActivation> {
        let layout = self.caches.layout.as_ref()?;
        if layout.revision != self.state.revision || !layout.bounds.contains(&position) {
            return None;
        }
        let point = layout.to_layout(position, self.scroll_y);
        let (offset, _) = layout.offset_at(point);
        for offset in [offset, self.state.doc.clamp(offset.saturating_sub(1))] {
            if let Some(link) = self.extensions.link_at(&self.state, offset, release)
                && layout
                    .range_boxes(link.label.clone())
                    .iter()
                    .any(|bounds| bounds.contains(&point))
            {
                return Some(link);
            }
        }
        None
    }

    pub(super) fn offset_for(&self, position: Point<Pixels>) -> Option<(usize, bool)> {
        let layout = self.caches.layout.as_ref()?;
        let (offset, upstream) = layout.offset_at(layout.to_layout(position, self.scroll_y));
        Some((self.state.doc.clamp(offset), upstream))
    }

    pub(in crate::file_bench::engines::view) fn mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus.focus(window, cx);
        if event.button != MouseButton::Left {
            return;
        }
        let Some((offset, upstream)) = self.offset_for(event.position) else {
            return;
        };
        if event.modifiers.alt && event.click_count == 1 && !event.modifiers.shift {
            self.pointer.drag = None;
            self.add_selection(
                Selection {
                    upstream,
                    ..Selection::cursor(offset)
                },
                cx,
            );
            return;
        }
        self.secondary.clear();
        self.pointer.link_press = None;
        if event.click_count == 1
            && self.state.selection.is_empty()
            && !self.composing()
            && !self.read_only()
        {
            self.pointer.link_press =
                self.link_for(event.position, false)
                    .map(|activation| LinkPress {
                        activation,
                        position: event.position,
                        revision: self.state.revision,
                        anchor: self.state.selection.anchor,
                    });
        }
        let granularity = match event.click_count {
            2 => {
                let r = words::group_at_in(&self.state.doc, offset);
                Granularity::Word(r.start, r.end)
            }
            n if n >= 3 => {
                let line = self.state.doc.line_index(offset);
                let r = self.state.doc.line_range(line);
                let end = if line + 1 < self.state.doc.line_count() {
                    self.state.doc.line_range(line + 1).start
                } else {
                    r.end
                };
                Granularity::Line(r.start, end)
            }
            _ => Granularity::Char,
        };
        let selection = match granularity {
            Granularity::Char if event.modifiers.shift => {
                Selection::range(self.state.selection.anchor, offset)
            }
            Granularity::Char => Selection {
                upstream,
                ..Selection::cursor(offset)
            },
            Granularity::Word(a, b) | Granularity::Line(a, b) => Selection::range(a, b),
        };
        let anchor = if event.modifiers.shift {
            self.state.selection.anchor
        } else {
            selection.anchor
        };
        self.pointer.drag = Some(Drag {
            anchor,
            granularity,
            position: event.position,
            moved: false,
            last_frame: None,
        });
        self.dispatch(
            Transaction::select(selection).with_annotation(Annotation::SELECT_POINTER),
            cx,
        );
    }

    pub(in crate::file_bench::engines::view) fn mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pointer.link_press.as_ref().is_some_and(|press| {
            (press.position.x - event.position.x).abs() > px(4.)
                || (press.position.y - event.position.y).abs() > px(4.)
                || event.pressed_button != Some(MouseButton::Left)
        }) {
            self.pointer.link_press = None;
        }

        let max_scroll = self.max_scroll();
        let mut pctx = PluginPointerCx {
            state: &self.state,
            layout: self.caches.layout.as_deref(),
            scroll_y: self.scroll_y,
            max_scroll,
            read_only: self.read_only,
            scroll_delta: 0.,
            notify: false,
        };
        let mut consumed = false;
        for plugin in &mut self.extensions.plugins {
            if plugin.on_mouse_move(event, &mut pctx) == PluginPointerOutcome::Consumed {
                consumed = true;
                break;
            }
        }
        let (scroll_delta, notify) = (pctx.scroll_delta, pctx.notify);
        if scroll_delta != 0. {
            self.scroll_by(scroll_delta, window, cx);
        } else if notify {
            cx.notify();
        }
        if consumed {
            return;
        }

        if event.pressed_button != Some(MouseButton::Left) {
            self.end_selection_drag(cx);
            return;
        }
        self.track_selection(event.position, false, cx);
    }

    pub(in crate::file_bench::engines::view) fn end_selection_drag(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.pointer.link_press = None;
        if self.pointer.drag.take().is_some() {
            self.extensions
                .selection_changed(&self.state, self.focused_before, false);
            cx.notify();
        }
    }

    fn track_selection(&mut self, position: Point<Pixels>, scrolled: bool, cx: &mut Context<Self>) {
        let Some(drag) = self.pointer.drag.as_mut() else {
            return;
        };
        if !scrolled && drag.position == position {
            return;
        }
        drag.position = position;
        drag.moved = true;
        if scrolled {
            self.pointer.link_press = None;
        }
        // The pointer owns scrolling until release. A pending caret reveal would
        // otherwise pull the viewport back to the old selection.
        self.pointer.reveal_caret = false;
        self.pointer.reveal_centered = false;
        self.extend_selection_drag(cx);
        // Entering the edge band can leave the same byte under the pointer.
        cx.notify();
    }

    pub(in crate::file_bench::engines::view) fn extend_selection_drag(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.pointer.drag.filter(|drag| drag.moved) else {
            return;
        };
        let Some((offset, upstream)) = self.drag_offset(drag.position) else {
            return;
        };
        let selection = match drag.granularity {
            Granularity::Char => Selection {
                upstream,
                ..Selection::range(self.state.doc.clamp(drag.anchor), offset)
            },
            Granularity::Word(a, b) | Granularity::Line(a, b) => {
                let (a, b) = (self.state.doc.clamp(a), self.state.doc.clamp(b));
                let unit = match drag.granularity {
                    Granularity::Word(..) => words::group_at_in(&self.state.doc, offset),
                    _ => {
                        let line = self.state.doc.line_index(offset);
                        let r = self.state.doc.line_range(line);
                        let end = if line + 1 < self.state.doc.line_count() {
                            self.state.doc.line_range(line + 1).start
                        } else {
                            r.end
                        };
                        r.start..end
                    }
                };
                if offset < a {
                    Selection::range(b, unit.start)
                } else {
                    Selection::range(a, unit.end.max(b))
                }
            }
        };
        if selection != self.state.selection {
            let tr = Transaction::select(selection)
                .with_annotation(Annotation::SELECT_POINTER)
                .with_scroll_into_view(false);
            self.dispatch(tr, cx);
        }
    }

    pub(in crate::file_bench::engines::view) fn mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }

        let max_scroll = self.max_scroll();
        let mut pctx = PluginPointerCx {
            state: &self.state,
            layout: self.caches.layout.as_deref(),
            scroll_y: self.scroll_y,
            max_scroll,
            read_only: self.read_only,
            scroll_delta: 0.,
            notify: false,
        };
        let mut drop_outcome = None;
        for plugin in &mut self.extensions.plugins {
            if let Some(outcome) = plugin.on_mouse_up(event, &mut pctx) {
                drop_outcome = Some(outcome);
                break;
            }
        }
        let (scroll_delta, notify) = (pctx.scroll_delta, pctx.notify);
        if scroll_delta != 0. {
            self.scroll_by(scroll_delta, window, cx);
        }
        if let Some(PluginDropOutcome::Consumed(maybe_tr)) = drop_outcome {
            if let Some(tr) = maybe_tr {
                self.dispatch(tr, cx);
            } else if notify {
                cx.notify();
            }
            return;
        }

        if let Some(press) = self.pointer.link_press.take()
            && press.revision == self.state.revision
            && self.state.selection.is_empty()
            && !self.composing()
            && !self.read_only()
            && (press.position.x - event.position.x).abs() <= px(4.)
            && (press.position.y - event.position.y).abs() <= px(4.)
            && let Some(release) = self.link_for(event.position, true)
            && release.key == press.activation.key
        {
            self.follow(release.action, press.anchor, cx);
        }
        self.end_selection_drag(cx);
    }

    /// Follow a link: a position in this document moves the caret there;
    /// anything else leaves the caret at `anchor`.
    pub(in crate::file_bench::engines::view) fn follow(
        &mut self,
        action: super::super::extension::LinkAction,
        anchor: usize,
        cx: &mut Context<Self>,
    ) {
        use super::super::extension::LinkAction;
        let position = if let LinkAction::Position(position) = action {
            position
        } else {
            anchor
        };
        let mut transaction = Transaction::select(Selection::cursor(position));
        transaction.scroll_into_view = matches!(action, LinkAction::Position(_));
        self.dispatch(transaction, cx);
        match action {
            LinkAction::Workspace(paths) => {
                cx.emit(super::super::editor::EditorEvent::OpenPaths(paths))
            }
            LinkAction::External(href) => cx.open_url(&href),
            LinkAction::Position(_) => {}
        }
    }

    /// Follow a link a widget carries (a linked image).
    pub fn follow_href(&mut self, href: &str, cx: &mut Context<Self>) {
        if let Some(action) = self.extensions.link_target(&self.state, href) {
            let anchor = self.state.selection.anchor;
            self.follow(action, anchor, cx);
        }
    }

    pub(in crate::file_bench::engines::view) fn scroll_wheel(
        &mut self,
        event: &ScrollWheelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = self
            .caches
            .layout
            .as_ref()
            .and_then(|l| l.leaves.first())
            .map_or(px(20.), |l| px(l.entry.style.line_height_px()));
        // Suppress tiny vertical finger wobble while an active trackpad gesture
        // is explicitly latched to horizontal panning (or Shift+Wheel).
        if self.scroll_latch.horizontal_delta(event, line).is_some() {
            return;
        }
        let delta = event.delta.pixel_delta(line);
        let before = self.scroll_y;
        self.scroll_by(-f32::from(delta.y), window, cx);
        if self.scroll_y != before {
            self.track_selection(event.position, true, cx);
        }
    }

    pub(crate) fn scroll_by(&mut self, dy: f32, _: &mut Window, cx: &mut Context<Self>) {
        let max = self.max_scroll();
        let next = (self.scroll_y + dy).clamp(0., max);
        if next != self.scroll_y {
            self.scroll_y = next;
            cx.notify();
        }
    }

    pub(crate) fn max_scroll(&self) -> f32 {
        self.caches.layout.as_ref().map_or(0., |l| l.max_scroll())
    }
}
