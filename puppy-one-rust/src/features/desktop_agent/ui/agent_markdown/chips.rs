//! Codex-style interactive reference chips (`[🖼️ 完整 SVG] · [🖼️ 透明 PNG]`)
//! and rounded local inline image preview cards inside Agent Markdown answers.
use super::ast::{Inline, plain};
use super::media::{MediaLoadState, get_workspace_image, normalize_workspace_media_path};
use super::reference::{
    ReferenceChip, Target, classify_inline_code_path, classify_link, resolve_local_image,
};
use super::*;
use crate::ui::components::tooltip;
use gpui_kit::base::h_flex;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

enum RowToken {
    Chip(ReferenceChip),
    Separator(String),
}

/// Formats a clear multi-line tooltip for a file or web chip (full path/URL +
/// subtle action hint).
pub(super) fn format_chip_tooltip(full_target: &str, is_web: bool) -> String {
    let hint = if is_web {
        crate::localization::t("agent.chip.openInBrowser")
    } else {
        crate::localization::t("agent.chip.openInPreview")
    };
    format!("{full_target}\n{hint}")
}

/// When a paragraph consists purely of file/web reference links (optionally
/// separated by quiet punctuation such as `·`, `,`, `、`, `|`, or spaces),
/// renders them as real interactive GPUI icon+label chip buttons (Option B
/// link-forward spirit harmonized with our calm palette) with full-path
/// tooltips — clicking opens files in Right Sidebar `Surface::Preview` and URLs
/// in Right Sidebar `Surface::Browser`.
pub(super) fn try_render_chip_row(
    inlines: &[Inline],
    size: f32,
    cx: &mut Context<'_>,
    path: &str,
) -> Option<AnyElement> {
    let tokens = extract_chip_row(inlines)?;
    let t = cx.t;
    let a = super::super::agent_theme::AgentTheme::new(&t);
    let link_ink = if t.dark { t.accent } else { t.accent_text };
    let chip_hover_bg = theme::alpha(t.accent, if t.dark { 0.16 } else { 0.10 });
    let open_file = cx.on_open_file.clone();
    let open_url = cx.on_open_url.clone();

    let mut row = h_flex()
        .debug_selector(|| "agent-markdown-chip-row".into())
        .w_full()
        .min_w_0()
        .flex_wrap()
        .items_center()
        .gap_x(px(4.))
        .gap_y(px(5.));

    let mut chip_index = 0usize;
    for token in tokens {
        match token {
            RowToken::Separator(sep) => {
                row = row.child(
                    div()
                        .px(px(1.))
                        .text_size(px(size))
                        .line_height(px(size * 1.4))
                        .text_color(a.text_subtle)
                        .child(sep),
                );
            }
            RowToken::Chip(chip) => {
                let id = SharedString::from(format!("{}:{path}:chip:{chip_index}", cx.key));
                let group = SharedString::from(format!("{}:{path}:chip-g:{chip_index}", cx.key));
                chip_index += 1;
                let selector = format!("agent-markdown-chip:{}", chip.label);
                let icon_name = chip.target.icon_name();
                let label = chip.label.clone();
                let is_web = matches!(chip.target, Target::Web { .. });
                let tip = format_chip_tooltip(&chip.tooltip, is_web);
                let target = chip.target.clone();
                let open_file = open_file.clone();
                let open_url = open_url.clone();

                row = row.child(
                    h_flex()
                        .id(id)
                        .group(group.clone())
                        .debug_selector(move || selector)
                        .items_center()
                        .gap(px(6.5))
                        .px(px(7.5))
                        .py(px(2.5))
                        .rounded(px(6.))
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |s| s.bg(chip_hover_bg))
                        .tooltip(tooltip(tip))
                        .on_click(move |_, window, app| {
                            dispatch_target(&target, &open_file, &open_url, window, app);
                        })
                        .child(
                            Icon::new(icon_name)
                                .with_size(px(12.5))
                                .stroke(1.8)
                                .color(link_ink),
                        )
                        .child(
                            div()
                                .text_size(px(size))
                                .line_height(px(size * 1.35))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(link_ink)
                                .group_hover(group, |s| s.underline())
                                .child(label),
                        ),
                );
            }
        }
    }

    Some(row.into_any_element())
}

/// When a paragraph is a standalone workspace image (`![alt](assets/img.png)` or
/// `![alt](/workspace/repo/img.svg)`), renders a clean rounded image card
/// loaded through Channel 2 (`WorkspaceMediaSource`) across Local, Remote Host,
/// and Cloud workspaces; falls back to local disk resolution when no abstract
/// media source was injected. Clicking opens the full-size image in Right
/// Sidebar `Surface::Preview`.
pub(super) fn try_render_inline_image(
    inlines: &[Inline],
    cx: &mut Context<'_>,
    path: &str,
) -> Option<AnyElement> {
    let (src, alt) = extract_standalone_image(inlines)?;
    let t = cx.t;
    let a = super::super::agent_theme::AgentTheme::new(&t);
    let max_w = cx.width.clamp(120., 460.);

    // Prefer unified Channel 2 (`WorkspaceMediaSource`) whenever available so
    // Local, Remote Host (`russh`), and Cloud render identically off-thread.
    if let Some(media_source) = cx.media_source.as_ref()
        && let Some(rel_path) =
            normalize_workspace_media_path(&src, cx.workspace_root.as_deref())
    {
        match get_workspace_image(media_source, &rel_path, cx.app) {
            MediaLoadState::Pending => {
                let id = SharedString::from(format!("{}:{path}:image-pending", cx.key));
                return Some(
                    div()
                        .id(id)
                        .debug_selector(|| "agent-markdown-image-pending".into())
                        .w(px(160.))
                        .h(px(96.))
                        .rounded(px(10.))
                        .bg(a.code_surface)
                        .into_any_element(),
                );
            }
            MediaLoadState::Ready(source) => {
                return Some(render_inline_image_card(
                    source,
                    rel_path,
                    alt,
                    max_w,
                    &a,
                    cx,
                    path,
                ));
            }
            MediaLoadState::Missing => {
                // Fall through to absolute local fallback if applicable.
            }
        }
    }

    let abs_path = resolve_local_image(&src, cx.workspace_root.as_deref())?;
    let source = load_cached_image(&abs_path, cx, path)?;
    let display_path = abs_path.to_string_lossy().into_owned();
    Some(render_inline_image_card(
        source,
        display_path,
        alt,
        max_w,
        &a,
        cx,
        path,
    ))
}

fn render_inline_image_card(
    source: ImageSource,
    display_path: String,
    alt: String,
    max_w: f32,
    a: &super::super::agent_theme::AgentTheme,
    cx: &Context<'_>,
    path: &str,
) -> AnyElement {
    let click_path = display_path.clone();
    let open_file = cx.on_open_file.clone();
    let id = SharedString::from(format!("{}:{path}:image", cx.key));
    let selector = format!(
        "agent-markdown-image:{}",
        if alt.is_empty() {
            display_path
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or("image")
                .to_owned()
        } else {
            alt
        }
    );
    let tip = format_chip_tooltip(&display_path, false);
    div()
        .id(id)
        .debug_selector(move || selector)
        .max_w(px(max_w))
        .rounded(px(10.))
        .overflow_hidden()
        .bg(a.code_surface)
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.opacity(0.92))
        .tooltip(tooltip(tip))
        .on_click(move |_, window, app| {
            if let Some(open) = &open_file {
                open(click_path.clone(), window, app);
            }
        })
        .child(
            img(source)
                .max_w_full()
                .max_h(px(300.))
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
}

pub(super) fn dispatch_target(
    target: &Target,
    open_file: &Option<OpenFileCallback>,
    open_url: &Option<OpenUrlCallback>,
    window: &mut Window,
    app: &mut App,
) {
    match target {
        Target::File { path, .. } => {
            if let Some(open) = open_file {
                open(path.clone(), window, app);
            }
        }
        Target::Web { url } => {
            if let Some(open) = open_url {
                open(url.clone(), window, app);
            } else {
                app.open_url(url);
            }
        }
        Target::Mailto(url) => app.open_url(url),
    }
}

fn extract_chip_row(inlines: &[Inline]) -> Option<Vec<RowToken>> {
    let mut tokens = Vec::new();
    let mut chip_count = 0usize;
    for inline in inlines {
        match inline {
            Inline::Link(href, children) => {
                let chip = classify_link(href, &plain(children))?;
                chip_count += 1;
                tokens.push(RowToken::Chip(chip));
            }
            Inline::Code(code) => {
                let chip = classify_inline_code_path(code)?;
                chip_count += 1;
                tokens.push(RowToken::Chip(chip));
            }
            Inline::Strong(children) | Inline::Emphasis(children) => {
                // Allow bold/italic wrapper around a single chip link.
                let nested = extract_chip_row(children)?;
                for tok in nested {
                    if matches!(tok, RowToken::Chip(_)) {
                        chip_count += 1;
                    }
                    tokens.push(tok);
                }
            }
            Inline::Text(text) => {
                let trimmed = text.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if is_chip_separator(trimmed) {
                    tokens.push(RowToken::Separator(trimmed.to_owned()));
                } else {
                    return None;
                }
            }
            Inline::SoftBreak => continue,
            _ => return None,
        }
    }
    if chip_count == 0 {
        return None;
    }
    // Trim leading/trailing stray separators so rows stay visually crisp.
    while matches!(tokens.first(), Some(RowToken::Separator(_))) {
        tokens.remove(0);
    }
    while matches!(tokens.last(), Some(RowToken::Separator(_))) {
        tokens.pop();
    }
    Some(tokens)
}

fn is_chip_separator(s: &str) -> bool {
    s.chars().count() <= 3
        && s.chars().all(|c| {
            matches!(
                c,
                '·' | '•' | '・' | ',' | '、' | '|' | '/' | ';' | '—' | '-' | ' '
            )
        })
}

fn extract_standalone_image(inlines: &[Inline]) -> Option<(String, String)> {
    let mut found: Option<(String, String)> = None;
    for inline in inlines {
        match inline {
            Inline::Image { src, alt } => {
                if found.is_some() {
                    return None;
                }
                found = Some((src.clone(), alt.clone()));
            }
            Inline::Link(_, children) => {
                let nested = extract_standalone_image(children)?;
                if found.is_some() {
                    return None;
                }
                found = Some(nested);
            }
            Inline::Text(t) if t.trim().is_empty() => {}
            Inline::SoftBreak => {}
            _ => return None,
        }
    }
    found
}

struct CachedImage {
    path: PathBuf,
    stamp: Option<SystemTime>,
    source: Option<ImageSource>,
}

fn load_cached_image(path: &Path, cx: &mut Context<'_>, node_path: &str) -> Option<ImageSource> {
    let stamp = std::fs::metadata(path).ok().and_then(|m| m.modified().ok());
    let key = SharedString::from(format!("{}:{node_path}:img-cache", cx.key));
    let slot = cx.window.use_keyed_state(key, cx.app, |_, _| CachedImage {
        path: PathBuf::new(),
        stamp: None,
        source: None,
    });
    let needs_load = {
        let cur = slot.read(cx.app);
        cur.path != path || cur.stamp != stamp
    };
    if needs_load {
        let source = build_image_source(path);
        slot.update(cx.app, |cur, _| {
            cur.path = path.to_path_buf();
            cur.stamp = stamp;
            cur.source = source;
        });
    }
    slot.read(cx.app).source.clone()
}

fn build_image_source(path: &Path) -> Option<ImageSource> {
    let is_svg = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"));
    if is_svg {
        let bytes = std::fs::read(path).ok()?;
        let raster = crate::platform::svg::rasterize_svg(&bytes, 2.0).ok()?;
        let buf = image::RgbaImage::from_raw(
            raster.pixel_width,
            raster.pixel_height,
            raster.bgra,
        )?;
        Some(ImageSource::Render(Arc::new(RenderImage::new(vec![
            image::Frame::new(buf),
        ]))))
    } else {
        Some(ImageSource::from(path.to_path_buf()))
    }
}
