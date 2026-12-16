//! `AgentVisualAttachmentList`: the draft's image references on the thumbnail
//! shelf, each with its status and a remove control.
use super::super::theme::AgentTheme;
use super::thumbnail::attachment_thumbnail as thumbnail;
use super::{ComposerEvent, ComposerView};
use crate::agent::contract::dto::{DraftReference, ReferenceStatus};
use crate::localization::{Arg, t, tf};
use crate::theme;
use crate::theme::visuals;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, tooltip};
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use gpui_kit::component::Sizable as _;
use std::path::PathBuf;

/// `localizedReferenceError(reference, t)`.
fn localized_reference_error(reference: &DraftReference) -> String {
    const LOCALIZED: [&str; 10] = [
        "capability-unreported",
        "reference-size",
        "workspace-directory-unsupported",
        "workspace-file-unsupported",
        "image-unsupported",
        "file-unsupported",
        "mime-unsupported",
        "reference-limit",
        "reference-total-size",
        "workspace-resolution-failed",
    ];
    let error = reference.error.as_ref();
    match error.map(|e| e.code.as_str()) {
        Some(code) if LOCALIZED.contains(&code) => {
            t(&format!("agent.reference.error.{code}")).into()
        }
        _ => error
            .map(|e| e.message.clone())
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| t("agent.reference.failed").into()),
    }
}

/// `AgentVisualAttachment`'s status details: the localized state, then the
/// raw error when it says more.
pub(super) fn reference_details(reference: &DraftReference) -> Vec<String> {
    let status = match reference.status {
        ReferenceStatus::Resolving => t("agent.reference.resolving").to_string(),
        ReferenceStatus::Error => localized_reference_error(reference),
        ReferenceStatus::Ready => String::new(),
    };
    let raw = if reference.status == ReferenceStatus::Error {
        reference
            .error
            .as_ref()
            .map(|e| e.message.clone())
            .unwrap_or_default()
    } else {
        String::new()
    };
    let raw = if raw != status { raw } else { String::new() };
    [status, raw]
        .into_iter()
        .filter(|d| !d.is_empty())
        .collect()
}

impl ComposerView {
    /// `AgentVisualAttachmentList`: image references on the thumbnail shelf.
    pub(super) fn render_visual_attachments(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = &self.data;
        let t_ = cx.palette();
        let a = AgentTheme::new(&t_);
        let media: Vec<DraftReference> = state
            .references
            .iter()
            .filter(|r| self.is_visual_media(r))
            .cloned()
            .collect();
        if media.is_empty() {
            return None;
        }
        let card_style = visuals::attachments();
        let action_hover = theme::mix(t_.menu_bg, t_.text, visuals::tints().attachment_hover);
        let mut shelf = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_start()
            .gap(px(visuals::spacing().section))
            .pt(px(visuals::spacing().content))
            .pb(px(visuals::spacing().micro))
            .px(px(visuals::spacing().body));
        for reference in media {
            let id = reference.id.clone();
            let name = reference.display_name.clone();
            // The card's picture, a small thumbnail made in the background:
            // an image the machine handed over inline (`data:`), or a file on
            // this computer. Nothing is copied or read unless it is missing.
            let image: Option<ImageSource> = self.data.previews.get(&id).and_then(|url| {
                let identity = (id.as_str(), url.len());
                let picture = if let Some(rest) = url.strip_prefix("data:")
                    && let Some((mime_part, _)) = rest.split_once(";base64,")
                {
                    let mime = mime_part.trim().to_ascii_lowercase();
                    thumbnail(identity, &mime, window, cx, || {
                        let url = url.clone();
                        move || {
                            use base64::Engine as _;
                            let (_, b64) = url.split_once(";base64,")?;
                            base64::engine::general_purpose::STANDARD
                                .decode(b64.trim().as_bytes())
                                .ok()
                        }
                    })
                } else {
                    let hint = reference.mime.clone().unwrap_or_else(|| url.clone());
                    thumbnail((identity, url.as_str()), &hint, window, cx, || {
                        let path = PathBuf::from(url);
                        move || std::fs::read(path).ok()
                    })
                };
                picture.ready().cloned().map(ImageSource::Render)
            });
            let group = SharedString::from(format!("panel-visual-attachment-{id}"));
            let failed = reference.status == ReferenceStatus::Error;
            let remove = tf(
                "agent.reference.remove",
                &[("name", Arg::Text(name.clone()))],
            );
            let remove_id = id.clone();
            let status = match reference.status {
                ReferenceStatus::Resolving => "resolving",
                ReferenceStatus::Ready => "ready",
                ReferenceStatus::Error => "error",
            };
            let card_selector = format!("agent-attachment:{name}:{status}");
            let remove_selector = format!("agent-attachment-remove:{name}");
            shelf = shelf.child(
                div()
                    .id(SharedString::from(format!("panel-visual-card-{id}")))
                    .debug_selector(move || card_selector)
                    .group(group.clone())
                    .relative()
                    .size(px(card_style.card))
                    .flex_shrink_0()
                    .rounded(px(visuals::corners().button))
                    .border_1()
                    .border_color(if failed { t_.danger } else { a.border_subtle })
                    .bg(a.row_hover)
                    .tooltip(tooltip(
                        std::iter::once(name.clone())
                            .chain(reference_details(&reference))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(visuals::corners().control))
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_center()
                            .map(|d| match image {
                                Some(image) => {
                                    d.child(img(image).size_full().object_fit(ObjectFit::Cover))
                                }
                                None => d.child(
                                    Icon::new("image")
                                        .with_size(px(card_style.image_icon))
                                        .stroke(card_style.image_stroke)
                                        .color(a.text_muted),
                                ),
                            }),
                    )
                    .child(
                        gpui_kit::base::Button::new(SharedString::from(format!(
                            "panel-visual-remove-{id}"
                        )))
                        .accessibility_label(remove)
                        .debug_selector(move || remove_selector)
                        .absolute()
                        .top(px(-card_style.remove_offset))
                        .right(px(-card_style.remove_offset))
                        .size(px(card_style.remove_button))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(t_.menu_bg)
                        .invisible()
                        .group_hover(group, |s| s.visible())
                        .hover(move |s| s.bg(action_hover))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ComposerEvent::RemoveReference(remove_id.clone()));
                        }))
                        .child(
                            Icon::new("x")
                                .with_size(px(card_style.remove_icon))
                                .stroke(card_style.remove_stroke)
                                .color(a.text_muted),
                        ),
                    ),
            );
        }
        Some(shelf.into_any_element())
    }
}
