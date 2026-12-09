//! The Agent views' drawing vocabulary (`styles/activities.css`,
//! `styles/transcript.css`): `AgentToolGlyph`, `AgentActivityShell`'s row and
//! status icon, `AgentToolStepText`, the evidence tree
//! (`AgentToolEvidenceTree/Node`, `AgentToolTextEvidence`, search results),
//! `AgentPlanItem`, the context divider and `AgentRunFeedback`.
use super::theme::AgentTheme;
use crate::theme::{self};
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use gpui_kit::component::Sizable as _;

/// Opens a workspace path from a transcript row.
pub type OpenFile = std::rc::Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Unified geometry & typography for every tool step and detail (`v1` Option A,
/// borderless): step rows sit at the meta size of the working status
/// ([`tool_step_font_size`]), and 12px serves all expanded details, diffs,
/// search results, prose, and metadata.
pub const TOOL_ICON: f32 = 14.;
/// Every tool glyph (and the step rows' left icon column): one size and one
/// fine stroke for every state.
pub const TOOL_GLYPH: f32 = 16.;
/// 1.25px on screen, as the product's non-scaling glyph stroke; Lucide
/// strokes are in its 24-unit view box.
pub const TOOL_GLYPH_STROKE: f32 = 1.25 * 24. / TOOL_GLYPH;
pub const ROW_PADDING: f32 = 6.;
pub const STEP_OUTER_MARGIN: f32 = 4.;
pub const GROUP_NEST_INDENT: f32 = 22.;
/// Unified card radius shared by timeline cards, tool detail cards, and code blocks.
pub const CARD_RADIUS: f32 = 8.;
/// Unified interactive row / chip / control radius across the transcript.
pub const ROW_RADIUS: f32 = 6.;
/// Step rows and their folded summaries read at the working status's meta
/// size (`AgentRunFeedback`, `--agent-font-size-meta`): 12px at the Medium
/// preset, following the user's text size.
pub fn tool_step_font_size() -> f32 {
    theme::ty().left.meta
}
/// `--agent-meta-line-height`: 19px at the Medium preset.
pub fn tool_step_line_height() -> f32 {
    theme::ty().right.meta_line_height
}
pub const TOOL_DETAIL_FONT_SIZE: f32 = 12.;
pub const TOOL_DETAIL_LINE_HEIGHT: f32 = 18.5;

mod command_card;
mod detail_surface;
mod evidence;
mod tool;
mod turn_timeline;

pub use crate::ui::disclosure::{
    DisclosureFrame, DisclosureTracker, MeasuredHeight, disclosure_reveal,
};
pub use command_card::*;
pub use detail_surface::*;
pub use evidence::*;
pub use tool::*;
pub use turn_timeline::*;

/// `.desktop-agent-context-divider`: a rule on both sides of a small label.
pub fn context_divider(label: SharedString, a: &AgentTheme) -> AnyElement {
    let rule = || div().flex_1().min_w(px(18.)).h(px(1.)).bg(a.border_subtle);
    h_flex()
        .mt(px(5.))
        .mx(px(4.))
        .mb(px(8.))
        .gap(px(10.))
        .text_color(a.text_subtle)
        .child(rule())
        .child(
            div()
                .text_size(px(theme::ty().left.meta))
                .line_height(px(theme::ty().right.meta_line_height))
                .font_weight(FontWeight::NORMAL)
                .child(label),
        )
        .child(rule())
        .into_any_element()
}

/// The same `LoadingMark size="xs"` as `AgentRunFeedback` in the product.
pub fn dots(id: impl Into<SharedString>, color: Rgba) -> crate::ui::loading::LoadingMark {
    crate::ui::loading::LoadingMark::new(ElementId::Name(id.into()))
        .size(crate::ui::loading::LoaderSize::Xs)
        .color(color)
}

/// `AgentRunFeedback`: turn summary / run status label (and dots while busy)
/// at the content inset, a footnote under the answer in the divider's
/// meta size rather than body copy.
pub fn run_feedback(label: SharedString, busy: Option<SharedString>, a: &AgentTheme) -> Div {
    let size = theme::ty().left.meta;
    let line_height = theme::ty().right.meta_line_height;
    h_flex()
        .min_h(px(line_height))
        .gap(px(7.))
        .px(px(10.))
        .text_size(px(size))
        .line_height(px(line_height))
        .text_color(a.text_subtle)
        .whitespace_nowrap()
        .child(div().min_w_0().truncate().child(label.clone()))
        .children(busy.map(|id| dots(id, a.loader).beside(label)))
}

/// `.desktop-agent-prompt-mention` (and the resolving placeholder).
pub fn mention_chip(a: &AgentTheme, label: String, resolving: bool) -> Div {
    let selector = format!("agent-mention:{label}");
    div()
        .debug_selector(move || selector)
        .min_w_0()
        .max_w_full()
        .truncate()
        .flex_shrink_0()
        .mt(px(0.5))
        .px(px(4.))
        .rounded(px(4.))
        .border_1()
        .border_color(theme::mix(a.accent, a.border_subtle, 0.36))
        .bg(theme::alpha(a.accent, 0.16 * 0.58))
        .text_color(theme::mix(a.accent, a.text, 0.78))
        .text_size(px(14.))
        .line_height(px(18.))
        .font_weight(FontWeight::NORMAL)
        .when(resolving, |d| d.opacity(0.68))
        .child(label)
}

/// A reasoning effort in its provider's own word (Claude: Low … Max; Codex:
/// None … Extra high). These are the providers' names for their steps, so they
/// are not translated.
pub fn effort_label(id: &str) -> String {
    match id {
        "none" => "None",
        "minimal" => "Minimal",
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" => "Extra high",
        "max" => "Max",
        other => return other.to_owned(),
    }
    .to_owned()
}

/// `.desktop-agent-button` tones.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonTone {
    Quiet,
    Secondary,
    Primary,
}

/// `.desktop-agent-button`.
pub fn agent_button(
    id: impl Into<ElementId>,
    label: SharedString,
    tone: ButtonTone,
    disabled: bool,
    a: &AgentTheme,
) -> gpui_kit::base::Button {
    let a = *a;
    let (border, bg, fg, hover_bg, hover_border) = match tone {
        ButtonTone::Quiet => (
            theme::alpha(a.border_subtle, 0.),
            None,
            a.text_subtle,
            Some(a.row_hover),
            None,
        ),
        ButtonTone::Secondary => (
            a.border_subtle,
            None,
            a.text_muted,
            Some(a.row_hover),
            Some(a.border),
        ),
        ButtonTone::Primary => (
            a.text,
            Some(a.text),
            a.canvas,
            Some(a.primary_hover),
            Some(a.primary_hover),
        ),
    };
    gpui_kit::base::Button::new(id)
        .accessibility_label(label.clone())
        .h(px(theme::control()))
        .px(px(10.))
        .rounded(px(6.))
        .border_1()
        .border_color(border)
        .when_some(bg, |b, bg| b.bg(bg))
        .text_size(px(theme::ty().left.content))
        .line_height(relative(1.))
        .font_weight(if tone == ButtonTone::Primary {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(fg)
        .whitespace_nowrap()
        .when(disabled, |b| b.opacity(0.45))
        .when(!disabled, |b| {
            b.cursor(theme::clickable_cursor()).hover(move |s| {
                let s = if let Some(bg) = hover_bg { s.bg(bg) } else { s };
                let s = if let Some(border) = hover_border {
                    s.border_color(border)
                } else {
                    s
                };
                if tone == ButtonTone::Primary {
                    s
                } else {
                    s.text_color(a.text)
                }
            })
        })
        .disabled(disabled)
        .child(label)
}
