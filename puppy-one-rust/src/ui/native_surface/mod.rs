//! Native-surface compositor contract (`po-ui` ↔ `po-file-bench::web_host`).
//!
//! A native child view (an HTML page's `WKWebView` / `WebView2`) always renders
//! and hit-tests above everything GPUI paints. GPUI components declare their
//! per-frame occlusion and clipping intents here without taking any OS or
//! WebView dependency:
//! - [`visual_hole`] / [`reporter`]: opaque floating surfaces (menus, popovers,
//!   tooltips, find bars, dialogs) requiring both visual mask cutouts and
//!   pointer pass-through.
//! - [`pointer_passthrough`]: transparent interactive lanes (`ResizeHandle`)
//!   requiring pointer pass-through ONLY, with zero visual mask hole and never
//!   hiding non-cutout backends (Windows WebView2).
//! - [`drag_shield`]: window-wide pointer isolation while a sash or split drag
//!   is in flight.
//! - [`viewport_clip`] / [`current_clip`]: visible pane-frame clipping so
//!   native child views never bleed past animating or scrolled pane bounds.
mod clip;
mod region;
mod reporter;

pub use clip::{NativeViewportClip, current_clip, viewport_clip};
pub use region::{
    Cutout, FrameOcclusion, report, report_drag_shield, report_passthrough, take, take_frame,
};
pub use reporter::{drag_shield, pointer_passthrough, reporter, visual_hole};

#[cfg(test)]
mod component_tests {
    use super::*;
    use crate::ui::components::{ResizeHandle, SurfaceFrame};
    use core::prelude::v1::test;
    use gpui::{prelude::*, *};
    use std::{cell::Cell, rc::Rc};

    struct Surfaces {
        resizing: bool,
    }

    impl Render for Surfaces {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(
                    SurfaceFrame::menu("menu")
                        .absolute()
                        .left(px(10.))
                        .top(px(20.))
                        .w(px(100.))
                        .h(px(50.)),
                )
                .child(
                    SurfaceFrame::card("card")
                        .absolute()
                        .left(px(200.))
                        .top(px(20.))
                        .w(px(80.))
                        .h(px(40.)),
                )
                .child(
                    ResizeHandle::new("test-sash", Axis::Horizontal)
                        .resizing(self.resizing)
                        .absolute()
                        .left(px(296.))
                        .top(px(0.))
                        .w(px(8.))
                        .h(px(300.)),
                )
        }
    }

    #[gpui::test]
    fn a_floating_surface_reports_its_border_box_and_an_inline_card_does_not(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|_, _| Surfaces { resizing: false });
        cx.simulate_resize(size(px(400.), px(300.)));
        cx.run_until_parked();
        let id = cx.update(|window, _| window.window_handle().window_id().as_u64());
        let frame = take_frame(id);
        assert_eq!(
            frame.visual_holes.last(),
            Some(&Cutout {
                bounds: Bounds::new(point(px(10.), px(20.)), size(px(100.), px(50.))),
                radius: crate::theme::metric::MENU_RADIUS,
            })
        );
        assert!(
            frame
                .visual_holes
                .iter()
                .all(|s| s.bounds.origin.x < px(200.)),
            "neither inline card nor idle ResizeHandle punches a visual hole: {:?}",
            frame.visual_holes
        );
        assert_eq!(
            frame.pointer_passthrough,
            vec![Bounds::new(point(px(296.), px(0.)), size(px(8.), px(300.)))],
            "ResizeHandle reports its hit lane as pointer-only passthrough"
        );
        assert!(!frame.drag_shield);
        // Taken once: the next frame reports afresh.
        assert_eq!(take_frame(id), FrameOcclusion::default());
    }

    #[gpui::test]
    fn active_resize_handle_activates_drag_shield_without_visual_cutout(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (_, cx) = cx.add_window_view(|_, _| Surfaces { resizing: true });
        cx.simulate_resize(size(px(400.), px(300.)));
        cx.run_until_parked();
        let id = cx.update(|window, _| window.window_handle().window_id().as_u64());
        let frame = take_frame(id);
        assert!(frame.drag_shield, "dragging ResizeHandle arms DragShield");
        assert!(
            frame
                .pointer_passthrough
                .contains(&Bounds::new(point(px(296.), px(0.)), size(px(8.), px(300.))))
        );
    }

    #[gpui::test]
    fn nested_viewport_clip_intersects_bounds_and_unwinds_cleanly(cx: &mut TestAppContext) {
        struct Clipped {
            observed: Rc<Cell<Option<Bounds<Pixels>>>>,
            outside: Rc<Cell<Option<Bounds<Pixels>>>>,
        }
        impl Render for Clipped {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let observed = self.observed.clone();
                let outside = self.outside.clone();
                let outer = Bounds::new(point(px(100.), px(40.)), size(px(300.), px(200.)));
                let inner = Bounds::new(point(px(250.), px(20.)), size(px(200.), px(260.)));
                div()
                    .size_full()
                    .child(viewport_clip(
                        outer,
                        viewport_clip(
                            inner,
                            canvas(
                                |_, _, _| {},
                                move |_, _, _, _| observed.set(current_clip()),
                            )
                            .size_full(),
                        ),
                    ))
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |_, _, _, _| outside.set(current_clip()),
                        )
                        .size_0(),
                    )
            }
        }
        cx.update(gpui_kit::init);
        let observed = Rc::new(Cell::new(None));
        let outside = Rc::new(Cell::new(None));
        let obs_clone = observed.clone();
        let out_clone = outside.clone();
        let (_, cx) = cx.add_window_view(|_, _| Clipped {
            observed: obs_clone,
            outside: out_clone,
        });
        cx.simulate_resize(size(px(500.), px(300.)));
        cx.run_until_parked();
        assert_eq!(
            observed.get(),
            Some(Bounds::new(
                point(px(250.), px(40.)),
                size(px(150.), px(200.))
            )),
            "nested clips intersect to the shared visible rectangle"
        );
        assert_eq!(
            outside.get(),
            None,
            "clip stack unwinds cleanly after painting children"
        );
    }
}
