use super::*;
use core::prelude::v1::test;
use gpui::TestAppContext;

struct Banner;
impl Render for Banner {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(LiverySurface::new(LiverySpec {
            family: LiveryFamily::Topo,
            seed: 7,
        }))
    }
}

/// Dragging a window through many widths paints no new livery: one
/// picture per height, pasted and cropped at every width.
#[gpui::test]
fn resizing_a_banner_paints_no_new_livery(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| Banner);
    cx.run_until_parked();
    for step in 0..80 {
        cx.simulate_resize(size(px(120. + 7. * step as f32), px(40.)));
        cx.run_until_parked();
    }
    let census = cx.update(|_, cx| pictures::census(cx));
    assert_eq!((census.running, census.queued), (0, 0));
    // The window's first height and the 40 pt it was resized to.
    assert_eq!((census.kept, census.places), (2, 2), "{census:?}");
}

/// The picture lies centred (or against the right edge for Signal) so a
/// banner shows it 1:1, on device pixels.
#[test]
fn banners_crop_the_picture_without_scaling_it() {
    let bounds = Bounds::new(point(px(100.5), px(20.)), size(px(401.), px(48.)));
    let centred = picture_bounds(bounds, 48, LiveryAnchor::Center, 2.0);
    assert_eq!(centred.size, size(px(LIVERY_CANVAS_WIDTH as f32), px(48.)));
    assert_eq!(
        centred.origin,
        point(px(100.5 + (401. - 960.) / 2.), px(20.))
    );
    let end = picture_bounds(bounds, 48, LiveryAnchor::End, 2.0);
    assert_eq!(
        end.origin.x + end.size.width,
        bounds.origin.x + bounds.size.width
    );
    // Wider than the picture: stretched to cover, never a gap.
    let wide = Bounds::new(point(px(0.), px(0.)), size(px(1200.), px(48.)));
    assert_eq!(picture_bounds(wide, 48, LiveryAnchor::Center, 2.0), wide);
}
