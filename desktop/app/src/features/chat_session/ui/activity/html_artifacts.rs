//! Claude-style minimal single-layer HTML Artifact Cards rendered inside the
//! Turn Artifact Strip for workspace `.html`/`.htm` files and inline HTML
//! [`RunArtifact`] outputs — compact, calm, no fake-interactive preview box,
//! opening the full interactive `HtmlViewer` in Right Sidebar on click.
use super::super::elements::OpenFile;
use super::super::markdown::media::{
    TextLoadState, WorkspaceMediaSource, get_workspace_text, materialize_inline_preview_file,
};
use super::super::theme::AgentTheme;
use super::viewed_images::{InlineHtmlArtifact, WorkspaceHtmlArtifact};
use crate::agent::contract::session_port::extract_html_title_fast;
use crate::theme::visuals;
use crate::theme::{self, Theme};
use crate::ui::components::{Icon, tooltip};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;

type OpenHandler = Box<dyn Fn(&mut Window, &mut App) + 'static>;

const STRIP_CARD_WIDTH: f32 = 276.;
const ICON_TILE_SIZE: f32 = 34.;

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

    if artifact.title.is_none()
        && let Some(source) = media_source
        && let TextLoadState::Ready(html) =
            get_workspace_text(source, &artifact.rel_path, window, cx)
        && let Some(parsed) = extract_html_title_fast(&html)
    {
        title = parsed;
    }

    let id = SharedString::from(format!("{scope_key}:viewed-html:{idx}"));
    let selector = format!("agent-viewed-html:{}", artifact.rel_path);
    let click_path = artifact.rel_path.clone();
    let subtitle = format!("Interactive HTML · {basename}");
    let tip = format!(
        "{}\n{}",
        artifact.rel_path,
        crate::localization::t("agent.chip.openInPreview")
    );
    html_strip_card(
        id,
        selector,
        title,
        subtitle,
        tip,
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
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    let id = SharedString::from(format!("{scope_key}:inline-html:{idx}:{}", artifact.key));
    let selector = format!("agent-artifact-html:{}", artifact.title);
    let html_bytes = artifact.html.into_bytes();
    let tip = format!(
        "{}\n{}",
        artifact.title,
        crate::localization::t("agent.chip.openInPreview")
    );
    html_strip_card(
        id,
        selector,
        artifact.title,
        "Interactive HTML".to_owned(),
        tip,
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
fn html_strip_card(
    id: SharedString,
    selector: String,
    title: String,
    subtitle: String,
    tip: String,
    palette: Theme,
    a: &AgentTheme,
    on_open: OpenHandler,
) -> AnyElement {
    let title_size = (theme::ty().left.content - 1.).max(12.5);
    let sub_size = theme::ty().right.caption;
    let hover_bg = theme::alpha(a.text, if palette.dark { 0.06 } else { 0.04 });
    let hover_border = theme::alpha(a.text, if palette.dark { 0.16 } else { 0.14 });

    h_flex()
        .id(id)
        .debug_selector(move || selector)
        .w(px(STRIP_CARD_WIDTH))
        .min_w_0()
        .px(px(visuals::spacing().block))
        .py(px(visuals::spacing().field))
        .gap(px(visuals::spacing().content))
        .items_center()
        .rounded(px(visuals::corners().panel))
        .border_1()
        .border_color(a.border_subtle)
        .bg(a.code_surface)
        .cursor(CursorStyle::PointingHand)
        .hover(move |s| s.bg(hover_bg).border_color(hover_border))
        .tooltip(tooltip(tip))
        .on_click(move |_, window, app| on_open(window, app))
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
                    Icon::new("globe-2")
                        .with_size(px(15.))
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
        .into_any_element()
}
