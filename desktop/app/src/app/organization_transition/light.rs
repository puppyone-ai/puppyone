//! The light that carries one workspace out and the next one in: a wide, soft
//! arc that rises from the lower left corner to the top of the window. Where
//! it has passed, the new workspace shows.
//!
//! Everything is laid out on one sheet of [`SHEET`] units that is stretched
//! over the window, so the picture is painted once and only moves. The Web
//! workbench draws the same light (`web/features/workspace/organizationLight.ts`);
//! `fixtures/workspace/organization-light.json` holds both to the same numbers.
use crate::ui::motion::cubic_bezier;
use gpui::Rgba;
use std::{ops::Range, time::Duration};

pub(super) const DURATION: Duration = Duration::from_millis(760);
/// The sheet the light is laid out on, stretched over the window.
pub(super) const SHEET: (f32, f32) = (1180., 760.);
/// The arc: a circle whose highest point is right above the workspace menu.
const APEX: f32 = 118.;
const RADIUS: f32 = 2400.;
/// Half the width of the change from one workspace to the next.
const FEATHER: f32 = 34.;

/// Where the light is at one point of its way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Moment {
    /// The highest point of the arc, from the top of the sheet.
    pub front: f32,
    /// The opacity of each of the two [`PICTURES`], the second over the first.
    pub lights: [f32; 2],
}

impl Moment {
    pub fn at(t: f32) -> Self {
        let glow = smooth(0., 0.1, t) * (1. - smooth(0.52, 1., t));
        let travel = smooth(PICTURES[0], PICTURES[1], t);
        Self {
            front: 810. - 1180. * cubic_bezier(0.36, 0.06, 0.22, 1., t),
            // Two half-transparent pictures cover less than one whole one, so
            // the first goes later than the second comes: no dip in between.
            lights: [(1. - travel) / (1. - 0.8 * travel), travel].map(|share| glow * share),
        }
    }

    /// The heights between which the old workspace gives way to the new one.
    pub fn edge(&self, x: f32) -> Range<f32> {
        let down = height(x);
        let arc = self.front + RADIUS - down;
        let feather = FEATHER * RADIUS / down;
        arc - feather..arc + feather
    }
}

/// How far the arc is above the centre of its circle.
fn height(x: f32) -> f32 {
    let across = x - APEX;
    (RADIUS * RADIUS - across * across).max(1.).sqrt()
}

/// How far behind the arc a point lies, square to it. Negative: ahead of it.
fn passed(x: f32, y: f32) -> f32 {
    let down = height(x);
    (y - RADIUS + down) * down / RADIUS
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let x = ((x - from) / (to - from)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

/// The two points of the way whose light is painted; between them one gives
/// way to the other, so the bright place travels along the arc.
pub(super) const PICTURES: [f32; 2] = [0.12, 0.5];
/// What a picture covers: left, top, width and height on the sheet, with the
/// arc's highest point at zero.
pub(super) const AREA: (f32, f32, f32, f32) = (-24., -384., 1230., 1290.);
/// Sheet units per texel. The light is soft, so this is far below what the
/// window shows.
const TEXEL: f32 = 6.;
pub(super) const TEXELS: (u32, u32) = ((AREA.2 / TEXEL) as u32, (AREA.3 / TEXEL) as u32);

/// The light at one of [`PICTURES`], as straight BGRA. `hues` are the
/// workspace's own colour between its two neighbours, left to right.
pub(super) fn picture(hues: [Rgba; 3], dark: bool, t: f32) -> Vec<u8> {
    let mut pixels = Vec::with_capacity((TEXELS.0 * TEXELS.1 * 4) as usize);
    let columns: Vec<_> = (0..TEXELS.0)
        .map(|column| {
            let x = AREA.0 + (column as f32 + 0.5) * TEXEL;
            (x, strength(x, t), hue(hues, x, t))
        })
        .collect();
    for row in 0..TEXELS.1 {
        let y = AREA.1 + (row as f32 + 0.5) * TEXEL;
        // Nothing may be left of the light at the edges of its picture.
        let edge = smooth(AREA.1, AREA.1 + 90., y)
            * (1. - smooth(AREA.1 + AREA.3 - 180., AREA.1 + AREA.3, y));
        for &(x, strength, hue) in &columns {
            let [r, g, b, a] = shade(passed(x, y), strength, hue, dark);
            pixels.extend([b, g, r, a * edge].map(|v| (v * 255.).round() as u8));
        }
    }
    pixels
}

/// One bright place along the arc, and a slow unevenness.
fn strength(x: f32, t: f32) -> f32 {
    let along = x - APEX;
    let place = (along - 40. - 780. * t) / 430.;
    0.40 + 0.62 * (-place * place).exp() + 0.07 * (1. + (along / 95. + t * 5.).sin())
}

fn hue([left, own, right]: [Rgba; 3], x: f32, t: f32) -> [f32; 3] {
    let x = (x - APEX) / 1062. + 0.06 - t * 0.1;
    if x < 0.5 {
        blend(channels(left), channels(own), smooth(0., 0.5, x))
    } else {
        blend(channels(own), channels(right), smooth(0.5, 1., x))
    }
}

/// Colour and opacity `behind` units behind the arc: a long tail, a wide glow
/// and a soft bright edge, one over the other.
fn shade(behind: f32, strength: f32, hue: [f32; 3], dark: bool) -> [f32; 4] {
    let ahead = behind < 0.;
    let fall = |ahead_by: f32, behind_by: f32| {
        let by = if ahead { ahead_by } else { behind_by };
        (-behind * behind / (2. * by * by)).exp()
    };
    let tail = (-behind.abs() / if ahead { 90. } else { 190. }).exp() * strength;
    let glow = fall(44., 84.) * strength;
    let edge = fall(12., 26.) * strength * strength;
    let pale = blend(hue, [1.; 3], 0.8);
    let layers = if dark {
        [
            (hue, 0.24 * tail),
            (blend(hue, pale, 0.30), 0.38 * glow),
            (pale, 0.96 * (1. - (-1.3 * edge).exp())),
        ]
    } else {
        // Light on a light window: colour around it, white in it.
        [
            (hue, 0.24 * tail),
            (hue, 0.36 * glow),
            ([1.; 3], 1.05 * (1. - (-edge).exp())),
        ]
    };
    let (mut colour, mut alpha) = ([0.; 3], 0.);
    for (layer, opacity) in layers {
        let opacity = opacity.min(1.);
        for (under, over) in colour.iter_mut().zip(layer) {
            *under = over * opacity + *under * (1. - opacity);
        }
        alpha = opacity + alpha * (1. - opacity);
    }
    let [r, g, b] = colour.map(|v| if alpha > 0. { v / alpha } else { 0. });
    [r, g, b, alpha]
}

fn channels(c: Rgba) -> [f32; 3] {
    [c.r, c.g, c.b]
}

fn blend(a: [f32; 3], b: [f32; 3], share: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * share)
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/organization_light.rs"]
mod unit_tests;
