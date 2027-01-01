//! Keep a selection anchored in the document while the pointer stays in window coordinates.
use super::super::editor::EditorView;
use gpui::*;

impl EditorView {
    pub(in crate::file_bench::engines::view) fn capture_selection_drag(
        view: &Entity<Self>,
        window: &mut Window,
    ) {
        // The root's bubble listener only sees moves while hovered. Check the
        // gesture at event time so even a rapid first move can leave the pane.
        let selection = view.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture && selection.read(cx).pointer.drag.is_some() {
                selection.update(cx, |v, cx| v.mouse_move(event, window, cx));
                cx.stop_propagation();
            }
        });
        // Finish before an embedded widget can consume the release. Ordinary
        // clicks still bubble to the widget or link that owns them.
        let view = view.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture
                && event.button == MouseButton::Left
                && view.read(cx).pointer.drag.is_some_and(|drag| drag.moved)
            {
                view.update(cx, |v, cx| v.mouse_up(event, window, cx));
                cx.stop_propagation();
            }
        });
    }

    pub(super) fn drag_offset(&self, mut position: Point<Pixels>) -> Option<(usize, bool)> {
        let layout = self.caches.layout.as_ref()?;
        let bounds = layout.bounds;
        if position.y <= bounds.top() + px(1.) && layout.starts_document && self.scroll_y <= 0. {
            return Some((0, false));
        }
        if position.y >= bounds.bottom() - px(1.)
            && layout.ends_document
            && self.scroll_y >= layout.max_scroll() - 0.5
        {
            return Some((self.state.doc.len(), false));
        }
        // Offscreen overscan is a layout detail, not part of the visible selection.
        position.y = position.y.clamp(bounds.top(), bounds.bottom());
        position.x = position.x.clamp(bounds.left(), bounds.right());
        self.offset_for(position)
    }

    pub(in crate::file_bench::engines::view) fn scroll_selection_drag(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.pointer.drag.as_mut().filter(|drag| drag.moved) else {
            return;
        };
        let Some(layout) = self.caches.layout.as_ref() else {
            return;
        };
        let speed = edge_speed(layout.bounds, drag.position.y);
        let max = layout.max_scroll();
        if speed == 0.
            || (speed < 0. && self.scroll_y <= 0.)
            || (speed > 0. && self.scroll_y >= max - 0.5)
        {
            drag.last_frame = None;
            return;
        }
        // Drive only visible editors. A delayed frame must not jump a screen,
        // and releasing the button leaves no timer that can mutate selection.
        let now = cx.background_executor().now();
        if let Some(last) = drag.last_frame.replace(now) {
            let dt = now.saturating_duration_since(last).as_secs_f32().min(0.05);
            self.scroll_y = (self.scroll_y + speed * dt).clamp(0., max);
        }
        window.request_animation_frame();
    }
}

/// Pixels per second. Start gently inside the edge and accelerate outside it.
fn edge_speed(bounds: Bounds<Pixels>, y: Pixels) -> f32 {
    let height = f32::from(bounds.size.height);
    let band = 24_f32.min(height / 4.);
    let bottom = f32::from(y - bounds.bottom()) + band;
    let top = f32::from(bounds.top() - y) + band;
    let distance = bottom.max(top);
    if distance <= 0. {
        return 0.;
    }
    let speed = 80. + height.clamp(300., 800.) * (distance / 16.).min(6.);
    if bottom > top { speed } else { -speed }
}
