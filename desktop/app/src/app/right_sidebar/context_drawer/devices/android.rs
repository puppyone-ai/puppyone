//! The Android surface owns one pinned preview. Read and write in order,
//! never accumulate a backlog of frames or replay inputs after reconnect.
use crate::{
    features::{
        computers::{PreviewTarget, android_error},
        settings::PreferencesStore,
    },
    localization::t as tr,
    platform::{
        attached_devices::adb::{Bridge, Error, Gesture, Session},
        views::screen::{self, ScreenSurface},
    },
    theme,
    ui::{
        appearance::ActiveAppearance,
        components::{Button, IconButton, Spinner},
    },
};
use gpui::{prelude::*, *};
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use po_client::application::computers::attached_devices::Source;
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

type Pixel = (u32, u32);
struct Input {
    gesture: Gesture,
    dims: Pixel,
    at: Instant,
}

pub(super) struct Preview {
    target: PreviewTarget,
    prefs: Entity<PreferencesStore>,
    task: Option<Task<()>>,
    cancel: Arc<AtomicBool>,
    frame: Option<ScreenSurface>,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    down: Option<(Pixel, Instant)>,
    pending: Option<Input>,
    issue: Option<Error>,
    updated: Option<Instant>,
    last_scroll: Option<Instant>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release)
    }
}
impl Preview {
    pub(super) fn new(
        target: PreviewTarget,
        prefs: Entity<PreferencesStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut s = Self {
            target,
            prefs,
            task: None,
            cancel: Arc::default(),
            frame: None,
            bounds: Rc::default(),
            down: None,
            pending: None,
            issue: None,
            updated: None,
            last_scroll: None,
        };
        s.start(cx);
        s
    }
    pub(super) fn stop(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Release);
        self.task = None;
        self.clear(cx);
    }
    fn clear(&mut self, cx: &mut Context<Self>) {
        if let Some(frame) = self.frame.take() {
            frame.drop_gpu_resources(cx)
        }
        self.down = None;
        self.pending = None;
        self.updated = None;
        self.bounds.set(None);
        cx.notify();
    }
    fn start(&mut self, cx: &mut Context<Self>) {
        let Source::Adb(binding) = self.target.source else {
            return;
        };
        if !self.target.valid(&self.prefs, cx) {
            return;
        }
        self.stop(cx);
        self.issue = None;
        self.cancel = Arc::default();
        let cancel = self.cancel.clone();
        self.task = Some(cx.spawn(async move |this, cx| {
            let mut pinned: Option<Session> = None;
            loop {
                let Some(input) = this
                    .update(cx, |s, cx| {
                        if !s.target.valid(&s.prefs, cx) || !Arc::ptr_eq(&s.cancel, &cancel) {
                            s.clear(cx);
                            return None;
                        }
                        Some(
                            s.pending
                                .take()
                                .filter(|i| i.at.elapsed() < Duration::from_millis(900)),
                        )
                    })
                    .ok()
                    .flatten()
                else {
                    break;
                };
                let flag = cancel.clone();
                let result: Result<_, Error> = cx
                    .background_executor()
                    .spawn(async move {
                        let mut session = match pinned {
                            Some(s) => s,
                            None => Session::open(Bridge::locate()?, binding, &flag)?,
                        };
                        if let Some(input) = input {
                            session.send(input.gesture, input.dims, &flag)?;
                        }
                        let png = session.capture(&flag)?;
                        let frame = ScreenSurface::from_png(&png).ok_or(Error::Capture)?;
                        Ok((session, frame))
                    })
                    .await;
                let Ok((session, frame)) = result else {
                    let _ = this.update(cx, |s, cx| {
                        if Arc::ptr_eq(&s.cancel, &cancel) {
                            s.clear(cx);
                            s.issue = result.err();
                        }
                    });
                    break;
                };
                pinned = Some(session);
                let Ok(true) = this.update(cx, |s, cx| {
                    if !Arc::ptr_eq(&s.cancel, &cancel) || !s.target.valid(&s.prefs, cx) {
                        s.clear(cx);
                        return false;
                    }
                    if let Some(old) = s.frame.replace(frame) {
                        if s.frame.as_ref().map(ScreenSurface::dims) != Some(old.dims()) {
                            s.down = None;
                            s.pending = None;
                            s.bounds.set(None);
                        }
                        old.drop_gpu_resources(cx);
                    }
                    s.updated = Some(Instant::now());
                    cx.notify();
                    true
                }) else {
                    break;
                };
                cx.background_executor()
                    .timer(Duration::from_millis(45))
                    .await;
            }
        }));
    }
    fn queue(&mut self, gesture: Gesture, cx: &mut Context<Self>) {
        if self.pending.is_some()
            || !self.target.valid(&self.prefs, cx)
            || !self
                .updated
                .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        if let Some(frame) = &self.frame {
            self.pending = Some(Input {
                gesture,
                dims: frame.dims(),
                at: Instant::now(),
            });
            cx.stop_propagation();
        }
    }
    fn point(&self, p: Point<Pixels>) -> Option<Pixel> {
        let dims = self.frame.as_ref()?.dims();
        let shown = screen::contain(self.bounds.get()?, dims)?;
        if !shown.contains(&p) {
            return None;
        }
        let x = f32::from(p.x - shown.left()) / f32::from(shown.size.width);
        let y = f32::from(p.y - shown.top()) / f32::from(shown.size.height);
        Some((
            ((x * dims.0 as f32) as u32).min(dims.0 - 1),
            ((y * dims.1 as f32) as u32).min(dims.1 - 1),
        ))
    }
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = cx.palette();
        let spacing = theme::visuals::spacing();
        let panel = h_flex()
            .size_full()
            .min_h_0()
            .items_center()
            .justify_center()
            .p(px(spacing.tight))
            .gap(px(spacing.tight))
            .bg(t.auxiliary());
        if !self.target.valid(&self.prefs, cx) {
            return panel.into_any_element();
        }
        if let Some(reason) = self.issue {
            return panel
                .child(
                    v_flex()
                        .items_center()
                        .gap(px(spacing.content))
                        .text_color(t.muted)
                        .child(tr(android_error(reason)))
                        .child(
                            Button::new("android-retry")
                                .label(tr("ade.iphone.retry"))
                                .on_click(cx.listener(|s, _, _, cx| s.start(cx))),
                        ),
                )
                .into_any_element();
        }
        let Some(frame) = &self.frame else {
            return panel
                .child(Spinner::new("android-opening", t.border_strong, t.muted))
                .into_any_element();
        };
        let holder = self.bounds.clone();
        let screen = div()
            .id("android-preview")
            .debug_selector(|| "android-preview".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            .cursor(theme::clickable_cursor())
            .child(frame.paint_contained(10.).size_full())
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, _, _| holder.set(Some(bounds)),
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, _, cx| {
                    s.down = s.point(e.position).map(|p| (p, Instant::now()));
                    if s.down.is_some() {
                        cx.stop_propagation()
                    }
                }),
            )
            .on_mouse_up_out(MouseButton::Left, cx.listener(|s, _, _, _| s.down = None))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, e: &MouseUpEvent, _, cx| {
                    if let Some((start, at)) = s.down.take()
                        && let Some(end) = s.point(e.position)
                    {
                        let ms = at.elapsed().as_millis().min(1500) as u32;
                        let near = start.0.abs_diff(end.0) < 10 && start.1.abs_diff(end.1) < 10;
                        let action = if near && ms < 450 {
                            Gesture::Tap(end.0, end.1)
                        } else {
                            Gesture::Swipe { start, end, ms }
                        };
                        s.queue(action, cx);
                    }
                }),
            )
            .on_scroll_wheel(cx.listener(|s, e: &ScrollWheelEvent, _, cx| {
                let Some((x, y)) = s.point(e.position) else {
                    return;
                };
                cx.stop_propagation();
                if s.last_scroll
                    .is_some_and(|t| t.elapsed() < Duration::from_millis(180))
                {
                    return;
                }
                let Some((w, h)) = s.frame.as_ref().map(ScreenSurface::dims) else {
                    return;
                };
                let delta = e.delta.pixel_delta(px(32.));
                let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
                if dx.abs().max(dy.abs()) < 1. {
                    return;
                }
                let (start, end) = if dx.abs() > dy.abs() {
                    let a = (w / 4, y);
                    let b = (w * 3 / 4, y);
                    if dx > 0. { (a, b) } else { (b, a) }
                } else {
                    let a = (x, h / 4);
                    let b = (x, h * 3 / 4);
                    if dy > 0. { (a, b) } else { (b, a) }
                };
                s.last_scroll = Some(Instant::now());
                s.queue(
                    Gesture::Swipe {
                        start,
                        end,
                        ms: 200,
                    },
                    cx,
                );
            }));
        let mut nav = v_flex().flex_none().gap(px(spacing.normal)).items_center();
        for (id, icon, label, action) in [
            (
                "android-back",
                "chevron-left",
                "ade.files.back",
                Gesture::Back,
            ),
            ("android-home", "house", "ade.iphone.home", Gesture::Home),
            (
                "android-overview",
                "layers",
                "ade.iphone.switcher",
                Gesture::Overview,
            ),
        ] {
            nav = nav.child(
                IconButton::new(id, icon)
                    .debug_selector(move || id.into())
                    .small()
                    .color(t.muted)
                    .label(tr(label))
                    .on_click(cx.listener(move |s, _, _, cx| s.queue(action, cx))),
            );
        }
        panel.child(screen).child(nav).into_any_element()
    }
}
