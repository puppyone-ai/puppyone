//! HTML preview cards rendered inside the Turn Artifact Strip for workspace
//! `.html`/`.htm` files and inline HTML [`RunArtifact`] outputs.
use super::super::agent_markdown::artifact_card::html_snapshot_request;
use super::super::agent_markdown::media::{
    TextLoadState, WorkspaceMediaSource, decode_activity_media, get_workspace_text,
    materialize_inline_preview_file,
};
use super::super::agent_theme::AgentTheme;
use super::super::elements::OpenFile;
use super::viewed_images::{InlineHtmlArtifact, WorkspaceHtmlArtifact};
use crate::render_service::html_snapshot::{self, HtmlSnapshotState, extract_html_title};
use crate::theme::{self, Theme};
use crate::ui::components::{Icon, tooltip};
use crate::ui::loading;
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;

const HTML_CARD_WIDTH: f32 = 216.;
const HTML_STAGE_HEIGHT: f32 = 122.;
const THUMB_RADIUS: f32 = 8.;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_workspace_html_card(
    scope_key: &str,
    idx: usize,
    artifact: WorkspaceHtmlArtifact,
    media_source: Option<&WorkspaceMediaSource>,
    open_file: Option<OpenFile>,
    palette: Theme,
    a: &AgentTheme,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let basename = artifact
        .rel_path
        .rsplit('/')
        .next()
        .unwrap_or(&artifact.rel_path)
        .to_owned();
    let mut title = artifact.title.clone().unwrap_or_else(|| basename.clone());
    let mut preview_img: Option<ImageSource> = None;
    let mut pending = false;

    if let Some(source) = media_source {
        match get_workspace_text(source, &artifact.rel_path, cx) {
            TextLoadState::Pending => pending = true,
            TextLoadState::Ready(html) => {
                if artifact.title.is_none()
                    && let Some(parsed) = extract_html_title(&html)
                {
                    title = parsed;
                }
                let req = html_snapshot_request(&html, &palette);
                match html_snapshot::get(&req, window, cx) {
                    HtmlSnapshotState::Ready(rendered) => {
                        preview_img = Some(ImageSource::Render(rendered.image));
                    }
                    HtmlSnapshotState::Pending => pending = true,
                    HtmlSnapshotState::Failed(_) | HtmlSnapshotState::Unavailable => {}
                }
            }
            TextLoadState::Missing => {}
        }
    }
    if preview_img.is_none()
        && let Some(offline) = artifact.offline_preview.as_ref()
        && let Some(img_src) = decode_activity_media(offline)
    {
        preview_img = Some(img_src);
        pending = false;
    }

    let id = SharedString::from(format!("{scope_key}:viewed-html:{idx}"));
    let selector = format!("agent-viewed-html:{}", artifact.rel_path);
    let click_path = artifact.rel_path.clone();
    let tip = format!(
        "{}\n{}",
        artifact.rel_path,
        crate::localization::t("agent.chip.openInPreview")
    );
    html_artifact_card_shell(
        id,
        selector,
        title,
        tip,
        preview_img,
        pending,
        palette,
        a,
        Box::new(move |window, app| {
            if let Some(cb) = &open_file {
                cb(click_path.clone(), window, app);
            }
        }),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_inline_html_card(
    scope_key: &str,
    idx: usize,
    artifact: InlineHtmlArtifact,
    open_file: Option<OpenFile>,
    palette: Theme,
    a: &AgentTheme,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let req = html_snapshot_request(&artifact.html, &palette);
    let (mut preview_img, mut pending) = match html_snapshot::get(&req, window, cx) {
        HtmlSnapshotState::Ready(rendered) => (Some(ImageSource::Render(rendered.image)), false),
        HtmlSnapshotState::Pending => (None, true),
        HtmlSnapshotState::Failed(_) | HtmlSnapshotState::Unavailable => (None, false),
    };
    if preview_img.is_none()
        && let Some(offline) = artifact.offline_preview.as_ref()
        && let Some(img_src) = decode_activity_media(offline)
    {
        preview_img = Some(img_src);
        pending = false;
    }

    let id = SharedString::from(format!("{scope_key}:inline-html:{idx}:{}", artifact.key));
    let selector = format!("agent-artifact-html:{}", artifact.title);
    let html_bytes = artifact.html.into_bytes();
    let tip = format!(
        "{}\n{}",
        artifact.title,
        crate::localization::t("agent.chip.openInPreview")
    );
    html_artifact_card_shell(
        id,
        selector,
        artifact.title,
        tip,
        preview_img,
        pending,
        palette,
        a,
        Box::new(move |window, app| {
            if let Some(cb) = &open_file
                && let Some(temp) = materialize_inline_preview_file("html", &html_bytes)
            {
                cb(temp.to_string_lossy().into_owned(), window, app);
            }
        }),
    )
}

#[allow(clippy::too_many_arguments)]
fn html_artifact_card_shell(
    id: SharedString,
    selector: String,
    title: String,
    tip: String,
    preview_img: Option<ImageSource>,
    pending: bool,
    palette: Theme,
    a: &AgentTheme,
    on_open: Box<dyn Fn(&mut Window, &mut App) + 'static>,
) -> AnyElement {
    let caption = theme::ty().right.caption;
    let link_ink = if palette.dark {
        palette.accent
    } else {
        palette.accent_text
    };
    let badge_bg = theme::alpha(palette.accent, if palette.dark { 0.16 } else { 0.11 });

    let stage: AnyElement = if let Some(img_src) = preview_img {
        div()
            .w_full()
            .h(px(HTML_STAGE_HEIGHT))
            .bg(a.canvas)
            .overflow_hidden()
            .child(img(img_src).size_full().object_fit(ObjectFit::Cover))
            .into_any_element()
    } else if pending {
        div()
            .w_full()
            .h(px(HTML_STAGE_HEIGHT))
            .bg(a.canvas)
            .flex()
            .items_center()
            .justify_center()
            .child(
                loading::LoadingMark::new(SharedString::from(format!("{id}:spin")))
                    .size(loading::LoaderSize::Xs)
                    .tone(loading::Tone::Neutral),
            )
            .into_any_element()
    } else {
        div()
            .w_full()
            .h(px(HTML_STAGE_HEIGHT))
            .bg(a.canvas)
            .flex()
            .items_center()
            .justify_center()
            .child(
                Icon::new("globe-2")
                    .with_size(px(22.))
                    .stroke(1.6)
                    .color(a.text_subtle),
            )
            .into_any_element()
    };

    v_flex()
        .id(id)
        .debug_selector(move || selector)
        .w(px(HTML_CARD_WIDTH))
        .rounded(px(THUMB_RADIUS))
        .overflow_hidden()
        .border_1()
        .border_color(a.border_subtle)
        .bg(a.code_surface)
        .cursor(CursorStyle::PointingHand)
        .hover(|s| s.opacity(0.94))
        .tooltip(tooltip(tip))
        .on_click(move |_, window, app| on_open(window, app))
        .child(stage)
        .child(
            h_flex()
                .w_full()
                .px(px(8.))
                .py(px(5.))
                .border_t_1()
                .border_color(a.border_subtle)
                .bg(a.code_header_surface)
                .items_center()
                .gap(px(5.))
                .child(
                    Icon::new("globe-2")
                        .with_size(px(12.))
                        .stroke(1.8)
                        .color(link_ink),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_size(px(caption))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(a.text)
                        .child(title),
                )
                .child(
                    div()
                        .px(px(4.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(badge_bg)
                        .text_size(px((caption - 1.).max(9.)))
                        .font_family(theme::mono())
                        .text_color(link_ink)
                        .child("HTML"),
                ),
        )
        .into_any_element()
}
