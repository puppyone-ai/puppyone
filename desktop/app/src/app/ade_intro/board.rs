//! Render only this entity on animation frames, leaving the shell idle.
use super::art::{CABLES, DEVICES, SLOT, Stroke, XY};
use crate::ui::components::{Button, ButtonVariant};
use crate::{
    theme,
    ui::{
        appearance::ActiveAppearance,
        layout::with_bounds,
        motion::{cubic_bezier, frozen_time},
    },
};
use gpui::{prelude::*, *};
use std::time::Instant;

const WIDTH: f32 = 960.;
const HEIGHT: f32 = 848.;
const REST: f32 = 6.;
// The last cable pulse fades in from 4.4 to 5.2 seconds.
const REVEAL: f32 = 5.2;
fn action_opacity(t: f32) -> f32 {
    fade(t, REVEAL, 0.4)
}

/// Fit once to the actual pane. A resize changes only the transform, never time.
#[derive(Clone, Copy)]
struct Fit {
    scale: f32,
    offset: XY,
}

impl Fit {
    fn new(width: f32, height: f32) -> Self {
        let scale = (width / WIDTH).min(height / HEIGHT);
        Self {
            scale,
            offset: [
                (width - WIDTH * scale) * 0.5,
                (height - HEIGHT * scale) * 0.5,
            ],
        }
    }

    fn point(self, [x, y]: XY) -> Point<Pixels> {
        point(
            px(self.offset[0] + x * self.scale),
            px(self.offset[1] + y * self.scale),
        )
    }
}

fn ramp(t: f32, delay: f32, duration: f32, curve: [f32; 4]) -> f32 {
    if t <= delay {
        return 0.;
    }
    if t >= delay + duration {
        return 1.;
    }
    let [a, b, c, d] = curve;
    cubic_bezier(a, b, c, d, (t - delay) / duration)
}

fn draw(t: f32, delay: f32, duration: f32) -> f32 {
    ramp(t, delay, duration, [0.65, 0., 0.25, 1.])
}

fn fade(t: f32, delay: f32, duration: f32) -> f32 {
    ramp(t, delay, duration, [0.25, 0.1, 0.25, 1.])
}

fn alternate(t: f32, period: f32) -> f32 {
    1. - (t.rem_euclid(period) * 2. / period - 1.).abs()
}

fn lift(t: f32, i: usize) -> f32 {
    -5. * cubic_bezier(0.45, 0., 0.55, 1., alternate(t + i as f32 * 0.37, 3.))
}

struct Pulse {
    cable: usize,
    duration: f32,
    delay: f32,
    reverse: bool,
    bright: bool,
}

impl Pulse {
    fn position(&self, t: f32) -> XY {
        // Motion runs from scene time zero underneath the opacity reveal.
        let phase = t / self.duration;
        let progress = if self.reverse {
            1. - (phase - 0.5).rem_euclid(1.)
        } else {
            phase.fract()
        };
        let cable = &CABLES[self.cable];
        cable.at(progress * cable.length()).1
    }
}

const PULSES: [Pulse; 8] = [
    Pulse {
        cable: 0,
        duration: 3.2,
        delay: 2.8,
        reverse: false,
        bright: true,
    },
    Pulse {
        cable: 0,
        duration: 4.1,
        delay: 3.6,
        reverse: true,
        bright: true,
    },
    Pulse {
        cable: 3,
        duration: 2.6,
        delay: 3.,
        reverse: false,
        bright: true,
    },
    Pulse {
        cable: 3,
        duration: 3.4,
        delay: 3.9,
        reverse: true,
        bright: false,
    },
    Pulse {
        cable: 1,
        duration: 3.8,
        delay: 3.2,
        reverse: false,
        bright: false,
    },
    Pulse {
        cable: 1,
        duration: 4.6,
        delay: 4.2,
        reverse: true,
        bright: false,
    },
    Pulse {
        cable: 2,
        duration: 2.4,
        delay: 3.4,
        reverse: false,
        bright: false,
    },
    Pulse {
        cable: 2,
        duration: 3.6,
        delay: 4.4,
        reverse: true,
        bright: false,
    },
];

struct Painter<'w> {
    window: &'w mut Window,
    fit: Fit,
    paper: Rgba,
    foreground: Rgba,
}

impl Painter<'_> {
    // Contrast relative to the source board's 22..250 grayscale range.
    // The default dark theme reproduces those values exactly. Other themes
    // retain the same contrast steps using their own text and canvas.
    fn ink(&self, level: f32) -> Rgba {
        theme::mix(self.foreground, self.paper, (level - 22.) / 228.)
    }

    fn disk(&mut self, at: XY, radius: f32, color: Rgba) {
        let center = self.fit.point(at);
        let r = px(radius * self.fit.scale);
        self.window.paint_quad(
            fill(
                Bounds::new(center - point(r, r), size(r * 2., r * 2.)),
                color,
            )
            .corner_radii(r),
        );
    }

    fn stroke(&mut self, path: &Stroke, width: f32, color: Rgba, fraction: f32, dashed: bool) {
        if fraction <= 0. || color.a <= 0. {
            return;
        }
        let mut pen = PathBuilder::stroke(px(width * self.fit.scale));
        let start = path.points[0];
        pen.move_to(self.fit.point(start));
        let (i, end) = path.at(path.length() * fraction);
        for &p in &path.points[1..i] {
            pen.line_to(self.fit.point(p));
        }
        pen.line_to(self.fit.point(end));
        if dashed {
            pen = pen.dash_array(&[px(3. * self.fit.scale), px(5. * self.fit.scale)]);
        }
        if let Ok(line) = pen.build() {
            self.window.paint_path(line, color);
        }
        if !dashed && width == 1.25 && start != end {
            self.disk(start, width / 2., color);
            self.disk(end, width / 2., color);
        }
    }

    fn paint(&mut self, t: f32) {
        let grid = self.ink(35.);
        for x in (12..960).step_by(24) {
            for y in (12..848).step_by(24) {
                self.disk([x as f32, y as f32], 1., grid);
            }
        }
        let wire = self.ink(58.);
        let hot = self.ink(154.);
        let faint = self.ink(74.);
        let device = self.ink(207.);
        for (i, delay) in [1.6, 1.8, 2., 2.1].into_iter().enumerate() {
            let ink = if i == 0 || i == 3 { hot } else { wire };
            self.stroke(&CABLES[i], 1.2, ink, draw(t, delay, 1.6), false);
        }
        self.stroke(
            &CABLES[4],
            1.2,
            theme::alpha(faint, fade(t, 2.4, 1.)),
            1.,
            true,
        );
        for hardware in DEVICES.iter() {
            let progress = draw(t, hardware.delay, 1.8);
            for part in &hardware.paths {
                self.stroke(part, 1.25, device, progress, false);
            }
        }
        let slot = fade(t, 2.6, 0.8);
        self.stroke(&SLOT, 1., theme::alpha(faint, slot), 1., true);
        let plus = theme::alpha(self.ink(138.), slot);
        self.line([150., 590.], [150., 610.], 1.2, plus);
        self.line([140., 600.], [160., 600.], 1.2, plus);
        let code = theme::alpha(hot, fade(t, 2.2, 0.8));
        for (y, from, to, duration) in [
            (290., 30., 52., 3.),
            (302., 48., 20., 2.4),
            (314., 10., 44., 3.6),
        ] {
            let w = from + (to - from) * alternate(t, duration);
            self.line([292., y], [292. + w, y], 1.4, code);
        }
        for pulse in PULSES.iter() {
            let opacity = fade(t, pulse.delay, 0.8);
            if opacity > 0. {
                let (color, radius) = if pulse.bright {
                    (self.ink(242.), 2.4)
                } else {
                    (hot, 2.)
                };
                self.disk(pulse.position(t), radius, theme::alpha(color, opacity));
            }
        }
    }

    fn line(&mut self, start: XY, end: XY, width: f32, color: Rgba) {
        if color.a <= 0. {
            return;
        }
        let mut pen = PathBuilder::stroke(px(width * self.fit.scale));
        pen.move_to(self.fit.point(start));
        pen.line_to(self.fit.point(end));
        if let Ok(line) = pen.build() {
            self.window.paint_path(line, color);
        }
    }
}

pub(in crate::app) struct Board {
    start: Option<Instant>,
    ready: bool,
}

pub(super) struct GetStarted;
impl EventEmitter<GetStarted> for Board {}

impl Board {
    pub(super) fn new() -> Self {
        Self {
            start: None,
            ready: false,
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.ready
    }
}

impl Render for Board {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let (dark, paper, foreground) = (palette.dark, palette.canvas, palette.text);
        let t = if cx.reduce_motion() {
            REST
        } else if let Some(t) = frozen_time() {
            t * REST
        } else {
            window.request_animation_frame();
            self.start
                .get_or_insert_with(Instant::now)
                .elapsed()
                .as_secs_f32()
        };
        let opacity = action_opacity(t);
        self.ready = opacity > 0.;
        let start = cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(GetStarted));
        with_bounds("ade-onboarding-art", move |bounds, _, _| {
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let fit = Fit::new(w, h);
            let mut panel = div()
                .relative()
                .w(px(w))
                .h(px(h))
                .overflow_hidden()
                .debug_selector(|| "ade-onboarding-board".into());
            if w < 160. || h < 100. {
                return panel.into_any_element();
            }
            panel = panel.child(
                canvas(
                    |_, _, _| (),
                    move |area, _, window, _| {
                        let mut fit = fit;
                        fit.offset[0] += f32::from(area.origin.x);
                        fit.offset[1] += f32::from(area.origin.y);
                        Painter {
                            window,
                            fit,
                            paper,
                            foreground,
                        }
                        .paint(t);
                    },
                )
                .size_full(),
            );

            let claude = "agents/claude-code.svg";
            let codex = if dark {
                "agents/codex-dark.png"
            } else {
                "agents/codex-light.png"
            };
            let cursor = if dark {
                "agents/cursor-dark.svg"
            } else {
                "agents/cursor.svg"
            };
            let antigravity = "agents/acp/antigravity/icon.svg";
            let gemini = "agents/gemini.svg";
            // Only the 20 × 20 artwork floats. No backing plates or outlines.
            for (x, y, delay, logos) in [
                (325., 222., 2.3, &[claude, codex, antigravity][..]),
                (700., 72., 2.6, &[cursor, gemini][..]),
                (705., 692., 2.9, &[codex, claude][..]),
            ] {
                for (i, &src) in logos.iter().enumerate() {
                    let at = fit.point([
                        x + (i as f32 - (logos.len() - 1) as f32 / 2.) * 40. - 10.,
                        y + lift(t, i) - 10.,
                    ]);
                    panel = panel.child(
                        div()
                            .absolute()
                            .left(at.x)
                            .top(at.y)
                            .size(px(20. * fit.scale))
                            .opacity(fade(t, delay + i as f32 * 0.12, 0.8))
                            .child(
                                img(SharedString::from(src))
                                    .size_full()
                                    .object_fit(ObjectFit::Contain),
                            ),
                    );
                }
            }
            // Reserve the same geometry from frame zero. Only mount the
            // action once it is visible, so early clicks cannot skip the art.
            if opacity > 0. {
                let center = f32::from(fit.point([480., 780.]).y).min(h - 34.);
                panel = panel.child(
                    div()
                        .absolute()
                        .top(px(center - 20.))
                        .left_0()
                        .w_full()
                        .flex()
                        .justify_center()
                        .opacity(opacity)
                        .child(
                            Button::new("ade-get-started")
                                .debug_selector(|| "ade-get-started".into())
                                .variant(ButtonVariant::Solid)
                                .label(crate::localization::t("ade.onboarding.getStarted"))
                                .h(px(40.))
                                .min_w(px(148.))
                                .on_click(start),
                        ),
                );
            }
            panel.into_any_element()
        })
        .size_full()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/ade_intro.rs"]
mod unit_tests;
