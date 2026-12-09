//! Explorer keyboard: typed actions bound in the `Explorer` key context
//! (the focused tree), so they never shadow the editor's bindings.
use super::*;

pub(super) const CONTEXT: &str = "Explorer";

actions!(
    explorer,
    [
        SelectNext,
        SelectPrevious,
        SelectFirst,
        SelectLast,
        /// Expand a folder, or step into the next row.
        ExpandOrNext,
        /// Collapse a folder, or step out to the parent.
        CollapseOrParent,
        OpenSelected,
        CopyItems,
        CutItems,
        PasteItems,
        DuplicateItems,
    ]
);

/// `isExplorerDeleteShortcut`: plain Delete everywhere, and ⌘⌫ where the
/// platform says so (`backspace`, macOS). Control, Option or Shift, or a
/// held key, never deletes.
pub(super) fn delete_shortcut(keystroke: &Keystroke, held: bool, backspace: bool) -> bool {
    let m = &keystroke.modifiers;
    if held || m.control || m.alt || m.shift {
        return false;
    }
    match keystroke.key.as_str() {
        "delete" => !m.platform,
        "backspace" => backspace && m.platform,
        _ => false,
    }
}
/// The delete chord as the node menu shows it.
pub(super) fn delete_shortcut_label() -> String {
    let conventions = crate::platform::conventions::Conventions::current();
    if conventions.delete_with_primary_backspace {
        conventions.format_primary_shortcut("⌫")
    } else {
        "Delete".into()
    }
}

pub fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, context),
        KeyBinding::new("up", SelectPrevious, context),
        KeyBinding::new("home", SelectFirst, context),
        KeyBinding::new("end", SelectLast, context),
        KeyBinding::new("right", ExpandOrNext, context),
        KeyBinding::new("left", CollapseOrParent, context),
        KeyBinding::new("enter", OpenSelected, context),
        KeyBinding::new("space", OpenSelected, context),
        KeyBinding::new("secondary-c", CopyItems, context),
        KeyBinding::new("secondary-x", CutItems, context),
        KeyBinding::new("secondary-v", PasteItems, context),
        KeyBinding::new("secondary-d", DuplicateItems, context),
    ]);
}

impl Explorer {
    pub(super) fn on_explorer_actions(
        &self,
        tree: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        tree.on_action(cx.listener(|s, _: &SelectNext, _, cx| {
            let rows = s.session.read(cx).tree().rows.clone();
            // Status rows are not entries; the selection steps over them.
            let mut next = s.selected_index(cx).map_or(0, |i| i + 1);
            while rows.get(next).is_some_and(|r| r.status) {
                next += 1;
            }
            if next >= rows.len() {
                return;
            }
            s.select_index(next, cx)
        }))
        .on_action(cx.listener(|s, _: &SelectPrevious, _, cx| {
            let Some(mut previous) = s.selected_index(cx).map(|i| i.saturating_sub(1)) else {
                return s.select_index(0, cx);
            };
            let tree = s.session.read(cx).tree();
            while previous > 0 && tree.rows.get(previous).is_some_and(|r| r.status) {
                previous -= 1;
            }
            s.select_index(previous, cx)
        }))
        // Home and End land on entries, never on a folder's status line.
        .on_action(cx.listener(|s, _: &SelectFirst, _, cx| {
            let rows = &s.session.read(cx).tree().rows;
            if let Some(first) = rows.iter().position(|r| !r.status) {
                s.select_index(first, cx)
            }
        }))
        .on_action(cx.listener(|s, _: &SelectLast, _, cx| {
            let rows = &s.session.read(cx).tree().rows;
            if let Some(last) = rows.iter().rposition(|r| !r.status) {
                s.select_index(last, cx)
            }
        }))
        .on_action(cx.listener(|s, _: &ExpandOrNext, _, cx| {
            let Some(i) = s.selected_index(cx) else {
                return;
            };
            let tree = s.session.read(cx).tree();
            let (row, len) = (tree.rows[i].clone(), tree.rows.len());
            if row.folder && !row.expanded {
                s.session
                    .update(cx, |session, cx| session.set_expanded(&row.path, true, cx));
            } else if i + 1 < len {
                s.select_index(i + 1, cx)
            }
        }))
        .on_action(cx.listener(|s, _: &CollapseOrParent, _, cx| {
            let Some(i) = s.selected_index(cx) else {
                return;
            };
            let tree = s.session.read(cx).tree();
            let row = tree.rows[i].clone();
            if row.folder && row.expanded {
                s.session
                    .update(cx, |session, cx| session.set_expanded(&row.path, false, cx));
            } else if let Some(parent) = tree.index_of(&parent_of(&row.path)) {
                s.select_index(parent, cx)
            }
        }))
        .on_action(cx.listener(|s, _: &OpenSelected, _, cx| {
            if let Some(i) = s.selected_index(cx) {
                s.open_row(i, cx)
            }
        }))
        .on_action(cx.listener(|s, _: &CopyItems, _, cx| {
            s.session.update(cx, |session, cx| {
                let paths = session.tree().selected_roots();
                session.copy(paths, cx)
            })
        }))
        .on_action(cx.listener(|s, _: &CutItems, _, cx| {
            s.session.update(cx, |session, cx| {
                let paths = session.tree().selected_roots();
                session.set_clipboard(FileClipboard::Cut(paths), cx)
            })
        }))
        .on_action(cx.listener(|s, _: &PasteItems, _, cx| {
            // Into the selected folder, or next to the selected file.
            let selected = s.selected_index(cx);
            s.session.update(cx, |session, cx| {
                let target = selected
                    .map(|i| {
                        let row = &session.tree().rows[i];
                        if row.folder {
                            row.path.clone()
                        } else {
                            parent_of(&row.path)
                        }
                    })
                    .unwrap_or_default();
                session.paste_into(target, cx)
            })
        }))
        .on_action(cx.listener(|s, _: &DuplicateItems, _, cx| {
            s.session.update(cx, |session, cx| {
                let paths = session.tree().selected_roots();
                session.duplicate(paths, cx)
            })
        }))
        // Not a binding: a held key must not delete again.
        .on_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
            let conventions = crate::platform::conventions::Conventions::current();
            let backspace = conventions.delete_with_primary_backspace;
            if delete_shortcut(&e.keystroke, e.is_held, backspace) {
                cx.stop_propagation();
                s.delete_from_keyboard(w, cx)
            }
        }))
    }
    /// The delete shortcut: only what the cursor and the selection agree on,
    /// and nothing while a menu, a create form or another operation is open.
    fn delete_from_keyboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        if self.menu.is_some()
            || session.busy()
            || session.creating().is_some()
            || !session.capabilities().remove
        {
            return;
        }
        let tree = session.tree();
        let cursor = tree.selected.clone();
        if !tree.selection.contains(&cursor) {
            return;
        }
        let paths = tree.selected_roots();
        let focus = tree.index_of(&cursor).map(|index| (cursor, index));
        self.confirm_delete_then(paths, focus, window, cx)
    }
    /// After a deletion from the keyboard the cursor stays in the tree: on
    /// the next row that is left, else the one before (by place, not by
    /// the old index's entry).
    pub(super) fn follow_deletion(&mut self, cx: &mut Context<Self>) {
        let Some((path, index)) = self.delete_focus.clone() else {
            return;
        };
        let session = self.session.read(cx);
        if session.busy() {
            return;
        }
        self.delete_focus = None;
        let rows = &session.tree().rows;
        if rows.is_empty() || rows.iter().any(|row| row.path == path) {
            return;
        }
        let start = index.min(rows.len() - 1);
        let next = (start..rows.len())
            .find(|&i| !rows[i].status)
            .or_else(|| (0..start).rev().find(|&i| !rows[i].status));
        if let Some(next) = next {
            self.select_index(next, cx)
        }
    }
    fn selected_index(&self, cx: &App) -> Option<usize> {
        let tree = self.session.read(cx).tree();
        tree.index_of(&tree.selected)
    }
    /// Selects a row, keeps it in view and opens it when it is a file.
    fn select_index(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self
            .session
            .read(cx)
            .tree()
            .rows
            .get(index)
            .cloned()
            .filter(|r| !r.status)
        else {
            return;
        };
        self.session.update(cx, |session, cx| {
            session.select(&row.path, false, false, cx);
            session
                .scroll()
                .scroll_to_item(index, ScrollStrategy::Nearest);
        });
        if !row.folder {
            self.open_row(index, cx);
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;
    /// `explorerDeleteShortcut.test.ts`.
    #[test]
    fn plain_delete_everywhere_and_command_backspace_only_on_macos() {
        // Modifiers spelled out: the chord differs by platform on purpose.
        let key = |key: &str, modifiers: Modifiers| Keystroke {
            modifiers,
            key: key.into(),
            key_char: None,
        };
        let plain = Modifiers::none();
        let command = Modifiers {
            platform: true,
            ..Modifiers::none()
        };
        for mac in [true, false] {
            assert!(delete_shortcut(&key("delete", plain), false, mac));
            assert!(
                !delete_shortcut(&key("delete", plain), true, mac),
                "a held key"
            );
            for other in [
                command,
                Modifiers::control(),
                Modifiers::alt(),
                Modifiers::shift(),
            ] {
                assert!(
                    !delete_shortcut(&key("delete", other), false, mac),
                    "{other:?}"
                );
            }
            assert!(!delete_shortcut(&key("backspace", plain), false, mac));
            let command_shift = Modifiers {
                shift: true,
                ..command
            };
            assert!(!delete_shortcut(
                &key("backspace", command_shift),
                false,
                mac
            ));
        }
        assert!(delete_shortcut(&key("backspace", command), false, true));
        assert!(!delete_shortcut(&key("backspace", command), false, false));
        assert!(!delete_shortcut(
            &key("backspace", Modifiers::control()),
            false,
            false
        ));
    }
}
