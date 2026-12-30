//! A short-lived, non-interactive reveal above the entire workbench. Never
//! capture the previous workspace or keep its views mounted for animation.
use super::*;
use crate::features::cloud::{OrganizationSwitched, global_machines};
use std::time::Instant;

pub(super) struct Reveal {
    started: Option<Instant>,
}

impl Reveal {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let organizations = global_machines(cx);
        cx.subscribe(&organizations, |s, _, _: &OrganizationSwitched, cx| {
            s.started = (!cx.reduce_motion()).then(Instant::now);
            cx.notify();
        })
        .detach();
        Self { started: None }
    }
}

impl Render for Reveal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(started) = self.started else {
            return Empty.into_any_element();
        };
        let progress = started.elapsed().as_secs_f32() / 0.78;
        if progress >= 1. || cx.reduce_motion() {
            self.started = None;
            return Empty.into_any_element();
        }
        let palette = cx.palette();
        let (paper, dark) = (palette.canvas, palette.dark);
        window.request_animation_frame();
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| paint(bounds, progress, paper, dark, window),
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
}

// Independent waves at several scales keep the front uneven without flicker.
// The same curve drives the Web workbench.
fn edge(x: f32, height: f32, t: f32) -> f32 {
    let travel = t + 0.2 * t * (1. - t);
    let phase = t * 9.;
    let noise = (x * 0.021 - phase * 0.56).sin() + 0.65 * (x * 0.047 + phase).sin();
    let heat =
        (0.56 * (x * 0.093 + noise + phase).sin() + 0.44 * (x * 0.167 - phase * 1.6).sin()).max(0.);
    height + 78. - (height + 156.) * travel
        + 17. * (x * 0.008 + phase * 0.37 + 0.28 * noise).sin()
        + 8. * noise
        + 3. * (x * 0.074 + noise).sin()
        + 1.6 * (x * 0.49 - phase * 2.).sin()
        - 19. * heat.powi(3)
}

fn paint(bounds: Bounds<Pixels>, t: f32, paper: Rgba, dark: bool, window: &mut Window) {
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let at = |x, y| point(bounds.left() + px(x), bounds.top() + px(y));
    let steps = (w / 3.).ceil().clamp(1., 720.) as usize;
    let front = (0..=steps)
        .map(|i| {
            let x = w * i as f32 / steps as f32;
            at(x, edge(x, h, t))
        })
        .collect::<Vec<_>>();

    // Burn through a sheet of the current theme's canvas, then feather the
    // edge with a soft amber bloom and narrow incandescent core.
    let mut sheet = PathBuilder::fill();
    sheet.move_to(at(0., -128.));
    for &p in &front {
        sheet.line_to(p);
    }
    sheet.line_to(at(w, -128.));
    sheet.close();
    if let Ok(path) = sheet.build() {
        window.paint_path(path, theme::alpha(paper, 0.94 - 0.26 * t));
    }
    let fade = ((1. - t) * 7.).min(1.);
    // A smooth falloff around a very thin bright rim. Wider strokes can
    // follow a coarser version of the wave without losing fine detail.
    let glow = (1..=14).rev().map(|step| {
        let r = step as f32 / 14.;
        (5. + 80. * r * r, 0xff6622, 0.012 + 0.13 * (1. - r).powi(2))
    });
    for (width, color, alpha) in glow.chain([
        (5., 0xff7825, 0.43),
        (3., 0xffaa43, 0.74),
        (1.35, 0xfff6d3, 1.),
    ]) {
        let mut line = PathBuilder::stroke(px(width));
        line.move_to(front[0]);
        let stride = if width > 24. {
            4
        } else if width > 9. {
            2
        } else {
            1
        };
        for i in (stride..steps).step_by(stride) {
            line.line_to(front[i]);
        }
        line.line_to(front[steps]);
        if let Ok(path) = line.build() {
            window.paint_path(path, theme::alpha(rgb(color), alpha * fade));
        }
    }

    // Stable seeds give each ember a trajectory instead of frame-wise noise.
    for i in 0..(w / 14.).clamp(12., 140.) as usize {
        let seed = i as f32;
        let age = (seed * 0.75488 + t * 2.4).fract();
        let x = (seed * 0.618034).fract() * w + (seed + t * 8.).sin() * 9.;
        let y = edge(x, h, t) - age * (28. + (seed * 0.371).fract() * 58.);
        let r = 0.7 + (seed * 0.421).fract() * 1.4;
        let color = if dark && i % 3 == 0 {
            0xffedb3
        } else {
            0xff912f
        };
        let rect = Bounds::new(at(x, y), size(px(r), px(r * 1.65)));
        window.paint_quad(gpui::fill(
            rect,
            theme::alpha(rgb(color), (1. - age) * fade),
        ));
    }
}
