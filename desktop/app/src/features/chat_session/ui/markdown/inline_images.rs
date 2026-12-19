//! Rounded inline image preview cards for Agent Markdown answers — supporting
//! standalone images (`![alt](path)`), mixed text+image paragraphs
//! (`Here is the chart:\n![chart](assets/chart.png)`), and multi-image strips
//! (`![a](a.png) ![b](b.png)`), loaded across Channel 2 (`WorkspaceMediaSource`).
use super::{
    Context,
    ast::Inline,
    chips::{format_chip_tooltip, try_render_chip_row},
    media::{
        MediaLoadState, get_workspace_image, local_image, normalize_workspace_media_path,
        resolve_local_image,
    },
    reference::local_image_path,
};
use crate::theme::visuals;
use crate::ui::components::tooltip;
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;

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

    let mut col = div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap(px(visuals::spacing().normal));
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
                        crate::theme::conversation_weight(),
                        size,
                        line,
                        cx,
                        &seg_path,
                    ));
                }
                idx += 1;
            }
            Segment::Image(..) => {
                let mut row = h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_start()
                    .gap(px(visuals::spacing().normal));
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
                            crate::theme::conversation_weight(),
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
        && let Some(rel_path) = normalize_workspace_media_path(src, cx.workspace_root.as_deref())
    {
        match get_workspace_image(media_source, &rel_path, cx.window, cx.app) {
            MediaLoadState::Pending => return Some(render_pending_image(&a, cx, path)),
            MediaLoadState::Ready(source) => {
                return Some(render_inline_image_card(
                    source,
                    ImageOrigin::Workspace(rel_path),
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

    // A picture on this computer outside the workspace: where it is, and
    // the picture, are worked out in the background.
    local_image_path(src)?;
    let root = cx.workspace_root.clone();
    let source = match local_image(src, root.as_deref(), cx.window, cx.app) {
        MediaLoadState::Ready(source) => source,
        MediaLoadState::Pending => return Some(render_pending_image(&a, cx, path)),
        MediaLoadState::Missing => return None,
    };
    Some(render_inline_image_card(
        source,
        ImageOrigin::Local(src.to_owned()),
        alt.to_owned(),
        max_w,
        &a,
        cx,
        path,
    ))
}

/// The image's place while it is read and decoded in the background.
fn render_pending_image(
    a: &super::super::theme::AgentTheme,
    cx: &Context<'_>,
    path: &str,
) -> AnyElement {
    div()
        .id(SharedString::from(format!(
            "{}:{path}:image-pending",
            cx.key
        )))
        .debug_selector(|| "agent-markdown-image-pending".into())
        .w(px(160.))
        .h(px(96.))
        .rounded(px(visuals::corners().panel))
        .bg(a.code_surface)
        .into_any_element()
}

/// Where a chat image comes from: what its tooltip names and what a click
/// opens.
enum ImageOrigin {
    /// A workspace file (its workspace-relative path).
    Workspace(String),
    /// A file on this computer as the message wrote it; found on the click.
    Local(String),
}

fn render_inline_image_card(
    source: ImageSource,
    origin: ImageOrigin,
    alt: String,
    max_w: f32,
    a: &super::super::theme::AgentTheme,
    cx: &Context<'_>,
    path: &str,
) -> AnyElement {
    let (display_path, local_src) = match origin {
        ImageOrigin::Workspace(rel_path) => (rel_path, None),
        ImageOrigin::Local(src) => (src.clone(), Some(src)),
    };
    let click_path = display_path.clone();
    let workspace_root = cx.workspace_root.clone();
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
        .rounded(px(visuals::corners().panel))
        .overflow_hidden()
        .bg(a.code_surface)
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.opacity(0.92))
        .tooltip(tooltip(tip))
        .on_click(move |_, window, app| {
            if let Some(open) = &open_file {
                // A picture outside the workspace is found on the click.
                let target = local_src
                    .as_deref()
                    .and_then(|src| resolve_local_image(src, workspace_root.as_deref()))
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_else(|| click_path.clone());
                open(target, window, app);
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
