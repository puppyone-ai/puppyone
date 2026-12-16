//! Claude-style minimal single-layer Artifact Cards for standalone Markdown
//! links pointing to interactive/document/table/media/whiteboard workspace
//! files, plus borderless inline image rendering for standalone image links.
//!
//! Deliberately avoids heavy headers, horizontal dividers, colored pill tags,
//! or giant non-interactive webpage screenshots inside the chat scroll flow:
//! Chat shows one calm, scannable entry card and clicking opens the full
//! interactive Viewer in Right Sidebar `Surface::Preview`.
use super::super::media::{
    MediaLoadState, TextLoadState, get_workspace_image, get_workspace_text,
    normalize_workspace_media_path,
};
use super::super::reference::ReferenceChip;
use super::super::*;
use super::format_chip_tooltip;
use crate::agent::contract::session_port::{
    ArtifactPolicy, ChatBlockPresentation, extract_csv_preview, extract_html_title_fast,
    normalize_artifact_rel_path,
};
use crate::theme::visuals;
use crate::ui::components::tooltip;
use crate::ui::loading;
use gpui_kit::base::{h_flex, v_flex};

const ARTIFACT_CARD_MAX_WIDTH: f32 = 388.;
const ICON_TILE_SIZE: f32 = 36.;

pub(super) fn try_render_standalone_artifact_card(
    chip: &ReferenceChip,
    file_path: &str,
    policy: ArtifactPolicy,
    cx: &mut Context<'_>,
    path: &str,
) -> Option<AnyElement> {
    match policy.block_mode {
        ChatBlockPresentation::InlineImage => render_image_link_card(chip, file_path, cx, path),
        ChatBlockPresentation::HtmlPreviewCard
        | ChatBlockPresentation::DocumentPreviewCard
        | ChatBlockPresentation::TablePreviewCard
        | ChatBlockPresentation::MediaPreviewCard
        | ChatBlockPresentation::WhiteboardPreviewCard => {
            render_artifact_card(chip, file_path, policy, cx, path)
        }
        ChatBlockPresentation::InlineDiagramCard
        | ChatBlockPresentation::CompactChip
        | ChatBlockPresentation::WebPreviewChip => None,
    }
}

fn render_artifact_card(
    chip: &ReferenceChip,
    file_path: &str,
    policy: ArtifactPolicy,
    cx: &mut Context<'_>,
    path: &str,
) -> Option<AnyElement> {
    let t = cx.t;
    let a = super::super::super::theme::AgentTheme::new(&t);
    let title_size = (theme::ty().left.content - 1.).max(12.5);
    let sub_size = theme::ty().right.caption;

    let rel = normalize_artifact_rel_path(file_path, cx.workspace_root.as_deref());
    let display_path = rel.as_deref().unwrap_or(chip.tooltip.as_str());
    let basename = display_path.rsplit('/').next().unwrap_or(display_path);
    let ext = basename
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();

    let mut title = chip.label.clone();
    let mut table_dims: Option<String> = None;

    // Quietly inspect workspace text metadata via Channel 2 (no heavy card chrome):
    // - Missing workspace HTML/MD/CSV links gracefully fall back to a compact chip.
    // - Bare `.html` filename links upgrade their title to `<title>` when available.
    // - `.csv`/`.tsv` subtitles show quiet row × col counts (`Table · 120 × 6 · sales.csv`).
    let is_meta_readable = matches!(ext.as_str(), "html" | "htm" | "csv" | "tsv" | "md" | "mdx");
    if is_meta_readable
        && let (Some(source), Some(rel_path)) = (cx.media_source.as_ref(), rel.as_deref())
    {
        match get_workspace_text(source, rel_path, cx.window, cx.app) {
            TextLoadState::Missing => return None,
            TextLoadState::Pending => {}
            TextLoadState::Ready(content) => {
                if matches!(ext.as_str(), "html" | "htm")
                    && (title.trim().is_empty() || title == basename)
                    && let Some(parsed) = extract_html_title_fast(&content)
                {
                    title = parsed;
                } else if matches!(ext.as_str(), "csv" | "tsv") {
                    let delim = if ext == "tsv" { '\t' } else { ',' };
                    if let Some(summary) = extract_csv_preview(&content, delim, 1, 4) {
                        table_dims =
                            Some(format!("{} × {}", summary.total_rows, summary.total_cols));
                    }
                }
            }
        }
    }

    let subtitle = quiet_artifact_subtitle(policy, &ext, basename, table_dims.as_deref());
    let open_file = cx.on_open_file.clone();
    let click_path = file_path.to_owned();
    let tip = format_chip_tooltip(&chip.tooltip, false);
    let card_id = SharedString::from(format!("{}:{path}:artifact-card", cx.key));
    let selector = if policy.block_mode == ChatBlockPresentation::HtmlPreviewCard {
        format!("agent-markdown-html-link-card:{}", chip.label)
    } else {
        format!(
            "agent-markdown-artifact-card:{}:{}",
            policy.badge_label, chip.label
        )
    };

    let hover_bg = theme::alpha(a.text, if t.dark { 0.06 } else { 0.04 });
    let hover_border = theme::alpha(a.text, if t.dark { 0.16 } else { 0.14 });

    Some(
        h_flex()
            .id(card_id)
            .debug_selector(move || selector)
            .w_full()
            .max_w(px(ARTIFACT_CARD_MAX_WIDTH))
            .min_w_0()
            .px(px(visuals::spacing().section))
            .py(px(visuals::spacing().content))
            .gap(px(visuals::spacing().block))
            .items_center()
            .rounded(px(visuals::corners().panel))
            .border_1()
            .border_color(a.border_subtle)
            .bg(a.code_surface)
            .cursor(CursorStyle::PointingHand)
            .hover(move |s| s.bg(hover_bg).border_color(hover_border))
            .tooltip(tooltip(tip))
            .on_click(move |_, window, app| {
                if let Some(open) = &open_file {
                    open(click_path.clone(), window, app);
                }
            })
            .child(
                div()
                    .w(px(ICON_TILE_SIZE))
                    .h(px(ICON_TILE_SIZE))
                    .flex_shrink_0()
                    .rounded(px(visuals::corners().card))
                    .border_1()
                    .border_color(a.border_subtle)
                    .bg(a.canvas)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        Icon::new(policy.icon_name)
                            .with_size(px(16.))
                            .stroke(1.65)
                            .color(a.text_muted),
                    ),
            )
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .gap(px(visuals::spacing().micro))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(title_size))
                            .line_height(px(title_size * 1.35))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(a.text)
                            .child(title),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(sub_size))
                            .line_height(px(sub_size * 1.35))
                            .text_color(a.text_subtle)
                            .child(subtitle),
                    ),
            )
            .into_any_element(),
    )
}

fn quiet_artifact_subtitle(
    policy: ArtifactPolicy,
    ext: &str,
    basename: &str,
    table_dims: Option<&str>,
) -> String {
    let kind_label = match policy.block_mode {
        ChatBlockPresentation::HtmlPreviewCard => "Interactive HTML",
        ChatBlockPresentation::DocumentPreviewCard => match ext {
            "pdf" => "PDF",
            "md" | "mdx" => "Markdown",
            "ppt" | "pptx" | "odp" | "key" => "Slides",
            _ => "Document",
        },
        ChatBlockPresentation::TablePreviewCard => match ext {
            "sqlite" | "sqlite3" | "db" | "duckdb" | "parquet" => "Database",
            "xls" | "xlsx" | "ods" => "Spreadsheet",
            _ => "Table",
        },
        ChatBlockPresentation::MediaPreviewCard => match ext {
            "mp3" | "wav" | "m4a" | "ogg" | "flac" | "aac" => "Audio",
            _ => "Video",
        },
        ChatBlockPresentation::WhiteboardPreviewCard => "Canvas",
        _ => "File",
    };
    match table_dims {
        Some(dims) if !basename.is_empty() => format!("{kind_label} · {dims} · {basename}"),
        Some(dims) => format!("{kind_label} · {dims}"),
        None if !basename.is_empty() => format!("{kind_label} · {basename}"),
        None => kind_label.to_owned(),
    }
}

fn render_image_link_card(
    chip: &ReferenceChip,
    file_path: &str,
    cx: &mut Context<'_>,
    path: &str,
) -> Option<AnyElement> {
    let source = cx.media_source.as_ref()?;
    let rel = normalize_workspace_media_path(file_path, cx.workspace_root.as_deref())?;
    let t = cx.t;
    let a = super::super::super::theme::AgentTheme::new(&t);
    let open_file = cx.on_open_file.clone();
    let click_path = file_path.to_owned();
    let tip = format_chip_tooltip(&chip.tooltip, false);
    let card_id = SharedString::from(format!("{}:{path}:img-link-card", cx.key));
    let selector = format!("agent-markdown-image-link-card:{}", chip.label);
    let max_w = cx.width.clamp(180., 460.);

    let stage: AnyElement = match get_workspace_image(source, &rel, cx.window, cx.app) {
        MediaLoadState::Missing => return None,
        MediaLoadState::Pending => div()
            .w(px(160.))
            .h(px(100.))
            .flex()
            .items_center()
            .justify_center()
            .bg(a.code_surface)
            .child(
                loading::LoadingMark::new(SharedString::from(format!(
                    "{}:{path}:img-link-spin",
                    cx.key
                )))
                .size(loading::LoaderSize::Xs)
                .tone(loading::Tone::Neutral),
            )
            .into_any_element(),
        MediaLoadState::Ready(image_source) => img(image_source)
            .max_w(px(max_w))
            .max_h(px(300.))
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
    };

    Some(
        div()
            .id(card_id)
            .debug_selector(move || selector)
            .max_w(px(max_w))
            .overflow_hidden()
            .border_1()
            .border_color(a.border_subtle)
            .rounded(px(visuals::corners().panel))
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.opacity(0.95))
            .tooltip(tooltip(tip))
            .on_click(move |_, window, app| {
                if let Some(open) = &open_file {
                    open(click_path.clone(), window, app);
                }
            })
            .child(stage)
            .into_any_element(),
    )
}
