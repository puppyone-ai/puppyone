//! A single-window ScreenCaptureKit stream always contains the window's
//! entire bounds. Measure the fixed Apple chrome once per video size. Keep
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

// Scan in from each edge. Look for a transition shared by most of the
// middle third of a line. This rejects individual toolbar glyphs and works
// for light, dark and solid backgrounds. Ignore the outermost window stroke.
fn edge(
    short: usize,
    span: usize,
    max: usize,
    sample: impl Fn(usize, usize) -> u8,
) -> Option<usize> {
    let start = (short / 110).max(3);
    (start..max).find(|&depth| {
        (0..11)
            .filter(|&i| {
                let along = span * (10 + i) / 30;
                sample(along, depth).abs_diff(sample(along, depth - 2)) >= 7
            })
            .count()
            >= 8
    })
}

pub(super) fn measure(width: usize, height: usize, luma: impl Fn(usize, usize) -> u8) -> Aperture {
    let full = Aperture::whole(width, height);
    let short = width.min(height);
    let long = width.max(height);
    if short < 180 || long > 4096 || long * 10 < short * 14 || long > short * 3 {
        return full;
    }
    let limit = short / 16;
    let left = edge(short, height, limit, |y, x| luma(x, y));
    let right = edge(short, height, limit, |y, x| luma(width - 1 - x, y));
    let bottom = edge(short, width, limit, |x, y| luma(x, height - 1 - y));
    let top = edge(short, width, short / 5, &luma);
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
#[path = "../../../../../../tests/regression/screen/unit/po_platform/iphone_aperture.rs"]
mod unit_tests;
