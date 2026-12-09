//! The selection formatting toolbar's model (product
//! `core/interaction/selection-toolbar/`): whether the toolbar shows for the
//! selection, what it marks, the commands its controls run, and where it
//! goes. Pure and `gpui`-free (`R10`); the toolbar itself is the
//! `addons::selection_toolbar` add-on, which reaches the document only
//! through these commands.
pub use crate::file_bench::viewers::markdown::core::commands::{
    highlight::{HighlightColor, HighlightState},
    selection::BlockType,
};
use crate::file_bench::{
    engines::{text::state::EditorState, view::extension::command::Command},
    viewers::markdown::core::{
        commands::{
            FORMAT_FEATURE_ID, FormatCommand, highlight, selection, selection::InlineFormat,
        },
        plans::Plan,
        syntax::Syntax,
    },
};
use std::rc::Rc;

/// The host's model of the current selection (`None`: no toolbar), over the
/// pipeline's parse of the revision; the flag is the editor's read-only.
pub type ToolbarProvider = Rc<dyn Fn(&EditorState, bool) -> Option<ToolbarModel>>;

/// An inline control, in the toolbar's order (`INLINE_ACTIONS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InlineAction {
    Strong,
    Emphasis,
    Underline,
    Strike,
    InlineCode,
    /// Opens the colour menu.
    Highlight,
    Link,
}

impl InlineAction {
    pub const ALL: [InlineAction; 7] = [
        InlineAction::Strong,
        InlineAction::Emphasis,
        InlineAction::Underline,
        InlineAction::Strike,
        InlineAction::InlineCode,
        InlineAction::Highlight,
        InlineAction::Link,
    ];

    pub fn id(self) -> &'static str {
        match self {
            InlineAction::Strong => "strong",
            InlineAction::Emphasis => "emphasis",
            InlineAction::Underline => "underline",
            InlineAction::Strike => "strike",
            InlineAction::InlineCode => "inlineCode",
            InlineAction::Highlight => "highlight",
            InlineAction::Link => "link",
        }
    }

    /// The localization key of its label (and tooltip).
    pub fn label(self) -> &'static str {
        match self {
            InlineAction::Strong => "editor.shortcuts.strong",
            InlineAction::Emphasis => "editor.shortcuts.emphasis",
            InlineAction::Underline => "editor.shortcuts.underline",
            InlineAction::Strike => "editor.shortcuts.strike",
            InlineAction::InlineCode => "editor.shortcuts.inlineCode",
            InlineAction::Highlight => "editor.selectionToolbar.highlight",
            InlineAction::Link => "editor.shortcuts.link",
        }
    }

    fn format(self) -> Option<InlineFormat> {
        match self {
            InlineAction::Strong => Some(InlineFormat::Strong),
            InlineAction::Emphasis => Some(InlineFormat::Emphasis),
            InlineAction::Underline => Some(InlineFormat::Underline),
            InlineAction::Strike => Some(InlineFormat::Strike),
            InlineAction::InlineCode => Some(InlineFormat::Code),
            InlineAction::Highlight | InlineAction::Link => None,
        }
    }

    fn command(self) -> Option<FormatCommand> {
        match self {
            InlineAction::Strong => Some(FormatCommand::Bold),
            InlineAction::Emphasis => Some(FormatCommand::Italic),
            InlineAction::Underline => Some(FormatCommand::Underline),
            InlineAction::Strike => Some(FormatCommand::Strike),
            InlineAction::InlineCode => Some(FormatCommand::Code),
            InlineAction::Link => Some(FormatCommand::Link),
            InlineAction::Highlight => None,
        }
    }
}

/// The label key of a block type.
pub fn block_label(kind: BlockType) -> String {
    format!("editor.shortcuts.{}", kind.id())
}

/// The label key of a highlight choice (`None`: remove).
pub fn color_label(color: Option<HighlightColor>) -> String {
    format!(
        "editor.selectionToolbar.colors.{}",
        color.map_or("none", HighlightColor::id)
    )
}

/// What the toolbar shows for one selection.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolbarModel {
    pub block: BlockType,
    /// Inline controls apply: the selection stays within one block's text.
    pub inline: bool,
    /// The highlight control applies.
    pub highlight: bool,
    /// The highlight under the selection.
    pub highlighted: Option<HighlightState>,
    active: Vec<InlineAction>,
}

impl ToolbarModel {
    /// The control shows pressed (`aria-pressed`).
    pub fn pressed(&self, action: InlineAction) -> bool {
        self.inline
            && match action {
                InlineAction::Highlight => self.highlighted.is_some(),
                InlineAction::Link => false,
                _ => self.active.contains(&action),
            }
    }

    pub fn enabled(&self, action: InlineAction) -> bool {
        self.inline && (action != InlineAction::Highlight || self.highlight)
    }

    /// The colour the highlight menu checks (`None`: "Remove highlight").
    pub fn checked_color(&self) -> Option<Option<HighlightColor>> {
        match self.highlighted {
            None => Some(None),
            Some(HighlightState::Color(color)) => Some(Some(color)),
            Some(_) => None,
        }
    }
}

/// `canFormatSelection` and the toolbar's state for it.
pub fn model(
    state: &EditorState,
    syntax: &Syntax,
    plans: &[Plan],
    read_only: bool,
) -> Option<ToolbarModel> {
    if !selection::can_format(state, syntax, plans, read_only) {
        return None;
    }
    let inline = selection::can_format_inline(state, syntax);
    let active = InlineAction::ALL
        .into_iter()
        .filter(|a| {
            a.format()
                .is_some_and(|f| selection::format_active(state, syntax, f))
        })
        .collect();
    Some(ToolbarModel {
        block: selection::block_type(state, syntax),
        inline,
        highlight: inline && highlight::can_highlight(state, syntax, plans, read_only),
        highlighted: inline.then(|| highlight::state(state, syntax)).flatten(),
        active,
    })
}

/// What a control runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToolbarAction {
    Inline(InlineAction),
    Block(BlockType),
    Highlight(Option<HighlightColor>),
}

/// The editor command of `action` (`None` for the highlight control, which
/// only opens its menu).
pub fn command(action: ToolbarAction) -> Option<Command> {
    let format = match action {
        ToolbarAction::Inline(inline) => inline.command()?,
        ToolbarAction::Block(kind) => FormatCommand::BlockType(kind),
        ToolbarAction::Highlight(color) => FormatCommand::Highlight(color),
    };
    Some(Command::new(FORMAT_FEATURE_ID, format))
}

/// A box in the editor's coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

/// `.cm-md-selection-toolbar` metrics: 30px controls, 2px gaps, 5px padding
/// inside a 1px border, a 120px minimum block control and an 18px icon.
pub const CONTROL: f32 = 30.;
pub const GAP: f32 = 2.;
pub const PADDING: f32 = 5.;
pub const RADIUS: f32 = 10.;
pub const CONTROL_RADIUS: f32 = 6.;
pub const ICON: f32 = 18.;
pub const BLOCK_MIN_WIDTH: f32 = 120.;
pub const DIVIDER_MARGIN: f32 = 4.;
/// `.cm-md-selection-toolbar__menu`: 210px wide, 6px from the toolbar, 32px
/// rows, 360px tall at most.
pub const MENU_WIDTH: f32 = 210.;
pub const MENU_GAP: f32 = 6.;
pub const MENU_ROW: f32 = 32.;
pub const CHOICES_RADIUS: f32 = 8.;
pub const MENU_MAX_HEIGHT: f32 = 360.;
/// The toolbar's height: one control row inside padding and border.
pub const HEIGHT: f32 = CONTROL + 2. * (PADDING + 1.);

/// `placeSelectionToolbar`: centred over the selection's first row, 8px
/// above it, or below when there is no room above; kept 6px inside `pane`.
pub fn place(anchor: Rect, pane: Rect, width: f32, height: f32) -> (f32, f32) {
    let left = (pane.left + 6.)
        .max(((anchor.left + anchor.right - width) / 2.).min(pane.right - width - 6.));
    let above = anchor.top - height - 8.;
    let top = if above >= pane.top + 6. {
        above
    } else {
        (anchor.bottom + 8.).min(pane.bottom - height - 6.)
    };
    (left, (pane.top + 6.).max(top))
}

/// Where a menu opens from a toolbar at `top`: below when it has 360px or
/// more room than above, with its height limited to that room.
pub fn menu_placement(pane: Rect, top: f32, height: f32) -> (bool, f32) {
    let below = pane.bottom - top - height - 12.;
    let above = top - pane.top - 12.;
    let down = below >= MENU_MAX_HEIGHT || below >= above;
    (
        down,
        (if down { below } else { above }).clamp(32., MENU_MAX_HEIGHT),
    )
}
