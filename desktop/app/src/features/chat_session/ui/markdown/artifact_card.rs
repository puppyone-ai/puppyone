//! Visual preview cards for fenced `html` / `htm` / `svg` blocks inside Agent
//! Markdown answers.
//!
//! Renders untrusted HTML offscreen via [`crate::render_service::html_snapshot`]
//! (opaque-origin `<iframe sandbox="allow-scripts">` with strict no-network CSP)
//! into a crisp GPU-cached `RenderImage`, and renders inline SVG natively at 2x
//! Retina via `platform::svg`. Every card offers one-click `[Preview | View source]`
//! switching, clipboard Copy, and interactive Open in our full `HtmlViewer` /
//! `ImageViewer`.
use super::{
    Context,
    code::code_block,
    media::{MediaLoadState, inline_svg_picture, materialize_inline_preview_file},
};
use crate::render_service::{
    self,
    html_snapshot::{self, HtmlSnapshotRequest, HtmlSnapshotState, extract_html_title},
};
use crate::theme::visuals;
use crate::ui::components::{Icon, tooltip};
use crate::{theme, ui::loading};
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use gpui_kit::component::Sizable as _;

/// Default virtual desktop viewport used when snapshotting HTML artifacts so
/// responsive pages and dashboards lay out naturally inside the 16:10 card.
pub(crate) const HTML_SNAPSHOT_VIEWPORT_W: f32 = 800.;
pub(crate) const HTML_SNAPSHOT_VIEWPORT_H: f32 = 500.;

/// Returns `true` when a closed fenced code block is an HTML artifact eligible
/// for inline visual preview in Chat.
pub(super) fn is_visual_html_fence(language: &str, text: &str) -> bool {
    let lang = language.trim().to_ascii_lowercase();
    if !matches!(lang.as_str(), "html" | "htm") {
        return false;
    }
    let trimmed = text.trim();
    trimmed.len() >= 8 && trimmed.contains('<') && trimmed.contains('>')
}

/// Returns `true` when a closed fenced code block is an SVG artifact eligible
/// for native 2x Retina preview in Chat.
pub(super) fn is_visual_svg_fence(language: &str, text: &str) -> bool {
    let lang = language.trim().to_ascii_lowercase();
    if lang != "svg" {
        return false;
    }
    let lower = text.trim().to_ascii_lowercase();
    lower.contains("<svg") && lower.contains("</svg")
}

/// Builds the canonical [`HtmlSnapshotRequest`] matching `cx.t` theme tokens.
pub(crate) fn html_snapshot_request(source: &str, t: &theme::Theme) -> HtmlSnapshotRequest {
    let a = super::super::theme::AgentTheme::new(t);
    HtmlSnapshotRequest {
        source: source.to_owned(),
        background: render_service::hex(crate::file_bench::tokens::over(a.canvas, t.canvas)),
        text_color: render_service::hex(a.text),
        dark: t.dark,
        viewport_width: HTML_SNAPSHOT_VIEWPORT_W,
        viewport_height: HTML_SNAPSHOT_VIEWPORT_H,
        scale: 1.5,
    }
}

/// Renders a closed `html` or `svg` fenced block as a calm interactive visual
/// preview card with `[Preview | View source]` toggle and one-click Open.
pub(super) fn render_inline_artifact_card(
    language: &str,
    source: &str,
    cx: &mut Context<'_>,
    path: &str,
) -> AnyElement {
    let is_svg = language.trim().eq_ignore_ascii_case("svg");
    let t = cx.t;
    let a = super::super::theme::AgentTheme::new(&t);
    let caption = theme::ty().right.caption;
    let badge_text = if is_svg { "SVG" } else { "HTML" };
    let title = if is_svg {
        "SVG Preview".to_owned()
    } else {
        extract_html_title(source).unwrap_or_else(|| "HTML Preview".to_owned())
    };
    let icon_name = if is_svg { "image" } else { "globe-2" };

    // Per-block view-source toggle persisted on the window (default: Preview).
    let state_key = SharedString::from(format!("{}:{path}:artifact-show-source", cx.key));
    let show_source_state = cx.window.use_keyed_state(state_key, cx.app, |_, _| false);
    let show_source = *show_source_state.read(cx.app);

    let hover_bg = theme::alpha(t.accent, if t.dark { 0.16 } else { 0.10 });
    let badge_bg = theme::alpha(t.accent, if t.dark { 0.16 } else { 0.11 });
    let link_ink = if t.dark { t.accent } else { t.accent_text };

    // Header actions: [Preview / View source], [Open interactive], [Copy].
    let toggle_state = show_source_state.clone();
    let toggle_label: SharedString = if show_source {
        crate::localization::t("puppytwo.inspector.preview").into()
    } else {
        crate::localization::t("native.web.viewSource").into()
    };
    let toggle_icon = if show_source { "eye" } else { "code-xml" };
    let toggle_selector = if is_svg {
        "agent-artifact-toggle-source:svg"
    } else {
        "agent-artifact-toggle-source:html"
    };
    let toggle_btn = h_flex()
        .id(SharedString::from(format!(
            "{}:{path}:artifact-toggle",
            cx.key
        )))
        .debug_selector(move || toggle_selector.into())
        .items_center()
        .gap(px(visuals::spacing().tight))
        .px(px(visuals::spacing().control))
        .h(px(22.))
        .rounded(px(visuals::corners().control))
        .cursor(CursorStyle::PointingHand)
        .text_size(px(caption))
        .text_color(a.text_muted)
        .hover(move |s| s.bg(hover_bg).text_color(a.text))
        .on_click(move |_, window, app| {
            toggle_state.update(app, |flag, cx| {
                *flag = !*flag;
                cx.notify();
            });
            window.refresh();
            app.refresh_windows();
        })
        .child(
            Icon::new(toggle_icon)
                .with_size(px(12.))
                .stroke(1.8)
                .color(a.text_muted),
        )
        .child(toggle_label);

    let open_ext = if is_svg { "svg" } else { "html" };
    let open_src = source.to_owned();
    let open_cb = cx.on_open_file.clone();
    let open_tip = crate::localization::t("agent.chip.openInPreview");
    let open_btn = gpui_kit::base::Button::new(SharedString::from(format!(
        "{}:{path}:artifact-open",
        cx.key
    )))
    .accessibility_label(open_tip)
    .debug_selector(|| "agent-artifact-open".into())
    .flex()
    .flex_row()
    .items_center()
    .gap(px(visuals::spacing().tight))
    .px(px(visuals::spacing().control))
    .h(px(22.))
    .rounded(px(visuals::corners().control))
    .cursor(CursorStyle::PointingHand)
    .text_size(px(caption))
    .text_color(link_ink)
    .hover(move |s| s.bg(hover_bg))
    .on_click(move |_, window, app| {
        if let Some(cb) = &open_cb
            && let Some(temp_path) = materialize_inline_preview_file(open_ext, open_src.as_bytes())
        {
            cb(temp_path.to_string_lossy().into_owned(), window, app);
        }
    })
    .child(
        Icon::new("arrow-up-right")
            .with_size(px(12.))
            .stroke(1.8)
            .color(link_ink),
    )
    .child(crate::localization::t("puppytwo.inspector.preview"));

    let copy_src = source.to_owned();
    let copy_key = format!("{}:{path}:artifact-copy", cx.key);
    let copied = cx.copied_key.as_deref() == Some(copy_key.as_str());
    let copy_label = crate::localization::t(if copied {
        "agent.message.copied"
    } else {
        "common.action.copy"
    });
    let on_copy = cx.on_copy.clone();
    let copy_key_for_click = copy_key.clone();
    let copy_btn = gpui_kit::base::Button::new(SharedString::from(copy_key))
        .focusable(false)
        .accessibility_label(copy_label)
        .debug_selector(|| "agent-artifact-copy".into())
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .size(px(22.))
        .rounded(px(visuals::corners().control))
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(hover_bg))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .on_click(move |_, window, app| {
            app.stop_propagation();
            app.write_to_clipboard(ClipboardItem::new_string(copy_src.clone()));
            if let Some(cb) = &on_copy {
                cb(copy_key_for_click.clone(), window, app);
            }
        })
        .child(if copied {
            Icon::new("check")
                .with_size(px(12.))
                .stroke(2.0)
                .color(t.success)
        } else {
            Icon::new("copy")
                .with_size(px(12.))
                .stroke(1.8)
                .color(a.text_muted)
        });

    let header = h_flex()
        .w_full()
        .min_h(px(32.))
        .px(px(visuals::spacing().content))
        .py(px(visuals::spacing().compact))
        .justify_between()
        .items_center()
        .gap(px(visuals::spacing().normal))
        .border_b_1()
        .border_color(a.border_subtle)
        .bg(a.code_header_surface)
        .child(
            h_flex()
                .min_w_0()
                .flex_1()
                .items_center()
                .gap(px(visuals::spacing().inline))
                .child(
                    Icon::new(icon_name)
                        .with_size(px(13.))
                        .stroke(1.8)
                        .color(link_ink),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(caption))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(a.text)
                        .child(title),
                )
                .child(
                    div()
                        .px(px(visuals::spacing().compact))
                        .py(px(visuals::spacing().stroke))
                        .rounded(px(visuals::corners().chip))
                        .bg(badge_bg)
                        .text_size(px((caption - 1.).max(9.)))
                        .font_family(theme::mono())
                        .text_color(link_ink)
                        .child(badge_text),
                ),
        )
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(visuals::spacing().tight))
                .child(toggle_btn)
                .child(open_btn)
                .child(copy_btn),
        );

    let body: AnyElement = if show_source {
        code_block(language, source, cx, path)
    } else if is_svg {
        render_svg_stage(source, cx, path, &a)
    } else {
        render_html_stage(source, cx, path, &t, &a)
    };

    let selector = if is_svg {
        "agent-markdown-svg-card"
    } else {
        "agent-markdown-html-card"
    };

    div()
        .debug_selector(move || selector.into())
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .border_1()
        .border_color(a.border_subtle)
        .rounded(px(visuals::corners().panel))
        .bg(a.code_surface)
        .child(header)
        .child(body)
        .into_any_element()
}

fn render_svg_stage(
    source: &str,
    cx: &mut Context<'_>,
    path: &str,
    a: &super::super::theme::AgentTheme,
) -> AnyElement {
    let place = (cx.key.as_str(), path);
    let image_source = match inline_svg_picture(place, source, cx.window, cx.app) {
        MediaLoadState::Ready(image_source) => Some(image_source),
        // Drawn in the background: the stage keeps its size meanwhile.
        MediaLoadState::Pending => None,
        MediaLoadState::Missing => return code_block("svg", source, cx, path),
    };
    let open_cb = cx.on_open_file.clone();
    let open_src = source.to_owned();
    let tip = crate::localization::t("agent.chip.openInPreview");
    div()
        .id(SharedString::from(format!("{}:{path}:svg-stage", cx.key)))
        .debug_selector(|| "agent-markdown-svg-preview".into())
        .w_full()
        .min_h(px(96.))
        .p(px(visuals::spacing().section))
        .flex()
        .items_center()
        .justify_center()
        .bg(a.canvas)
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.opacity(0.95))
        .tooltip(tooltip(tip))
        .on_click(move |_, window, app| {
            if let Some(cb) = &open_cb
                && let Some(temp_path) = materialize_inline_preview_file("svg", open_src.as_bytes())
            {
                cb(temp_path.to_string_lossy().into_owned(), window, app);
            }
        })
        .children(image_source.map(|image_source| {
            img(image_source)
                .max_w_full()
                .max_h(px(320.))
                .object_fit(ObjectFit::Contain)
        }))
        .into_any_element()
}

fn render_html_stage(
    source: &str,
    cx: &mut Context<'_>,
    path: &str,
    t: &theme::Theme,
    a: &super::super::theme::AgentTheme,
) -> AnyElement {
    let request = html_snapshot_request(source, t);
    let available = (cx.width - 2.).clamp(180., 680.);
    let stage_h =
        (available * (HTML_SNAPSHOT_VIEWPORT_H / HTML_SNAPSHOT_VIEWPORT_W)).clamp(140., 340.);

    match html_snapshot::get(&request, cx.window, cx.app) {
        HtmlSnapshotState::Ready(rendered) => {
            let fit = (available / rendered.width.max(1.)).min(1.);
            let draw_w = rendered.width * fit;
            let draw_h = (rendered.height * fit).min(360.);
            let open_cb = cx.on_open_file.clone();
            let open_src = source.to_owned();
            let tip = crate::localization::t("agent.chip.openInPreview");
            div()
                .id(SharedString::from(format!("{}:{path}:html-stage", cx.key)))
                .debug_selector(|| "agent-markdown-html-preview".into())
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(a.canvas)
                .cursor(CursorStyle::PointingHand)
                .hover(|s| s.opacity(0.95))
                .tooltip(tooltip(tip))
                .on_click(move |_, window, app| {
                    if let Some(cb) = &open_cb
                        && let Some(temp_path) =
                            materialize_inline_preview_file("html", open_src.as_bytes())
                    {
                        cb(temp_path.to_string_lossy().into_owned(), window, app);
                    }
                })
                .child(
                    img(ImageSource::Render(rendered.image))
                        .w(px(draw_w))
                        .h(px(draw_h))
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element()
        }
        HtmlSnapshotState::Pending => div()
            .id(SharedString::from(format!(
                "{}:{path}:html-loading",
                cx.key
            )))
            .debug_selector(|| "agent-markdown-html-pending".into())
            .w_full()
            .h(px(stage_h))
            .flex()
            .items_center()
            .justify_center()
            .bg(a.canvas)
            .child(
                loading::LoadingMark::new(SharedString::from(format!(
                    "{}:{path}:html-spinner",
                    cx.key
                )))
                .size(loading::LoaderSize::Xs)
                .tone(loading::Tone::Neutral),
            )
            .into_any_element(),
        HtmlSnapshotState::Failed(_) | HtmlSnapshotState::Unavailable => {
            code_block("html", source, cx, path)
        }
    }
}
