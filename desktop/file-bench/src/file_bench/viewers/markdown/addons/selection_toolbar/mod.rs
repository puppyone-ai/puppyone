//! Markdown selection formatting toolbar (product
//! `core/interaction/selection-toolbar/`, `TA-60`, `R8` `ADDON_CORE_PORTS`):
//! a floating bar over a non-empty selection in Live Preview with the
//! block type (a menu of paragraph, headings, quote and lists) and inline
//! controls (bold, italic, underline, strikethrough, code, highlight with
//! five colours, link), each marked pressed when its format covers the
//! selection.
//!
//! - It shows while the editor (or the bar) has focus, the selection is
//!   formattable prose, no pointer drag or IME composition is under way and
//!   Escape has not dismissed it for this selection.
//! - ⌥F10 moves focus to the bar; arrows, Home / End move between its
//!   controls (and a menu's choices), Enter / Space run one, Escape closes
//!   the menu, then the bar, returning focus to the text.
//! - Controls run the format's own commands, so every choice is one
//!   undoable transaction and the source stays the only truth.
//! - Imports ONLY the `core::interaction::selection_toolbar` port.
mod render;

use crate::file_bench::{
    engines::{
        text::state::{Applied, EditorState},
        view::{EditorView, plugins::ViewPlugin},
    },
    viewers::markdown::core::interaction::selection_toolbar::{
        self as port, BlockType, HighlightColor, InlineAction, ToolbarAction, ToolbarProvider,
    },
};
use gpui::{prelude::*, *};
use std::{
    any::Any,
    cell::{Cell, OnceCell},
    rc::Rc,
};

actions!(
    markdown_selection_toolbar,
    [
        FocusSelectionToolbar,
        PreviousControl,
        NextControl,
        FirstControl,
        LastControl,
        ActivateControl,
        CloseSelectionToolbar,
    ]
);

/// The editor's context entry while the add-on is installed (⌥F10).
pub const HOST_CONTEXT: &str = "MarkdownSelectionToolbarHost";
/// The focused bar's own context.
pub const KEY_CONTEXT: &str = "MarkdownSelectionToolbar";

/// An open choice menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Menu {
    Block,
    Highlight,
}

/// The keyboard cursor while the bar has focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cursor {
    /// `0` is the block control, then the inline controls.
    Row(usize),
    Menu(usize),
}

/// The row's controls: the block control and the inline ones.
const ROW: usize = 1 + InlineAction::ALL.len();

fn menu_len(menu: Menu) -> usize {
    match menu {
        Menu::Block => BlockType::ALL.len(),
        Menu::Highlight => HighlightColor::all().count() + 1,
    }
}

/// The highlight menu's choices: the colours, then "Remove highlight".
fn color_at(index: usize) -> Option<HighlightColor> {
    HighlightColor::all().nth(index)
}

pub struct SelectionToolbarAddon {
    provider: ToolbarProvider,
    /// Live Preview (`MarkdownExtension::live`).
    live: Rc<Cell<bool>>,
    focus: OnceCell<FocusHandle>,
    /// The selection and revision the bar was last reset for.
    seen: Option<(usize, usize, u64)>,
    dismissed: bool,
    dragging: bool,
    menu: Option<Menu>,
    cursor: Option<Cursor>,
    /// Whether the last frame showed the bar (Escape dismisses only then).
    shown: Cell<bool>,
}

impl SelectionToolbarAddon {
    pub fn install(provider: ToolbarProvider, live: Rc<Cell<bool>>) -> Box<dyn ViewPlugin> {
        Box::new(Self {
            provider,
            live,
            focus: OnceCell::new(),
            seen: None,
            dismissed: false,
            dragging: false,
            menu: None,
            cursor: None,
            shown: Cell::new(false),
        })
    }

    /// A new selection or text shows the bar again with its menus closed.
    fn reset_for(&mut self, state: &EditorState) {
        let s = state.selection;
        let key = (s.anchor, s.head, state.revision);
        if self.seen != Some(key) {
            self.seen = Some(key);
            self.dismissed = false;
            self.menu = None;
        }
    }

    fn focus_handle(&self, cx: &mut App) -> FocusHandle {
        self.focus.get_or_init(|| cx.focus_handle()).clone()
    }
}

#[cfg(test)]
impl SelectionToolbarAddon {
    pub(crate) fn open_menu(&self) -> Option<Menu> {
        self.menu
    }
    pub(crate) fn toolbar_focus(&self) -> Option<FocusHandle> {
        self.focus.get().cloned()
    }
}

fn addon(view: &mut EditorView) -> Option<&mut SelectionToolbarAddon> {
    view.plugin_mut::<SelectionToolbarAddon>()
}

/// Run `action` on the document and return focus to the text.
pub(crate) fn run(
    view: &mut EditorView,
    action: ToolbarAction,
    window: &mut Window,
    cx: &mut Context<EditorView>,
) {
    if let Some(addon) = addon(view) {
        addon.menu = None;
        addon.cursor = None;
    }
    if let Some(command) = port::command(action) {
        view.run_command(&command, window, cx);
    }
    view.focus(window, cx);
    cx.notify();
}

/// Open or close `menu`; from the keyboard the cursor enters it on the
/// checked choice.
pub(crate) fn toggle_menu(
    view: &mut EditorView,
    menu: Menu,
    keyboard: bool,
    cx: &mut Context<EditorView>,
) {
    let model = model_of(view);
    let Some(addon) = addon(view) else {
        return;
    };
    if addon.menu == Some(menu) {
        addon.menu = None;
        if keyboard {
            addon.cursor = Some(Cursor::Row(trigger(menu)));
        }
    } else {
        addon.menu = Some(menu);
        if keyboard {
            let checked = model.as_ref().and_then(|m| match menu {
                Menu::Block => BlockType::ALL.iter().position(|b| *b == m.block),
                Menu::Highlight => m.checked_color().map(|c| {
                    c.and_then(|c| HighlightColor::all().position(|x| x == c))
                        .unwrap_or(menu_len(Menu::Highlight) - 1)
                }),
            });
            addon.cursor = Some(Cursor::Menu(checked.unwrap_or(0)));
        }
    }
    cx.notify();
}

fn trigger(menu: Menu) -> usize {
    match menu {
        Menu::Block => 0,
        Menu::Highlight => {
            1 + InlineAction::ALL
                .iter()
                .position(|a| *a == InlineAction::Highlight)
                .unwrap_or(0)
        }
    }
}

fn model_of(view: &EditorView) -> Option<port::ToolbarModel> {
    let addon = view.plugin::<SelectionToolbarAddon>()?;
    (addon.provider)(view.state(), view.read_only())
}

/// Run the control under the keyboard cursor.
fn activate(view: &mut EditorView, window: &mut Window, cx: &mut Context<EditorView>) {
    let Some(model) = model_of(view) else {
        return;
    };
    let Some(addon) = addon(view) else {
        return;
    };
    match (addon.cursor, addon.menu) {
        (Some(Cursor::Row(0)), _) => toggle_menu(view, Menu::Block, true, cx),
        (Some(Cursor::Row(i)), _) => {
            let action = InlineAction::ALL[i - 1];
            if !model.enabled(action) {
                return;
            }
            if action == InlineAction::Highlight {
                toggle_menu(view, Menu::Highlight, true, cx);
            } else {
                run(view, ToolbarAction::Inline(action), window, cx);
            }
        }
        (Some(Cursor::Menu(i)), Some(Menu::Block)) => {
            run(view, ToolbarAction::Block(BlockType::ALL[i]), window, cx)
        }
        (Some(Cursor::Menu(i)), Some(Menu::Highlight)) => {
            run(view, ToolbarAction::Highlight(color_at(i)), window, cx)
        }
        _ => {}
    }
}

/// Move the keyboard cursor (`onToolbarKeyDown`): within the open menu, else
/// along the row; either way it wraps.
fn step(view: &mut EditorView, to: Step, cx: &mut Context<EditorView>) {
    let Some(addon) = addon(view) else {
        return;
    };
    let (index, len, menu) = match (addon.cursor, addon.menu) {
        (Some(Cursor::Menu(i)), Some(menu)) => (i, menu_len(menu), true),
        (Some(Cursor::Row(i)), _) => (i, ROW, false),
        _ => (0, ROW, false),
    };
    let next = match to {
        Step::Previous => (index + len - 1) % len,
        Step::Next => (index + 1) % len,
        Step::First => 0,
        Step::Last => len - 1,
    };
    addon.cursor = Some(if menu {
        Cursor::Menu(next)
    } else {
        Cursor::Row(next)
    });
    cx.notify();
}

#[derive(Clone, Copy)]
enum Step {
    Previous,
    Next,
    First,
    Last,
}

/// Escape: a menu closes back to its control, then the bar closes and the
/// text takes focus.
fn close(view: &mut EditorView, window: &mut Window, cx: &mut Context<EditorView>) {
    let Some(addon) = addon(view) else {
        return;
    };
    if let Some(menu) = addon.menu.take() {
        addon.cursor = Some(Cursor::Row(trigger(menu)));
    } else {
        addon.dismissed = true;
        addon.cursor = None;
        view.focus(window, cx);
    }
    cx.notify();
}

impl ViewPlugin for SelectionToolbarAddon {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn key_context(&self) -> Option<&'static str> {
        Some(HOST_CONTEXT)
    }

    fn register_keymap(&self, cx: &mut App) {
        cx.bind_keys([KeyBinding::new(
            "alt-f10",
            FocusSelectionToolbar,
            Some(HOST_CONTEXT),
        )]);
        let c = Some(KEY_CONTEXT);
        cx.bind_keys([
            KeyBinding::new("left", PreviousControl, c),
            KeyBinding::new("up", PreviousControl, c),
            KeyBinding::new("right", NextControl, c),
            KeyBinding::new("down", NextControl, c),
            KeyBinding::new("home", FirstControl, c),
            KeyBinding::new("end", LastControl, c),
            KeyBinding::new("enter", ActivateControl, c),
            KeyBinding::new("space", ActivateControl, c),
            KeyBinding::new("escape", CloseSelectionToolbar, c),
        ]);
    }

    fn bind_actions(&self, root: Div, cx: &mut Context<EditorView>) -> Div {
        root.on_action(cx.listener(|view, _: &FocusSelectionToolbar, window, cx| {
            let shown = view
                .plugin::<SelectionToolbarAddon>()
                .is_some_and(|a| a.shown.get());
            if !shown {
                cx.propagate();
                return;
            }
            let Some(addon) = addon(view) else {
                return;
            };
            addon.cursor = Some(Cursor::Row(0));
            let focus = addon.focus_handle(cx);
            focus.focus(window, cx);
            cx.notify();
        }))
    }

    fn on_applied(&mut self, _applied: &Applied, state: &EditorState) {
        self.reset_for(state);
    }

    fn on_selection_changed(
        &mut self,
        state: &EditorState,
        _focused: bool,
        pointer_selecting: bool,
    ) {
        self.dragging = pointer_selecting;
        self.reset_for(state);
    }

    fn on_escape(&mut self, _state: &EditorState) -> bool {
        if self.menu.take().is_some() {
            return true;
        }
        if self.shown.get() && !self.dismissed {
            self.dismissed = true;
            return true;
        }
        false
    }

    fn overlay(
        &self,
        view: &EditorView,
        window: &mut Window,
        cx: &mut Context<EditorView>,
    ) -> Vec<AnyElement> {
        let focus = self.focus_handle(cx);
        let toolbar_focused = focus.is_focused(window);
        let focused = Focusable::focus_handle(view, cx).contains_focused(window, cx);
        let model = (self.live.get()
            && focused
            && window.is_window_active()
            && !self.dragging
            && !self.dismissed
            && !view.composing())
        .then(|| (self.provider)(view.state(), view.read_only()))
        .flatten();
        let elements = model.and_then(|model| {
            render::toolbar(
                render::Input {
                    model: &model,
                    menu: self.menu,
                    cursor: self.cursor.filter(|_| toolbar_focused),
                    focus: &focus,
                    dark: view.dark(),
                },
                view,
                window,
                cx,
            )
        });
        self.shown.set(elements.is_some());
        elements.unwrap_or_default()
    }
}

/// The bar's own key bindings, on its focused surface.
pub(crate) fn bind_toolbar_keys<E: InteractiveElement>(
    element: E,
    entity: WeakEntity<EditorView>,
) -> E {
    let on = |entity: &WeakEntity<EditorView>,
              f: fn(&mut EditorView, &mut Window, &mut Context<EditorView>)| {
        let entity = entity.clone();
        move |window: &mut Window, cx: &mut App| {
            let _ = entity.update(cx, |view, cx| f(view, window, cx));
        }
    };
    let previous = on(&entity, |v, _, cx| step(v, Step::Previous, cx));
    let next = on(&entity, |v, _, cx| step(v, Step::Next, cx));
    let first = on(&entity, |v, _, cx| step(v, Step::First, cx));
    let last = on(&entity, |v, _, cx| step(v, Step::Last, cx));
    let activate = on(&entity, activate);
    let close = on(&entity, close);
    element
        .on_action(move |_: &PreviousControl, w, cx| previous(w, cx))
        .on_action(move |_: &NextControl, w, cx| next(w, cx))
        .on_action(move |_: &FirstControl, w, cx| first(w, cx))
        .on_action(move |_: &LastControl, w, cx| last(w, cx))
        .on_action(move |_: &ActivateControl, w, cx| activate(w, cx))
        .on_action(move |_: &CloseSelectionToolbar, w, cx| close(w, cx))
}
