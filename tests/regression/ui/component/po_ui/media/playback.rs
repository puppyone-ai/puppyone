use super::*;
use crate::ui::media::render_image_from_bgra;
use gpui::{Context, IntoElement, Render, TestAppContext, Window, div};

struct StubSource {
    step: u8,
}

impl MediaFrameSource for StubSource {
    fn next_frame(&mut self) -> Option<MediaFrame> {
        self.step = self.step.wrapping_add(1);
        let px = [self.step, 40, 200, 255];
        let bgra = px.repeat(16);
        let image = render_image_from_bgra(4, 4, bgra, 25)?;
        Some(MediaFrame {
            image,
            delay: Duration::from_millis(25),
            decoded_max_px: 4,
        })
    }

    fn set_target_max_px(&mut self, _target_max_px: u32) {}
}

struct HostView {
    playback: MediaPlayback,
}

impl Render for HostView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[gpui::test]
fn streaming_playback_pauses_when_hidden_and_resumes_when_visible(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut host = HostView {
            playback: MediaPlayback::new(),
        };
        let first = MediaFrame {
            image: render_image_from_bgra(4, 4, [10, 20, 200, 255].repeat(16), 25).unwrap(),
            delay: Duration::from_millis(25),
            decoded_max_px: 4,
        };
        host.playback.set_streaming(
            first,
            Box::new(StubSource { step: 0 }),
            cx,
            |v: &mut HostView| &mut v.playback,
        );
        host
    });

    view.read_with(cx, |v, _| {
        assert!(v.playback.has_media());
        assert!(v.playback.is_streaming());
        assert!(v.playback.is_playing());
    });

    // Advance virtual clock so at least one frame swaps.
    cx.executor().advance_clock(Duration::from_millis(40));
    cx.run_until_parked();
    let ticks_before_hide = view.read_with(cx, |v, _| v.playback.frame_ticks());
    assert!(
        ticks_before_hide >= 1,
        "expected at least one animation tick"
    );

    // Hide surface -> animation pauses cleanly and stops ticking.
    view.update(cx, |v, cx| {
        v.playback.set_visible(false, cx, |v| &mut v.playback);
        assert!(v.playback.is_paused());
        assert!(!v.playback.is_playing());
    });
    cx.executor().advance_clock(Duration::from_millis(200));
    cx.run_until_parked();
    let ticks_while_hidden = view.read_with(cx, |v, _| v.playback.frame_ticks());
    assert_eq!(
        ticks_while_hidden, ticks_before_hide,
        "hidden media playback must not tick"
    );

    // Show surface again -> playback resumes and advances frames.
    view.update(cx, |v, cx| {
        v.playback.set_visible(true, cx, |v| &mut v.playback);
        assert!(!v.playback.is_paused());
        assert!(v.playback.is_playing());
    });
    cx.executor().advance_clock(Duration::from_millis(40));
    cx.run_until_parked();
    let ticks_after_resume = view.read_with(cx, |v, _| v.playback.frame_ticks());
    assert!(
        ticks_after_resume > ticks_while_hidden,
        "resumed media playback must advance frames"
    );

    view.update(cx, |v, cx| v.playback.clear(cx));
    view.read_with(cx, |v, _| {
        assert!(!v.playback.has_media());
        assert!(!v.playback.is_streaming());
    });
}
