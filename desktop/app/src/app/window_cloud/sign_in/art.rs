//! Pixel-exact 3-slide line-art scenes for the unified pre-sign-in dialog
//! (`380 × 330` coordinate space):
//! 1. `devices`: Mac, Laptop & Phone linked by marching dashed cables with
//!    floating real Agent logo chips.
//! 2. `control`: foreground landscape Phone mirroring a background Laptop's
//!    desktop, with a synchronized touch point, arrow pointer, click ripples,
//!    target window highlight, and blinking `LIVE` dot.
//! 3. `team`: NeXT cube cloud computer with Agent chips, collaborator avatars,
//!    marching dashed links, and live named collaborator cursors.
use crate::{
    localization::t as tr,
    theme::{self, Theme},
    ui::motion::cubic_bezier,
};
use gpui::{prelude::*, *};
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    sync::LazyLock,
};

pub(super) const ART_W: f32 = 380.;
pub(super) const ART_H: f32 = 330.;
/// Settled timestamp used when `reduce_motion` or capture lab freezes motion.
pub(super) const REST_MOMENT: f32 = 3.0;

pub(super) type XY = [f32; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Slide {
    Devices,
    Control,
    Team,
}

#[derive(Clone, Copy)]
pub(super) struct SignInPalette {
    pub dark: bool,
    pub dlg: Rgba,
    pub dlg_border: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub art: Rgba,
    pub art_dash: Rgba,
    pub chip: Rgba,
    pub btn: Rgba,
    pub btn_text: Rgba,
    pub live_dot: Rgba,
}

impl SignInPalette {
    pub(super) fn from_theme(t: &Theme) -> Self {
        let dlg = if t.dark {
            theme::mix(t.panel_raised, t.panel, 0.25)
        } else {
            t.overlay
        };
        let dlg_border = theme::mix(t.text, dlg, if t.dark { 0.085 } else { 0.11 });
        let art = theme::mix(t.text, dlg, if t.dark { 0.82 } else { 0.96 });
        let art_dash = theme::mix(t.text, dlg, if t.dark { 0.30 } else { 0.28 });
        let chip = if t.dark { t.canvas } else { t.overlay };
        let btn = if t.dark {
            theme::mix(t.text, dlg, 0.96)
        } else {
            t.text
        };
        let live_dot = Rgba {
            r: 1.0,
            g: 0.373,
            b: 0.341,
            a: 1.0,
        };
        Self {
            dark: t.dark,
            dlg,
            dlg_border,
            text: t.text,
            muted: t.muted,
            art,
            art_dash,
            chip,
            btn,
            btn_text: t.text_inverse,
            live_dot,
        }
    }
}

#[derive(Clone, Copy)]
enum AgentBrand {
    Claude,
    Codex,
    Cursor,
    Gemini,
}

impl AgentBrand {
    fn asset(self, dark: bool) -> &'static str {
        match self {
            Self::Claude => "agents/claude-code.svg",
            Self::Codex => {
                if dark {
                    "agents/codex-dark.png"
                } else {
                    "agents/codex-light.png"
                }
            }
            Self::Cursor => {
                if dark {
                    "agents/cursor-dark.svg"
                } else {
                    "agents/cursor.svg"
                }
            }
            Self::Gemini => "agents/gemini.svg",
        }
    }

    fn border_color(self) -> Rgba {
        let (r, g, b) = match self {
            Self::Claude => (0xd9, 0x77, 0x57),
            Self::Codex => (0x8e, 0xa2, 0xff),
            Self::Cursor => (0x99, 0x99, 0x99),
            Self::Gemini => (0x31, 0x86, 0xff),
        };
        Rgba {
            r: r as f32 / 255.,
            g: g as f32 / 255.,
            b: b as f32 / 255.,
            a: 0.6,
        }
    }
}

pub(super) struct Stroke {
    pub points: Vec<XY>,
    distances: Vec<f32>,
}

impl Stroke {
    fn new(points: Vec<XY>) -> Self {
        let mut distances = vec![0.];
        for pair in points.windows(2) {
            let [[x, y], [u, v]] = [pair[0], pair[1]];
            distances.push(distances.last().unwrap() + (x - u).hypot(y - v));
        }
        Self { points, distances }
    }

    pub(super) fn length(&self) -> f32 {
        *self.distances.last().unwrap()
    }

    pub(super) fn at(&self, distance: f32) -> (usize, XY) {
        let d = distance.clamp(0., self.length());
        let i = self.distances.partition_point(|n| *n < d).max(1);
        let [a, b] = [self.distances[i - 1], self.distances[i]];
        let span = (b - a).max(f32::EPSILON);
        let t = (d - a) / span;
        let [x, y] = self.points[i - 1];
        let [u, v] = self.points[i];
        (i, [x + (u - x) * t, y + (v - y) * t])
    }

    fn cubic(a: XY, b: XY, c: XY, d: XY) -> Self {
        Self::new(
            (0..=96)
                .map(|i| {
                    let t = i as f32 / 96.;
                    let s = 1. - t;
                    std::array::from_fn(|k| {
                        a[k] * s * s * s
                            + 3. * b[k] * s * s * t
                            + 3. * c[k] * s * t * t
                            + d[k] * t * t * t
                    })
                })
                .collect(),
        )
    }
}

fn rounded_rect_points(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<XY> {
    let r = r.min(w * 0.5).min(h * 0.5);
    let start = [x + r, y];
    let mut points = vec![start];
    for (i, [cx, cy]) in [
        [x + w - r, y + r],
        [x + w - r, y + h - r],
        [x + r, y + h - r],
        [x + r, y + r],
    ]
    .into_iter()
    .enumerate()
    {
        for n in 0..=10 {
            let angle = (i as f32 - 1. + n as f32 / 10.) * FRAC_PI_2;
            let p = [cx + r * angle.cos(), cy + r * angle.sin()];
            if points.last() != Some(&p) {
                points.push(p);
            }
        }
    }
    *points.last_mut().unwrap() = start;
    points
}

fn circle_points(cx: f32, cy: f32, r: f32) -> Vec<XY> {
    (0..=36)
        .map(|n| {
            let a = TAU * n as f32 / 36.;
            [cx + r * a.cos(), cy + r * a.sin()]
        })
        .collect()
}

struct Part {
    stroke: Stroke,
    filled: bool,
}

struct Hardware {
    delay: f32,
    parts: Vec<Part>,
}

#[derive(Clone, Copy)]
struct Frame {
    left: f32,
    top: f32,
    scale: f32,
}

impl Frame {
    fn map(&self, points: impl IntoIterator<Item = XY>) -> Vec<XY> {
        points
            .into_iter()
            .map(|[x, y]| [self.left + x * self.scale, self.top + y * self.scale])
            .collect()
    }

    fn path(&self, points: impl IntoIterator<Item = XY>, filled: bool) -> Part {
        Part {
            stroke: Stroke::new(self.map(points)),
            filled,
        }
    }

    fn rect(&self, x: f32, y: f32, w: f32, h: f32, r: f32, filled: bool) -> Part {
        self.path(rounded_rect_points(x, y, w, h, r), filled)
    }
}

fn mac_art(left: f32, top: f32, width: f32, delay: f32) -> Hardware {
    let f = Frame {
        left,
        top,
        scale: width / 100.,
    };
    Hardware {
        delay,
        parts: vec![
            f.rect(10., 4., 80., 96., 7., true),
            f.rect(20., 14., 60., 46., 4., false),
            f.path([[54., 78.], [78., 78.]], false),
            f.path([[16., 100.], [13., 114.], [87., 114.], [84., 100.]], true),
        ],
    }
}

fn laptop_art(left: f32, top: f32, width: f32, delay: f32) -> Hardware {
    let f = Frame {
        left,
        top,
        scale: width / 150.,
    };
    Hardware {
        delay,
        parts: vec![
            f.path(
                [[10., 74.], [140., 74.], [132., 90.], [18., 90.], [10., 74.]],
                true,
            ),
            f.rect(25., 6., 100., 66., 4., true),
            f.rect(32., 13., 86., 52., 1.5, false),
        ],
    }
}

fn phone_art(left: f32, top: f32, width: f32, delay: f32) -> Hardware {
    let f = Frame {
        left,
        top,
        scale: width / 60.,
    };
    Hardware {
        delay,
        parts: vec![
            f.rect(6., 4., 48., 102., 10., true),
            f.rect(24., 12., 12., 4., 2., false),
        ],
    }
}

fn cube_art(left: f32, top: f32, width: f32, delay: f32) -> Hardware {
    let f = Frame {
        left,
        top,
        scale: width / 110.,
    };
    Hardware {
        delay,
        parts: vec![
            f.path(
                [
                    [55., 6.],
                    [102., 32.],
                    [102., 88.],
                    [55., 114.],
                    [8., 88.],
                    [8., 32.],
                    [55., 6.],
                ],
                true,
            ),
            f.path([[8., 32.], [55., 58.], [102., 32.]], false),
            f.path([[55., 58.], [55., 114.]], false),
        ],
    }
}

struct DashedCable {
    delay: f32,
    stroke: Stroke,
}

static DEVICES_HARDWARE: LazyLock<[Hardware; 3]> = LazyLock::new(|| {
    [
        mac_art(36., 96., 96., 0.),
        laptop_art(214., 118., 146., 0.2),
        phone_art(158., 196., 40., 0.4),
    ]
});

static DEVICES_CABLES: LazyLock<[DashedCable; 3]> = LazyLock::new(|| {
    [
        DashedCable {
            delay: 0.85,
            stroke: Stroke::cubic([132., 160.], [170., 160.], [190., 170.], [214., 172.]),
        },
        DashedCable {
            delay: 0.95,
            stroke: Stroke::cubic([100., 214.], [110., 250.], [140., 250.], [158., 246.]),
        },
        DashedCable {
            delay: 1.05,
            stroke: Stroke::cubic([198., 246.], [240., 250.], [270., 240.], [286., 216.]),
        },
    ]
});

static CONTROL_LAPTOP: LazyLock<Hardware> = LazyLock::new(|| laptop_art(146., 34., 226., 0.));

static TEAM_CUBE: LazyLock<Hardware> = LazyLock::new(|| cube_art(140., 96., 100., 0.));

static TEAM_CABLES: LazyLock<[DashedCable; 3]> = LazyLock::new(|| {
    [
        DashedCable {
            delay: 0.85,
            stroke: Stroke::cubic([73., 112.], [100., 115.], [120., 130.], [142., 140.]),
        },
        DashedCable {
            delay: 0.95,
            stroke: Stroke::cubic([63., 200.], [100., 200.], [120., 190.], [142., 180.]),
        },
        DashedCable {
            delay: 1.05,
            stroke: Stroke::cubic([309., 150.], [280., 150.], [260., 150.], [238., 150.]),
        },
    ]
});

/// Keyframes of the synchronized phone finger & laptop pointer in Scene 2.
const CONTROL_KEYS: [(f32, f32, bool); 5] = [
    (0.30, 0.32, false),
    (0.70, 0.56, true),
    (0.64, 0.80, false),
    (0.28, 0.50, true),
    (0.44, 0.26, false),
];
const CONTROL_LEG_SECS: f32 = 0.95;

#[derive(Clone, Copy, Debug)]
pub(super) struct ControlState {
    pub u: f32,
    pub v: f32,
    /// Click ripple origin & normalized age (`0..1`) if a click just landed.
    pub ripple: Option<(f32, f32, f32)>,
    /// Target window border flash intensity (`0..1`) decaying over 0.7s.
    pub flash: f32,
}

fn quad_ease_in_out(p: f32) -> f32 {
    let p = p.clamp(0., 1.);
    if p < 0.5 {
        2. * p * p
    } else {
        1. - (-2. * p + 2.).powi(2) / 2.
    }
}

pub(super) fn control_state(motion: Option<f32>) -> ControlState {
    let Some(t) = motion else {
        // Resting frame: settled cleanly over the target window with a subtle highlight.
        return ControlState {
            u: CONTROL_KEYS[1].0,
            v: CONTROL_KEYS[1].1,
            ripple: None,
            flash: 0.35,
        };
    };
    let n = CONTROL_KEYS.len();
    let total_legs = t / CONTROL_LEG_SECS;
    let leg = (total_legs.floor() as usize) % n;
    let p = total_legs.fract();
    let e = quad_ease_in_out(p);
    let a = CONTROL_KEYS[leg];
    let b = CONTROL_KEYS[(leg + 1) % n];
    let u = a.0 + (b.0 - a.0) * e;
    let v = a.1 + (b.1 - a.1) * e;

    // A click lands when arriving at `CONTROL_KEYS[leg]` (which was the target of leg - 1).
    let since_land = p * CONTROL_LEG_SECS;
    let landed = total_legs >= 1. && CONTROL_KEYS[leg].2;
    let ripple = (landed && since_land < 0.6).then_some((a.0, a.1, since_land / 0.6));
    let flash = if landed && since_land < 0.7 {
        1. - since_land / 0.7
    } else {
        0.
    };
    ControlState {
        u,
        v,
        ripple,
        flash,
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

pub(super) fn draw_progress(moment: Option<f32>, delay: f32) -> f32 {
    moment.map_or(1., |t| ramp(t, delay, 1.4, [0.65, 0., 0.25, 1.]))
}

pub(super) fn fade_opacity(moment: Option<f32>, delay: f32) -> f32 {
    moment.map_or(1., |t| ramp(t, delay, 0.6, [0.25, 0.1, 0.25, 1.]))
}

fn alternate(t: f32, period: f32) -> f32 {
    1. - (t.rem_euclid(period) * 2. / period - 1.).abs()
}

pub(super) fn chip_hop(motion: Option<f32>, index: usize) -> f32 {
    motion.map_or(0., |t| {
        -3. * cubic_bezier(
            0.45,
            0.,
            0.55,
            1.,
            alternate(t + index as f32 * 0.4, 2.8),
        )
    })
}

fn live_pulse(motion: Option<f32>) -> f32 {
    motion.map_or(1., |t| 0.3 + 0.7 * (1. - alternate(t, 1.6)))
}

struct Painter<'w> {
    window: &'w mut Window,
    origin: Point<Pixels>,
    scale: f32,
    p: SignInPalette,
}

impl Painter<'_> {
    fn pt(&self, [x, y]: XY) -> Point<Pixels> {
        point(
            self.origin.x + px(x * self.scale),
            self.origin.y + px(y * self.scale),
        )
    }

    fn fill_poly(&mut self, points: &[XY], color: Rgba) {
        if points.len() < 3 || color.a <= 0. {
            return;
        }
        let mapped: Vec<_> = points.iter().map(|&p| self.pt(p)).collect();
        let mut builder = PathBuilder::fill();
        builder.add_polygon(&mapped, true);
        if let Ok(path) = builder.build() {
            self.window.paint_path(path, color);
        }
    }

    fn stroke_poly(&mut self, points: &[XY], width: f32, color: Rgba) {
        if points.len() < 2 || color.a <= 0. {
            return;
        }
        let mut pen = PathBuilder::stroke(px(width * self.scale));
        pen.move_to(self.pt(points[0]));
        for &p in &points[1..] {
            pen.line_to(self.pt(p));
        }
        if let Ok(path) = pen.build() {
            self.window.paint_path(path, color);
        }
    }

    fn stroke_fraction(&mut self, stroke: &Stroke, width: f32, color: Rgba, fraction: f32) {
        if fraction <= 0. || color.a <= 0. {
            return;
        }
        let mut pen = PathBuilder::stroke(px(width * self.scale));
        let start = stroke.points[0];
        pen.move_to(self.pt(start));
        let (i, end) = stroke.at(stroke.length() * fraction);
        for &pt in &stroke.points[1..i] {
            pen.line_to(self.pt(pt));
        }
        pen.line_to(self.pt(end));
        if let Ok(path) = pen.build() {
            self.window.paint_path(path, color);
        }
    }

    /// Paints a marching `4px dash / 5px gap` curve (`stroke-dashoffset: -18` per 1.1s).
    fn marching_dashed(&mut self, stroke: &Stroke, width: f32, color: Rgba, motion: Option<f32>) {
        if color.a <= 0. {
            return;
        }
        let dash = 4.0;
        let gap = 5.0;
        let period = dash + gap;
        let total = stroke.length();
        let offset = motion.map_or(0., |m| (m * (18. / 1.1)).rem_euclid(period));
        let mut start_d = offset - period;
        while start_d < total {
            let a = start_d.max(0.);
            let b = (start_d + dash).min(total);
            if b > a + 0.1 {
                let (ia, pa) = stroke.at(a);
                let (ib, pb) = stroke.at(b);
                let mut pen = PathBuilder::stroke(px(width * self.scale));
                pen.move_to(self.pt(pa));
                for &pt in &stroke.points[ia..ib] {
                    pen.line_to(self.pt(pt));
                }
                pen.line_to(self.pt(pb));
                if let Ok(path) = pen.build() {
                    self.window.paint_path(path, color);
                }
            }
            start_d += period;
        }
    }

    fn line(&mut self, a: XY, b: XY, width: f32, color: Rgba) {
        self.stroke_poly(&[a, b], width, color);
    }

    fn disk(&mut self, center: XY, r: f32, color: Rgba) {
        if color.a <= 0. || r <= 0. {
            return;
        }
        let c = self.pt(center);
        let radius = px(r * self.scale);
        self.window.paint_quad(
            fill(
                Bounds::new(c - point(radius, radius), size(radius * 2., radius * 2.)),
                color,
            )
            .corner_radii(radius),
        );
    }

    fn ring(&mut self, center: XY, r: f32, width: f32, color: Rgba) {
        if color.a <= 0. || r <= 0. {
            return;
        }
        let pts = circle_points(center[0], center[1], r);
        self.stroke_poly(&pts, width, color);
    }

    fn hardware(&mut self, hw: &Hardware, moment: Option<f32>) {
        let prog = draw_progress(moment, hw.delay);
        if prog <= 0. {
            return;
        }
        for part in &hw.parts {
            if part.filled {
                self.fill_poly(&part.stroke.points, self.p.dlg);
            }
            self.stroke_fraction(&part.stroke, 1.25, self.p.art, prog);
        }
    }

    fn desk(&mut self, x: f32, y: f32, w: f32, h: f32, opacity: f32, flash: f32) {
        if opacity <= 0. {
            return;
        }
        let art = theme::alpha(self.p.art, opacity);
        let art_60 = theme::alpha(self.p.art, opacity * 0.6);
        let art_45 = theme::alpha(self.p.art, opacity * 0.45);
        let art_18 = theme::alpha(self.p.art, opacity * 0.18);
        let chip = theme::alpha(self.p.chip, opacity);

        // Window A (`wa`)
        let wa = rounded_rect_points(x + 0.07 * w, y + 0.10 * h, 0.50 * w, 0.56 * h, 0.02 * w);
        self.fill_poly(&wa, chip);
        self.stroke_poly(&wa, 1.0, art);
        self.line([x + 0.07 * w, y + 0.20 * h], [x + 0.57 * w, y + 0.20 * h], 0.8, art_60);
        for (ry, rx_end) in [(0.30, 0.40), (0.38, 0.48), (0.46, 0.34)] {
            self.line(
                [x + 0.12 * w, y + ry * h],
                [x + rx_end * w, y + ry * h],
                0.8,
                art_45,
            );
        }

        // Window B (`wb`, highlights on click)
        let wb = rounded_rect_points(x + 0.46 * w, y + 0.36 * h, 0.46 * w, 0.50 * h, 0.02 * w);
        self.fill_poly(&wb, chip);
        self.stroke_poly(&wb, 1.0 + 1.8 * flash, art);
        self.line([x + 0.46 * w, y + 0.46 * h], [x + 0.92 * w, y + 0.46 * h], 0.8, art_60);
        let thumb = rounded_rect_points(x + 0.52 * w, y + 0.53 * h, 0.16 * w, 0.22 * h, 0.5);
        self.fill_poly(&thumb, art_18);
        for (ry, rx_end) in [(0.56, 0.86), (0.63, 0.84), (0.70, 0.80)] {
            self.line(
                [x + 0.72 * w, y + ry * h],
                [x + rx_end * w, y + ry * h],
                0.8,
                art_45,
            );
        }
    }

    fn pointer(&mut self, origin: XY, shape: &[XY], fill_col: Rgba, stroke_col: Option<(f32, Rgba)>) {
        if fill_col.a <= 0. {
            return;
        }
        let pts: Vec<XY> = shape
            .iter()
            .map(|&[dx, dy]| [origin[0] + dx, origin[1] + dy])
            .collect();
        self.fill_poly(&pts, fill_col);
        if let Some((w, sc)) = stroke_col {
            let mut closed = pts;
            closed.push(closed[0]);
            self.stroke_poly(&closed, w, sc);
        }
    }

    fn paint_devices(&mut self, moment: Option<f32>, motion: Option<f32>) {
        for cable in DEVICES_CABLES.iter() {
            let a = fade_opacity(moment, cable.delay);
            self.marching_dashed(
                &cable.stroke,
                1.2,
                theme::alpha(self.p.art_dash, a),
                motion,
            );
        }
        for hw in DEVICES_HARDWARE.iter() {
            self.hardware(hw, moment);
        }
    }

    fn paint_control(&mut self, moment: Option<f32>, motion: Option<f32>) {
        // 1. Background Laptop
        self.hardware(&CONTROL_LAPTOP, moment);

        let ctl = control_state(motion);
        // 2. Laptop mirrored desktop + synchronized arrow pointer + click ripple
        let lap_op = fade_opacity(moment, 0.9);
        self.desk(196., 53., 130., 79., lap_op, ctl.flash);
        if lap_op > 0. {
            if let Some((ru, rv, age)) = ctl.ripple {
                self.ring(
                    [196. + ru * 130., 53. + rv * 79.],
                    2. + 10. * age,
                    1.0,
                    theme::alpha(self.p.art, lap_op * 0.9 * (1. - age)),
                );
            }
            const LAP_PTR: [XY; 7] = [
                [0., 0.],
                [0., 13.],
                [3.6, 9.8],
                [6.4, 15.4],
                [8.6, 14.4],
                [5.8, 8.9],
                [10.6, 8.5],
            ];
            self.pointer(
                [196. + ctl.u * 130., 53. + ctl.v * 79.],
                &LAP_PTR,
                theme::alpha(self.p.art, lap_op),
                Some((0.8, theme::alpha(self.p.dlg, lap_op))),
            );
        }

        // 3. Foreground Landscape Phone + mirrored desktop + touch dot + click ripple
        let ph_op = fade_opacity(moment, 0.5);
        if ph_op > 0. {
            let outer = rounded_rect_points(34., 186., 196., 108., 18.);
            self.fill_poly(&outer, theme::alpha(self.p.dlg, ph_op));
            self.stroke_poly(&outer, 1.3, theme::alpha(self.p.art, ph_op));

            let inner = rounded_rect_points(44., 195., 176., 90., 10.);
            self.stroke_poly(&inner, 1.0, theme::alpha(self.p.art, ph_op));

            let island = rounded_rect_points(38., 232., 3., 16., 1.5);
            self.fill_poly(&island, theme::alpha(self.p.art, ph_op));

            self.desk(58., 195., 148., 90., ph_op, ctl.flash);
            if let Some((ru, rv, age)) = ctl.ripple {
                self.ring(
                    [58. + ru * 148., 195. + rv * 90.],
                    2. + 14. * age,
                    1.0,
                    theme::alpha(self.p.art, ph_op * 0.9 * (1. - age)),
                );
            }
            self.disk(
                [58. + ctl.u * 148., 195. + ctl.v * 90.],
                9.,
                theme::alpha(self.p.art, ph_op * 0.28),
            );
        }

        // 4. Blinking LIVE dot above the phone
        let live_op = fade_opacity(moment, 0.9);
        if live_op > 0. {
            self.disk(
                [52., 176.],
                3.,
                theme::alpha(self.p.live_dot, live_op * live_pulse(motion)),
            );
        }
    }

    fn paint_team(&mut self, moment: Option<f32>, motion: Option<f32>) {
        // 1. Center NeXT Cube
        self.hardware(&TEAM_CUBE, moment);

        // 2. Marching dashed links from collaborator avatars
        for cable in TEAM_CABLES.iter() {
            let a = fade_opacity(moment, cable.delay);
            self.marching_dashed(
                &cable.stroke,
                1.2,
                theme::alpha(self.p.art_dash, a),
                motion,
            );
        }

        // 3. Collaborator avatar circle shells
        for (cx, cy, delay) in [(56., 110., 0.7), (46., 200., 0.85), (326., 150., 1.0)] {
            let a = fade_opacity(moment, delay);
            if a > 0. {
                let circle = circle_points(cx, cy, 17.);
                self.fill_poly(&circle, theme::alpha(self.p.chip, a));
                self.stroke_poly(&circle, 1.2, theme::alpha(self.p.art, a));
            }
        }

        // 4. Collaborator pointer arrows (`Mia` and `Alex`)
        const TEAM_PTR: [XY; 7] = [
            [0., 0.],
            [0., 14.],
            [4., 10.5],
            [7., 16.5],
            [9.4, 15.4],
            [6.4, 9.5],
            [11.6, 9.],
        ];
        for (x, y, delay) in [(210., 190., 1.15), (150., 150., 1.3)] {
            let a = fade_opacity(moment, delay);
            self.pointer([x, y], &TEAM_PTR, theme::alpha(self.p.art, a), None);
        }
    }
}

fn agent_chip(
    p: SignInPalette,
    brand: AgentBrand,
    cx: f32,
    cy: f32,
    chip_size: f32,
    scale: f32,
    opacity: f32,
    hop_y: f32,
) -> Div {
    let s = chip_size * scale;
    let icon_s = chip_size * 0.66 * scale;
    let left = (cx - chip_size * 0.5) * scale;
    let top = (cy - chip_size * 0.5 + hop_y) * scale;
    div()
        .absolute()
        .left(px(left))
        .top(px(top))
        .size(px(s))
        .rounded(px(chip_size * 0.27 * scale))
        .bg(p.chip)
        .border_1()
        .border_color(brand.border_color())
        .opacity(opacity)
        .flex()
        .items_center()
        .justify_center()
        .child(
            img(SharedString::from(brand.asset(p.dark)))
                .size(px(icon_s))
                .object_fit(ObjectFit::Contain),
        )
}

fn chip_row(
    p: SignInPalette,
    cx: f32,
    cy: f32,
    brands: &[AgentBrand],
    chip_size: f32,
    delay: f32,
    scale: f32,
    moment: Option<f32>,
    motion: Option<f32>,
) -> Vec<Div> {
    let step = chip_size + 6.;
    brands
        .iter()
        .enumerate()
        .map(|(i, &brand)| {
            let x = cx + (i as f32 - (brands.len() - 1) as f32 * 0.5) * step;
            let op = fade_opacity(moment, delay + i as f32 * 0.1);
            let hop = chip_hop(motion, i);
            agent_chip(p, brand, x, cy, chip_size, scale, op, hop)
        })
        .collect()
}

/// Renders one slide's `380 × 330` illustration scaled cleanly by `scale`.
pub(super) fn render_slide(
    t: &Theme,
    slide: Slide,
    scale: f32,
    moment: Option<f32>,
    motion: Option<f32>,
) -> AnyElement {
    let p = SignInPalette::from_theme(t);
    let w = ART_W * scale;
    let h = ART_H * scale;
    let mut root = div().relative().w(px(w)).h(px(h)).flex_none().child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let mut painter = Painter {
                    window,
                    origin: bounds.origin,
                    scale,
                    p,
                };
                match slide {
                    Slide::Devices => painter.paint_devices(moment, motion),
                    Slide::Control => painter.paint_control(moment, motion),
                    Slide::Team => painter.paint_team(moment, motion),
                }
            },
        )
        .size_full(),
    );

    match slide {
        Slide::Devices => {
            root = root
                .children(chip_row(
                    p,
                    84.,
                    74.,
                    &[AgentBrand::Claude, AgentBrand::Codex],
                    24.,
                    1.0,
                    scale,
                    moment,
                    motion,
                ))
                .children(chip_row(
                    p,
                    287.,
                    96.,
                    &[AgentBrand::Codex, AgentBrand::Gemini],
                    24.,
                    1.2,
                    scale,
                    moment,
                    motion,
                ));
        }
        Slide::Control => {
            let live_op = fade_opacity(moment, 0.9);
            root = root.child(
                div()
                    .absolute()
                    .left(px(60. * scale))
                    .top(px(169.5 * scale))
                    .opacity(live_op)
                    .font_family(theme::mono())
                    .text_size(px(9.5 * scale))
                    .line_height(px(13. * scale))
                    .text_color(p.muted)
                    .whitespace_nowrap()
                    .child(tr("native.signIn.live")),
            );
        }
        Slide::Team => {
            root = root.children(chip_row(
                p,
                190.,
                66.,
                &[AgentBrand::Claude, AgentBrand::Cursor],
                24.,
                0.9,
                scale,
                moment,
                motion,
            ));
            // Avatar initials centered inside each 34px circle.
            for (cx, cy, ch, delay) in [
                (56., 110., "G", 0.7),
                (46., 200., "A", 0.85),
                (326., 150., "M", 1.0),
            ] {
                let op = fade_opacity(moment, delay);
                root = root.child(
                    div()
                        .absolute()
                        .left(px((cx - 17.) * scale))
                        .top(px((cy - 17.) * scale))
                        .size(px(34. * scale))
                        .opacity(op)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12. * scale))
                        .line_height(px(12. * scale))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text)
                        .child(ch),
                );
            }
            // Collaborator cursor name pills (`Mia`, `Alex`).
            for (x, y, name, delay) in [(210., 190., "Mia", 1.15), (150., 150., "Alex", 1.3)] {
                let op = fade_opacity(moment, delay);
                root = root.child(
                    div()
                        .absolute()
                        .left(px((x + 12.) * scale))
                        .top(px((y + 14.) * scale))
                        .h(px(16. * scale))
                        .px(px(6. * scale))
                        .rounded(px(5. * scale))
                        .bg(p.btn)
                        .opacity(op)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(10. * scale))
                        .line_height(px(10. * scale))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.btn_text)
                        .whitespace_nowrap()
                        .child(name),
                );
            }
        }
    }

    root.into_any_element()
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/workbench/unit/po_app/app/window_cloud/sign_in_art.rs"]
mod unit_tests;
