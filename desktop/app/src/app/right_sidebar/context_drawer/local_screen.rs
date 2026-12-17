//! A one-shot, window-local screen preview. Unlike a personal or Cloud
//! computer there is no remote session and no input/control path here.
use super::*;
use crate::app::overview::{ASPECT, glass};
use gpui_kit::base::h_flex;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct LocalPreview {
    picture: Option<Arc<RenderImage>>,
    job: Option<Task<()>>,
    failed: bool,
}

impl LocalPreview {
    pub(super) fn clear(&mut self, cx: &mut App) {
        self.job = None;
        self.failed = false;
        if let Some(image) = self.picture.take() {
            cx.drop_image(image, None);
        }
    }
}

// Called only after the explicit snapshot action. Never enumerate displays in
// response to opening a drawer, a hotkey, a render, or an account change.
fn snapshot() -> Option<Arc<RenderImage>> {
    use puppyone_stream::{capture::FrameSource, desktop};
    if !desktop::permission(false, true) {
        return None;
    }
    let display = desktop::displays().into_iter().next()?;
    let mut source = FrameSource::open(&display, false).ok()?;
    let frame = source.grab(&mut Vec::new()).ok()?;
    let pixels = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra)?;
    // GPUI RenderImage and FrameSource both use BGRA. Retain just the small
    // bitmap, never a native display stream or an on-disk screenshot.
    let preview = image::DynamicImage::ImageRgba8(pixels)
        .thumbnail(800, 500)
        .into_rgba8();
    crate::ui::media::render_image_from_bgra(
        preview.width(),
        preview.height(),
        preview.into_raw(),
        0,
    )
}

impl ContextDrawer {
    pub(in crate::app::right_sidebar) fn local_picture(&self, cx: &App) -> Option<AnyElement> {
        if !self.local_computer(cx) {
            return None;
        }
        let picture = self.local_preview.picture.clone()?;
        Some(
            img(picture)
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
        )
    }

    fn take_snapshot(&mut self, cx: &mut Context<Self>) {
        if self.local_preview.job.is_some()
            || !self.local_computer(cx)
            || self.surface != Surface::Screen
        {
            return;
        }
        self.local_preview.failed = false;
        self.local_preview.job = Some(cx.spawn(async move |this, cx| {
            let picture = cx.background_executor().spawn(async { snapshot() }).await;
            let _ = this.update(cx, |s, cx| {
                s.local_preview.clear(cx);
                if s.agent_shell
                    && s.local_computer(cx)
                    && s.surface == Surface::Screen
                    && s.panes.read(cx).right().open
                {
                    s.local_preview.failed = picture.is_none();
                    s.local_preview.picture = picture;
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn render_local_preview(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = cx.palette();
        let spacing = visuals::spacing();
        let computer = self.resolve_computer(cx);
        let clear = self.local_preview.picture.is_some();
        let pending = self.local_preview.job.is_some();
        let label = if pending {
            "…"
        } else if clear {
            tr("ade.overview.clear")
        } else {
            tr("ade.overview.snapshot")
        };
        let preview = glass(
            &computer.identity,
            &computer.key,
            false,
            false,
            self.local_picture(cx),
            cx,
        );
        v_flex()
            .size_full()
            .px(px(spacing.section))
            .pt(px(spacing.section))
            .gap(px(spacing.content))
            .child(
                div()
                    .debug_selector(|| "ade-local-screen".into())
                    .w_full()
                    .aspect_ratio(ASPECT)
                    .flex_none()
                    .child(preview),
            )
            .child(
                h_flex().child(
                    div()
                        .id("ade-snapshot")
                        .debug_selector(|| "ade-snapshot".into())
                        .px(px(spacing.content))
                        .py(px(spacing.compact))
                        .rounded(px(visuals::corners().button))
                        .bg(t.hover)
                        .text_color(t.ink_secondary())
                        .text_size(px(theme::ty().left.meta))
                        .when(!pending, |d| {
                            d.cursor(theme::clickable_cursor())
                                .hover(move |s| s.text_color(t.text))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    if clear {
                                        s.local_preview.clear(cx);
                                        cx.notify();
                                    } else {
                                        s.take_snapshot(cx);
                                    }
                                }))
                        })
                        .child(label),
                ),
            )
            .when(self.local_preview.failed, |d| {
                d.child(
                    div()
                        .text_color(t.muted)
                        .text_size(px(theme::ty().left.meta))
                        .child(tr("ade.overview.unavailable")),
                )
            })
            .into_any_element()
    }
}
