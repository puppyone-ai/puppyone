//! Borderless tool detail views for file reads, edits/diffs, search/list
//! results, generic outputs, reasoning prose, and plans. Shares the exact same
//! borderless surface and unified 12px typography as `command_card.rs` — zero
//! elbow rails, zero borders.
use super::super::activity::agent_activity_views::{
    EvidenceContent, EvidenceNode, EvidenceTone, PlanStep, ResultLinks,
};
use super::super::theme::AgentTheme;
use super::detail_surface::{
    MAX_COLLAPSED_DETAIL_LINES, ToggleLines, clipped_mono_block, detail_copy_button,
    detail_line_count, show_all_lines_button, tool_detail_surface,
};
use super::*;
use crate::localization::{Arg, format_number, t, tf};
use crate::theme;
use crate::ui::rich_text::DocumentSelection;
use gpui_kit::base::{h_flex, v_flex};
use std::collections::HashSet;
use std::rc::Rc;

type CopyHandler = std::rc::Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Callback factory to toggle "Show all N lines" for a specific detail block key.
pub type ToggleDetailKey = CopyHandler;

/// Renders a tool step's evidence nodes inside the shared borderless 12px
/// quiet surface (no elbow connector rails, no borders). When `hint_path` or a
/// preceding `FilePath` node identifies a known code file, applies syntax
/// highlighting cleanly.
#[allow(clippy::too_many_arguments)]
pub fn evidence_detail(
    id: &str,
    nodes: &[EvidenceNode],
    hint_path: Option<&str>,
    open_file: Option<OpenFile>,
    expanded_outputs: &HashSet<String>,
    on_toggle_key: ToggleDetailKey,
    selection: Option<(DocumentSelection, usize, Rgba)>,
    copied_key: Option<&str>,
    on_copy: Option<CopyHandler>,
    a: &AgentTheme,
) -> AnyElement {
    let mut surface = tool_detail_surface(a)
        .py(px(8.))
        .px(px(12.))
        .gap(px(6.))
        .font_family(theme::mono())
        .text_size(px(TOOL_DETAIL_FONT_SIZE))
        .line_height(px(TOOL_DETAIL_LINE_HEIGHT));

    let mut active_lang: Option<String> = hint_path
        .and_then(super::super::markdown::highlight::language_from_path)
        .map(str::to_owned);

    for (index, node) in nodes.iter().enumerate() {
        let node_key = format!("{id}:{index}");
        let node_id = format!("{id}-{index}");
        let show_all = expanded_outputs.contains(&node_key);
        let toggle: ToggleLines = {
            let key = node_key.clone();
            let on_toggle = on_toggle_key.clone();
            Rc::new(move |window, cx| on_toggle(key.clone(), window, cx))
        };
        let element = match &node.content {
            EvidenceContent::Text(text) => match node.tone {
                Some(tone) => diff_block(
                    &node_id,
                    node.marker,
                    tone,
                    text,
                    active_lang.as_deref(),
                    show_all,
                    toggle,
                    selection.clone(),
                    a,
                ),
                None => plain_text_block(
                    &node_id,
                    text,
                    active_lang.as_deref(),
                    show_all,
                    toggle,
                    selection.clone(),
                    copied_key,
                    on_copy.clone(),
                    a,
                ),
            },
            EvidenceContent::FilePath(path) => {
                active_lang = super::super::markdown::highlight::language_from_path(path)
                    .map(str::to_owned);
                file_path_row(&node_id, path, open_file.clone(), a)
            }
            EvidenceContent::SearchResults(results, links) => search_results(
                &node_id,
                results,
                links,
                open_file.clone(),
                show_all,
                toggle,
                a,
            ),
            EvidenceContent::Empty(text) => div()
                .text_size(px(TOOL_DETAIL_FONT_SIZE))
                .line_height(px(TOOL_DETAIL_LINE_HEIGHT))
                .font_family(theme::sans())
                .italic()
                .text_color(a.text_subtle)
                .child(text.clone())
                .into_any_element(),
        };
        surface = surface.child(element);
    }

    surface.into_any_element()
}

/// Plain text detail block (file read content, generic input/output, raw diff)
/// with 8-line clip + fade + "Show all N lines" toggle + quiet top-right copy.
#[allow(clippy::too_many_arguments)]
fn plain_text_block(
    id: &str,
    text: &str,
    language: Option<&str>,
    show_all: bool,
    on_toggle_lines: ToggleLines,
    selection: Option<(DocumentSelection, usize, Rgba)>,
    copied_key: Option<&str>,
    on_copy: Option<CopyHandler>,
    a: &AgentTheme,
) -> AnyElement {
    let total_lines = detail_line_count(text);
    let needs_clip = total_lines > MAX_COLLAPSED_DETAIL_LINES;
    let clipped = needs_clip && !show_all;

    let body = clipped_mono_block(
        &format!("{id}-text"),
        text,
        total_lines,
        clipped,
        true,
        language,
        a.tool_subject,
        selection,
        a,
    );

    v_flex()
        .min_w_0()
        .gap(px(4.))
        .child(
            h_flex()
                .items_start()
                .gap(px(8.))
                .min_w_0()
                .child(div().flex_1().min_w_0().child(body))
                .child({
                    let btn_id = format!("{id}-copy");
                    let copied = copied_key == Some(btn_id.as_str());
                    detail_copy_button(
                        btn_id,
                        text.to_string(),
                        "agent.activity.copyFullOutput",
                        copied,
                        on_copy,
                        a,
                    )
                    .mt(px(-2.))
                    .mr(px(-4.))
                }),
        )
        .when(needs_clip, |d| {
            d.child(
                h_flex()
                    .items_center()
                    .justify_end()
                    .pt(px(2.))
                    .font_family(theme::sans())
                    .child(show_all_lines_button(
                        format!("{id}-toggle"),
                        total_lines,
                        show_all,
                        on_toggle_lines,
                        a,
                    )),
            )
        })
        .into_any_element()
}

/// Borderless diff block (`+` addition or `−` deletion) in unified 12px
/// monospace with soft semantic background tint and no borders.
#[allow(clippy::too_many_arguments)]
fn diff_block(
    id: &str,
    marker: Option<&'static str>,
    tone: EvidenceTone,
    text: &str,
    language: Option<&str>,
    show_all: bool,
    on_toggle_lines: ToggleLines,
    selection: Option<(DocumentSelection, usize, Rgba)>,
    a: &AgentTheme,
) -> AnyElement {
    let total_lines = detail_line_count(text);
    let needs_clip = total_lines > MAX_COLLAPSED_DETAIL_LINES;
    let clipped = needs_clip && !show_all;
    let (tint, marker_color) = match tone {
        EvidenceTone::Addition => (theme::alpha(a.tool_ok, 0.09), a.diff_added_text),
        EvidenceTone::Deletion => (theme::alpha(a.tool_bad, 0.09), a.diff_removed_text),
    };
    let marker = marker.unwrap_or(match tone {
        EvidenceTone::Addition => "+",
        EvidenceTone::Deletion => "−",
    });

    let body = clipped_mono_block(
        &format!("{id}-diff"),
        text,
        total_lines,
        clipped,
        false,
        language,
        a.tool_action,
        selection,
        a,
    );

    v_flex()
        .min_w_0()
        .gap(px(4.))
        .child(
            h_flex()
                .items_start()
                .gap(px(8.))
                .min_w_0()
                .px(px(8.))
                .py(px(5.))
                .rounded(px(6.))
                .bg(tint)
                .child(
                    div()
                        .flex_none()
                        .font_family(theme::mono())
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(TOOL_DETAIL_FONT_SIZE))
                        .line_height(px(TOOL_DETAIL_LINE_HEIGHT))
                        .text_color(marker_color)
                        .child(marker),
                )
                .child(div().flex_1().min_w_0().child(body)),
        )
        .when(needs_clip, |d| {
            d.child(
                h_flex()
                    .items_center()
                    .justify_end()
                    .font_family(theme::sans())
                    .child(show_all_lines_button(
                        format!("{id}-diff-toggle"),
                        total_lines,
                        show_all,
                        on_toggle_lines,
                        a,
                    )),
            )
        })
        .into_any_element()
}

/// Clickable file path header inside an Edit / Write detail block.
fn file_path_row(id: &str, path: &str, open_file: Option<OpenFile>, a: &AgentTheme) -> AnyElement {
    let row = div()
        .id(SharedString::from(format!("{id}-path")))
        .min_w_0()
        .truncate()
        .font_family(theme::mono())
        .text_size(px(TOOL_DETAIL_FONT_SIZE))
        .line_height(px(TOOL_DETAIL_LINE_HEIGHT))
        .text_color(a.tool_action)
        .child(path.to_string());
    match open_file {
        Some(open) => {
            let path = path.to_string();
            row.cursor(theme::navigation_cursor())
                .hover(|s| s.underline())
                .on_click(move |_, window, cx| open(path.clone(), window, cx))
                .into_any_element()
        }
        None => row.into_any_element(),
    }
}

/// Search / list result rows in unified 12px monospace, clipped to 8 rows
/// until expanded via "Show all N lines".
fn search_results(
    id: &str,
    results: &crate::features::chat_session::domain::tool_evidence::AgentToolResultLines,
    links: &ResultLinks,
    open_file: Option<OpenFile>,
    show_all: bool,
    on_toggle_lines: ToggleLines,
    a: &AgentTheme,
) -> AnyElement {
    if results.lines.is_empty() {
        return div()
            .font_family(theme::sans())
            .text_size(px(TOOL_DETAIL_FONT_SIZE))
            .line_height(px(TOOL_DETAIL_LINE_HEIGHT))
            .italic()
            .text_color(a.text_subtle)
            .child(t("agent.activity.noResults"))
            .into_any_element();
    }

    let total_rows = results.lines.len();
    let needs_clip = total_rows > MAX_COLLAPSED_DETAIL_LINES;
    let visible_count = if needs_clip && !show_all {
        MAX_COLLAPSED_DETAIL_LINES
    } else {
        total_rows
    };

    let mut list = v_flex()
        .id(SharedString::from(format!("{id}-results")))
        .min_w_0()
        .when(show_all && total_rows > 16, |d| {
            d.max_h(px(300.)).overflow_y_scroll()
        })
        .font_family(theme::mono())
        .text_size(px(TOOL_DETAIL_FONT_SIZE))
        .line_height(px(TOOL_DETAIL_LINE_HEIGHT));

    for (index, line) in results.lines.iter().take(visible_count).enumerate() {
        let path = links.path_for(line);
        let row = div()
            .id(SharedString::from(format!("{id}-result-{index}")))
            .px(px(6.))
            .mx(px(-6.))
            .py(px(1.5))
            .rounded(px(4.))
            .text_color(a.tool_subject)
            .truncate()
            .child(line.clone());
        let row = match (path, open_file.clone()) {
            (Some(path), Some(open)) => {
                let hover = a.row_hover;
                let text = a.tool_action;
                row.cursor(theme::navigation_cursor())
                    .hover(move |s| s.bg(hover).text_color(text))
                    .on_click(move |_, window, cx| open(path.clone(), window, cx))
            }
            _ => row,
        };
        list = list.child(row);
    }

    if (!needs_clip || show_all) && results.omitted_lines > 0 {
        list = list.child(
            div()
                .pt(px(4.))
                .font_family(theme::sans())
                .text_size(px(TOOL_DETAIL_FONT_SIZE))
                .text_color(a.text_subtle)
                .child(tf(
                    "agent.activity.moreResults",
                    &[
                        ("count", Arg::Number(results.omitted_lines as i64)),
                        (
                            "value",
                            Arg::Text(format_number(results.omitted_lines as i64)),
                        ),
                    ],
                )),
        );
    }

    v_flex()
        .min_w_0()
        .gap(px(4.))
        .child(list)
        .when(needs_clip, |d| {
            d.child(
                h_flex()
                    .items_center()
                    .justify_end()
                    .pt(px(2.))
                    .font_family(theme::sans())
                    .child(show_all_lines_button(
                        format!("{id}-results-toggle"),
                        results.total_lines.max(total_rows),
                        show_all,
                        on_toggle_lines,
                        a,
                    )),
            )
        })
        .into_any_element()
}

/// Borderless quiet surface for prose disclosures (reasoning, plan) in unified
/// 12px typography — zero left border rail.
pub fn prose_branch(content: AnyElement, a: &AgentTheme) -> Div {
    tool_detail_surface(a).px(px(12.)).py(px(9.)).child(content)
}

/// `AgentPlanItem`: unified 12px typography inside the borderless surface.
pub fn plan_list(steps: &[PlanStep], a: &AgentTheme) -> AnyElement {
    v_flex()
        .gap(px(4.))
        .children(steps.iter().enumerate().map(|(index, step)| {
            h_flex()
                .gap(px(8.))
                .items_baseline()
                .text_size(px(TOOL_DETAIL_FONT_SIZE))
                .line_height(px(TOOL_DETAIL_LINE_HEIGHT))
                .child(
                    div()
                        .text_color(a.text_subtle)
                        .child(format!("{}.", index + 1)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .text_color(if step.status == "completed" {
                            a.text_subtle
                        } else {
                            a.tool_subject
                        })
                        .when(step.status == "completed", |d| d.line_through())
                        .child(step.step.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(TOOL_DETAIL_FONT_SIZE))
                        .text_color(a.text_subtle)
                        .child(step.status_label.clone()),
                )
        }))
        .into_any_element()
}
