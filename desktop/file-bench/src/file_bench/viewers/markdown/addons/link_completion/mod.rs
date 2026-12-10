//! Link completion (`TA-60`, `R8` `ADDON_CORE_PORTS`): a suggestion list
//! under the caret while a link target is typed — workspace files after
//! `[[` or `[label](`, headings or table columns after `#`.
//!
//! - Typing opens it (an IME composition does not, and hides it while it
//!   is open); it closes when the caret leaves the target, the link is
//!   closed, the editor loses focus, or on Escape. Typing on in the target
//!   filters it again from the top.
//! - ↑ / ↓ move the highlight, Enter / Tab accept it, a click accepts a
//!   row. The keys are bound only while the list shows (its own key context
//!   entry), so they never reach the shortcut reference.
//! - Accepting is one undoable edit from the format's port
//!   (`link_completion::accept`).
//! - Imports ONLY the `core::interaction::link_completion` port.
mod render;

use crate::file_bench::{
    engines::{
        text::{
            change::{Assoc, ChangeSet},
            selection::Selection,
            state::{Applied, EditorState, Transaction, UserEvent},
        },
        view::{EditorView, plugins::ViewPlugin},
    },
    viewers::markdown::core::interaction::link_completion::{self as port, CompletionProvider},
};
use gpui::{prelude::*, *};
use std::{any::Any, cell::Cell};

actions!(
    markdown_link_completion,
    [
        PreviousSuggestion,
        NextSuggestion,
        AcceptSuggestion,
        CloseSuggestions,
    ]
);

/// The editor's context entry while the list shows.
pub const KEY_CONTEXT: &str = "MarkdownLinkCompletion";

pub struct LinkCompletionAddon {
    provider: CompletionProvider,
    /// Where the target the list is open for starts (`Trigger::start`).
    open: Option<usize>,
    /// The highlighted row.
    highlight: usize,
    /// Whether the last frame showed the list (its keys are bound only then).
    shown: Cell<bool>,
    list: UniformListScrollHandle,
}

/// The add-on over the format's completion port.
pub fn install(provider: CompletionProvider) -> Box<dyn ViewPlugin> {
    Box::new(LinkCompletionAddon {
        provider,
        open: None,
        highlight: 0,
        shown: Cell::new(false),
        list: UniformListScrollHandle::new(),
    })
}

impl LinkCompletionAddon {
    /// The target being typed at the caret of `state`, if any.
    fn typed(state: &EditorState) -> Option<usize> {
        let selection = state.selection;
        selection
            .is_empty()
            .then(|| port::detect(&state.doc, selection.head))
            .flatten()
            .map(|t| t.start)
    }

    /// The model of the open list, when it is for the open target.
    fn model(&self, view: &EditorView) -> Option<std::rc::Rc<port::Model>> {
        let open = self.open?;
        (self.provider)(view.state()).filter(|m| m.trigger.start == open)
    }
}

#[cfg(test)]
impl LinkCompletionAddon {
    pub(crate) fn highlighted(&self) -> Option<usize> {
        self.shown.get().then_some(self.highlight)
    }
}

fn addon(view: &mut EditorView) -> Option<&mut LinkCompletionAddon> {
    view.plugin_mut::<LinkCompletionAddon>()
}

fn shown(view: &EditorView) -> bool {
    view.plugin::<LinkCompletionAddon>()
        .is_some_and(|a| a.open.is_some() && a.shown.get())
}

/// Move the highlight by `by` rows, wrapping.
fn step(view: &mut EditorView, by: isize, cx: &mut Context<EditorView>) {
    let len = view
        .plugin::<LinkCompletionAddon>()
        .and_then(|a| a.model(view))
        .map_or(0, |m| m.suggestions.len());
    let Some(addon) = addon(view).filter(|_| len > 0) else {
        return;
    };
    let current = addon.highlight.min(len - 1) as isize;
    addon.highlight = (current + by).rem_euclid(len as isize) as usize;
    addon
        .list
        .scroll_to_item(addon.highlight, ScrollStrategy::Nearest);
    cx.notify();
}

/// Accept row `index` (the highlighted one when `None`).
pub(crate) fn accept(view: &mut EditorView, index: Option<usize>, cx: &mut Context<EditorView>) {
    let Some(plugin) = view.plugin::<LinkCompletionAddon>() else {
        return;
    };
    let Some(model) = plugin.model(view) else {
        return;
    };
    let index = index
        .unwrap_or(plugin.highlight)
        .min(model.suggestions.len().saturating_sub(1));
    let Some(suggestion) = model.suggestions.get(index) else {
        return;
    };
    let edit = port::accept(&view.state().doc, &model.trigger, suggestion);
    if let Some(addon) = addon(view) {
        addon.open = None;
    }
    view.dispatch(
        Transaction::edit(
            ChangeSet::replace(edit.range, edit.text),
            Some(Selection::cursor(edit.caret)),
            UserEvent::Command,
        ),
        cx,
    );
}

fn close(view: &mut EditorView, cx: &mut Context<EditorView>) {
    if let Some(addon) = addon(view) {
        addon.open = None;
    }
    cx.notify();
}

impl ViewPlugin for LinkCompletionAddon {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn key_context(&self) -> Option<&'static str> {
        (self.open.is_some() && self.shown.get()).then_some(KEY_CONTEXT)
    }

    fn register_keymap(&self, cx: &mut App) {
        let c = Some(KEY_CONTEXT);
        cx.bind_keys([
            KeyBinding::new("up", PreviousSuggestion, c),
            KeyBinding::new("down", NextSuggestion, c),
            KeyBinding::new("enter", AcceptSuggestion, c),
            KeyBinding::new("tab", AcceptSuggestion, c),
            KeyBinding::new("escape", CloseSuggestions, c),
        ]);
    }

    fn bind_actions(&self, root: Div, cx: &mut Context<EditorView>) -> Div {
        // A key the list no longer shows for (it closed since the frame)
        // goes on to the editor.
        fn when_shown(
            f: fn(&mut EditorView, &mut Context<EditorView>),
        ) -> impl Fn(&mut EditorView, &mut Context<EditorView>) {
            move |view, cx| {
                if shown(view) {
                    f(view, cx)
                } else {
                    cx.propagate()
                }
            }
        }
        let previous = when_shown(|v, cx| step(v, -1, cx));
        let next = when_shown(|v, cx| step(v, 1, cx));
        let accept = when_shown(|v, cx| accept(v, None, cx));
        let close = when_shown(close);
        root.on_action(cx.listener(move |v, _: &PreviousSuggestion, _, cx| previous(v, cx)))
            .on_action(cx.listener(move |v, _: &NextSuggestion, _, cx| next(v, cx)))
            .on_action(cx.listener(move |v, _: &AcceptSuggestion, _, cx| accept(v, cx)))
            .on_action(cx.listener(move |v, _: &CloseSuggestions, _, cx| close(v, cx)))
    }

    fn on_applied(&mut self, applied: &Applied, state: &EditorState) {
        let open = self
            .open
            .map(|start| applied.changes.map(start, Assoc::Before));
        let typed = Self::typed(state);
        // Typing opens the list; any edit keeps an open one on its target,
        // filtering again from the top.
        self.open = typed.filter(|t| applied.event == UserEvent::Input || open == Some(*t));
        if self.open.is_some() {
            self.highlight = 0;
            self.list.scroll_to_item(0, ScrollStrategy::Top);
        }
    }

    fn on_selection_changed(
        &mut self,
        state: &EditorState,
        _focused: bool,
        _pointer_selecting: bool,
    ) {
        if self.open.is_some() && Self::typed(state) != self.open {
            self.open = None;
        }
    }

    fn on_blur(&mut self, _state: &EditorState) -> bool {
        self.open.take().is_some()
    }

    fn overlay(
        &self,
        view: &EditorView,
        window: &mut Window,
        cx: &mut Context<EditorView>,
    ) -> Vec<AnyElement> {
        let focused = Focusable::focus_handle(view, cx).contains_focused(window, cx);
        let element = (focused && !view.read_only() && !view.composing())
            .then(|| self.model(view))
            .flatten()
            .and_then(|model| {
                render::list(
                    render::Input {
                        model: &model,
                        highlight: self.highlight.min(model.suggestions.len() - 1),
                        list: &self.list,
                        dark: view.dark(),
                    },
                    view,
                    cx,
                )
            });
        self.shown.set(element.is_some());
        element.into_iter().collect()
    }
}
