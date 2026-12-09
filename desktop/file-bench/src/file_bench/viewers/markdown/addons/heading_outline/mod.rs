//! Markdown heading outline rail (product
//! `core/interaction/markdownHeadingOutline.ts`, `TA-60`, `R8`
//! `ADDON_CORE_PORTS`): a quiet column of ticks in the reading gutter, one
//! per heading, with the current one marked; hovering or focusing it opens
//! a list of the headings centred in the editor, and choosing one scrolls
//! that heading to the top.
//!
//! - Live Preview only, and only while the preference is on
//!   (`outline::enabled`), the document has three headings and scrolls.
//! - The outline is the pipeline's, cached per document revision
//!   ([`OutlineProvider`]); a frame reads `O(log n)` block tops for the
//!   current heading and paints the ticks in one canvas, and the open list
//!   builds only its visible rows.
//! - Imports ONLY the `core::interaction::outline` port.
mod popover;
mod rail;

use crate::file_bench::{
    engines::view::{EditorView, plugins::ViewPlugin},
    viewers::markdown::core::interaction::outline::{
        self, Outline, OutlineProvider,
        rail::{JUMP_MARGIN, POPOVER_CLOSE_DELAY_MS, Step, active_index, step},
    },
};
use gpui::{prelude::*, *};
use std::{
    any::Any,
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
    time::Duration,
};

actions!(
    markdown_heading_outline,
    [
        NextHeading,
        PreviousHeading,
        FirstHeading,
        LastHeading,
        OpenHeading,
        CloseOutline
    ]
);

/// The key context of the focused rail (its roving keyboard cursor).
pub const KEY_CONTEXT: &str = "MarkdownHeadingOutline";

pub struct HeadingOutlineAddon {
    provider: OutlineProvider,
    /// Live Preview (`MarkdownExtension::live`).
    live: Rc<Cell<bool>>,
    /// The rail's single tab stop; arrows move a cursor between its ticks
    /// (the product's roving `tabIndex`).
    focus: OnceCell<FocusHandle>,
    focus_events: RefCell<Vec<Subscription>>,
    list: UniformListScrollHandle,
    /// The heading the pointer previews (rail or list); `Some` keeps the
    /// list open.
    previewed: Option<usize>,
    /// The tick under the pointer.
    hovered: Option<usize>,
    /// The keyboard cursor while the rail holds focus.
    cursor: Option<usize>,
    popover_hovered: bool,
    close: Option<Task<()>>,
}

impl HeadingOutlineAddon {
    pub fn install(provider: OutlineProvider, live: Rc<Cell<bool>>) -> Box<dyn ViewPlugin> {
        Box::new(Self {
            provider,
            live,
            focus: OnceCell::new(),
            focus_events: RefCell::default(),
            list: UniformListScrollHandle::new(),
            previewed: None,
            hovered: None,
            cursor: None,
            popover_hovered: false,
            close: None,
        })
    }

    /// The outline when the rail may show at all (preference, Live Preview).
    fn outline(&self, view: &EditorView) -> Option<Rc<Outline>> {
        if !outline::enabled() || !self.live.get() {
            return None;
        }
        let state = view.state();
        (self.provider)(&state.doc, state.revision)
    }

    /// Preview `index` in the open list, scrolled into view.
    fn preview(&mut self, index: usize) {
        self.close = None;
        if self.previewed != Some(index) {
            self.list.scroll_to_item(index, ScrollStrategy::Center);
        }
        self.previewed = Some(index);
    }

    fn close_now(&mut self) {
        self.close = None;
        self.previewed = None;
        self.hovered = None;
        self.popover_hovered = false;
    }

    /// The previewed heading the list marks: the keyboard cursor while the
    /// rail is focused, else the pointer's.
    fn marked(&self, focused: bool) -> Option<usize> {
        self.cursor.filter(|_| focused).or(self.previewed)
    }
}

#[cfg(test)]
impl HeadingOutlineAddon {
    /// The heading the open list previews (`None`: closed).
    pub(crate) fn previewed(&self) -> Option<usize> {
        self.previewed
    }

    pub(crate) fn cursor(&self) -> Option<usize> {
        self.cursor
    }

    pub(crate) fn rail_focus(&self) -> Option<FocusHandle> {
        self.focus.get().cloned()
    }

    pub(crate) fn outline_of(&self, view: &EditorView) -> Option<Rc<Outline>> {
        self.outline(view)
    }
}

/// The heading the rail marks current.
#[cfg(test)]
pub(crate) fn current_heading(view: &EditorView) -> Option<usize> {
    let outline = view.plugin::<HeadingOutlineAddon>()?.outline(view)?;
    current(view, &outline)
}

fn addon(view: &mut EditorView) -> Option<&mut HeadingOutlineAddon> {
    view.plugin_mut::<HeadingOutlineAddon>()
}

/// The current heading: the last whose block passed the reading marker.
fn current(view: &EditorView, outline: &Outline) -> Option<usize> {
    let headings = &outline.headings;
    active_index(headings.len(), view.scroll_top(), |i| {
        view.block_top_of(headings[i].from)
    })
}

/// Close the list after the pointer or focus has been gone for 140ms
/// (`scheduleClose`); a focused rail keeps it.
fn schedule_close(view: &mut EditorView, window: &mut Window, cx: &mut Context<EditorView>) {
    let task = cx.spawn_in(window, async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(POPOVER_CLOSE_DELAY_MS))
            .await;
        let _ = this.update_in(cx, |view, window, cx| {
            let Some(addon) = addon(view) else {
                return;
            };
            let focused = addon.focus.get().is_some_and(|f| f.is_focused(window));
            if !focused && !addon.popover_hovered && addon.hovered.is_none() {
                addon.close_now();
                cx.notify();
            }
        });
    });
    if let Some(addon) = addon(view) {
        addon.close = Some(task);
    }
}

/// Scroll heading `index` to the top (16px below it), close the list and
/// give the editor focus back; the selection stays where it was
/// (`jumpToHeading`).
fn jump(view: &mut EditorView, index: usize, window: &mut Window, cx: &mut Context<EditorView>) {
    let Some(outline) = view
        .plugin::<HeadingOutlineAddon>()
        .and_then(|a| a.outline(view))
    else {
        return;
    };
    let Some(heading) = outline.headings.get(index) else {
        return;
    };
    view.scroll_to_top_of(heading.from, JUMP_MARGIN, cx);
    if let Some(addon) = addon(view) {
        addon.close_now();
        addon.cursor = None;
    }
    view.focus(window, cx);
    cx.notify();
}

/// Move the focused rail's cursor (`onTickKeyDown`).
fn move_cursor(view: &mut EditorView, to: Step, cx: &mut Context<EditorView>) {
    let Some(outline) = view
        .plugin::<HeadingOutlineAddon>()
        .and_then(|a| a.outline(view))
    else {
        return;
    };
    let count = outline.headings.len();
    let from = view
        .plugin::<HeadingOutlineAddon>()
        .and_then(|a| a.cursor)
        .or_else(|| current(view, &outline))
        .unwrap_or(0);
    let next = step(from.min(count.saturating_sub(1)), count, to);
    if let Some(addon) = addon(view) {
        addon.cursor = Some(next);
        addon.preview(next);
    }
    cx.notify();
}

impl ViewPlugin for HeadingOutlineAddon {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn register_keymap(&self, cx: &mut App) {
        let c = Some(KEY_CONTEXT);
        cx.bind_keys([
            KeyBinding::new("down", NextHeading, c),
            KeyBinding::new("right", NextHeading, c),
            KeyBinding::new("up", PreviousHeading, c),
            KeyBinding::new("left", PreviousHeading, c),
            KeyBinding::new("home", FirstHeading, c),
            KeyBinding::new("end", LastHeading, c),
            KeyBinding::new("enter", OpenHeading, c),
            KeyBinding::new("space", OpenHeading, c),
            KeyBinding::new("escape", CloseOutline, c),
        ]);
    }

    fn overlay(
        &self,
        view: &EditorView,
        window: &mut Window,
        cx: &mut Context<EditorView>,
    ) -> Vec<AnyElement> {
        let Some(outline) = self.outline(view) else {
            return Vec::new();
        };
        let Some(layout) = view.layout() else {
            return Vec::new();
        };
        if !outline::rail::visible(outline.headings.len(), layout.max_scroll()) {
            return Vec::new();
        }
        let focus = self.focus.get_or_init(|| cx.focus_handle().tab_stop(true));
        if self.focus_events.borrow().is_empty() {
            // Focusing the rail puts its cursor on the current heading and
            // opens the list there (`onTickFocus`); leaving it drops the
            // cursor and the list follows the pointer's 140ms grace
            // (`blur` → `scheduleClose`).
            let focused = cx.on_focus(focus, window, |view, _, cx| {
                let outline = view
                    .plugin::<HeadingOutlineAddon>()
                    .and_then(|a| a.outline(view));
                let at = outline.and_then(|o| current(view, &o)).unwrap_or(0);
                if let Some(addon) = addon(view) {
                    addon.cursor = Some(at);
                    addon.preview(at);
                }
                cx.notify();
            });
            let blurred = cx.on_blur(focus, window, |view, window, cx| {
                if let Some(addon) = addon(view) {
                    addon.cursor = None;
                }
                schedule_close(view, window, cx);
                cx.notify();
            });
            self.focus_events.borrow_mut().extend([focused, blurred]);
        }
        let focused = focus.is_focused(window);
        let active = current(view, &outline);
        let geometry = rail::Geometry::of(layout, outline.headings.len());
        let Some(geometry) = geometry else {
            return Vec::new();
        };
        let mut out = vec![rail::render(
            rail::RailInput {
                headings: &outline,
                geometry,
                active,
                hovered: self.hovered,
                cursor: self.cursor.filter(|_| focused),
                focus,
                focus_visible: focused && window.last_input_was_keyboard(),
                dark: view.dark(),
            },
            cx,
        )];
        if self.previewed.is_some() {
            out.push(popover::render(
                popover::PopoverInput {
                    outline: Rc::clone(&outline),
                    geometry,
                    active,
                    marked: self.marked(focused),
                    window_width: f32::from(window.viewport_size().width),
                    list: &self.list,
                    dark: view.dark(),
                },
                cx,
            ));
        }
        out
    }
}
