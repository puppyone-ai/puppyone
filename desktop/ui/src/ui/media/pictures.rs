//! The app's pictures: the one owner of every picture the app decodes or
//! draws itself (attachment cards, chat images, liveries, …).
//!
//! - **Never on the foreground thread.** A missing picture is made by the
//!   job its caller hands in, on the background executor; the views that
//!   asked for it are notified when it is ready, and meanwhile they show
//!   [`Picture::Pending`] (or a picture they already have).
//! - **Bounded.** One byte budget for the whole app, least recently used
//!   first out. A picture used within [`PINNED_FOR`] is never let go of
//!   (it is on screen; letting it go would only make it again, forever), so
//!   the budget bounds what is off screen. At most [`MAX_RUNNING`] jobs run
//!   at once, the newest request first (the one most likely on screen).
//! - **Owned.** GPUI keeps a painted `RenderImage` in the window's atlas until
//!   `drop_image`, and dropping the `Arc` frees only the CPU copy. Every
//!   picture the store lets go of is handed back to GPUI.
//!
//! Pictures that stream (a remote screen, an animated image) or that one
//! view owns for its lifetime (a PDF page, the image viewer) keep their own
//! owner (`MediaPlayback`, the viewers); everything else asks here.
use gpui::{App, EntityId, Global, RenderImage, Window};
use std::{
    collections::{HashMap, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
    time::{Duration, Instant},
};

/// What every kept picture may weigh together (CPU copy; the atlas holds a
/// second copy of the ones on screen).
pub const MAX_BYTES: usize = 128 * 1024 * 1024;
const MAX_ENTRIES: usize = 1024;
/// Jobs running at once: decoding is CPU-bound, and the rest of the app
/// (shaping, Agent hosts, Git) shares the cores.
pub const MAX_RUNNING: usize = 2;
/// Requests waiting beyond this are dropped oldest first; their views are
/// told, and ask again if the picture is still on screen.
const MAX_QUEUED: usize = 64;
/// What a picture that could not be made weighs in the budget.
const MISSING_BYTES: usize = 64;
/// A picture used this recently is on screen and is never let go of.
pub const PINNED_FOR: Duration = Duration::from_secs(2);

/// A picture as a view sees it this frame.
#[derive(Clone)]
pub enum Picture {
    /// Being made; the view is notified when it is ready.
    Pending,
    Ready(Arc<RenderImage>),
    /// Its job made nothing (unreadable, undecodable, too large).
    Missing,
}

impl Picture {
    pub fn ready(&self) -> Option<&Arc<RenderImage>> {
        match self {
            Self::Ready(image) => Some(image),
            Self::Pending | Self::Missing => None,
        }
    }
}

/// Names one picture: what kind of picture it is and what identifies its
/// content (a path and size, an attachment id, a content hash, …). Two
/// requests with the same key share one picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PictureKey(u64);

impl PictureKey {
    pub fn new(kind: &'static str, identity: impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        kind.hash(&mut hasher);
        identity.hash(&mut hasher);
        Self(hasher.finish())
    }
}

/// Makes one picture, off the foreground thread.
type Job = Box<dyn FnOnce() -> Option<Arc<RenderImage>> + Send>;

#[derive(Clone)]
enum Kept {
    Ready(Arc<RenderImage>),
    Missing,
}

struct Entry {
    kept: Kept,
    bytes: usize,
    used: Instant,
}

struct Pictures {
    kept: HashMap<PictureKey, Entry>,
    bytes: usize,
    pinned_for: Duration,
    /// Views waiting for each picture being made or queued.
    waiting: HashMap<PictureKey, Vec<EntityId>>,
    queue: VecDeque<(PictureKey, Job)>,
    running: usize,
    /// The last picture made for each place (see [`picture_at`]); a place
    /// is forgotten with its picture.
    places: HashMap<PictureKey, PictureKey>,
}

impl Global for Pictures {}

impl Pictures {
    fn new() -> Self {
        Self {
            kept: HashMap::new(),
            bytes: 0,
            pinned_for: PINNED_FOR,
            waiting: HashMap::new(),
            queue: VecDeque::new(),
            running: 0,
            places: HashMap::new(),
        }
    }

    fn get(&mut self, key: &PictureKey) -> Option<Kept> {
        let entry = self.kept.get_mut(key)?;
        entry.used = Instant::now();
        Some(entry.kept.clone())
    }

    fn remove(&mut self, key: &PictureKey) -> Option<Kept> {
        let entry = self.kept.remove(key)?;
        self.bytes -= entry.bytes;
        self.places.retain(|_, shown| shown != key);
        Some(entry.kept)
    }

    /// Keeps `kept` and lets go of the least recently used pictures not on
    /// screen until the store is within budget; returns them.
    fn insert(&mut self, key: PictureKey, kept: Kept, bytes: usize) -> Vec<Arc<RenderImage>> {
        let mut gone: Vec<_> = self.remove(&key).into_iter().collect();
        let now = Instant::now();
        self.kept.insert(
            key,
            Entry {
                kept,
                bytes,
                used: now,
            },
        );
        self.bytes += bytes;
        while self.bytes > MAX_BYTES || self.kept.len() > MAX_ENTRIES {
            let oldest = self
                .kept
                .iter()
                .filter(|(k, e)| **k != key && now.duration_since(e.used) >= self.pinned_for)
                .min_by_key(|(_, e)| e.used)
                .map(|(k, _)| *k);
            let Some(oldest) = oldest else {
                break;
            };
            gone.extend(self.remove(&oldest));
        }
        gone.into_iter()
            .filter_map(|kept| match kept {
                Kept::Ready(image) => Some(image),
                Kept::Missing => None,
            })
            .collect()
    }
}

fn store(cx: &mut App) -> &mut Pictures {
    if !cx.has_global::<Pictures>() {
        cx.set_global(Pictures::new());
    }
    cx.global_mut::<Pictures>()
}

/// The picture for `key`. When there is none yet, `job` is asked for the
/// work that makes it (so a caller builds that work only when it is needed);
/// the work runs in the background and the view being drawn is notified when
/// it is done.
pub fn picture<W>(
    key: PictureKey,
    window: &mut Window,
    cx: &mut App,
    job: impl FnOnce() -> W,
) -> Picture
where
    W: FnOnce() -> Option<Arc<RenderImage>> + Send + 'static,
{
    let view = window.current_view();
    let pictures = store(cx);
    match pictures.get(&key) {
        Some(Kept::Ready(image)) => return Picture::Ready(image),
        Some(Kept::Missing) => return Picture::Missing,
        None => {}
    }
    let first = !pictures.waiting.contains_key(&key);
    let views = pictures.waiting.entry(key).or_default();
    if !views.contains(&view) {
        views.push(view);
    }
    if first {
        pictures.queue.push_back((key, Box::new(job())));
        let dropped = if pictures.queue.len() > MAX_QUEUED {
            pictures.queue.pop_front().map(|(dropped, _)| dropped)
        } else {
            None
        };
        if let Some(dropped) = dropped {
            let views = pictures.waiting.remove(&dropped).unwrap_or_default();
            cx.defer(move |cx| views.into_iter().for_each(|view| cx.notify(view)));
        }
        pump(cx);
    }
    Picture::Pending
}

/// Like [`picture`] for a picture shown at one `place` whose content keeps
/// changing (a livery while its card is resized, an image while its message
/// streams): while the new picture is made, the last one made for `place` is
/// shown instead of nothing.
pub fn picture_at<W>(
    place: PictureKey,
    key: PictureKey,
    window: &mut Window,
    cx: &mut App,
    job: impl FnOnce() -> W,
) -> Picture
where
    W: FnOnce() -> Option<Arc<RenderImage>> + Send + 'static,
{
    let found = picture(key, window, cx, job);
    let pictures = store(cx);
    match found {
        Picture::Ready(_) => {
            pictures.places.insert(place, key);
            found
        }
        Picture::Pending => match pictures.places.get(&place).copied() {
            Some(last) => match pictures.get(&last) {
                Some(Kept::Ready(image)) => Picture::Ready(image),
                _ => Picture::Pending,
            },
            None => Picture::Pending,
        },
        Picture::Missing => Picture::Missing,
    }
}

/// The picture for `key` if it is ready; never starts any work.
pub fn peek(key: PictureKey, cx: &mut App) -> Option<Arc<RenderImage>> {
    match store(cx).get(&key) {
        Some(Kept::Ready(image)) => Some(image),
        _ => None,
    }
}

/// Lets go of the picture for `key` (its content changed): the next request
/// makes it again.
pub fn forget(key: PictureKey, cx: &mut App) {
    if let Some(Kept::Ready(image)) = store(cx).remove(&key) {
        release(image, cx);
    }
}

/// Starts the newest queued jobs while fewer than [`MAX_RUNNING`] run.
fn pump(cx: &mut App) {
    loop {
        let pictures = store(cx);
        if pictures.running >= MAX_RUNNING {
            return;
        }
        let Some((key, job)) = pictures.queue.pop_back() else {
            return;
        };
        pictures.running += 1;
        cx.spawn(async move |cx| {
            let made = cx.background_executor().spawn(async move { job() }).await;
            cx.update(|cx| finish(key, made, cx));
        })
        .detach();
    }
}

fn finish(key: PictureKey, made: Option<Arc<RenderImage>>, cx: &mut App) {
    let pictures = store(cx);
    pictures.running = pictures.running.saturating_sub(1);
    let (kept, bytes) = match made {
        Some(image) => {
            let bytes = image_bytes(&image);
            (Kept::Ready(image), bytes)
        }
        None => (Kept::Missing, MISSING_BYTES),
    };
    let gone = pictures.insert(key, kept, bytes);
    let views = pictures.waiting.remove(&key).unwrap_or_default();
    for image in gone {
        release(image, cx);
    }
    for view in views {
        cx.notify(view);
    }
    pump(cx);
}

/// Hands a picture back to GPUI in every window. Called between frames
/// (from finished jobs or event handlers), when no window is being drawn.
fn release(image: Arc<RenderImage>, cx: &mut App) {
    cx.drop_image(image, None);
}

fn image_bytes(image: &RenderImage) -> usize {
    (0..image.frame_count())
        .filter_map(|frame| image.as_bytes(frame).map(<[u8]>::len))
        .sum::<usize>()
        .max(1)
}

/// What the store holds now (tests and diagnostics).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Census {
    pub kept: usize,
    pub bytes: usize,
    pub running: usize,
    pub queued: usize,
    pub places: usize,
}

pub fn census(cx: &mut App) -> Census {
    let pictures = store(cx);
    Census {
        kept: pictures.kept.len(),
        bytes: pictures.bytes,
        running: pictures.running,
        queued: pictures.queue.len(),
        places: pictures.places.len(),
    }
}

/// Tests: how long a used picture stays pinned.
#[cfg(any(test, feature = "test-support"))]
pub fn pin_for_tests(pinned_for: Duration, cx: &mut App) {
    store(cx).pinned_for = pinned_for;
}

#[cfg(test)]
mod component_tests {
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
                            render_image_from_bgra(
                                side,
                                side,
                                vec![0; (side * side * 4) as usize],
                                0,
                            )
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
            let job = || {
                move || render_image_from_bgra(content as u32 + 1, 1, vec![0; (content + 1) * 4], 0)
            };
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
}
