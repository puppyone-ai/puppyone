#[path = "tests.rs"]
mod tests;
use super::*;
use core::prelude::v1::test;

fn make_png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(w, h, image::Rgba([40, 120, 210, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[gpui::test]
fn image_decodes_at_display_size_supports_zoom_pan_and_redecodes_on_zoom(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("big.png"), make_png(2400, 1600)).unwrap();
    let ws = crate::workspace::Workspace::open(dir.path()).unwrap();
    let resource = ws.resource(std::path::Path::new("big.png")).unwrap();

    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut v = ImagePreview::new("big.png".into(), 1.0, cx);
        v.viewport = Size {
            width: px(448.),
            height: px(348.),
        };
        v.load(Some(resource), cx);
        v
    });

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while view.read_with(cx, |v, _| v.loading) {
        cx.run_until_parked();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let initial_decoded = view.read_with(cx, |v, _| {
        assert_eq!(v.natural_size, (2400, 1600));
        // Display-size decode: initially decoded for ~448px viewport, well below 2400px!
        let decoded_px = v.playback.decoded_max_px();
        assert!(decoded_px <= 512, "decoded={decoded_px}");
        assert_eq!(v.zoom, ZoomMode::Fit);
        let entries = v.pane_entries();
        assert_eq!(entries.items.len(), 4);
        decoded_px
    });

    // Switch to ActualSize 100%: triggers higher-resolution re-decode and allows panning.
    view.update(cx, |v, cx| v.run_pane_item(ITEM_ACTUAL, cx));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while view.read_with(cx, |v, _| v.pending_max_px > 0) {
        cx.run_until_parked();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    view.update(cx, |v, cx| {
        assert_eq!(v.zoom, ZoomMode::Manual(1.0));
        let decoded_px = v.playback.decoded_max_px();
        assert!(
            decoded_px > initial_decoded,
            "expected higher-res redecode: {} > {}",
            decoded_px,
            initial_decoded
        );
        assert!(v.can_pan());
        v.pan_by(500., -300., cx);
        assert!(v.pan.0 > 0. && v.pan.1 < 0.);
        // Fit resets pan to (0, 0).
        v.run_pane_item(ITEM_FIT, cx);
        assert_eq!(v.pan, (0., 0.));
    });
}

#[gpui::test]
fn animated_gif_streams_and_respects_set_visible_pause_and_resume(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let mut gif = Vec::new();
    {
        let mut enc = image::codecs::gif::GifEncoder::new(&mut gif);
        let f0 = image::Frame::from_parts(
            image::RgbaImage::from_pixel(16, 12, image::Rgba([220, 40, 20, 255])),
            0,
            0,
            image::Delay::from_numer_denom_ms(30, 1),
        );
        let f1 = image::Frame::from_parts(
            image::RgbaImage::from_pixel(16, 12, image::Rgba([20, 60, 220, 255])),
            0,
            0,
            image::Delay::from_numer_denom_ms(30, 1),
        );
        enc.encode_frames([f0, f1]).unwrap();
    }
    std::fs::write(dir.path().join("anim.gif"), &gif).unwrap();
    let ws = crate::workspace::Workspace::open(dir.path()).unwrap();
    let resource = ws.resource(std::path::Path::new("anim.gif")).unwrap();

    let (view, cx) = cx.add_window_view(|w, cx| {
        w.activate_window();
        cx.set_reduce_motion(false);
        let mut v = ImagePreview::new("anim.gif".into(), 1.0, cx);
        v.load(Some(resource), cx);
        v
    });

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while view.read_with(cx, |v, _| v.loading) {
        cx.run_until_parked();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    view.read_with(cx, |v, _| {
        assert!(v.playback.is_streaming(), "multi-frame GIF must stream");
        assert!(
            v.playback.is_playing(),
            "visible GIF must play (visible={} paused={})",
            v.playback.is_visible(),
            v.playback.is_paused(),
        );
        assert_eq!(v.natural_size, (16, 12));
    });

    cx.executor().advance_clock(Duration::from_millis(45));
    cx.run_until_parked();
    let ticks_before = view.read_with(cx, |v, _| v.playback.frame_ticks());
    assert!(ticks_before >= 1);

    view.update(cx, |v, cx| v.set_visible(false, cx));
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.playback.frame_ticks()),
        ticks_before,
        "hidden GIF viewer must not tick"
    );

    view.update(cx, |v, cx| v.set_visible(true, cx));
    cx.executor().advance_clock(Duration::from_millis(45));
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |v, _| v.playback.frame_ticks()) > ticks_before,
        "re-shown GIF viewer must resume"
    );
}
