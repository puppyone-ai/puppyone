//! `AgentVisualAttachmentList`: the draft's image references on the 40px
//! shelf, each with its status and a remove control.
use super::super::theme::AgentTheme;
use super::thumbnail::attachment_thumbnail as thumbnail;
use super::{ComposerEvent, ComposerView};
use crate::agent::contract::dto::{DraftReference, ReferenceStatus};
use crate::localization::{Arg, t, tf};
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::{Icon, tooltip};
use gpui::{prelude::*, *};
use gpui_kit::base::h_flex;
use gpui_kit::component::Sizable as _;
use std::path::PathBuf;

/// `--agent-reference-card-height`.
const CARD: f32 = 40.;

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
    /// `AgentVisualAttachmentList`: image references on the 40px shelf.
    pub(super) fn render_visual_attachments(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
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
        let action_hover = theme::mix(t_.menu_bg, t_.text, 0.88);
        let mut shelf = h_flex()
            .w_full()
            .min_w_0()
            .flex_wrap()
            .items_start()
            .gap(px(12.))
            .pt(px(10.))
            .pb(px(2.))
            .px(px(13.));
        for reference in media {
            let id = reference.id.clone();
            let name = reference.display_name.clone();
            let preview = self.data.previews.get(&id).cloned();
            // The card's picture, decoded small and kept by the shared
            // thumbnail cache: an image the machine handed over inline
            // (`data:`), or a file on this computer.
            let image: Option<ImageSource> = preview.and_then(|url| {
                let key = hash_of(&url);
                let image = if let Some(rest) = url.strip_prefix("data:")
                    && let Some((mime_part, b64)) = rest.split_once(";base64,")
                {
                    use base64::Engine as _;
                    let mime = mime_part.trim().to_ascii_lowercase();
                    let load = || {
                        base64::engine::general_purpose::STANDARD
                            .decode(b64.trim().as_bytes())
                            .ok()
                    };
                    thumbnail(key, &mime, load, cx)?
                } else {
                    let hint = reference.mime.clone().unwrap_or_else(|| url.to_string());
                    thumbnail(key, &hint, || std::fs::read(PathBuf::from(&*url)).ok(), cx)?
                };
                Some(ImageSource::Render(image))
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
                    .size(px(CARD))
                    .flex_shrink_0()
                    .rounded(px(6.))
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
                            .rounded(px(5.))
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
                                        .with_size(px(18.))
                                        .stroke(2.)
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
                        .top(px(-6.))
                        .right(px(-6.))
                        .size(px(20.))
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
                                .with_size(px(12.))
                                .stroke(2.)
                                .color(a.text_muted),
                        ),
                    ),
            );
        }
        Some(shelf.into_any_element())
    }
}

fn hash_of(value: &impl std::hash::Hash) -> u64 {
    use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
    BuildHasherDefault::<DefaultHasher>::default().hash_one(value)
}
