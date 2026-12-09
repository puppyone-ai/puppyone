//! Rounded inline image preview cards for Agent Markdown answers — supporting
//! standalone images (`![alt](path)`), mixed text+image paragraphs
//! (`Here is the chart:\n![chart](assets/chart.png)`), and multi-image strips
//! (`![a](a.png) ![b](b.png)`), loaded across Channel 2 (`WorkspaceMediaSource`).
use super::{
    Context,
    ast::Inline,
    chips::{format_chip_tooltip, try_render_chip_row},
    media::{MediaLoadState, get_workspace_image, normalize_workspace_media_path},
    reference::local_image_path,
};
use crate::ui::components::tooltip;
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Renders a standalone workspace image paragraph (`![alt](assets/img.png)`).
pub(super) fn try_render_inline_image(
    inlines: &[Inline],
    cx: &mut Context<'_>,
    path: &str,
) -> Option<AnyElement> {
    let (src, alt) = extract_standalone_image(inlines)?;
    render_single_image(&src, &alt, cx, path)
}

/// Renders a paragraph containing one or more Markdown images alongside text
/// (e.g. `Here is the chart:\n![chart](assets/chart.png)`) or multiple images
/// side-by-side (`![a](a.png) ![b](b.png)`).
pub(super) fn try_render_paragraph_with_images(
    inlines: &[Inline],
    tight: bool,
    size: f32,
    line: f32,
    cx: &mut Context<'_>,
    path: &str,
) -> Option<AnyElement> {
    if !contains_any_image(inlines) {
        return None;
    }

    enum Segment<'a> {
        Text(Vec<Inline>),
        Image(&'a str, &'a str),
    }

    let mut segments: Vec<Segment<'_>> = Vec::new();
    let mut text_buf: Vec<Inline> = Vec::new();
    let flush_text = |buf: &mut Vec<Inline>, out: &mut Vec<Segment<'_>>| {
        let has_visible = buf.iter().any(|inl| match inl {
            Inline::Text(t) => !t.trim().is_empty(),
            Inline::SoftBreak | Inline::HardBreak => false,
            _ => true,
        });
        if has_visible {
            while matches!(buf.first(), Some(Inline::SoftBreak | Inline::HardBreak)) {
                buf.remove(0);
            }
            while matches!(buf.last(), Some(Inline::SoftBreak | Inline::HardBreak)) {
                buf.pop();
            }
            if !buf.is_empty() {
                out.push(Segment::Text(std::mem::take(buf)));
            }
        } else {
            buf.clear();
        }
    };

    for inline in inlines {
        match inline {
            Inline::Image { src, alt } => {
                flush_text(&mut text_buf, &mut segments);
                segments.push(Segment::Image(src.as_str(), alt.as_str()));
            }
            Inline::Link(_, children)
                if children.len() == 1
                    && matches!(children.first(), Some(Inline::Image { .. })) =>
            {
                if let Some(Inline::Image { src, alt }) = children.first() {
                    flush_text(&mut text_buf, &mut segments);
                    segments.push(Segment::Image(src.as_str(), alt.as_str()));
                }
            }
            other => text_buf.push(other.clone()),
        }
    }
    flush_text(&mut text_buf, &mut segments);

    let mut col = div().flex().flex_col().w_full().min_w_0().gap(px(8.));
    let mut rendered_any_image = false;
    let mut idx = 0usize;
    while idx < segments.len() {
        match &segments[idx] {
            Segment::Text(run) => {
                let seg_path = format!("{path}:seg:{idx}");
                if let Some(chips) = try_render_chip_row(run, size, cx, &seg_path) {
                    col = col.child(chips);
                } else {
                    col = col.child(super::blocks::rich(
                        run,
                        !tight,
                        FontWeight::NORMAL,
                        size,
                        line,
                        cx,
                        &seg_path,
                    ));
                }
                idx += 1;
            }
            Segment::Image(..) => {
                let mut row = h_flex().w_full().min_w_0().flex_wrap().items_start().gap(px(8.));
                let mut row_count = 0usize;
                while idx < segments.len() {
                    let Segment::Image(src, alt) = segments[idx] else {
                        break;
                    };
                    let seg_path = format!("{path}:img:{idx}");
                    if let Some(card) = render_single_image(src, alt, cx, &seg_path) {
                        row = row.child(card);
                        row_count += 1;
                        rendered_any_image = true;
                    } else if !alt.is_empty() {
                        row = row.child(super::blocks::rich(
                            &[Inline::Text(alt.to_owned())],
                            false,
                            FontWeight::NORMAL,
                            size,
                            line,
                            cx,
                            &seg_path,
                        ));
                    }
                    idx += 1;
                }
                if row_count > 0 {
                    col = col.child(row);
                }
            }
        }
    }

    rendered_any_image.then(|| col.into_any_element())
}

fn contains_any_image(inlines: &[Inline]) -> bool {
    inlines.iter().any(|inline| match inline {
        Inline::Image { .. } => true,
        Inline::Link(_, children) => contains_any_image(children),
        _ => false,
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

fn render_single_image(
    src: &str,
    alt: &str,
    cx: &mut Context<'_>,
    path: &str,
) -> Option<AnyElement> {
    let t = cx.t;
    let a = super::super::theme::AgentTheme::new(&t);
    let max_w = cx.width.clamp(120., 460.);

    // Prefer unified Channel 2 (`WorkspaceMediaSource`) whenever available so
    // Local, Remote Host (`russh`), and Cloud render identically off-thread.
    if let Some(media_source) = cx.media_source.as_ref()
        && let Some(rel_path) =
            normalize_workspace_media_path(src, cx.workspace_root.as_deref())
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
                    alt.to_owned(),
                    max_w,
                    &a,
                    cx,
                    path,
                ));
            }
            MediaLoadState::Missing => {}
        }
    }

    let abs_path = resolve_local_image(src, cx.workspace_root.as_deref())?;
    let source = load_cached_image(&abs_path, cx, path)?;
    let display_path = abs_path.to_string_lossy().into_owned();
    Some(render_inline_image_card(
        source,
        display_path,
        alt.to_owned(),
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
    a: &super::super::theme::AgentTheme,
    cx: &Context<'_>,
    path: &str,
) -> AnyElement {
    let click_path = display_path.clone();
    let open_file = cx.on_open_file.clone();
    let id = SharedString::from(format!("{}:{path}:image", cx.key));
    let img_id = SharedString::from(format!("{}:{path}:image-media", cx.key));
    let selector = format!(
        "agent-markdown-image:{}",
        if alt.is_empty() {
            display_path
                .rsplit(['/', '\\'])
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
                .id(img_id)
                .max_w_full()
                .max_h(px(300.))
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
}

struct CachedImage {
    path: PathBuf,
    stamp: Option<SystemTime>,
    source: Option<ImageSource>,
}

impl Drop for CachedImage {
    /// The message scrolled away for good: its picture goes back to GPUI on
    /// the next render (`release_media`).
    fn drop(&mut self) {
        super::media::let_go_source(self.source.take());
    }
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
        let replaced = slot.update(cx.app, |cur, _| {
            cur.path = path.to_path_buf();
            cur.stamp = stamp;
            std::mem::replace(&mut cur.source, source)
        });
        super::media::let_go_source(replaced);
        super::media::release_media(cx.window, cx.app);
    }
    slot.read(cx.app).source.clone()
}

fn build_image_source(path: &Path) -> Option<ImageSource> {
    let bytes = std::fs::read(path).ok()?;
    let hint = path.to_string_lossy();
    super::media::decode_image_bytes(&hint, &bytes)
}

/// Finds a Markdown image `src` on this computer's disk: core decides it is a
/// local image path; here it is resolved against home and the workspace.
fn resolve_local_image(src: &str, workspace_root: Option<&Path>) -> Option<PathBuf> {
    let raw_path = local_image_path(src)?;
    let candidate = expand_path(&raw_path, workspace_root)?;
    candidate.is_file().then_some(candidate)
}

fn expand_path(raw: &str, workspace_root: Option<&Path>) -> Option<PathBuf> {
    if let Some(rest) = raw.strip_prefix("~/") {
        return Some(crate::platform::paths::home_dir().join(rest));
    }
    let p = Path::new(raw);
    if p.is_absolute() {
        return Some(p.to_path_buf());
    }
    let root = workspace_root?;
    let direct = root.join(p);
    if direct.is_file() {
        return Some(direct);
    }
    // Also check one level down (e.g. monorepo workspace with `puppy-one-rust/`).
    if let Ok(entries) = std::fs::read_dir(root) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                let nested = entry.path().join(p);
                if nested.is_file() {
                    return Some(nested);
                }
            }
        }
    }
    Some(direct)
}
