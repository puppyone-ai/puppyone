//! A single-window ScreenCaptureKit stream always contains the window's
//! entire bounds. Recheck the chrome as Apple switches from setup to iOS. Keep
//! only geometry, never samples or a copy of the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aperture {
    pub source: (usize, usize),
    pub left: usize,
    pub top: usize,
    pub width: usize,
    pub height: usize,
    pub phone_shape: bool,
}

impl Aperture {
    pub fn whole(width: usize, height: usize) -> Self {
        Self {
            source: (width, height),
            left: 0,
            top: 0,
            width,
            height,
            phone_shape: false,
        }
    }

    fn inset(self, rim: usize, top: usize) -> Option<Self> {
        let width = self.width.checked_sub(rim * 2)?;
        let height = self.height.checked_sub(rim + top)?;
        let ratio = width.max(height) as f32 / width.min(height) as f32;
        // A separate system dialog, or an unrecognized window size, must
        // never be cropped to a guessed phone aspect ratio.
        if !(1.70..=1.85).contains(&ratio) && !(2.08..=2.25).contains(&ratio) {
            return None;
        }
        Some(Self {
            left: rim,
            top,
            width,
            height,
            phone_shape: ratio > 2.,
            ..self
        })
    }
}

// A faint outer stroke can appear before the real display. Prefer the
// strongest transition shared by the whole middle band over toolbar icons,
// status text or isolated lines. Keep the first match on a tie.
fn edge(span: usize, max: usize, sample: impl Fn(usize, usize) -> u8) -> Option<usize> {
    let mut best = None;
    let mut contrast = 6;
    for depth in 3..max {
        let mut deltas: [u8; 15] = std::array::from_fn(|i| {
            let along = span * (9 + i) / 32;
            sample(along, depth).abs_diff(sample(along, depth - 2))
        });
        let score = *deltas.select_nth_unstable(4).1;
        if score > contrast {
            best = Some(depth);
            contrast = score;
        }
    }
    best
}

#[derive(Clone, Copy, Default)]
pub(super) struct Tracker {
    current: Option<Aperture>,
    candidate: Option<Aperture>,
    frames: u32,
}

impl Tracker {
    pub fn update(&mut self, size: (usize, usize), measure: impl FnOnce() -> Aperture) -> Aperture {
        let Some(current) = self.current.filter(|a| a.source == size) else {
            let initial = measure();
            *self = Self {
                current: Some(initial),
                ..Self::default()
            };
            return initial;
        };
        self.frames = self.frames.wrapping_add(1);
        // Recheck early, then sample sparsely. Corroborate a new crop on
        // the next frame before moving the user's input target.
        if self.frames > 8 && self.candidate.is_none() && !self.frames.is_multiple_of(12) {
            return current;
        }
        let next = measure();
        let close = |a: Aperture| a.left.abs_diff(next.left) <= 2 && a.top.abs_diff(next.top) <= 2;
        if next.left == 0 || close(current) || next == fallback(size.0, size.1) {
            self.candidate = None;
        } else if self.candidate.is_some_and(close) {
            self.current = Some(next);
            self.candidate = None;
            return next;
        } else {
            self.candidate = Some(next);
        }
        current
    }
}

pub(super) fn measure(width: usize, height: usize, luma: impl Fn(usize, usize) -> u8) -> Aperture {
    let full = Aperture::whole(width, height);
    let short = width.min(height);
    let long = width.max(height);
    if short < 180 || long > 4096 || long * 10 < short * 14 || long > short * 3 {
        return full;
    }
    let limit = short / 14;
    let left = edge(height, limit, |y, x| luma(x, y));
    let right = edge(height, limit, |y, x| luma(width - 1 - x, y));
    let bottom = edge(width, limit, |x, y| luma(x, height - 1 - y));
    let top = edge(width, short / 5, &luma);
    let slack = (short / 120).max(2);
    let bleed = (short * 45).div_ceil(10000);
    if let (Some(l), Some(r), Some(b), Some(t)) = (left, right, bottom, top) {
        let rim = l.max(r).max(b);
        if rim - l.min(r).min(b) <= slack
            && t + slack >= rim
            && let Some(crop) = full.inset(rim + bleed, t + bleed)
        {
            return crop;
        }
    }
    fallback(width, height)
}

fn fallback(width: usize, height: usize) -> Aperture {
    let full = Aperture::whole(width, height);
    let short = width.min(height);
    // Some frames start completely black. Limit the fallback to the
    // characteristic outer geometry of the framed modern Apple window.
    // Do not remove a title bar from an already edge-to-edge source.
    let ratio = width as f32 / height as f32;
    if (0.447..=0.457).contains(&ratio) || (1.89..=1.95).contains(&ratio) {
        let rim = (short * 29).div_ceil(1000);
        let toolbar = (short * 124).div_ceil(1000);
        if let Some(crop) = full.inset(rim, toolbar) {
            return crop;
        }
    }
    full
}

#[cfg(test)]
#[path = "../../../../../../../tests/regression/screen/unit/po_platform/iphone_aperture.rs"]
mod unit_tests;
