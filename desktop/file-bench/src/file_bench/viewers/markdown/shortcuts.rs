//! The Markdown editor's shortcuts (product `shared/markdown-shortcuts.mjs`):
//! one table drives the keymap, the action listeners and any shortcut
//! reference, so a binding and its description never drift apart.
//!
//! Keys use GPUI's `secondary-` (⌘ on macOS, Ctrl elsewhere). A shortcut
//! with `mac` keys uses only those on macOS, where ⌘⇧ chords are taken by
//! the system and the product moves them to ⌘⌥. The editor's
//! `MarkdownEditor` key context is deeper than the window's, so these keys
//! win over global ones (⌘\ toggles the Explorer elsewhere) while a Markdown
//! editor has focus.
use super::{config::format_command, core::commands::FormatCommand};
use crate::file_bench::engines::view::EditorView;
use gpui::{App, Context, Div, InteractiveElement as _, KeyBinding, actions};

/// One Markdown shortcut: what it does, its label and its keys.
pub struct MarkdownShortcut {
    /// The product's stable shortcut id (`MARKDOWN_SHORTCUT_DEFINITIONS`).
    pub id: &'static str,
    /// The localization key of its description.
    pub label: &'static str,
    pub command: FormatCommand,
    keys: &'static [&'static str],
    mac: &'static [&'static str],
}

impl MarkdownShortcut {
    /// The GPUI keystrokes bound on this platform, primary first.
    pub fn keys(&self) -> &'static [&'static str] {
        if crate::platform::conventions::Conventions::current().markdown_option_shortcuts
            && !self.mac.is_empty()
        {
            self.mac
        } else {
            self.keys
        }
    }
}

/// `matchMarkdownFormatInput`: the window's format shortcuts, which apply
/// once while held; their auto-repeats do nothing.
fn applies_once_while_held(cmd: FormatCommand) -> bool {
    matches!(
        cmd,
        FormatCommand::Bold
            | FormatCommand::Italic
            | FormatCommand::Underline
            | FormatCommand::Strike
    )
}

fn run(
    view: &mut EditorView,
    cmd: FormatCommand,
    window: &mut gpui::Window,
    cx: &mut Context<EditorView>,
) {
    if applies_once_while_held(cmd) && crate::platform::key_repeat::repeating() {
        return;
    }
    view.run_command(&format_command(cmd), window, cx);
}

macro_rules! markdown_shortcuts {
    ($(
        $action:ident = $id:literal, $label:literal, $cmd:expr,
        [$($key:literal),*] $(, mac [$($mac:literal),*])?;
    )*) => {
        actions!(markdown_editor, [$($action),*]);

        /// Every Markdown shortcut, in the product's reference order.
        pub static SHORTCUTS: &[MarkdownShortcut] = &[$(MarkdownShortcut {
            id: $id,
            label: $label,
            command: $cmd,
            keys: &[$($key),*],
            mac: &[$($($mac),*)?],
        }),*];

        /// Binds every shortcut's keys for this platform in `context`.
        pub(super) fn bind_shortcut_keys(cx: &mut App, context: Option<&str>) {
            let mut shortcuts = SHORTCUTS.iter();
            $(
                if let Some(shortcut) = shortcuts.next() {
                    for key in shortcut.keys() {
                        cx.bind_keys([KeyBinding::new(key, $action, context)]);
                    }
                }
            )*
        }

        pub(super) fn bind_shortcut_actions(mut root: Div, cx: &mut Context<EditorView>) -> Div {
            $(
                root = root.on_action(cx.listener(|view, _: &$action, window, cx| {
                    run(view, $cmd, window, cx)
                }));
            )*
            root
        }
    };
}

markdown_shortcuts! {
    ToggleBold = "strong", "editor.shortcuts.strong", FormatCommand::Bold, ["secondary-b"];
    ToggleItalic = "emphasis", "editor.shortcuts.emphasis", FormatCommand::Italic, ["secondary-i"];
    ToggleUnderline = "underline", "editor.shortcuts.underline", FormatCommand::Underline,
        ["secondary-u"];
    ToggleStrike = "strike", "editor.shortcuts.strike", FormatCommand::Strike,
        ["secondary-d", "secondary-shift-x"];
    ToggleCode = "inlineCode", "editor.shortcuts.inlineCode", FormatCommand::Code, ["secondary-e"];
    InsertLink = "link", "editor.shortcuts.link", FormatCommand::Link, ["secondary-k"];
    ClearFormatting = "clearFormat", "editor.shortcuts.clearFormat",
        FormatCommand::ClearFormatting, ["secondary-\\"];
    // ⌘⌥0–6 are the native editor's earlier heading keys, kept as aliases.
    Heading0 = "paragraph", "editor.shortcuts.paragraph", FormatCommand::Heading(0),
        ["secondary-0", "secondary-alt-0"];
    Heading1 = "heading1", "editor.shortcuts.heading1", FormatCommand::Heading(1),
        ["secondary-1", "secondary-alt-1"];
    Heading2 = "heading2", "editor.shortcuts.heading2", FormatCommand::Heading(2),
        ["secondary-2", "secondary-alt-2"];
    Heading3 = "heading3", "editor.shortcuts.heading3", FormatCommand::Heading(3),
        ["secondary-3", "secondary-alt-3"];
    Heading4 = "heading4", "editor.shortcuts.heading4", FormatCommand::Heading(4),
        ["secondary-4", "secondary-alt-4"];
    Heading5 = "heading5", "editor.shortcuts.heading5", FormatCommand::Heading(5),
        ["secondary-5", "secondary-alt-5"];
    Heading6 = "heading6", "editor.shortcuts.heading6", FormatCommand::Heading(6),
        ["secondary-6", "secondary-alt-6"];
    ToggleOrderedList = "orderedList", "editor.shortcuts.orderedList", FormatCommand::OrderedList,
        ["secondary-shift-7"], mac ["secondary-shift-7", "secondary-alt-o"];
    ToggleBulletList = "bulletList", "editor.shortcuts.bulletList", FormatCommand::BulletList,
        ["secondary-shift-8"], mac ["secondary-shift-8", "secondary-alt-u"];
    ToggleTaskList = "taskList", "editor.shortcuts.taskList", FormatCommand::TaskList,
        ["secondary-shift-9"], mac ["secondary-shift-9", "secondary-alt-x"];
    ToggleQuote = "quote", "editor.shortcuts.quote", FormatCommand::Quote,
        ["secondary-shift-."], mac ["secondary-shift-.", "secondary-alt-q"];
    InsertTable = "table", "editor.shortcuts.table", FormatCommand::Table,
        ["secondary-shift-t"], mac ["secondary-alt-t"];
    InsertCodeBlock = "codeBlock", "editor.shortcuts.codeBlock", FormatCommand::CodeBlock,
        ["secondary-shift-c"], mac ["secondary-alt-c"];
    InsertMathBlock = "mathBlock", "editor.shortcuts.mathBlock", FormatCommand::MathBlock,
        ["secondary-shift-b"], mac ["secondary-alt-b"];
    InsertHorizontalRule = "horizontalRule", "editor.shortcuts.horizontalRule",
        FormatCommand::HorizontalRule, ["secondary-shift--"], mac ["secondary-alt--"];
    InsertFootnote = "footnote", "editor.shortcuts.footnote", FormatCommand::Footnote,
        ["secondary-shift-6"], mac ["secondary-alt-r"];
    InsertReferenceLink = "referenceLink", "editor.shortcuts.referenceLink",
        FormatCommand::ReferenceLink, ["secondary-shift-l"], mac ["secondary-alt-l"];
}
