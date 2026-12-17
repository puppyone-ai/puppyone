//! Calm visual artifact strip for images, HTML pages, and inline media
//! read/viewed/produced during Agent tool steps — visible even when a tool
//! group is folded (`Explored 3 files` / `Edited 2 files`), powered by
//! Channel 2 (`WorkspaceMediaSource`), sandboxed offscreen HTML snapshots
//! ([`crate::render_service::html_snapshot`]), and inline [`ActivityMedia`].
use super::super::elements::OpenFile;
use super::super::markdown::media::{
    MediaLoadState, WorkspaceMediaSource, activity_media_picture, decode_activity_media_bytes,
    get_workspace_image, materialize_inline_preview_file, normalize_workspace_html_path,
    normalize_workspace_media_path,
};
use super::super::theme::AgentTheme;
use super::html_artifacts::{render_inline_html_card, render_workspace_html_card};
use crate::agent::contract::dto::{ActivityMedia, Part};
use crate::features::chat_session::domain::activity_presentation::path_for_activity;
use crate::render_service::html_snapshot::extract_html_title;
use crate::theme::Theme;
use crate::theme::visuals;
use crate::ui::components::tooltip;
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

const THUMB_MAX_HEIGHT: f32 = 112.;
const THUMB_MAX_WIDTH: f32 = 180.;
const THUMB_PLACEHOLDER_WIDTH: f32 = 96.;
const THUMB_PLACEHOLDER_HEIGHT: f32 = 64.;
const THUMB_RADIUS: f32 = 8.;
const MAX_STRIP_ITEMS: usize = 8;

/// Returns whether a tool/activity part is settled (not actively running,
/// failed, or cancelled) so we only surface completed views and outputs.
fn is_settled_part(part: &Part) -> bool {
    !matches!(
        part.status.as_str(),
        "running" | "in_progress" | "pending" | "failed" | "error" | "cancelled" | "canceled"
    )
}

fn collect_part_paths(part: &Part) -> Vec<String> {
    let mut raw_paths = Vec::new();
    let primary = path_for_activity(part);
    if !primary.is_empty() {
        raw_paths.push(primary);
    }
    if let Some(p) = part.detail.text("path")
        && !p.trim().is_empty()
    {
        raw_paths.push(p.to_owned());
    }
    for change in part.detail.records("changes") {
        if let Some(p) = change.text("path")
            && !p.trim().is_empty()
        {
            raw_paths.push(p.to_owned());
        }
    }
    raw_paths
}

/// Extracts deduplicated, workspace-normalized image paths from settled tool or
/// file-change steps (`read`, `view`, `write`, `edit`, `changes`, etc.).
pub fn extract_viewed_image_paths(
    parts: &[Arc<Part>],
    workspace_root: Option<&Path>,
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in parts {
        if !matches!(part.kind.as_str(), "tool" | "file-change") || !is_settled_part(part) {
            continue;
        }
        for raw_path in collect_part_paths(part.as_ref()) {
            if let Some(rel) = normalize_workspace_media_path(&raw_path, workspace_root)
                && seen.insert(rel.clone())
            {
                out.push(rel);
                if out.len() >= MAX_STRIP_ITEMS {
                    return out;
                }
            }
        }
    }
    out
}

/// Workspace-backed `.html` / `.htm` artifact extracted from settled tool steps
/// or projected [`crate::agent::contract::session_port::RunArtifact`] rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceHtmlArtifact {
    pub rel_path: String,
    pub title: Option<String>,
    pub offline_preview: Option<ActivityMedia>,
}

/// Extracts deduplicated workspace `.html` / `.htm` artifacts from settled tool
/// or file-change steps.
pub fn extract_html_artifact_paths(
    parts: &[Arc<Part>],
    workspace_root: Option<&Path>,
) -> Vec<WorkspaceHtmlArtifact> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in parts {
        if !matches!(part.kind.as_str(), "tool" | "file-change") || !is_settled_part(part) {
            continue;
        }
        let offline_preview = part
            .media
            .iter()
            .find(|m| !m.data_base64.trim().is_empty())
            .cloned();
        let explicit_title = (!part.label.trim().is_empty()
            && part.detail.text("artifactKind") == Some("html"))
        .then(|| part.label.clone());
        for raw_path in collect_part_paths(part.as_ref()) {
            if let Some(rel) = normalize_workspace_html_path(&raw_path, workspace_root)
                && seen.insert(rel.clone())
            {
                out.push(WorkspaceHtmlArtifact {
                    rel_path: rel,
                    title: explicit_title.clone(),
                    offline_preview: offline_preview.clone(),
                });
                if out.len() >= MAX_STRIP_ITEMS {
                    return out;
                }
            }
        }
    }
    out
}

/// Inline HTML artifact carried directly on a settled activity part (e.g.
/// `ArtifactSource::InlineHtml` projected from a `RunArtifact`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineHtmlArtifact {
    pub key: String,
    pub title: String,
    pub html: String,
    pub offline_preview: Option<ActivityMedia>,
}

/// Extracts inline HTML artifacts from settled activity parts.
pub fn extract_inline_html_artifacts(parts: &[Arc<Part>]) -> Vec<InlineHtmlArtifact> {
    let mut out = Vec::new();
    for part in parts {
        if !is_settled_part(part) {
            continue;
        }
        let Some(html) = part
            .detail
            .text("inlineHtml")
            .filter(|s| !s.trim().is_empty())
        else {
            continue;
        };
        let title = if !part.label.trim().is_empty() {
            part.label.clone()
        } else {
            extract_html_title(html).unwrap_or_else(|| "HTML Preview".into())
        };
        let offline_preview = part
            .media
            .iter()
            .find(|m| !m.data_base64.trim().is_empty())
            .cloned();
        out.push(InlineHtmlArtifact {
            key: format!("{}:inline-html", part.id),
            title,
            html: html.to_owned(),
            offline_preview,
        });
        if out.len() >= MAX_STRIP_ITEMS {
            break;
        }
    }
    out
}

/// One standalone inline base64 [`ActivityMedia`] block: the settled part it
/// belongs to and its index there (shared, never copied).
#[derive(Clone)]
pub struct InlineMedia {
    pub part: Arc<Part>,
    pub index: usize,
}

impl InlineMedia {
    pub fn key(&self) -> String {
        format!("{}:media:{}", self.part.id, self.index)
    }

    pub fn media(&self) -> &ActivityMedia {
        &self.part.media[self.index]
    }
}

/// Collects standalone inline base64 [`ActivityMedia`] blocks attached to
/// settled activity parts (excluding thumbnails already bound to an HTML
/// artifact so they never render twice).
pub fn extract_inline_media(parts: &[Arc<Part>]) -> Vec<InlineMedia> {
    let mut out = Vec::new();
    for part in parts {
        if !is_settled_part(part) || part.media.is_empty() {
            continue;
        }
        if part.detail.text("artifactKind") == Some("html")
            || part.detail.text("inlineHtml").is_some()
        {
            continue;
        }
        for (index, media) in part.media.iter().enumerate() {
            if media.data_base64.trim().is_empty() {
                continue;
            }
            out.push(InlineMedia {
                part: part.clone(),
                index,
            });
            if out.len() >= MAX_STRIP_ITEMS {
                return out;
            }
        }
    }
    out
}

/// Renders a calm, horizontally wrapping visual artifact strip for any images,
/// HTML pages, or inline media viewed/produced by `parts`.
#[allow(clippy::too_many_arguments)]
pub fn render_viewed_images_strip(
    scope_key: &str,
    parts: &[Arc<Part>],
    workspace_root: Option<&Path>,
    media_source: Option<&WorkspaceMediaSource>,
    open_file: Option<OpenFile>,
    palette: Theme,
    a: &AgentTheme,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let workspace_images = if media_source.is_some() {
        extract_viewed_image_paths(parts, workspace_root)
    } else {
        Vec::new()
    };
    let workspace_htmls = extract_html_artifact_paths(parts, workspace_root);
    let inline_htmls = extract_inline_html_artifacts(parts);
    let inline_media = extract_inline_media(parts);
    if workspace_images.is_empty()
        && workspace_htmls.is_empty()
        && inline_htmls.is_empty()
        && inline_media.is_empty()
    {
        return None;
    }

    let mut cards: Vec<AnyElement> = Vec::new();

    if let Some(source) = media_source {
        for (idx, rel_path) in workspace_images.into_iter().enumerate() {
            match get_workspace_image(source, &rel_path, window, cx) {
                MediaLoadState::Missing => continue,
                MediaLoadState::Pending => {
                    cards.push(
                        div()
                            .id(SharedString::from(format!(
                                "{scope_key}:viewed-pending:{idx}"
                            )))
                            .w(px(THUMB_PLACEHOLDER_WIDTH))
                            .h(px(THUMB_PLACEHOLDER_HEIGHT))
                            .rounded(px(THUMB_RADIUS))
                            .bg(a.code_surface)
                            .into_any_element(),
                    );
                }
                MediaLoadState::Ready(image_source) => {
                    cards.push(render_workspace_image_card(
                        scope_key,
                        idx,
                        rel_path,
                        image_source,
                        open_file.clone(),
                        a,
                    ));
                }
            }
        }
    }

    for (idx, artifact) in workspace_htmls.into_iter().enumerate() {
        cards.push(render_workspace_html_card(
            scope_key,
            idx,
            artifact,
            media_source,
            open_file.clone(),
            palette,
            a,
            window,
            cx,
        ));
    }

    for (idx, artifact) in inline_htmls.into_iter().enumerate() {
        cards.push(render_inline_html_card(
            scope_key,
            idx,
            artifact,
            open_file.clone(),
            palette,
            a,
            window,
            cx,
        ));
    }

    for (idx, inline) in inline_media.into_iter().enumerate() {
        let image_source = match activity_media_picture(&inline.part, inline.index, window, cx) {
            MediaLoadState::Ready(image_source) => image_source,
            MediaLoadState::Pending => {
                cards.push(
                    div()
                        .id(SharedString::from(format!(
                            "{scope_key}:inline-media-pending:{idx}"
                        )))
                        .w(px(THUMB_PLACEHOLDER_WIDTH))
                        .h(px(THUMB_PLACEHOLDER_HEIGHT))
                        .rounded(px(THUMB_RADIUS))
                        .bg(a.code_surface)
                        .into_any_element(),
                );
                continue;
            }
            MediaLoadState::Missing => continue,
        };
        let media_key = inline.key();
        let media = inline.media();
        let id = SharedString::from(format!("{scope_key}:inline-media:{idx}:{media_key}"));
        let img_id = SharedString::from(format!("{scope_key}:inline-media-img:{idx}:{media_key}"));
        let alt = media.alt.clone().unwrap_or_else(|| "image".into());
        let selector = format!("agent-activity-media:{alt}");
        let open = open_file.clone();
        let tip = match media.alt.clone().filter(|s| !s.trim().is_empty()) {
            Some(label) => {
                format!(
                    "{label}\n{}",
                    crate::localization::t("agent.chip.openInPreview")
                )
            }
            None => crate::localization::t("agent.chip.openInPreview").to_owned(),
        };
        cards.push(
            div()
                .id(id)
                .debug_selector(move || selector)
                .rounded(px(THUMB_RADIUS))
                .overflow_hidden()
                .bg(a.code_surface)
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.opacity(0.92))
                .tooltip(tooltip(tip))
                .on_click(move |_, window, app| {
                    if let Some(cb) = &open
                        && let Some((ext, bytes)) = decode_activity_media_bytes(inline.media())
                        && let Some(temp) = materialize_inline_preview_file(ext, &bytes)
                    {
                        cb(temp.to_string_lossy().into_owned(), window, app);
                    }
                })
                .child(
                    img(image_source)
                        .id(img_id)
                        .max_w(px(THUMB_MAX_WIDTH))
                        .max_h(px(THUMB_MAX_HEIGHT))
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element(),
        );
    }

    if cards.is_empty() {
        return None;
    }

    Some(
        h_flex()
            .debug_selector(|| "agent-viewed-images-strip".into())
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_start()
            .gap(px(visuals::spacing().normal))
            .pl(px(visuals::spacing().wide))
            .pt(px(visuals::spacing().tight))
            .pb(px(visuals::spacing().tight))
            .children(cards)
            .into_any_element(),
    )
}

fn render_workspace_image_card(
    scope_key: &str,
    idx: usize,
    rel_path: String,
    image_source: ImageSource,
    open_file: Option<OpenFile>,
    a: &AgentTheme,
) -> AnyElement {
    let id = SharedString::from(format!("{scope_key}:viewed-img:{idx}"));
    let img_id = SharedString::from(format!("{scope_key}:viewed-img-media:{idx}"));
    let selector = format!("agent-viewed-image:{rel_path}");
    let click_path = rel_path.clone();
    let tip = format!(
        "{rel_path}\n{}",
        crate::localization::t("agent.chip.openInPreview")
    );
    div()
        .id(id)
        .debug_selector(move || selector)
        .rounded(px(THUMB_RADIUS))
        .overflow_hidden()
        .bg(a.code_surface)
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.opacity(0.92))
        .tooltip(tooltip(tip))
        .on_click(move |_, window, app| {
            if let Some(cb) = &open_file {
                cb(click_path.clone(), window, app);
            }
        })
        .child(
            img(image_source)
                .id(img_id)
                .max_w(px(THUMB_MAX_WIDTH))
                .max_h(px(THUMB_MAX_HEIGHT))
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
}
