//! Structured preview cards rendered in-place inside Agent Markdown answers
//! for standalone Document (`.pdf`, `.md`, Office), TableData (`.csv`, `.tsv`,
//! `.xlsx`, `.sqlite`), Media (`.mp4`, `.mp3`), and Whiteboard (`.excalidraw`)
//! links, backed by Channel 2 (`WorkspaceMediaSource`).
use super::super::media::{TextLoadState, get_workspace_text};
use super::super::reference::ReferenceChip;
use super::super::*;
use super::cards::{card_header, clickable_artifact_card};
use super::format_chip_tooltip;
use crate::agent::contract::session_port::{
    ArtifactPolicy, extract_csv_preview, extract_markdown_excerpt, normalize_artifact_rel_path,
};
use gpui_kit::base::{h_flex, v_flex};

pub(super) fn render_structured_artifact_card(
    chip: &ReferenceChip,
    file_path: &str,
    policy: ArtifactPolicy,
    cx: &mut Context<'_>,
    path: &str,
) -> Option<AnyElement> {
    let t = cx.t;
    let a = super::super::super::agent_theme::AgentTheme::new(&t);
    let caption = theme::ty().right.caption;
    let link_ink = if t.dark { t.accent } else { t.accent_text };
    let badge_bg = theme::alpha(t.accent, if t.dark { 0.16 } else { 0.11 });

    let rel = normalize_artifact_rel_path(file_path, cx.workspace_root.as_deref());
    let ext = rel
        .as_deref()
        .unwrap_or(file_path)
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_text_previewable = matches!(ext.as_str(), "md" | "mdx" | "txt" | "csv" | "tsv");

    let mut preview_lines: Vec<String> = Vec::new();
    let mut table_meta: Option<String> = None;
    if is_text_previewable
        && let (Some(source), Some(rel_path)) = (cx.media_source.as_ref(), rel.as_deref())
    {
        match get_workspace_text(source, rel_path, cx.app) {
            TextLoadState::Missing => return None,
            TextLoadState::Pending => {}
            TextLoadState::Ready(content) => {
                if matches!(ext.as_str(), "csv" | "tsv") {
                    let delim = if ext == "tsv" { '\t' } else { ',' };
                    if let Some(summary) = extract_csv_preview(&content, delim, 3, 4) {
                        preview_lines.push(summary.headers.join("  ·  "));
                        for row in summary.rows {
                            preview_lines.push(row.join("  ·  "));
                        }
                        table_meta =
                            Some(format!("{} × {}", summary.total_rows, summary.total_cols));
                    }
                } else {
                    preview_lines = extract_markdown_excerpt(&content, 3, 120);
                }
            }
        }
    }

    let open_file = cx.on_open_file.clone();
    let click_path = file_path.to_owned();
    let tip = format_chip_tooltip(&chip.tooltip, false);
    let card_id = SharedString::from(format!("{}:{path}:artifact-link-card", cx.key));
    let selector = format!(
        "agent-markdown-artifact-card:{}:{}",
        policy.badge_label, chip.label
    );
    let subtitle = rel.unwrap_or_else(|| chip.tooltip.clone());

    let mut body = v_flex()
        .w_full()
        .px(px(12.))
        .py(px(8.))
        .gap(px(4.))
        .bg(a.canvas);

    if preview_lines.is_empty() {
        body = body.child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(caption))
                .font_family(theme::mono())
                .text_color(a.text_subtle)
                .child(subtitle),
        );
    } else {
        for (idx, line) in preview_lines.into_iter().enumerate() {
            let is_header = idx == 0 && table_meta.is_some();
            body = body.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(caption))
                    .when(table_meta.is_some(), |d| d.font_family(theme::mono()))
                    .when(is_header, |d| d.font_weight(FontWeight::MEDIUM))
                    .text_color(if is_header { a.text } else { a.text_muted })
                    .child(line),
            );
        }
        if let Some(meta) = table_meta {
            body = body.child(
                h_flex()
                    .pt(px(2.))
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px((caption - 1.).max(10.)))
                            .font_family(theme::mono())
                            .text_color(a.text_subtle)
                            .child(subtitle),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px((caption - 1.).max(10.)))
                            .font_family(theme::mono())
                            .text_color(a.text_subtle)
                            .child(meta),
                    ),
            );
        }
    }

    let header = card_header(
        policy.icon_name,
        chip.label.clone(),
        policy.badge_label,
        caption,
        link_ink,
        badge_bg,
        &a,
    );

    Some(clickable_artifact_card(
        card_id,
        selector,
        tip,
        header,
        body.into_any_element(),
        open_file,
        click_path,
        &a,
    ))
}
