//! Shared borderless detail container and 8-line clipped monospace text block
//! reused across every tool detail (`Command`, `Read`, `Edit`, `Search`,
//! `Generic`, `Reasoning`, `Plan`) so typography, spacing, and quiet surface
//! treatment stay 100% uniform with zero borders or connector rails.
use super::super::theme::AgentTheme;
use crate::theme::visuals;

use crate::features::chat_session::domain::tool_evidence::{
    AGENT_TOOL_EVIDENCE_LIMITS, create_agent_tool_evidence_preview,
};
use crate::localization::{Arg, format_number, t, tf};
use crate::theme;
use crate::ui::components::Icon;
use crate::ui::rich_text::{DocumentSelection, RichText};
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;
use gpui_kit::component::Sizable as _;
use std::rc::Rc;

type CopyHandler = Rc<dyn Fn(String, &mut Window, &mut App)>;
type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Output/file previews longer than 8 lines clip with a soft bottom fade until
/// expanded via "Show all N lines".
pub const MAX_COLLAPSED_DETAIL_LINES: usize = 8;

/// Toggles between the 8-line clipped preview and the full detail output.
pub type ToggleLines = Handler;

/// Shared monospace `Font` for all tool details (`Command`, `Read`, `Edit`,
/// `Search`, `Generic`).
pub fn detail_mono_font() -> Font {
    Font {
        family: theme::mono().into(),
        fallbacks: Some(crate::ui::fonts::fallbacks(
            crate::typography::fonts::Category::Monospace,
        )),
        ..Font::default()
    }
}

/// Shared borderless quiet surface aligned cleanly to the step row's icon left
/// edge and the transcript's `CONTENT_INSET` right edge (`mx(ROW_PADDING)` inside
/// the `STEP_OUTER_MARGIN` row container). Never draws a border or connector rail.
pub fn tool_detail_surface(a: &AgentTheme) -> Div {
    v_flex()
        .min_w_0()
        .mx(px(visuals::tools().row_padding))
        .mt(px(visuals::spacing().tight))
        .mb(px(visuals::spacing().normal))
        .rounded(px(visuals::tools().card_radius))
        .bg(a.tool_card_surface)
        .overflow_hidden()
}

/// Quiet 22×22 icon-only copy button used in the top-right corner of command
/// and text detail blocks.
pub fn detail_copy_button(
    id: impl Into<SharedString>,
    text_to_copy: String,
    tooltip_key: &'static str,
    copied: bool,
    on_copy: Option<CopyHandler>,
    a: &AgentTheme,
) -> gpui_kit::base::Button {
    let a = *a;
    let id: SharedString = id.into();
    let copy_key = id.to_string();
    let group = SharedString::from(format!("{id}-group"));
    let tip = t(if copied {
        "agent.message.copied"
    } else {
        tooltip_key
    });
    gpui_kit::base::Button::new(id)
        .focusable(false)
        .accessibility_label(tip)
        .group(group.clone())
        .size(px(22.))
        .rounded(px(visuals::tools().row_radius))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .cursor(theme::clickable_cursor())
        .hover(move |s| s.bg(a.row_hover))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(text_to_copy.clone()));
            if let Some(cb) = &on_copy {
                cb(copy_key.clone(), window, cx);
            }
        })
        .child(if copied {
            Icon::new("check")
                .with_size(px(13.))
                .stroke(2.0)
                .color(a.tool_ok)
        } else {
            Icon::new("copy")
                .with_size(px(13.))
                .stroke(1.65)
                .color(a.text_meta)
                .group_hover_color(group, a.text_muted)
        })
}

/// Counts display lines in a detail text block.
pub fn detail_line_count(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.lines().count().max(1)
    }
}

/// Renders bounded 12px monospace text (`clipped` -> first 8 lines with bottom
/// gradient fade into `a.tool_card_surface`; expanded -> safely bounded full
/// text with horizontal/vertical scrolling when long). When `language` is
/// supplied, applies the product's shared syntax highlighting palette.
#[allow(clippy::too_many_arguments)]
pub fn clipped_mono_block(
    id: &str,
    text: &str,
    total_lines: usize,
    clipped: bool,
    wrap: bool,
    language: Option<&str>,
    text_color: Rgba,
    selection: Option<(DocumentSelection, usize, Rgba)>,
    a: &AgentTheme,
) -> Div {
    let visible = if clipped {
        text.lines()
            .take(MAX_COLLAPSED_DETAIL_LINES)
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        let preview = create_agent_tool_evidence_preview(text, AGENT_TOOL_EVIDENCE_LIMITS);
        if preview.truncated {
            let marker = tf(
                "agent.activity.outputOmitted",
                &[
                    (
                        "lines",
                        Arg::Text(format_number(preview.omitted_lines as i64)),
                    ),
                    (
                        "characters",
                        Arg::Text(format_number(preview.omitted_chars as i64)),
                    ),
                ],
            );
            [
                preview.head.as_str(),
                marker.as_str(),
                preview.tail.as_str(),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
        } else {
            preview.head
        }
    };

    let ws = if wrap {
        WhiteSpace::Normal
    } else {
        WhiteSpace::Nowrap
    };

    let font = detail_mono_font();
    let body: AnyElement = match selection {
        Some((sel, row_index, sel_color)) if !visible.is_empty() => {
            let rich = if let Some(lang) = language {
                let runs = super::super::markdown::highlight::highlight_code_runs(
                    &visible, lang, &font, text_color, a.dark,
                );
                let style = TextStyleRefinement {
                    font_family: Some(font.family.clone()),
                    font_fallbacks: font.fallbacks.clone(),
                    font_weight: Some(font.weight),
                    font_style: Some(font.style),
                    font_size: Some(px(visuals::tools().detail_font).into()),
                    line_height: Some(px(visuals::tools().detail_line).into()),
                    color: Some(text_color.into()),
                    white_space: Some(ws),
                    ..Default::default()
                };
                RichText::new(
                    SharedString::from(format!("{id}-mono-text")),
                    visible.into(),
                    runs,
                    style,
                )
            } else {
                RichText::plain(
                    SharedString::from(format!("{id}-mono-text")),
                    visible,
                    font,
                    visuals::tools().detail_font,
                    visuals::tools().detail_line,
                    text_color,
                    ws,
                )
            };
            rich.with_host(sel, row_index)
                .selection_color(sel_color.into())
                .into_any_element()
        }
        _ => div()
            .font_family(theme::mono())
            .text_size(px(visuals::tools().detail_font))
            .line_height(px(visuals::tools().detail_line))
            .text_color(text_color)
            .when(wrap, |d| d.whitespace_normal())
            .when(!wrap, |d| d.whitespace_nowrap())
            .child(visible)
            .into_any_element(),
    };

    let scroll_box = div()
        .id(SharedString::from(format!("{id}-mono-scroll")))
        .min_w_0()
        .when(clipped, |d| {
            d.max_h(px(
                visuals::tools().detail_line * MAX_COLLAPSED_DETAIL_LINES as f32
            ))
            .overflow_hidden()
        })
        .when(!clipped && total_lines > 18, |d| {
            d.max_h(px(visuals::tools().detail_height))
                .overflow_scroll()
                .restrict_scroll_to_axis()
        })
        .when(!clipped && total_lines <= 18 && !wrap, |d| {
            d.overflow_x_scroll().restrict_scroll_to_axis()
        })
        .child(body);

    div()
        .relative()
        .min_w_0()
        .child(scroll_box)
        .when(clipped, |d| {
            d.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(28.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(theme::alpha(a.tool_card_surface, 0.), 0.),
                        linear_color_stop(a.tool_card_surface, 1.),
                    )),
            )
        })
}

/// Clickable "Show all N lines" / "Show less" toggle button in unified 12px
/// sans typography.
pub fn show_all_lines_button(
    id: impl Into<SharedString>,
    total_lines: usize,
    show_all: bool,
    on_toggle_lines: ToggleLines,
    a: &AgentTheme,
) -> Stateful<Div> {
    let a = *a;
    let label = if show_all {
        t("agent.toolStep.showLess").to_string()
    } else {
        tf(
            "agent.toolStep.showAllLines",
            &[
                ("count", Arg::Number(total_lines as i64)),
                ("value", Arg::Text(format_number(total_lines as i64))),
            ],
        )
    };
    div()
        .id(id.into())
        .flex_none()
        .text_size(px(visuals::tools().detail_font))
        .line_height(px(visuals::lines().dense))
        .text_color(a.text_muted)
        .cursor(theme::clickable_cursor())
        .hover(move |s| s.text_color(a.text))
        .on_click(move |_, window, cx| on_toggle_lines(window, cx))
        .child(label)
}
