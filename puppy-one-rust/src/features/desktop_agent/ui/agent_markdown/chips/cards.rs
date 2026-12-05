//! Visual HTML & Image standalone artifact preview cards rendered in-place
//! inside Agent Markdown answers, driven by
//! [`crate::agent::contract::session_port::ArtifactPolicy`].
use super::super::artifact_card::{
    HTML_SNAPSHOT_VIEWPORT_H, HTML_SNAPSHOT_VIEWPORT_W, html_snapshot_request,
};
use super::super::media::{
    MediaLoadState, TextLoadState, get_workspace_image, get_workspace_text,
    normalize_workspace_html_path, normalize_workspace_media_path,
};
use super::super::reference::ReferenceChip;
use super::super::*;
use super::format_chip_tooltip;
use super::structured::render_structured_artifact_card;
use crate::agent::contract::session_port::{ArtifactPolicy, ChatBlockPresentation};
use crate::render_service::html_snapshot::{self, HtmlSnapshotState, extract_html_title};
use crate::ui::components::tooltip;
use crate::ui::loading;
use gpui_kit::base::h_flex;

pub(super) fn try_render_standalone_artifact_card(
    chip: &ReferenceChip,
    file_path: &str,
    policy: ArtifactPolicy,
    cx: &mut Context<'_>,
    path: &str,
) -> Option<AnyElement> {
    match policy.block_mode {
        ChatBlockPresentation::HtmlPreviewCard => {
            render_html_link_card(chip, file_path, policy, cx, path)
        }
        ChatBlockPresentation::InlineImage => render_image_link_card(chip, file_path, cx, path),
        ChatBlockPresentation::DocumentPreviewCard
        | ChatBlockPresentation::TablePreviewCard
        | ChatBlockPresentation::MediaPreviewCard
        | ChatBlockPresentation::WhiteboardPreviewCard => {
            render_structured_artifact_card(chip, file_path, policy, cx, path)
        }
        ChatBlockPresentation::InlineDiagramCard
        | ChatBlockPresentation::CompactChip
        | ChatBlockPresentation::WebPreviewChip => None,
    }
}

fn render_html_link_card(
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

    let rel = normalize_workspace_html_path(file_path, cx.workspace_root.as_deref());
    let mut title = chip.label.clone();
    let mut preview_img: Option<(ImageSource, f32, f32)> = None;
    let mut pending = false;

    if let (Some(source), Some(rel_path)) = (cx.media_source.as_ref(), rel.as_deref()) {
        match get_workspace_text(source, rel_path, cx.app) {
            TextLoadState::Missing => return None,
            TextLoadState::Pending => pending = true,
            TextLoadState::Ready(html) => {
                let basename = rel_path.rsplit('/').next().unwrap_or(rel_path);
                if (title.trim().is_empty() || title == basename)
                    && let Some(parsed) = extract_html_title(&html)
                {
                    title = parsed;
                }
                let req = html_snapshot_request(&html, &t);
                match html_snapshot::get(&req, cx.window, cx.app) {
                    HtmlSnapshotState::Ready(rendered) => {
                        preview_img = Some((
                            ImageSource::Render(rendered.image),
                            rendered.width,
                            rendered.height,
                        ));
                    }
                    HtmlSnapshotState::Pending => pending = true,
                    HtmlSnapshotState::Failed(_) | HtmlSnapshotState::Unavailable => {}
                }
            }
        }
    }

    let available = (cx.width - 2.).clamp(180., 680.);
    let stage_h = (available * (HTML_SNAPSHOT_VIEWPORT_H / HTML_SNAPSHOT_VIEWPORT_W))
        .clamp(140., 300.);
    let open_file = cx.on_open_file.clone();
    let click_path = file_path.to_owned();
    let tip = format_chip_tooltip(&chip.tooltip, false);
    let card_id = SharedString::from(format!("{}:{path}:html-link-card", cx.key));
    let selector = format!("agent-markdown-html-link-card:{}", chip.label);
    let subtitle = rel.unwrap_or_else(|| chip.tooltip.clone());

    let stage: AnyElement = if let Some((image_source, img_w, img_h)) = preview_img {
        let fit = (available / img_w.max(1.)).min(1.);
        let draw_w = img_w * fit;
        let draw_h = (img_h * fit).min(340.);
        div()
            .debug_selector(|| "agent-markdown-html-link-preview".into())
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(a.canvas)
            .child(
                img(image_source)
                    .w(px(draw_w))
                    .h(px(draw_h))
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element()
    } else if pending {
        div()
            .debug_selector(|| "agent-markdown-html-link-pending".into())
            .w_full()
            .h(px(stage_h))
            .flex()
            .items_center()
            .justify_center()
            .bg(a.canvas)
            .child(
                loading::LoadingMark::new(SharedString::from(format!(
                    "{}:{path}:html-link-spin",
                    cx.key
                )))
                .size(loading::LoaderSize::Xs)
                .tone(loading::Tone::Neutral),
            )
            .into_any_element()
    } else {
        h_flex()
            .w_full()
            .px(px(12.))
            .py(px(10.))
            .bg(a.canvas)
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(caption))
                    .font_family(theme::mono())
                    .text_color(a.text_subtle)
                    .child(subtitle),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(caption))
                    .text_color(link_ink)
                    .child(crate::localization::t("agent.chip.openInPreview")),
            )
            .into_any_element()
    };

    let header = card_header(
        policy.icon_name,
        title,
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
        stage,
        open_file,
        click_path,
        &a,
    ))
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
    let a = super::super::super::agent_theme::AgentTheme::new(&t);
    let caption = theme::ty().right.caption;
    let open_file = cx.on_open_file.clone();
    let click_path = file_path.to_owned();
    let tip = format_chip_tooltip(&chip.tooltip, false);
    let card_id = SharedString::from(format!("{}:{path}:img-link-card", cx.key));
    let selector = format!("agent-markdown-image-link-card:{}", chip.label);

    let stage: AnyElement = match get_workspace_image(source, &rel, cx.app) {
        MediaLoadState::Missing => return None,
        MediaLoadState::Pending => div()
            .w(px(180.))
            .h(px(112.))
            .flex()
            .items_center()
            .justify_center()
            .bg(a.canvas)
            .child(
                loading::LoadingMark::new(SharedString::from(format!(
                    "{}:{path}:img-link-spin",
                    cx.key
                )))
                .size(loading::LoaderSize::Xs)
                .tone(loading::Tone::Neutral),
            )
            .into_any_element(),
        MediaLoadState::Ready(image_source) => div()
            .bg(a.canvas)
            .child(
                img(image_source)
                    .max_w(px(cx.width.clamp(180., 480.)))
                    .max_h(px(300.))
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element(),
    };

    Some(
        div()
            .id(card_id)
            .debug_selector(move || selector)
            .max_w(px(cx.width.clamp(180., 480.)))
            .overflow_hidden()
            .border_1()
            .border_color(a.border_subtle)
            .rounded(px(10.))
            .bg(a.code_surface)
            .cursor(CursorStyle::PointingHand)
            .hover(|s| s.opacity(0.95))
            .tooltip(tooltip(tip))
            .on_click(move |_, window, app| {
                if let Some(open) = &open_file {
                    open(click_path.clone(), window, app);
                }
            })
            .child(stage)
            .child(
                h_flex()
                    .px(px(10.))
                    .py(px(6.))
                    .border_t_1()
                    .border_color(a.border_subtle)
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(caption))
                            .text_color(a.text)
                            .child(chip.label.clone()),
                    )
                    .child(
                        Icon::new("arrow-up-right")
                            .with_size(px(12.))
                            .color(a.text_subtle),
                    ),
            )
            .into_any_element(),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn clickable_artifact_card(
    id: SharedString,
    selector: String,
    tip: String,
    header: Div,
    body: AnyElement,
    open_file: Option<OpenFileCallback>,
    click_path: String,
    a: &super::super::super::agent_theme::AgentTheme,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || selector)
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .border_1()
        .border_color(a.border_subtle)
        .rounded(px(10.))
        .bg(a.code_surface)
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.opacity(0.96))
        .tooltip(tooltip(tip))
        .on_click(move |_, window, app| {
            if let Some(open) = &open_file {
                open(click_path.clone(), window, app);
            }
        })
        .child(header)
        .child(body)
        .into_any_element()
}

pub(super) fn card_header(
    icon_name: &'static str,
    title: String,
    badge: &'static str,
    caption: f32,
    link_ink: Rgba,
    badge_bg: Rgba,
    a: &super::super::super::agent_theme::AgentTheme,
) -> Div {
    h_flex()
        .w_full()
        .min_w_0()
        .px(px(10.))
        .py(px(7.))
        .border_b_1()
        .border_color(a.border_subtle)
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            h_flex()
                .min_w_0()
                .flex_1()
                .items_center()
                .gap(px(6.))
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
                        .flex_shrink_0()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(badge_bg)
                        .text_size(px((caption - 1.).max(9.)))
                        .font_family(theme::mono())
                        .text_color(link_ink)
                        .child(badge),
                ),
        )
        .child(
            Icon::new("arrow-up-right")
                .with_size(px(13.))
                .color(a.text_subtle),
        )
}
