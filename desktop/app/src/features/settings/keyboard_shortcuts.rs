//! The keyboard shortcut reference (`keyboardShortcuts.ts`): what each
//! shortcut does, grouped by the area it works in. The keys themselves come
//! from the live GPUI keymap (`bind_all_keys`), so the reference shows the
//! chords the application actually binds on this platform; only keys a view
//! reads itself (a key-down handler, not a binding) are written here.
//!
//! Every action the application binds is either described by an entry or
//! listed in [`UNLISTED`] (caret motion and similar keys every text field
//! has); `unit_tests` fail when a new binding is neither.
use crate::platform::conventions::Conventions;
use gpui::{Keymap, Keystroke, Modifiers};

/// Where a shortcut works (`settings.shortcuts.group.*` and `.scope.*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Application,
    Editing,
    Code,
    Markdown,
    MarkdownTable,
    Explorer,
    Csv,
    Pdf,
    Html,
    AgentsTerminal,
    Navigation,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Self::Application => "settings.shortcuts.group.application",
            Self::Editing => "settings.shortcuts.group.editing",
            Self::Code => "settings.shortcuts.group.code",
            Self::Markdown => "settings.shortcuts.group.markdown",
            Self::MarkdownTable => "settings.shortcuts.group.markdownTable",
            Self::Explorer => "settings.shortcuts.group.explorer",
            Self::Csv => "settings.shortcuts.group.csv",
            Self::Pdf => "settings.shortcuts.group.pdf",
            Self::Html => "settings.shortcuts.group.html",
            Self::AgentsTerminal => "settings.shortcuts.group.agentsTerminal",
            Self::Navigation => "settings.shortcuts.group.navigation",
        }
    }

    pub fn scope(self) -> &'static str {
        match self {
            Self::Application => "settings.shortcuts.scope.application",
            Self::Editing => "settings.shortcuts.scope.editing",
            Self::Code => "settings.shortcuts.scope.code",
            Self::Markdown => "settings.shortcuts.scope.markdown",
            Self::MarkdownTable => "settings.shortcuts.scope.markdownTable",
            Self::Explorer => "settings.shortcuts.scope.explorer",
            Self::Csv => "settings.shortcuts.scope.csv",
            Self::Pdf => "settings.shortcuts.scope.pdf",
            Self::Html => "settings.shortcuts.scope.html",
            Self::AgentsTerminal => "settings.shortcuts.scope.agentsTerminal",
            Self::Navigation => "settings.shortcuts.scope.navigation",
        }
    }
}

/// Keys a view reads in its own key-down handler, per platform.
type Handled = fn(&Conventions) -> &'static [&'static str];

/// One line of the reference.
pub struct Entry {
    /// Stable id (`group.command`), also searched.
    pub id: &'static str,
    pub group: Group,
    /// Localization key of what the shortcut does.
    pub label: &'static str,
    /// The bound actions (`Action::name`) whose keys the line shows, in order.
    pub actions: &'static [&'static str],
    /// Only bindings whose key context mentions this one (the document
    /// editor's Undo, not a text field's).
    pub context: Option<&'static str>,
    /// Keys a view handles without a binding (GPUI keystroke syntax).
    pub handled: Handled,
}

const NONE: Handled = |_| &[];

const fn bound(
    id: &'static str,
    group: Group,
    label: &'static str,
    actions: &'static [&'static str],
) -> Entry {
    Entry {
        id,
        group,
        label,
        actions,
        context: None,
        handled: NONE,
    }
}

const fn in_context(
    id: &'static str,
    group: Group,
    label: &'static str,
    actions: &'static [&'static str],
    context: &'static str,
) -> Entry {
    Entry {
        id,
        group,
        label,
        actions,
        context: Some(context),
        handled: NONE,
    }
}

const fn handled(id: &'static str, group: Group, label: &'static str, keys: Handled) -> Entry {
    Entry {
        id,
        group,
        label,
        actions: &[],
        context: None,
        handled: keys,
    }
}

use Group::*;

/// The document editor's key context (`engines::view::KEY_CONTEXT`).
const EDITOR: &str = "PuppyEditor";

/// The reference, in reading order (`KEYBOARD_SHORTCUTS`).
#[rustfmt::skip]
pub const ENTRIES: &[Entry] = &[
    bound("application.settings", Application, "settings.shortcuts.command.settings", &["shell::OpenSettings"]),
    bound("application.newWindow", Application, "settings.shortcuts.command.newWindow", &["shell::NewWindow"]),
    bound("application.closeDocument", Application, "settings.shortcuts.command.closeDocument", &["shell::CloseWindow"]),
    bound("application.nextDocument", Application, "settings.shortcuts.command.nextDocument", &["shell::NextEditor"]),
    bound("application.previousDocument", Application, "settings.shortcuts.command.previousDocument", &["shell::PreviousEditor"]),
    bound("application.navigateBack", Application, "settings.shortcuts.command.navigateBack", &["shell::NavigateBack"]),
    bound("application.navigateForward", Application, "settings.shortcuts.command.navigateForward", &["shell::NavigateForward"]),
    bound("application.newThread", Application, "puppytwo.sidebar.newThread", &["shell::NewThread"]),
    bound("application.searchThreads", Application, "settings.shortcuts.command.searchThreads", &["shell::SearchSessions"]),
    bound("application.toggleExplorer", Application, "settings.shortcuts.command.toggleLeftSidebar", &["shell::ToggleExplorer"]),
    bound("application.toggleRightSidebar", Application, "settings.shortcuts.command.toggleRightSidebar", &["shell::ToggleRightSidebar"]),
    bound("application.toggleFiles", Application, "settings.shortcuts.command.toggleFiles", &["shell::ToggleFiles"]),
    bound("application.switchView", Application, "settings.shortcuts.command.switchView", &["shell::ToggleWorkspaceView"]),
    bound("application.fullScreen", Application, "native.menu.toggleFullScreen", &["shell::ToggleFullScreen"]),
    bound("application.minimize", Application, "native.window.minimize", &["shell::Minimize"]),
    bound("application.hide", Application, "native.menu.hideApp", &["shell::HideApp"]),
    bound("application.hideOthers", Application, "native.menu.hideOthers", &["shell::HideOtherApps"]),
    bound("application.quit", Application, "native.menu.quit", &["shell::Quit"]),
    bound("editing.save", Editing, "settings.shortcuts.command.save", &["shell::Save"]),
    in_context("editing.undo", Editing, "settings.shortcuts.command.undo", &["text_input::Undo"], EDITOR),
    in_context("editing.redo", Editing, "settings.shortcuts.command.redo", &["text_input::Redo"], EDITOR),
    in_context("editing.cut", Editing, "settings.shortcuts.command.cut", &["text_input::Cut"], EDITOR),
    in_context("editing.copy", Editing, "settings.shortcuts.command.copy", &["text_input::Copy"], EDITOR),
    in_context("editing.paste", Editing, "settings.shortcuts.command.paste", &["text_input::Paste"], EDITOR),
    in_context("editing.selectAll", Editing, "settings.shortcuts.command.selectAll", &["text_input::SelectAll"], EDITOR),
    bound("editing.find", Editing, "settings.shortcuts.command.find", &["document_editor::OpenFind"]),
    handled("editing.findNext", Editing, "settings.shortcuts.command.findNext", |_| &["enter"]),
    handled("editing.findPrevious", Editing, "settings.shortcuts.command.findPrevious", |_| &["shift-enter"]),
    handled("editing.closeFind", Editing, "settings.shortcuts.command.closeFind", |_| &["escape"]),
    bound("editing.lineUp", Editing, "settings.shortcuts.command.lineUp", &["puppy_editor::MoveLineUp"]),
    bound("editing.lineDown", Editing, "settings.shortcuts.command.lineDown", &["puppy_editor::MoveLineDown"]),
    bound("editing.copyLineUp", Editing, "settings.shortcuts.command.copyLineUp", &["puppy_editor::CopyLineUp"]),
    bound("editing.copyLineDown", Editing, "settings.shortcuts.command.copyLineDown", &["puppy_editor::CopyLineDown"]),
    bound("editing.deleteLine", Editing, "settings.shortcuts.command.deleteLine", &["puppy_editor::DeleteLine"]),
    in_context("editing.indent", Editing, "settings.shortcuts.command.indent", &["puppy_editor::IndentMore", "puppy_editor::Indent"], EDITOR),
    in_context("editing.outdent", Editing, "settings.shortcuts.command.outdent", &["puppy_editor::IndentLess", "puppy_editor::Outdent"], EDITOR),
    in_context("editing.blankLine", Editing, "settings.shortcuts.command.blankLine", &["puppy_editor::InsertBlankLine"], EDITOR),
    bound("editing.matchingBracket", Editing, "settings.shortcuts.command.matchingBracket", &["puppy_editor::GoToMatchingBracket"]),
    bound("editing.selectLine", Editing, "settings.shortcuts.command.selectLine", &["puppy_editor::SelectLine"]),
    bound("code.foldCode", Code, "settings.shortcuts.command.foldCode", &["code_editor::FoldCode"]),
    bound("code.unfoldCode", Code, "settings.shortcuts.command.unfoldCode", &["code_editor::UnfoldCode"]),
    bound("code.foldAll", Code, "settings.shortcuts.command.foldAll", &["code_editor::FoldAll"]),
    bound("code.unfoldAll", Code, "settings.shortcuts.command.unfoldAll", &["code_editor::UnfoldAll"]),
    bound("code.toggleComment", Code, "settings.shortcuts.command.toggleComment", &["code_editor::ToggleLineComment"]),
    bound("code.blockComment", Code, "settings.shortcuts.command.blockComment", &["code_editor::ToggleBlockComment"]),
    bound("markdown.strong", Markdown, "settings.shortcuts.command.strong", &["markdown_editor::ToggleBold"]),
    bound("markdown.emphasis", Markdown, "settings.shortcuts.command.emphasis", &["markdown_editor::ToggleItalic"]),
    bound("markdown.underline", Markdown, "settings.shortcuts.command.underline", &["markdown_editor::ToggleUnderline"]),
    bound("markdown.strike", Markdown, "settings.shortcuts.command.strike", &["markdown_editor::ToggleStrike"]),
    bound("markdown.inlineCode", Markdown, "settings.shortcuts.command.inlineCode", &["markdown_editor::ToggleCode"]),
    bound("markdown.link", Markdown, "settings.shortcuts.command.link", &["markdown_editor::InsertLink"]),
    bound("markdown.paragraph", Markdown, "settings.shortcuts.command.paragraph", &["markdown_editor::Heading0"]),
    bound("markdown.heading1", Markdown, "settings.shortcuts.command.heading1", &["markdown_editor::Heading1"]),
    bound("markdown.heading2", Markdown, "settings.shortcuts.command.heading2", &["markdown_editor::Heading2"]),
    bound("markdown.heading3", Markdown, "settings.shortcuts.command.heading3", &["markdown_editor::Heading3"]),
    bound("markdown.heading4", Markdown, "settings.shortcuts.command.heading4", &["markdown_editor::Heading4"]),
    bound("markdown.heading5", Markdown, "settings.shortcuts.command.heading5", &["markdown_editor::Heading5"]),
    bound("markdown.heading6", Markdown, "settings.shortcuts.command.heading6", &["markdown_editor::Heading6"]),
    bound("markdown.bulletList", Markdown, "settings.shortcuts.command.bulletList", &["markdown_editor::ToggleBulletList"]),
    bound("markdown.orderedList", Markdown, "settings.shortcuts.command.orderedList", &["markdown_editor::ToggleOrderedList"]),
    bound("markdown.taskList", Markdown, "settings.shortcuts.command.taskList", &["markdown_editor::ToggleTaskList"]),
    bound("markdown.quote", Markdown, "settings.shortcuts.command.quote", &["markdown_editor::ToggleQuote"]),
    bound("markdown.sourceMode", Markdown, "settings.shortcuts.command.sourceMode", &["shell::ToggleMarkdownSource"]),
    bound("markdown.blockUp", Markdown, "settings.shortcuts.command.blockUp", &["markdown_block_drag::MoveBlockUp"]),
    bound("markdown.blockDown", Markdown, "settings.shortcuts.command.blockDown", &["markdown_block_drag::MoveBlockDown"]),
    bound("markdown.clearFormat", Markdown, "editor.shortcuts.clearFormat", &["markdown_editor::ClearFormatting"]),
    bound("markdown.table", Markdown, "editor.shortcuts.table", &["markdown_editor::InsertTable"]),
    bound("markdown.codeBlock", Markdown, "editor.shortcuts.codeBlock", &["markdown_editor::InsertCodeBlock"]),
    bound("markdown.mathBlock", Markdown, "editor.shortcuts.mathBlock", &["markdown_editor::InsertMathBlock"]),
    bound("markdown.horizontalRule", Markdown, "editor.shortcuts.horizontalRule", &["markdown_editor::InsertHorizontalRule"]),
    bound("markdown.footnote", Markdown, "editor.shortcuts.footnote", &["markdown_editor::InsertFootnote"]),
    bound("markdown.referenceLink", Markdown, "editor.shortcuts.referenceLink", &["markdown_editor::InsertReferenceLink"]),
    bound("markdown.openLinkAtCursor", Markdown, "settings.shortcuts.command.openLinkAtCursor", &["markdown_editor::OpenLinkAtCursor"]),
    handled("markdown.revealSource", Markdown, "settings.shortcuts.command.revealSource", |_| &["enter"]),
    handled("markdown.collapseSource", Markdown, "settings.shortcuts.command.collapseSource", |_| &["escape"]),
    handled("markdownTable.nextCell", MarkdownTable, "settings.shortcuts.command.nextCell", |_| &["tab"]),
    handled("markdownTable.previousCell", MarkdownTable, "settings.shortcuts.command.previousCell", |_| &["shift-tab"]),
    handled("markdownTable.nextRow", MarkdownTable, "settings.shortcuts.command.nextRow", |_| &["enter"]),
    // The table feature's only `FeatureKeybinding` (Mod-Enter inserts a row).
    bound("markdownTable.insertRow", MarkdownTable, "settings.shortcuts.command.insertRow", &["RunFeatureKeybinding"]),
    bound("explorer.copyFiles", Explorer, "settings.shortcuts.command.copyFiles", &["explorer::CopyItems"]),
    bound("explorer.cutFiles", Explorer, "settings.shortcuts.command.cutFiles", &["explorer::CutItems"]),
    bound("explorer.pasteFiles", Explorer, "settings.shortcuts.command.pasteFiles", &["explorer::PasteItems"]),
    bound("explorer.duplicateFiles", Explorer, "settings.shortcuts.command.duplicateFiles", &["explorer::DuplicateItems"]),
    handled("explorer.deleteFiles", Explorer, "settings.shortcuts.command.deleteFiles", |c| {
        if c.delete_with_primary_backspace {
            &["delete", "secondary-backspace"]
        } else {
            &["delete"]
        }
    }),
    bound("explorer.openFile", Explorer, "settings.shortcuts.command.openFile", &["explorer::OpenSelected"]),
    bound("explorer.previousFile", Explorer, "settings.shortcuts.command.previousFile", &["explorer::SelectPrevious"]),
    bound("explorer.nextFile", Explorer, "settings.shortcuts.command.nextFile", &["explorer::SelectNext"]),
    bound("explorer.expandFolder", Explorer, "settings.shortcuts.command.expandFolder", &["explorer::ExpandOrNext"]),
    bound("explorer.collapseFolder", Explorer, "settings.shortcuts.command.collapseFolder", &["explorer::CollapseOrParent"]),
    bound("explorer.firstFile", Explorer, "settings.shortcuts.command.firstFile", &["explorer::SelectFirst"]),
    bound("explorer.lastFile", Explorer, "settings.shortcuts.command.lastFile", &["explorer::SelectLast"]),
    handled("csv.nextCell", Csv, "settings.shortcuts.command.nextCsvCell", |_| &["tab"]),
    handled("csv.previousCell", Csv, "settings.shortcuts.command.previousCell", |_| &["shift-tab"]),
    bound("csv.openCellLink", Csv, "settings.shortcuts.command.openCellLink", &["csv_table::OpenCellLink"]),
    in_context("csv.cellNewline", Csv, "settings.shortcuts.command.cellNewline", &["puppy_editor::InsertSoftNewline"], "CsvCell"),
    bound("csv.undo", Csv, "settings.shortcuts.command.undo", &["csv_table::Undo"]),
    bound("csv.redo", Csv, "settings.shortcuts.command.redo", &["csv_table::Redo"]),
    handled("csv.clearSelection", Csv, "settings.shortcuts.command.clearSelection", |_| &["escape"]),
    bound("pdf.zoomIn", Pdf, "editor.office.zoomIn", &["pdf_viewer::ZoomIn"]),
    bound("pdf.zoomOut", Pdf, "editor.office.zoomOut", &["pdf_viewer::ZoomOut"]),
    bound("pdf.zoomReset", Pdf, "settings.shortcuts.command.actualSize", &["pdf_viewer::ZoomReset"]),
    bound("html.reload", Html, "fileMode.html.reload", &["html_file_window::HtmlReload"]),
    bound("html.pick", Html, "settings.shortcuts.command.pickElement", &["html_file_window::HtmlPickElement"]),
    bound("html.annotate", Html, "settings.shortcuts.command.annotatePage", &["html_file_window::HtmlAnnotate"]),
    bound("html.screenshot", Html, "settings.shortcuts.command.screenshotPage", &["html_file_window::HtmlScreenshot"]),
    bound("html.chat", Html, "settings.shortcuts.command.openAgent", &["html_file_window::HtmlToggleChat"]),
    bound("html.present", Html, "fileMode.html.presentFullscreen", &["html_file_window::HtmlToggleFullscreen"]),
    Entry {
        id: "agentsTerminal.sendMessage",
        group: AgentsTerminal,
        label: "settings.shortcuts.command.sendMessage",
        actions: &["agent_panel::SubmitPrompt"],
        context: None,
        handled: |_| &["enter"],
    },
    handled("agentsTerminal.messageNewline", AgentsTerminal, "settings.shortcuts.command.messageNewline", |_| &["shift-enter"]),
    bound("navigation.nextControl", Navigation, "settings.shortcuts.command.nextControl", &["puppy_form::NextField"]),
    bound("navigation.previousControl", Navigation, "settings.shortcuts.command.previousControl", &["puppy_form::PreviousField"]),
    bound("navigation.activate", Navigation, "settings.shortcuts.command.activate", &["desktop_menu::Activate"]),
    bound("navigation.dismiss", Navigation, "settings.shortcuts.command.dismiss", &["shell::Escape", "desktop_menu::CloseSubmenu"]),
    bound("navigation.menuNext", Navigation, "settings.shortcuts.command.menuNext", &["desktop_menu::SelectNext"]),
    bound("navigation.menuPrevious", Navigation, "settings.shortcuts.command.menuPrevious", &["desktop_menu::SelectPrevious"]),
];

/// Bound actions the reference leaves out on purpose: caret motion,
/// deletion and line breaks every text field has, keys inside one control
/// (a menu, a tab strip, the heading rail), and gestures with no command of
/// their own.
#[cfg(test)]
pub const UNLISTED: &[&str] = &[
    "puppy_editor::MoveLeft",
    "puppy_editor::MoveRight",
    "puppy_editor::MoveUp",
    "puppy_editor::MoveDown",
    "puppy_editor::MoveGroupLeft",
    "puppy_editor::MoveGroupRight",
    "puppy_editor::MoveLineStart",
    "puppy_editor::MoveLineEnd",
    "puppy_editor::MoveDocStart",
    "puppy_editor::MoveDocEnd",
    "puppy_editor::MovePageUp",
    "puppy_editor::MovePageDown",
    "puppy_editor::SelectLeft",
    "puppy_editor::SelectRight",
    "puppy_editor::SelectUp",
    "puppy_editor::SelectDown",
    "puppy_editor::SelectGroupLeft",
    "puppy_editor::SelectGroupRight",
    "puppy_editor::SelectLineStart",
    "puppy_editor::SelectLineEnd",
    "puppy_editor::SelectDocStart",
    "puppy_editor::SelectDocEnd",
    "puppy_editor::SelectPageUp",
    "puppy_editor::SelectPageDown",
    "puppy_editor::DeleteBackward",
    "puppy_editor::DeleteForward",
    "puppy_editor::DeleteGroupBackward",
    "puppy_editor::DeleteGroupForward",
    "puppy_editor::DeleteLineBackward",
    "puppy_editor::InsertNewline",
    "puppy_editor::Cancel",
    "desktop_menu::SelectFirst",
    "desktop_menu::SelectLast",
    "desktop_menu::OpenSubmenu",
    "desktop_menu::LeaveSubmenu",
    "desktop_menu::LeaveMenu",
    "markdown_mdx_tabs::NextTab",
    "markdown_mdx_tabs::PreviousTab",
    "markdown_mdx_tabs::FirstTab",
    "markdown_mdx_tabs::LastTab",
    "markdown_heading_outline::NextHeading",
    "markdown_heading_outline::PreviousHeading",
    "markdown_heading_outline::FirstHeading",
    "markdown_heading_outline::LastHeading",
    "markdown_heading_outline::OpenHeading",
    "markdown_heading_outline::CloseOutline",
    // The selection toolbar: Alt-F10 reaches it and these keys move inside
    // it; the product's reference lists none of them.
    "markdown_selection_toolbar::FocusSelectionToolbar",
    "markdown_selection_toolbar::PreviousControl",
    "markdown_selection_toolbar::NextControl",
    "markdown_selection_toolbar::FirstControl",
    "markdown_selection_toolbar::LastControl",
    "markdown_selection_toolbar::ActivateControl",
    "markdown_selection_toolbar::CloseSelectionToolbar",
    // Link completion: bound only while its suggestion list shows under
    // the caret, to move in the list, accept a suggestion and close it.
    "markdown_link_completion::PreviousSuggestion",
    "markdown_link_completion::NextSuggestion",
    "markdown_link_completion::AcceptSuggestion",
    "markdown_link_completion::CloseSuggestions",
    // ⌘V on the Homepage keeps its paste; a template link opens its card.
    "shell::PasteTemplateLink",
];

/// A line as the page shows it: its entry and each alternative chord as
/// keycaps.
pub struct Row {
    pub entry: &'static Entry,
    pub chords: Vec<Vec<String>>,
}

/// The reference's lines with their keys on this platform; a line without
/// keys here (a macOS-only command elsewhere) is left out.
pub fn rows(keymap: &Keymap, conventions: &Conventions) -> Vec<Row> {
    ENTRIES
        .iter()
        .filter_map(|entry| {
            let mut chords: Vec<Vec<String>> = Vec::new();
            let mut push = |chord: Vec<String>| {
                if !chord.is_empty() && !chords.contains(&chord) {
                    chords.push(chord);
                }
            };
            for action in entry.actions {
                for binding in keymap.bindings() {
                    if binding.action().name() != *action {
                        continue;
                    }
                    if let Some(context) = entry.context
                        && !binding
                            .predicate()
                            .is_some_and(|p| p.to_string().contains(context))
                    {
                        continue;
                    }
                    push(
                        binding
                            .keystrokes()
                            .iter()
                            .flat_map(|k| keycaps(k.modifiers(), k.key(), conventions))
                            .collect(),
                    );
                }
            }
            for source in (entry.handled)(conventions) {
                if let Ok(k) = Keystroke::parse(source) {
                    push(keycaps(&k.modifiers, &k.key, conventions));
                }
            }
            (!chords.is_empty()).then_some(Row { entry, chords })
        })
        .collect()
}

/// A keystroke's keycaps: its modifiers in the platform's order, then the key.
pub fn keycaps(modifiers: &Modifiers, key: &str, conventions: &Conventions) -> Vec<String> {
    let mut caps: Vec<String> = conventions
        .modifier_keycaps(
            modifiers.control,
            modifiers.alt,
            modifiers.shift,
            modifiers.platform,
        )
        .into_iter()
        .map(str::to_owned)
        .collect();
    caps.push(key_label(key));
    caps
}

fn key_label(key: &str) -> String {
    match key {
        "up" => "↑".into(),
        "down" => "↓".into(),
        "left" => "←".into(),
        "right" => "→".into(),
        "escape" => "Esc".into(),
        "pageup" => "Page Up".into(),
        "pagedown" => "Page Down".into(),
        _ if key.chars().count() == 1 => key.to_uppercase(),
        _ => {
            let mut chars = key.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(chars).collect()
            })
        }
    }
}

/// Search text in comparable words: lower case, with each modifier glyph
/// also spelled out (`⌘` also matches "cmd" and "command") and separators as
/// spaces (`normalizeSearch`).
pub fn normalize(text: &str) -> String {
    let mut out = text.to_lowercase();
    for (glyph, words) in [
        ("⌘", " command cmd meta mod "),
        ("⌥", " option alt "),
        ("⇧", " shift "),
        ("ctrl", " control ctrl "),
        ("↑", " up arrowup "),
        ("↓", " down arrowdown "),
        ("←", " left arrowleft "),
        ("→", " right arrowright "),
        ("--", " minus "),
    ] {
        out = out.replace(glyph, words);
    }
    let words: Vec<&str> = out
        .split_whitespace()
        .map(|word| match word {
            "-" => "minus",
            "esc" => "esc escape",
            word => word,
        })
        .collect();
    words
        .join(" ")
        .replace(['+', '_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether every word of `query` is in the line's label, group, id or keys.
pub fn matches(row: &Row, label: &str, group: &str, query: &str) -> bool {
    let query = normalize(query);
    let words: Vec<&str> = query.split_whitespace().collect();
    if words.is_empty() {
        return true;
    }
    let mut text = format!("{label} {group} {}", row.entry.id);
    for chord in &row.chords {
        text.push(' ');
        text.push_str(&chord.join(" "));
    }
    let text = normalize(&text);
    words.iter().all(|word| text.contains(word))
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::platform::os::Os;

    #[test]
    fn keycaps_follow_the_platform() {
        let mac = Conventions::for_os(Os::Macos);
        let win = Conventions::for_os(Os::Windows);
        let shifted = Modifiers {
            shift: true,
            platform: true,
            ..Default::default()
        };
        assert_eq!(keycaps(&shifted, "k", &mac), ["⇧", "⌘", "K"]);
        let control = Modifiers {
            control: true,
            alt: true,
            ..Default::default()
        };
        assert_eq!(keycaps(&control, "[", &win), ["Ctrl", "Alt", "["]);
        assert_eq!(keycaps(&Modifiers::default(), "up", &win), ["↑"]);
        assert_eq!(keycaps(&Modifiers::default(), "escape", &mac), ["Esc"]);
        assert_eq!(
            keycaps(&Modifiers::default(), "pagedown", &mac),
            ["Page Down"]
        );
        assert_eq!(
            keycaps(&Modifiers::default(), "backspace", &mac),
            ["Backspace"]
        );
    }

    #[test]
    fn search_spells_out_glyphs_and_separators() {
        assert_eq!(normalize("⇧⌘K"), "shift command cmd meta mod k");
        assert_eq!(normalize("Ctrl+Shift+["), "control ctrl shift [");
        assert_eq!(normalize("Mod--"), "mod minus");
        assert_eq!(normalize("Esc"), "esc escape");
        assert_eq!(normalize("Ctrl -"), "control ctrl minus");
        let row = Row {
            entry: &ENTRIES[0],
            chords: vec![vec!["⌘".into(), ",".into()]],
        };
        assert!(matches(&row, "Open Settings", "Application", "cmd ,"));
        assert!(matches(&row, "Open Settings", "Application", "SETTINGS"));
        assert!(matches(&row, "Open Settings", "Application", ""));
        assert!(!matches(&row, "Open Settings", "Application", "shift"));
    }

    #[test]
    fn every_label_is_localized() {
        let groups = ENTRIES
            .iter()
            .flat_map(|e| [e.group.title(), e.group.scope()]);
        for key in ENTRIES.iter().map(|e| e.label).chain(groups) {
            assert_ne!(crate::localization::t(key), key, "{key} has no copy");
        }
    }

    #[test]
    fn entries_have_unique_ids_and_a_key_source() {
        let mut ids: Vec<_> = ENTRIES.iter().map(|e| e.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), ENTRIES.len(), "duplicate shortcut ids");
        let mac = Conventions::for_os(Os::Macos);
        for entry in ENTRIES {
            assert!(
                !entry.actions.is_empty() || !(entry.handled)(&mac).is_empty(),
                "{} has no keys",
                entry.id
            );
            for source in (entry.handled)(&mac) {
                assert!(Keystroke::parse(source).is_ok(), "{source}");
            }
        }
    }
}

#[cfg(test)]
mod component_tests {
    use super::*;
    use gpui::TestAppContext;
    use std::collections::HashSet;

    /// Bound only where the platform has them (`has_macos_app_visibility_shortcuts`).
    const MACOS_ONLY: &[&str] = &["shell::HideApp", "shell::HideOtherApps", "shell::Minimize"];

    #[gpui::test]
    fn every_bound_action_is_described_or_deliberately_unlisted(cx: &mut TestAppContext) {
        cx.update(|cx| {
            // GPUI Kit's own text-field keys are the fields', not ours.
            gpui_kit::init(cx);
            let kit: HashSet<&'static str> = cx
                .key_bindings()
                .borrow()
                .bindings()
                .map(|b| b.action().name())
                .collect();
            crate::app::bind_all_keys(cx);
            let keymap = cx.key_bindings();
            let keymap = keymap.borrow();
            let described: HashSet<&str> = ENTRIES
                .iter()
                .flat_map(|e| e.actions.iter().copied())
                .collect();
            let mut missing: Vec<String> = keymap
                .bindings()
                .filter(|b| {
                    let name = b.action().name();
                    !kit.contains(name)
                        && !gpui::is_no_action(b.action())
                        && !described.contains(name)
                        && !UNLISTED.contains(&name)
                })
                .map(|b| {
                    let keys: Vec<String> = b.keystrokes().iter().map(|k| k.unparse()).collect();
                    format!("{} ({})", b.action().name(), keys.join(" "))
                })
                .collect();
            missing.dedup();
            assert!(
                missing.is_empty(),
                "bound actions missing from the keyboard shortcut reference \
                 (describe them in `ENTRIES` or list them in `UNLISTED`): {missing:#?}"
            );

            let bound: HashSet<&str> = keymap.bindings().map(|b| b.action().name()).collect();
            let conventions = Conventions::current();
            let stale: Vec<&str> = described
                .iter()
                .chain(UNLISTED)
                .copied()
                .filter(|name| !bound.contains(name))
                .filter(|name| {
                    conventions.has_macos_app_visibility_shortcuts || !MACOS_ONLY.contains(name)
                })
                .collect();
            assert!(
                stale.is_empty(),
                "reference names unbound actions: {stale:?}"
            );
        });
    }

    #[gpui::test]
    fn rows_read_this_platforms_keys_from_the_keymap(cx: &mut TestAppContext) {
        cx.update(|cx| {
            crate::app::bind_all_keys(cx);
            let conventions = Conventions::current();
            let rows = rows(&cx.key_bindings().borrow(), &conventions);
            let keys = |id: &str| {
                rows.iter()
                    .find(|r| r.entry.id == id)
                    .map(|r| r.chords.clone())
                    .unwrap_or_default()
            };
            let chord = |source: &str| {
                let k = Keystroke::parse(source).unwrap();
                keycaps(&k.modifiers, &k.key, &conventions)
            };
            assert_eq!(keys("editing.lineUp"), [chord("alt-up")]);
            assert_eq!(
                keys("editing.selectLine"),
                [chord(conventions.select_line_key)]
            );
            assert_eq!(keys("code.foldCode"), [chord(conventions.fold_code_key)]);
            assert_eq!(
                keys("markdown.sourceMode"),
                [chord("secondary-/"), chord("secondary-shift-m")]
            );
            // The document editor's Redo, not a text field's ⌘Y on macOS.
            let mut redo = vec![chord("secondary-shift-z")];
            if conventions.redo_with_primary_y {
                redo.push(chord("secondary-y"));
            }
            assert_eq!(keys("editing.redo"), redo);
            assert_eq!(keys("editing.indent"), [chord("secondary-]"), chord("tab")]);
            assert_eq!(keys("csv.openCellLink"), [chord("secondary-enter")]);
            assert_eq!(keys("markdown.openLinkAtCursor"), [chord("secondary-enter")]);
            assert_eq!(
                keys("agentsTerminal.sendMessage"),
                [chord("secondary-enter"), chord("enter")]
            );
            assert_eq!(
                rows.iter().any(|r| r.entry.id == "application.hide"),
                conventions.has_macos_app_visibility_shortcuts
            );
            assert_eq!(
                keys("application.navigateBack"),
                [chord(conventions.navigate_back_key)]
            );
            assert_eq!(
                keys("application.navigateForward"),
                [chord(conventions.navigate_forward_key)]
            );
        });
    }

    /// Back / Forward's chords mean nothing else anywhere: not in a
    /// document editor, a text field or a menu. The browsers' `Alt-Left` /
    /// `Alt-Right` move by word in the document editors, which is why
    /// Windows and Linux use `Ctrl-Alt-Left` / `Ctrl-Alt-Right`.
    #[gpui::test]
    fn history_chords_clash_with_no_other_binding(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::app::bind_all_keys(cx);
            let keymap = cx.key_bindings();
            let keymap = keymap.borrow();
            let conventions = Conventions::current();
            let bound_to = |source: &str| -> Vec<&'static str> {
                let wanted = Keystroke::parse(source).unwrap();
                keymap
                    .bindings()
                    .filter(|b| {
                        let [k] = b.keystrokes() else { return false };
                        *k.modifiers() == wanted.modifiers && k.key() == wanted.key
                    })
                    .map(|b| b.action().name())
                    .collect()
            };
            assert_eq!(
                bound_to(conventions.navigate_back_key),
                ["shell::NavigateBack"]
            );
            assert_eq!(
                bound_to(conventions.navigate_forward_key),
                ["shell::NavigateForward"]
            );
            assert!(bound_to("alt-left").contains(&"puppy_editor::MoveGroupLeft"));
            assert!(bound_to("alt-right").contains(&"puppy_editor::MoveGroupRight"));
        });
    }
}
