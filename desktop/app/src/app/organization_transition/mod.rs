//! Switching workspace: the frame on screen stays, and a rising light in the
//! new workspace's own colour takes it away. Nothing goes dark in between,
//! what both workspaces share never moves, and the new workspace can be used
//! from the first frame.
mod light;

use super::*;
use crate::features::cloud::{OrganizationSwitched, active_organization, global_machines};
use crate::ui::{media::render_image_from_bgra, motion::FrameTimeline};
use gpui::KeptFrame;
use light::Moment;
use po_client::cloud_access::organizations::mark_tone;
use std::{
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// A switch nobody saw (the window was covered) is not shown later.
const STALE: Duration = Duration::from_secs(1);

pub(super) struct Reveal {
    /// Switched, and the frame on screen is still the old workspace.
    switched: Option<Instant>,
    leaving: Option<Leaving>,
}

/// The old workspace on its way out.
struct Leaving {
    frame: Rc<KeptFrame>,
    /// The light, once it is painted; until then the old frame stays whole.
    light: Option<[Arc<RenderImage>; 2]>,
    motion: FrameTimeline,
    _painting: gpui::Task<()>,
}

impl Reveal {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let organizations = global_machines(cx);
        cx.subscribe(&organizations, |s, _, _: &OrganizationSwitched, cx| {
            s.switched = Some(cx.background_executor().now());
            cx.notify();
        })
        .detach();
        Self {
            switched: None,
            leaving: None,
        }
    }

    fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A second switch keeps the frame of the first one half way.
        let frame = Rc::new(window.keep_frame());
        self.end(window, cx);
        let dark = cx.palette().dark;
        let tone = active_organization(cx).map_or(0, |org| mark_tone(&org.id) as usize);
        let hues = theme::space_light(tone, dark);
        let pictures = cx.background_executor().spawn(async move {
            light::PICTURES.map(|t| light::picture(hues, dark, t))
        });
        let _painting = cx.spawn(async move |this, cx| {
            let [first, second] = pictures.await;
            let image = |pixels| render_image_from_bgra(light::TEXELS.0, light::TEXELS.1, pixels, 0);
            let light = image(first).zip(image(second)).map(Into::into);
            this.update(cx, |s, cx| {
                // Without its light the old workspace must not stay either.
                s.leaving = s.leaving.take().filter(|_| light.is_some());
                if let Some(leaving) = &mut s.leaving {
                    leaving.light = light;
                }
                cx.notify();
            })
            .ok();
        });
        self.leaving = Some(Leaving {
            frame,
            light: None,
            motion: FrameTimeline::new(light::DURATION),
            _painting,
        });
    }

    fn end(&mut self, window: &mut Window, cx: &mut App) {
        let light = self.leaving.take().and_then(|leaving| leaving.light);
        for image in light.into_iter().flatten() {
            cx.drop_image(image, Some(window));
        }
    }
}

impl Render for Reveal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let calm = cx.reduce_motion();
        if let Some(switched) = self.switched.take()
            && !calm
            && now.saturating_duration_since(switched) < STALE
        {
            self.begin(window, cx);
        }
        let Some(leaving) = &mut self.leaving else {
            return Empty.into_any_element();
        };
        let light = leaving.light.clone();
        let t = light.as_ref().map_or(0., |_| leaving.motion.tick(now));
        if calm || leaving.motion.finished() {
            self.end(window, cx);
            return Empty.into_any_element();
        }
        if light.is_some() {
            window.request_animation_frame();
        }
        let frame = leaving.frame.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| paint(bounds, Moment::at(t), &frame, light, window),
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
}

fn paint(
    window_bounds: Bounds<Pixels>,
    moment: Moment,
    frame: &KeptFrame,
    light: Option<[Arc<RenderImage>; 2]>,
    window: &mut Window,
) {
    let (across, down) = (
        window_bounds.size.width / light::SHEET.0,
        window_bounds.size.height / light::SHEET.1,
    );
    window.paint_kept_frame(frame, |x| {
        let edge = moment.edge((x - window_bounds.left()) / across);
        let height = |y| window_bounds.top() + down * y;
        height(edge.start)..height(edge.end)
    });
    let (left, top, width, height) = light::AREA;
    let area = Bounds::new(
        window_bounds.origin + point(across * left, down * (moment.front + top)),
        size(across * width, down * height),
    );
    // The outermost texels would blend with the picture's neighbours in the atlas.
    let inner = Bounds::from_corners(
        area.origin
            + point(
                area.size.width / light::TEXELS.0 as f32,
                area.size.height / light::TEXELS.1 as f32,
            ),
        area.bottom_right()
            - point(
                area.size.width / light::TEXELS.0 as f32,
                area.size.height / light::TEXELS.1 as f32,
            ),
    );
    for (image, opacity) in light.into_iter().flatten().zip(moment.lights) {
        window.with_element_opacity(Some(opacity), |window| {
            window
                .paint_image(inner, area, Corners::default(), image, 0, false)
                .ok();
        });
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/component/po_app/app/organization_transition.rs"]
mod component_tests;
