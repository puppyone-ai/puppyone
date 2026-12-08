//! Unified GPUI media playback & double-buffered Metal texture lifecycle
//! controller (`po-ui::media::playback`).
//!
//! Owns:
//! - Current display `Arc<RenderImage>` and one-frame-delayed `retired` texture
//!   so GPUI/Metal never samples a freed texture during rapid animation swaps.
//! - Off-thread streaming frame pump (`MediaFrameSource`) driven on
//!   `cx.background_executor()`, automatically pausing when hidden
//!   (`set_visible(false)`), window-inactive, or `cx.reduce_motion()` is active.
//! - Clean GPU release (`cx.drop_image`) on replacement, reset, and entity drop.
use gpui::{App, Context, RenderImage, Task};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// One rendered frame produced off-thread by a [`MediaFrameSource`].
pub struct MediaFrame {
    pub image: Arc<RenderImage>,
    pub delay: Duration,
    pub decoded_max_px: u32,
}

/// Streaming off-thread frame producer adapted by viewers from
/// `platform::media::AnimatedStream`.
pub trait MediaFrameSource: Send + 'static {
    fn next_frame(&mut self) -> Option<MediaFrame>;
    fn set_target_max_px(&mut self, target_max_px: u32);
}

/// Reusable GPUI media playback controller for both static and streaming
/// animated images.
pub struct MediaPlayback {
    current: Option<Arc<RenderImage>>,
    /// Kept alive across one swap cycle so the active Metal command buffer
    /// never reads a texture that was synchronously released on frame swap.
    retired: Option<Arc<RenderImage>>,
    stream: Option<Arc<Mutex<Box<dyn MediaFrameSource>>>>,
    next_delay: Duration,
    last_decode_elapsed: Duration,
    load_generation: u64,
    anim_generation: u64,
    frame_ticks: u64,
    decoded_max_px: u32,
    visible: bool,
    window_active: bool,
    reduce_motion: bool,
    anim_task: Option<Task<()>>,
}

impl Default for MediaPlayback {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaPlayback {
    pub fn new() -> Self {
        Self {
            current: None,
            retired: None,
            stream: None,
            next_delay: Duration::from_millis(100),
            last_decode_elapsed: Duration::ZERO,
            load_generation: 0,
            anim_generation: 0,
            frame_ticks: 0,
            decoded_max_px: 0,
            visible: true,
            window_active: true,
            reduce_motion: false,
            anim_task: None,
        }
    }

    pub fn current(&self) -> Option<&Arc<RenderImage>> {
        self.current.as_ref()
    }

    pub fn has_media(&self) -> bool {
        self.current.is_some()
    }

    pub fn decoded_max_px(&self) -> u32 {
        self.decoded_max_px
    }

    pub fn is_streaming(&self) -> bool {
        self.stream.is_some()
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn is_paused(&self) -> bool {
        !self.visible || !self.window_active || self.reduce_motion
    }

    pub fn is_playing(&self) -> bool {
        self.stream.is_some() && !self.is_paused() && self.anim_task.is_some()
    }

    /// Monotonic generation bumped only when a new media asset is loaded
    /// (not on per-frame animation swaps) for stable GPUI `img().id(...)`.
    pub fn load_generation(&self) -> u64 {
        self.load_generation
    }

    /// Number of animation frame swaps completed for the active asset.
    pub fn frame_ticks(&self) -> u64 {
        self.frame_ticks
    }

    /// Installs a static (or bounded multi-frame) `RenderImage`, retiring any
    /// previous frame cleanly and stopping any active animation stream.
    pub fn set_static(&mut self, image: Arc<RenderImage>, decoded_max_px: u32, cx: &mut App) {
        self.stop_stream();
        self.load_generation = self.load_generation.wrapping_add(1);
        self.frame_ticks = 0;
        self.decoded_max_px = decoded_max_px;
        self.swap_current(image, cx);
    }

    /// Updates a static image in-place (for zoom re-decode of the same asset)
    /// without bumping `load_generation` or dropping visibility state.
    pub fn replace_static_resolution(
        &mut self,
        image: Arc<RenderImage>,
        decoded_max_px: u32,
        cx: &mut App,
    ) {
        self.decoded_max_px = decoded_max_px;
        self.swap_current(image, cx);
    }

    /// Installs a streaming animated image, displays its first frame
    /// immediately, and starts the off-thread playback pump when not paused.
    pub fn set_streaming<V: 'static>(
        &mut self,
        first_frame: MediaFrame,
        source: Box<dyn MediaFrameSource>,
        cx: &mut Context<V>,
        get_mut: fn(&mut V) -> &mut MediaPlayback,
    ) {
        self.stop_stream();
        self.load_generation = self.load_generation.wrapping_add(1);
        self.frame_ticks = 0;
        self.decoded_max_px = first_frame.decoded_max_px;
        self.next_delay = first_frame.delay.max(Duration::from_millis(20));
        self.last_decode_elapsed = Duration::ZERO;
        self.swap_current(first_frame.image, cx);
        self.stream = Some(Arc::new(Mutex::new(source)));
        if !self.is_paused() {
            self.schedule_next_frame(cx, get_mut);
        }
    }

    /// Updates the display decode resolution for future streaming frames.
    pub fn set_target_max_px(&mut self, target_max_px: u32) {
        if let Some(stream) = &self.stream
            && let Ok(mut guard) = stream.lock()
        {
            guard.set_target_max_px(target_max_px);
        }
    }

    /// Called from `ViewerSurface::set_visible`: pauses immediately when hidden
    /// (freeing CPU/timer wakeups) and resumes seamlessly when shown again.
    pub fn set_visible<V: 'static>(
        &mut self,
        visible: bool,
        cx: &mut Context<V>,
        get_mut: fn(&mut V) -> &mut MediaPlayback,
    ) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        self.reconcile_playback(cx, get_mut);
    }

    /// Called from `Render::render` to keep playback aligned with window focus
    /// and OS Reduce Motion settings.
    pub fn sync_render_state<V: 'static>(
        &mut self,
        window_active: bool,
        reduce_motion: bool,
        cx: &mut Context<V>,
        get_mut: fn(&mut V) -> &mut MediaPlayback,
    ) {
        if self.window_active == window_active && self.reduce_motion == reduce_motion {
            return;
        }
        self.window_active = window_active;
        self.reduce_motion = reduce_motion;
        self.reconcile_playback(cx, get_mut);
    }

    /// Releases all GPU textures and cancels any background playback task.
    pub fn clear(&mut self, cx: &mut App) {
        self.stop_stream();
        if let Some(retired) = self.retired.take() {
            cx.drop_image(retired, None);
        }
        if let Some(current) = self.current.take() {
            cx.drop_image(current, None);
        }
        self.decoded_max_px = 0;
        self.frame_ticks = 0;
    }

    fn stop_stream(&mut self) {
        self.anim_generation = self.anim_generation.wrapping_add(1);
        self.anim_task = None;
        self.stream = None;
    }

    fn swap_current(&mut self, next: Arc<RenderImage>, cx: &mut App) {
        if let Some(old_retired) = self.retired.take() {
            cx.drop_image(old_retired, None);
        }
        self.retired = self.current.replace(next);
    }

    fn reconcile_playback<V: 'static>(
        &mut self,
        cx: &mut Context<V>,
        get_mut: fn(&mut V) -> &mut MediaPlayback,
    ) {
        if self.stream.is_none() {
            return;
        }
        if self.is_paused() {
            self.anim_generation = self.anim_generation.wrapping_add(1);
            self.anim_task = None;
        } else if self.anim_task.is_none() {
            self.last_decode_elapsed = Duration::ZERO;
            self.schedule_next_frame(cx, get_mut);
        }
    }

    fn schedule_next_frame<V: 'static>(
        &mut self,
        cx: &mut Context<V>,
        get_mut: fn(&mut V) -> &mut MediaPlayback,
    ) {
        let Some(stream) = self.stream.clone() else {
            return;
        };
        if self.is_paused() {
            return;
        }
        self.anim_generation = self.anim_generation.wrapping_add(1);
        let generation = self.anim_generation;
        let wait = self
            .next_delay
            .saturating_sub(self.last_decode_elapsed)
            .max(Duration::from_millis(16));

        self.anim_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let decoded = cx
                .background_executor()
                .spawn(async move {
                    let started = Instant::now();
                    let frame = stream.lock().ok().and_then(|mut s| s.next_frame());
                    frame.map(|f| (f, started.elapsed()))
                })
                .await;

            let _ = this.update(cx, |view, cx| {
                let playback = get_mut(view);
                if playback.anim_generation != generation {
                    if let Some((frame, _)) = decoded {
                        cx.drop_image(frame.image, None);
                    }
                    return;
                }
                playback.anim_task = None;
                let Some((frame, decode_elapsed)) = decoded else {
                    return;
                };
                if playback.is_paused() {
                    // Preserve frame without dropping stream; resume will continue cleanly.
                    cx.drop_image(frame.image, None);
                    return;
                }
                playback.decoded_max_px = frame.decoded_max_px;
                playback.next_delay = frame.delay.max(Duration::from_millis(20));
                playback.last_decode_elapsed = decode_elapsed;
                playback.frame_ticks = playback.frame_ticks.wrapping_add(1);
                playback.swap_current(frame.image, cx);
                cx.notify();
                playback.schedule_next_frame(cx, get_mut);
            });
        }));
    }
}

#[cfg(test)]
mod component_tests {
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
            host.playback
                .set_streaming(first, Box::new(StubSource { step: 0 }), cx, |v: &mut HostView| {
                    &mut v.playback
                });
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
        assert!(ticks_before_hide >= 1, "expected at least one animation tick");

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
}
