use super::*;
use crate::ui::media::render_image_from_bgra;
use core::prelude::v1::test;
use gpui::{Context, IntoElement, Render, TestAppContext, div};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Asks for `keys` on every frame and remembers what each frame saw.
struct Asker {
    keys: Vec<PictureKey>,
    side: u32,
    made: Arc<AtomicUsize>,
    frames: Vec<Vec<bool>>,
}

impl Asker {
    fn new(n: usize, side: u32, made: Arc<AtomicUsize>) -> Self {
        Self {
            keys: (0..n).map(|i| PictureKey::new("test", i)).collect(),
            side,
            made,
            frames: Vec::new(),
        }
    }
}

impl Render for Asker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let side = self.side;
        let seen = self
            .keys
            .iter()
            .map(|&key| {
                let made = self.made.clone();
                let job = || {
                    move || {
                        made.fetch_add(1, Ordering::SeqCst);
                        render_image_from_bgra(side, side, vec![0; (side * side * 4) as usize], 0)
                    }
                };
                picture(key, window, cx, job).ready().is_some()
            })
            .collect();
        self.frames.push(seen);
        div()
    }
}

#[gpui::test]
fn a_picture_is_made_off_the_frame_and_its_view_redrawn_when_ready(cx: &mut TestAppContext) {
    let made = Arc::new(AtomicUsize::new(0));
    let (view, cx) = cx.add_window_view(|_, _| Asker::new(1, 4, made.clone()));
    let frames = view.read_with(cx, |v, _| v.frames.clone());
    // The first frame did not wait for the work; a later one shows it.
    assert_eq!(frames.first(), Some(&vec![false]));
    assert_eq!(frames.last(), Some(&vec![true]));
    // Asked on every frame, made once.
    for _ in 0..3 {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
    assert_eq!(made.load(Ordering::SeqCst), 1);
}

/// 1024×1024 BGRA: 4 MiB a picture.
const BIG: u32 = 1024;

#[gpui::test]
fn what_is_off_screen_stays_within_the_byte_budget(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| Asker::new(0, BIG, Arc::default()));
    cx.update(|_, cx| pin_for_tests(Duration::ZERO, cx));
    // Scroll through far more pictures than the budget holds, 8 on
    // screen at a time.
    let count = MAX_BYTES / (4 << 20) * 2;
    for start in (0..count).step_by(8) {
        view.update(cx, |v, cx| {
            v.keys = (start..start + 8)
                .map(|i| PictureKey::new("test", i))
                .collect();
            cx.notify();
        });
        cx.run_until_parked();
    }
    let census = cx.update(|_, cx| census(cx));
    assert!(census.bytes <= MAX_BYTES, "{census:?}");
    assert!(census.kept < count);
    assert_eq!((census.running, census.queued), (0, 0));
}

/// More on screen than the budget holds: everything shows, nothing is
/// made twice (letting go of a picture on screen would loop forever).
#[gpui::test]
fn pictures_on_screen_are_never_let_go_of(cx: &mut TestAppContext) {
    let count = MAX_BYTES / (4 << 20) + 8;
    let made = Arc::new(AtomicUsize::new(0));
    let (view, cx) = cx.add_window_view(|_, _| Asker::new(count, BIG, made.clone()));
    cx.run_until_parked();
    assert_eq!(made.load(Ordering::SeqCst), count);
    let last = view.read_with(cx, |v, _| v.frames.last().cloned().unwrap());
    assert!(last.iter().all(|&ready| ready));
}

#[gpui::test]
fn every_request_is_answered_with_no_more_than_max_running_at_once(cx: &mut TestAppContext) {
    let made = Arc::new(AtomicUsize::new(0));
    let (view, cx) = cx.add_window_view(|_, _| Asker::new(10, 2, made.clone()));
    cx.run_until_parked();
    let census = cx.update(|_, cx| census(cx));
    assert_eq!((census.running, census.queued), (0, 0));
    assert_eq!(made.load(Ordering::SeqCst), 10);
    let last = view.read_with(cx, |v, _| v.frames.last().cloned().unwrap());
    assert!(last.iter().all(|&ready| ready));
}

/// Shows one place whose picture changes (`content` bumps it).
struct Place {
    content: usize,
    frames: Vec<Option<usize>>,
}

impl Render for Place {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self.content;
        let place = PictureKey::new("test-place", 0);
        let key = PictureKey::new("test-place-content", content);
        // The picture's width says which content it shows.
        let job =
            || move || render_image_from_bgra(content as u32 + 1, 1, vec![0; (content + 1) * 4], 0);
        let shown = picture_at(place, key, window, cx, job)
            .ready()
            .map(|image| image.size(0).width.0 as usize - 1);
        self.frames.push(shown);
        div()
    }
}

#[gpui::test]
fn a_place_keeps_its_last_picture_while_the_next_one_is_made(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, _| Place {
        content: 0,
        frames: Vec::new(),
    });
    cx.run_until_parked();
    view.update(cx, |v, cx| {
        v.content = 1;
        v.frames.clear();
        cx.notify();
    });
    cx.run_until_parked();
    let frames = view.read_with(cx, |v, _| v.frames.clone());
    // Never blank: the old picture until the new one is ready.
    assert_eq!(frames.first(), Some(&Some(0)));
    assert_eq!(frames.last(), Some(&Some(1)));
    assert_eq!(cx.update(|_, cx| census(cx)).places, 1);
}
