//! Calm thumbnail strip for images read/viewed/produced during Agent tool
//! steps — visible even when a tool group is folded (`Explored 3 files`), and
//! powered by Channel 2 (`WorkspaceMediaSource`) plus inline [`ActivityMedia`].
use super::super::agent_markdown::media::{
    MediaLoadState, WorkspaceMediaSource, decode_activity_media, get_workspace_image,
    normalize_workspace_media_path,
};
use super::super::agent_theme::AgentTheme;
use super::super::elements::OpenFile;
use crate::agent::contract::dto::{ActivityMedia, Part};
use crate::features::desktop_agent::domain::agent_activity_presentation::path_for_activity;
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
/// failed, or cancelled) so we only surface completed image views/outputs.
fn is_settled_part(part: &Part) -> bool {
    !matches!(
        part.status.as_str(),
        "running" | "in_progress" | "pending" | "failed" | "error" | "cancelled" | "canceled"
    )
}

/// Extracts deduplicated, workspace-normalized image paths from settled tool or
/// file-change steps (`read`, `view`, `write`, `edit`, etc.) in order.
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
        let raw_path = path_for_activity(part.as_ref());
        if raw_path.is_empty() {
            continue;
        }
        if let Some(rel) = normalize_workspace_media_path(&raw_path, workspace_root)
            && seen.insert(rel.clone())
        {
            out.push(rel);
            if out.len() >= MAX_STRIP_ITEMS {
                break;
            }
        }
    }
    out
}

/// Collects inline base64 [`ActivityMedia`] blocks attached to settled activity
/// parts (e.g. screenshots or image outputs returned by sandboxed tools).
pub fn extract_inline_media(parts: &[Arc<Part>]) -> Vec<(String, ActivityMedia)> {
    let mut out = Vec::new();
    for part in parts {
        if !is_settled_part(part) || part.media.is_empty() {
            continue;
        }
        for (idx, media) in part.media.iter().enumerate() {
            if media.data_base64.trim().is_empty() {
                continue;
            }
            out.push((format!("{}:media:{idx}", part.id), media.clone()));
            if out.len() >= MAX_STRIP_ITEMS {
                return out;
            }
        }
    }
    out
}

/// Renders a calm, borderless, horizontally wrapping thumbnail strip for any
/// images viewed or returned by `parts`. Returns `None` when no images exist.
#[allow(clippy::too_many_arguments)]
pub fn render_viewed_images_strip(
    scope_key: &str,
    parts: &[Arc<Part>],
    workspace_root: Option<&Path>,
    media_source: Option<&WorkspaceMediaSource>,
    open_file: Option<OpenFile>,
    a: &AgentTheme,
    cx: &App,
) -> Option<AnyElement> {
    let workspace_paths = if media_source.is_some() {
        extract_viewed_image_paths(parts, workspace_root)
    } else {
        Vec::new()
    };
    let inline_media = extract_inline_media(parts);
    if workspace_paths.is_empty() && inline_media.is_empty() {
        return None;
    }

    let mut cards: Vec<AnyElement> = Vec::new();

    if let Some(source) = media_source {
        for (idx, rel_path) in workspace_paths.into_iter().enumerate() {
            let state = get_workspace_image(source, &rel_path, cx);
            match state {
                MediaLoadState::Missing => continue,
                MediaLoadState::Pending => {
                    let id = SharedString::from(format!("{scope_key}:viewed-pending:{idx}"));
                    cards.push(
                        div()
                            .id(id)
                            .w(px(THUMB_PLACEHOLDER_WIDTH))
                            .h(px(THUMB_PLACEHOLDER_HEIGHT))
                            .rounded(px(THUMB_RADIUS))
                            .bg(a.code_surface)
                            .into_any_element(),
                    );
                }
                MediaLoadState::Ready(image_source) => {
                    let id = SharedString::from(format!("{scope_key}:viewed-img:{idx}"));
                    let selector = format!("agent-viewed-image:{rel_path}");
                    let click_path = rel_path.clone();
                    let tip = format!(
                        "{rel_path}\n{}",
                        crate::localization::t("agent.chip.openInPreview")
                    );
                    let open = open_file.clone();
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
                                if let Some(cb) = &open {
                                    cb(click_path.clone(), window, app);
                                }
                            })
                            .child(
                                img(image_source)
                                    .max_w(px(THUMB_MAX_WIDTH))
                                    .max_h(px(THUMB_MAX_HEIGHT))
                                    .object_fit(ObjectFit::Contain),
                            )
                            .into_any_element(),
                    );
                }
            }
        }
    }

    for (idx, (media_key, media)) in inline_media.into_iter().enumerate() {
        let Some(image_source) = decode_activity_media(&media) else {
            continue;
        };
        let id = SharedString::from(format!("{scope_key}:inline-media:{idx}:{media_key}"));
        let alt = media.alt.clone().unwrap_or_else(|| "image".into());
        let selector = format!("agent-activity-media:{alt}");
        let mut card = div()
            .id(id)
            .debug_selector(move || selector)
            .rounded(px(THUMB_RADIUS))
            .overflow_hidden()
            .bg(a.code_surface);
        if let Some(tip) = media.alt.filter(|s| !s.trim().is_empty()) {
            card = card.tooltip(tooltip(tip));
        }
        cards.push(
            card.child(
                img(image_source)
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
            .gap(px(6.))
            .pl(px(20.))
            .pt(px(4.))
            .pb(px(4.))
            .children(cards)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::contract::dto::Record;
    use core::prelude::v1::test;
    use std::path::PathBuf;

    fn tool_part(id: &str, status: &str, path: &str) -> Arc<Part> {
        let detail: Record =
            serde_json::from_value(serde_json::json!({ "path": path })).expect("record");
        Arc::new(Part {
            id: id.into(),
            kind: "tool".into(),
            status: status.into(),
            detail,
            ..Part::default()
        })
    }

    #[test]
    fn extract_viewed_image_paths_dedups_normalizes_and_skips_running_or_non_images() {
        let root = PathBuf::from("/Users/dev/repo");
        let parts = vec![
            tool_part("p1", "completed", "assets/hero.png"),
            tool_part("p2", "completed", "/Users/dev/repo/assets/hero.png"),
            tool_part("p3", "running", "assets/in_progress.png"),
            tool_part("p4", "failed", "assets/broken.png"),
            tool_part("p5", "completed", "src/main.rs"),
            tool_part("p6", "completed", "/workspace/repo/out/diagram.svg"),
        ];

        let paths = extract_viewed_image_paths(&parts, Some(&root));
        assert_eq!(paths, vec!["assets/hero.png", "out/diagram.svg"]);
    }

    #[test]
    fn extract_inline_media_collects_settled_parts_only() {
        let settled = Arc::new(Part {
            id: "a1".into(),
            kind: "tool".into(),
            status: "completed".into(),
            media: vec![ActivityMedia {
                mime_type: "image/png".into(),
                data_base64: "iVBORw0KGgo=".into(),
                alt: Some("Browser screenshot".into()),
            }],
            ..Part::default()
        });
        let running = Arc::new(Part {
            id: "a2".into(),
            kind: "tool".into(),
            status: "running".into(),
            media: vec![ActivityMedia {
                mime_type: "image/png".into(),
                data_base64: "AAAA".into(),
                alt: None,
            }],
            ..Part::default()
        });

        let media = extract_inline_media(&[settled, running]);
        assert_eq!(media.len(), 1);
        assert_eq!(media[0].0, "a1:media:0");
        assert_eq!(media[0].1.mime_type, "image/png");
    }
}
