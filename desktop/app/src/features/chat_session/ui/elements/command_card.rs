//! Borderless mini-terminal detail for an expanded shell command step:
//! `$ command` written once and wrappable with copy button, output clipped to
//! 8 lines with a soft bottom fade and "Show all N lines" toggle, and a compact
//! 12px exit-code + duration footer.
use super::super::activity::agent_activity_views::CommandTerminalDetail;
use super::super::theme::AgentTheme;
use super::detail_surface::{
    MAX_COLLAPSED_DETAIL_LINES, ToggleLines, clipped_mono_block, detail_copy_button,
    detail_line_count, detail_mono_font, show_all_lines_button, tool_detail_surface,
};
use crate::theme::visuals;

use crate::features::chat_session::domain::command_summary::format_compact_step_duration;
use crate::localization::{Arg, format_number, t, tf};
use crate::theme;
use crate::ui::rich_text::{DocumentSelection, RichText};
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;

type CopyHandler = std::rc::Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Renders a borderless mini-terminal surface indented beneath a command step.
#[allow(clippy::too_many_arguments)]
pub fn command_card(
    id: &str,
    detail: &CommandTerminalDetail,
    show_all: bool,
    on_toggle_lines: ToggleLines,
    selection: Option<(DocumentSelection, usize, Rgba)>,
    copied_key: Option<&str>,
    on_copy: Option<CopyHandler>,
    a: &AgentTheme,
) -> AnyElement {
    let a = *a;
    let total_lines = detail_line_count(&detail.output);
    let needs_clip = total_lines > MAX_COLLAPSED_DETAIL_LINES;
    let clipped = needs_clip && !show_all;

    let mut card = tool_detail_surface(&a);

    if !detail.command.is_empty() {
        card = card.child(command_header(
            id,
            &detail.command,
            selection.clone(),
            copied_key,
            on_copy,
            &a,
        ));
    }

    if !detail.output.is_empty() {
        let output = clipped_mono_block(
            &format!("{id}-term-out"),
            &detail.output,
            total_lines,
            clipped,
            false,
            None,
            a.tool_subject,
            selection,
            &a,
        );
        card = card.child(
            div()
                .min_w_0()
                .pl(px(visuals::spacing().deep))
                .pr(px(visuals::spacing().section))
                .pb(px(
                    if detail.exit_code.is_some()
                        || detail.failed
                        || detail.duration_ms.is_some()
                        || needs_clip
                    {
                        2.
                    } else {
                        8.
                    },
                ))
                .child(output),
        );
    }

    let has_footer =
        detail.exit_code.is_some() || detail.failed || detail.duration_ms.is_some() || needs_clip;
    if has_footer {
        card = card.child(command_footer(
            id,
            detail,
            total_lines,
            needs_clip,
            show_all,
            on_toggle_lines,
            &a,
        ));
    }

    card.into_any_element()
}

fn command_header(
    id: &str,
    command: &str,
    selection: Option<(DocumentSelection, usize, Rgba)>,
    copied_key: Option<&str>,
    on_copy: Option<CopyHandler>,
    a: &AgentTheme,
) -> Div {
    let font = detail_mono_font();
    let cmd_el: AnyElement = match selection {
        Some((sel, row_index, sel_color)) => RichText::plain(
            SharedString::from(format!("{id}-term-command-text")),
            command.to_string(),
            font,
            visuals::tools().detail_font,
            visuals::tools().detail_line,
            a.tool_action,
            WhiteSpace::Normal,
        )
        .with_host(sel, row_index)
        .selection_color(sel_color.into())
        .into_any_element(),
        None => div()
            .font_family(theme::mono())
            .text_size(px(visuals::tools().detail_font))
            .line_height(px(visuals::tools().detail_line))
            .text_color(a.tool_action)
            .whitespace_normal()
            .child(command.to_string())
            .into_any_element(),
    };

    h_flex()
        .items_start()
        .gap(px(visuals::spacing().normal))
        .px(px(visuals::spacing().section))
        .pt(px(visuals::spacing().field))
        .pb(px(visuals::spacing().inline))
        .child(
            div()
                .flex_none()
                .font_family(theme::mono())
                .text_size(px(visuals::tools().detail_font))
                .line_height(px(visuals::tools().detail_line))
                .text_color(a.text_subtle)
                .child("$"),
        )
        .child(div().flex_1().min_w_0().child(cmd_el))
        .child({
            let btn_id = format!("{id}-term-copy");
            let copied = copied_key == Some(btn_id.as_str());
            detail_copy_button(
                btn_id,
                command.to_string(),
                "agent.toolStep.copyCommand",
                copied,
                on_copy,
                a,
            )
            .mt(px(-visuals::spacing().micro))
            .mr(px(-visuals::spacing().tight))
        })
}

fn command_footer(
    id: &str,
    detail: &CommandTerminalDetail,
    total_lines: usize,
    needs_clip: bool,
    show_all: bool,
    on_toggle_lines: ToggleLines,
    a: &AgentTheme,
) -> Div {
    let exit_label = if let Some(code) = detail.exit_code {
        let ok = code == 0 && !detail.failed;
        let text = tf(
            "agent.toolStep.exitCode",
            &[("code", Arg::Text(format_number(code)))],
        );
        Some(
            div()
                .flex_none()
                .text_color(if ok { a.tool_ok } else { a.tool_bad })
                .child(text),
        )
    } else if detail.failed {
        Some(
            div()
                .flex_none()
                .text_color(a.tool_bad)
                .child(t("agent.toolStep.failed")),
        )
    } else {
        None
    };

    let duration_label = detail.duration_ms.map(|ms| {
        div()
            .flex_none()
            .text_color(a.text_subtle)
            .child(format_compact_step_duration(ms, true))
    });

    let toggle_label = needs_clip.then(|| {
        show_all_lines_button(
            format!("{id}-term-toggle"),
            total_lines,
            show_all,
            on_toggle_lines,
            a,
        )
    });

    h_flex()
        .items_center()
        .gap(px(visuals::spacing().content))
        .pl(px(visuals::spacing().deep))
        .pr(px(visuals::spacing().section))
        .pt(px(visuals::spacing().tight))
        .pb(px(visuals::spacing().normal))
        .text_size(px(visuals::tools().detail_font))
        .line_height(px(visuals::lines().dense))
        .text_color(a.text_subtle)
        .children(exit_label)
        .children(duration_label)
        .child(div().flex_1())
        .children(toggle_label)
}
