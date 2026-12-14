//! Deterministic Cloud Computer Space "Livery" (涂装) model and procedural
//! 2x HiDPI BGRA raster engine, matching `liveryEngine.ts` and `v1.1.html`
//! bit-for-bit across all 6 families: `camo`, `stars`, `tartan`, `topo`,
//! `crackle`, and `signal`.
//!
//! Pure data and software rasterization live here in `po-workspace` (zero UI
//! dependencies); GPUI texture caching and presentation live in `po-ui`'s
//! `ui::livery`.
use serde::{Deserialize, Serialize};

pub const LIVERY_SEED_MODULO: u32 = 10_000;
const DPR: usize = 2;

/// Every livery is painted once, this wide (logical px), whatever its
/// banner's width. Banners show the picture 1:1 and crop it, so resizing a
/// window or dragging a pane never paints anything.
pub const LIVERY_CANVAS_WIDTH: u32 = 960;

/// Swatches and chips (28 px tall or less) show one bright star, not a
/// constellation.
const STAR_CHIP_MAX_HEIGHT: f32 = 28.0;
/// Signal samples one point every this many logical px.
const SIGNAL_SAMPLE_STEP: f32 = 6.0;

/// Where a banner holds the picture it crops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveryAnchor {
    Center,
    /// The right edge: Signal keeps its newest activity in view.
    End,
}

pub fn livery_anchor(family: LiveryFamily) -> LiveryAnchor {
    match family {
        LiveryFamily::Signal => LiveryAnchor::End,
        _ => LiveryAnchor::Center,
    }
}

/// The 6 procedural Space livery families.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LiveryFamily {
    Camo,
    Stars,
    Tartan,
    Topo,
    Crackle,
    Signal,
}

impl LiveryFamily {
    pub const ALL: [Self; 6] = [
        Self::Camo,
        Self::Stars,
        Self::Tartan,
        Self::Topo,
        Self::Crackle,
        Self::Signal,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Camo => "camo",
            Self::Stars => "stars",
            Self::Tartan => "tartan",
            Self::Topo => "topo",
            Self::Crackle => "crackle",
            Self::Signal => "signal",
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Camo => "settings.space.livery.family.camo",
            Self::Stars => "settings.space.livery.family.stars",
            Self::Tartan => "settings.space.livery.family.tartan",
            Self::Topo => "settings.space.livery.family.topo",
            Self::Crackle => "settings.space.livery.family.crackle",
            Self::Signal => "settings.space.livery.family.signal",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim() {
            "camo" => Some(Self::Camo),
            "stars" => Some(Self::Stars),
            "tartan" => Some(Self::Tartan),
            "topo" => Some(Self::Topo),
            "crackle" => Some(Self::Crackle),
            "signal" => Some(Self::Signal),
            _ => None,
        }
    }
}

/// Resolved livery specification: family + 0..9999 deterministic seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct LiverySpec {
    pub family: LiveryFamily,
    pub seed: u32,
}

/// A human Space member projected onto the `stars` constellation livery.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LiveryStarMember {
    pub id: String,
    pub here: bool,
    pub working: bool,
}

/// Options controlling live data-reactive livery elements (`stars` & `signal`).
#[derive(Clone, Debug, Default)]
pub struct LiveryPaintOptions<'a> {
    pub members: &'a [LiveryStarMember],
    /// 60 normalized 0..1 samples over the last hour, oldest -> newest.
    pub activity_buckets: &'a [f32],
    /// Static lively waveform for Settings thumbnails/previews.
    pub preview_mode: bool,
}

/// Rendered 2x HiDPI BGRA bitmap + metadata (accent RGB & twinkling star coords in CSS px).
#[derive(Clone, Debug)]
pub struct LiveryRaster {
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub bgra: Vec<u8>,
    pub accent: [u8; 3],
    pub live_stars: Vec<(f32, f32)>,
}

const CAMO_PALETTES: [[[u8; 3]; 4]; 4] = [
    // woodland
    [
        [0xA9, 0x9D, 0x72],
        [0x5D, 0x6A, 0x3A],
        [0x6A, 0x4E, 0x31],
        [0x27, 0x27, 0x20],
    ],
    // desert
    [
        [0xDC, 0xCD, 0xA6],
        [0xC0, 0xA5, 0x7A],
        [0x8E, 0x74, 0x54],
        [0x5B, 0x4C, 0x3A],
    ],
    // urban
    [
        [0xCD, 0xD0, 0xD3],
        [0x91, 0x97, 0x9D],
        [0x5C, 0x61, 0x67],
        [0x2C, 0x2F, 0x33],
    ],
    // arctic
    [
        [0xF2, 0xF4, 0xF5],
        [0xD2, 0xD9, 0xDE],
        [0xA4, 0xAF, 0xB8],
        [0x6B, 0x77, 0x83],
    ],
];

const TARTAN_THREADS: [[u8; 3]; 9] = [
    [0x1E, 0x2B, 0x4A], // navy
    [0x24, 0x45, 0x3A], // forest
    [0x9B, 0x2C, 0x2C], // red
    [0xC9, 0xA2, 0x3A], // gold
    [0x18, 0x19, 0x1B], // black
    [0xE9, 0xE2, 0xCF], // cream
    [0x5E, 0x86, 0xB5], // azure
    [0x4E, 0x3A, 0x63], // plum
    [0xA0, 0x52, 0x2D], // rust
];

const TOPO_INKS: [([u8; 3], [u8; 3]); 4] = [
    ([0xED, 0xE5, 0xD3], [0x9A, 0x74, 0x47]),
    ([0xE7, 0xEB, 0xE1], [0x5E, 0x7A, 0x5A]),
    ([0xE9, 0xE6, 0xEE], [0x6A, 0x5E, 0x86]),
    ([0xE4, 0xEC, 0xEE], [0x3F, 0x71, 0x83]),
];

const CRACKLE_GLAZES: [([u8; 3], [u8; 3]); 3] = [
    ([0xC7, 0xD4, 0xC2], [0xB4, 0xC6, 0xB2]),
    ([0xD9, 0xD3, 0xC1], [0xC8, 0xBF, 0xA8]),
    ([0xC9, 0xD2, 0xD8], [0xB3, 0xC0, 0xC9]),
];

const SIGNAL_HUES: [[u8; 3]; 3] = [[0xF2, 0xB8, 0x4B], [0x7F, 0xE0, 0xB0], [0x8F, 0xC3, 0xFF]];

const MEMBER_AVATAR_COLORS: [[u8; 3]; 12] = [
    [0xC9, 0x76, 0x5C],
    [0x5B, 0x86, 0xB8],
    [0x8A, 0x72, 0xB8],
    [0x4E, 0x9A, 0x84],
    [0xB8, 0x8B, 0x3E],
    [0x5E, 0x7B, 0xC0],
    [0xB5, 0x60, 0x7F],
    [0x7C, 0x8A, 0x3E],
    [0x6A, 0x7F, 0x8F],
    [0xA8, 0x6A, 0x4E],
    [0x5A, 0x9A, 0xA0],
    [0x8E, 0x6D, 0x4F],
];

/// Deterministic FNV-1a 32-bit hash over UTF-16 code units, matching
/// `hashLiveryString` in `liveryEngine.ts` and `v1.1.html` exactly.
pub fn hash_livery_str(s: &str) -> u32 {
    let mut h: u32 = 2_166_136_261;
    for unit in s.encode_utf16() {
        h ^= unit as u32;
        h = h.wrapping_mul(16_777_619);
    }
    h
}

pub fn normalize_seed(seed: Option<u32>) -> Option<u32> {
    seed.filter(|&s| s < LIVERY_SEED_MODULO)
}

/// Resolve a Cloud Machine's livery, falling back deterministically to its ID
/// when unset (preserving the wire/hash seed prefix `"space:{id}"` for parity
/// with `liveryEngine.ts`).
pub fn resolve_machine_livery(
    id: &str,
    explicit_family: Option<LiveryFamily>,
    explicit_seed: Option<u32>,
) -> LiverySpec {
    let family = explicit_family.unwrap_or_else(|| {
        let idx = (hash_livery_str(&format!("family:{id}")) as usize) % LIVERY_FAMILY_COUNT;
        LiveryFamily::ALL[idx]
    });
    let seed = normalize_seed(explicit_seed)
        .unwrap_or_else(|| hash_livery_str(&format!("space:{id}")) % LIVERY_SEED_MODULO);
    LiverySpec { family, seed }
}

const LIVERY_FAMILY_COUNT: usize = LiveryFamily::ALL.len();

/// Compute the next deterministic seed within the same family ("换一身").
pub fn reroll_livery_seed(seed: u32) -> u32 {
    let safe = (seed % LIVERY_SEED_MODULO) as u64;
    ((safe * 48_271 + 7) % (LIVERY_SEED_MODULO as u64)) as u32
}

/// Format serial badge (`No.0042`).
pub fn format_livery_serial(seed: u32) -> String {
    format!("No.{:04}", seed % LIVERY_SEED_MODULO)
}

fn rgb_luma(rgb: [u8; 3]) -> f32 {
    (0.2126 * rgb[0] as f32 + 0.7152 * rgb[1] as f32 + 0.0722 * rgb[2] as f32) / 255.0
}

/// Returns whether a livery family+seed reads as a dark surface so bare
/// foreground ink/icons placed directly on the banner use crisp light text
/// instead of dark charcoal.
pub fn livery_is_dark(family: LiveryFamily, seed: u32) -> bool {
    let safe = seed % LIVERY_SEED_MODULO;
    match family {
        LiveryFamily::Stars | LiveryFamily::Signal => true,
        LiveryFamily::Topo | LiveryFamily::Crackle => false,
        LiveryFamily::Camo => {
            let pal = CAMO_PALETTES[(safe as usize) % CAMO_PALETTES.len()];
            let avg = 0.30 * rgb_luma(pal[0])
                + 0.28 * rgb_luma(pal[1])
                + 0.24 * rgb_luma(pal[2])
                + 0.18 * rgb_luma(pal[3]);
            avg < 0.50
        }
        LiveryFamily::Tartan => {
            let mut r = Mulberry32::new(safe);
            let mut pick = Vec::with_capacity(4);
            while pick.len() < 4 {
                let idx = (r.next_f64() * TARTAN_THREADS.len() as f64).floor() as usize;
                let idx = idx.min(TARTAN_THREADS.len() - 1);
                if !pick.contains(&idx) {
                    pick.push(idx);
                }
            }
            let avg: f32 = pick
                .iter()
                .map(|&idx| rgb_luma(TARTAN_THREADS[idx]) * 0.95)
                .sum::<f32>()
                / pick.len() as f32;
            avg < 0.52
        }
    }
}

/// Deterministic RGB accent matching `resolveLiveryAccent` in `liveryEngine.ts`.
pub fn resolve_livery_accent(family: LiveryFamily, seed: u32) -> [u8; 3] {
    let safe = seed % LIVERY_SEED_MODULO;
    match family {
        LiveryFamily::Camo => CAMO_PALETTES[(safe as usize) % CAMO_PALETTES.len()][1],
        LiveryFamily::Stars => [0xE8, 0xC4, 0x6A],
        LiveryFamily::Tartan => {
            let mut r = Mulberry32::new(safe);
            let idx = (r.next_f64() * TARTAN_THREADS.len() as f64).floor() as usize;
            TARTAN_THREADS[idx.min(TARTAN_THREADS.len() - 1)]
        }
        LiveryFamily::Topo => TOPO_INKS[(safe as usize) % TOPO_INKS.len()].1,
        LiveryFamily::Crackle => [0xB9, 0x8A, 0x3E],
        LiveryFamily::Signal => SIGNAL_HUES[(safe as usize) % SIGNAL_HUES.len()],
    }
}

/// Deterministic collaborator avatar background color.
pub fn member_avatar_color(identity: &str) -> [u8; 3] {
    let key = if identity.is_empty() {
        "member"
    } else {
        identity
    };
    MEMBER_AVATAR_COLORS[(hash_livery_str(key) as usize) % MEMBER_AVATAR_COLORS.len()]
}

/// First uppercase character of a member's name or email.
pub fn member_avatar_initial(name: Option<&str>, email: Option<&str>) -> String {
    let source = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| email.map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or("?");
    source
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "?".to_owned())
}

// ------------------------------------------------------------------ PRNG & FBM

struct Mulberry32 {
    s: u32,
}

impl Mulberry32 {
    fn new(seed: u32) -> Self {
        Self { s: seed }
    }

    fn next_f64(&mut self) -> f64 {
        self.s = self.s.wrapping_add(0x6d2b_79f5);
        let mut t = (self.s ^ (self.s >> 15)).wrapping_mul(1 | self.s);
        t = (t.wrapping_add((t ^ (t >> 7)).wrapping_mul(61 | t))) ^ t;
        ((t ^ (t >> 14)) as f64) / 4_294_967_296.0
    }
}

struct ValueNoise2 {
    perm: [u16; 512],
    val: [f32; 256],
}

impl ValueNoise2 {
    fn new(seed: u32) -> Self {
        let mut r = Mulberry32::new(seed);
        let mut p = [0u16; 256];
        for (i, slot) in p.iter_mut().enumerate() {
            *slot = i as u16;
        }
        for i in (1..256).rev() {
            let j = (r.next_f64() * (i + 1) as f64).floor() as usize;
            p.swap(i, j);
        }
        let mut perm = [0u16; 512];
        for i in 0..512 {
            perm[i] = p[i & 255];
        }
        let mut val = [0.0f32; 256];
        for slot in &mut val {
            *slot = r.next_f64() as f32;
        }
        Self { perm, val }
    }

    #[inline]
    fn sample(&self, x: f64, y: f64) -> f64 {
        let xi = x.floor() as i64;
        let yi = y.floor() as i64;
        let fx = x - xi as f64;
        let fy = y - yi as f64;
        let u = fx * fx * (3.0 - 2.0 * fx);
        let v = fy * fy * (3.0 - 2.0 * fy);
        let xx = (xi & 255) as usize;
        let yy = (yi & 255) as usize;
        let a = self.val[self.perm[xx + self.perm[yy] as usize] as usize] as f64;
        let b = self.val[self.perm[xx + 1 + self.perm[yy] as usize] as usize] as f64;
        let c = self.val[self.perm[xx + self.perm[yy + 1] as usize] as usize] as f64;
        let d = self.val[self.perm[xx + 1 + self.perm[yy + 1] as usize] as usize] as f64;
        a + (b - a) * u + (c - a) * v + (a - b - c + d) * u * v
    }

    #[inline]
    fn fbm(&self, x: f64, y: f64, oct: usize) -> f64 {
        let mut s = 0.0;
        let mut amp = 0.5;
        let mut f = 1.0;
        let mut norm = 0.0;
        for i in 0..oct {
            let fi = i as f64;
            s += amp * self.sample(x * f + fi * 17.3, y * f - fi * 9.1);
            norm += amp;
            amp *= 0.5;
            f *= 2.03;
        }
        s / norm
    }
}

fn quantile(vals: &[f32], q: f64) -> f32 {
    let mut sample: Vec<f32> = vals.iter().step_by(7).copied().collect();
    if sample.is_empty() {
        return 0.0;
    }
    sample.sort_by(|a, b| a.total_cmp(b));
    let idx = ((q * (sample.len() - 1) as f64).floor() as usize).min(sample.len() - 1);
    sample[idx]
}

// ------------------------------------------------------------------ BGRA Canvas

struct BgraCanvas {
    w: usize,
    h: usize,
    data: Vec<u8>,
}

impl BgraCanvas {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            data: vec![0; w * h * 4],
        }
    }

    #[inline]
    fn set_opaque(&mut self, x: usize, y: usize, rgb: [u8; 3]) {
        let idx = (y * self.w + x) * 4;
        self.data[idx] = rgb[2];
        self.data[idx + 1] = rgb[1];
        self.data[idx + 2] = rgb[0];
        self.data[idx + 3] = 255;
    }

    #[inline]
    fn blend_pixel(&mut self, x: i32, y: i32, rgb: [u8; 3], alpha: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || alpha <= 0.001 {
            return;
        }
        let a = alpha.clamp(0.0, 1.0);
        let inv = 1.0 - a;
        let idx = (y as usize * self.w + x as usize) * 4;
        self.data[idx] = (self.data[idx] as f32 * inv + rgb[2] as f32 * a).round() as u8;
        self.data[idx + 1] = (self.data[idx + 1] as f32 * inv + rgb[1] as f32 * a).round() as u8;
        self.data[idx + 2] = (self.data[idx + 2] as f32 * inv + rgb[0] as f32 * a).round() as u8;
        self.data[idx + 3] = 255;
    }

    fn fill_linear_gradient(&mut self, c0: [u8; 3], c1: [u8; 3]) {
        let denom = ((self.w.saturating_sub(1)) + (self.h.saturating_sub(1))).max(1) as f32;
        for y in 0..self.h {
            for x in 0..self.w {
                let t = (x + y) as f32 / denom;
                let rgb = [
                    (c0[0] as f32 + (c1[0] as f32 - c0[0] as f32) * t).round() as u8,
                    (c0[1] as f32 + (c1[1] as f32 - c0[1] as f32) * t).round() as u8,
                    (c0[2] as f32 + (c1[2] as f32 - c0[2] as f32) * t).round() as u8,
                ];
                self.set_opaque(x, y, rgb);
            }
        }
    }

    fn fill_solid(&mut self, rgb: [u8; 3]) {
        for chunk in self.data.chunks_exact_mut(4) {
            chunk[0] = rgb[2];
            chunk[1] = rgb[1];
            chunk[2] = rgb[0];
            chunk[3] = 255;
        }
    }

    fn fill_rect_f(&mut self, x: f32, y: f32, rw: f32, rh: f32, rgb: [u8; 3], alpha: f32) {
        let x0 = (x.floor() as i32).max(0);
        let y0 = (y.floor() as i32).max(0);
        let x1 = ((x + rw).ceil() as i32).min(self.w as i32);
        let y1 = ((y + rh).ceil() as i32).min(self.h as i32);
        for py in y0..y1 {
            let cy = ((py as f32 + 1.0).min(y + rh) - (py as f32).max(y)).clamp(0.0, 1.0);
            for px in x0..x1 {
                let cx = ((px as f32 + 1.0).min(x + rw) - (px as f32).max(x)).clamp(0.0, 1.0);
                self.blend_pixel(px, py, rgb, alpha * cx * cy);
            }
        }
    }

    fn fill_circle_aa(&mut self, cx: f32, cy: f32, radius: f32, rgb: [u8; 3], alpha: f32) {
        let x0 = ((cx - radius - 1.0).floor() as i32).max(0);
        let y0 = ((cy - radius - 1.0).floor() as i32).max(0);
        let x1 = ((cx + radius + 1.0).ceil() as i32).min(self.w as i32);
        let y1 = ((cy + radius + 1.0).ceil() as i32).min(self.h as i32);
        for py in y0..y1 {
            for px in x0..x1 {
                let d = ((px as f32 + 0.5 - cx).hypot(py as f32 + 0.5 - cy)) - radius;
                let cov = (0.5 - d).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(px, py, rgb, alpha * cov);
                }
            }
        }
    }

    fn fill_radial_glow(&mut self, cx: f32, cy: f32, radius: f32, rgb: [u8; 3], peak_alpha: f32) {
        let x0 = ((cx - radius).floor() as i32).max(0);
        let y0 = ((cy - radius).floor() as i32).max(0);
        let x1 = ((cx + radius).ceil() as i32).min(self.w as i32);
        let y1 = ((cy + radius).ceil() as i32).min(self.h as i32);
        for py in y0..y1 {
            for px in x0..x1 {
                let d = (px as f32 + 0.5 - cx).hypot(py as f32 + 0.5 - cy);
                if d < radius {
                    let t = 1.0 - d / radius;
                    self.blend_pixel(px, py, rgb, peak_alpha * t * t);
                }
            }
        }
    }

    /// Distance-field anti-aliased line segment in pixel coordinates.
    #[allow(clippy::too_many_arguments)]
    fn draw_line_aa(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        width: f32,
        rgb: [u8; 3],
        alpha: f32,
    ) {
        let half = (width * 0.5).max(0.45);
        let pad = half + 1.2;
        let min_x = (x0.min(x1) - pad).floor().max(0.0) as i32;
        let min_y = (y0.min(y1) - pad).floor().max(0.0) as i32;
        let max_x = (x0.max(x1) + pad).ceil().min(self.w as f32) as i32;
        let max_y = (y0.max(y1) + pad).ceil().min(self.h as f32) as i32;
        let dx = x1 - x0;
        let dy = y1 - y0;
        let len2 = dx * dx + dy * dy;
        for py in min_y..max_y {
            let cy = py as f32 + 0.5;
            for px in min_x..max_x {
                let cx = px as f32 + 0.5;
                let t = if len2 <= 1e-6 {
                    0.0
                } else {
                    (((cx - x0) * dx + (cy - y0) * dy) / len2).clamp(0.0, 1.0)
                };
                let dist = (cx - (x0 + t * dx)).hypot(cy - (y0 + t * dy));
                let cov = (half + 0.65 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(px, py, rgb, alpha * cov);
                }
            }
        }
    }

    fn draw_polyline_aa(&mut self, pts: &[(f32, f32)], width: f32, rgb: [u8; 3], alpha: f32) {
        for seg in pts.windows(2) {
            self.draw_line_aa(seg[0].0, seg[0].1, seg[1].0, seg[1].1, width, rgb, alpha);
        }
    }
}

// ------------------------------------------------------------------ 6 Families

/// Rasterize a Space livery at 2x HiDPI into a BGRA pixel buffer for GPUI
/// `RenderImage`: [`LIVERY_CANVAS_WIDTH`] x `logical_height`. The banner's
/// width never matters; banners crop this picture (see [`livery_anchor`]).
pub fn rasterize_livery(
    spec: LiverySpec,
    logical_height: u32,
    opt: &LiveryPaintOptions<'_>,
) -> LiveryRaster {
    let lw = LIVERY_CANVAS_WIDTH as usize;
    let lh = logical_height.max(1) as usize;
    let w = lw * DPR;
    let h = lh * DPR;
    let seed = spec.seed % LIVERY_SEED_MODULO;
    let mut canvas = BgraCanvas::new(w, h);
    let (accent, live_stars) = match spec.family {
        LiveryFamily::Camo => (paint_camo(&mut canvas, seed), Vec::new()),
        LiveryFamily::Stars => paint_stars(&mut canvas, lw as f32, lh as f32, seed, opt),
        LiveryFamily::Tartan => (paint_tartan(&mut canvas, seed), Vec::new()),
        LiveryFamily::Topo => (paint_topo(&mut canvas, seed), Vec::new()),
        LiveryFamily::Crackle => (
            paint_crackle(&mut canvas, lw as f32, lh as f32, seed),
            Vec::new(),
        ),
        LiveryFamily::Signal => (
            paint_signal(&mut canvas, lw as f32, lh as f32, seed, opt),
            Vec::new(),
        ),
    };
    LiveryRaster {
        pixel_width: w as u32,
        pixel_height: h as u32,
        bgra: canvas.data,
        accent,
        live_stars,
    }
}

/// A feather-soft veil over a banner's edges so the bare computer name (left)
/// and member avatars (right) stay readable on any livery, with no pill or
/// box. It lies over the cropped picture, across the banner's own width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveryEdgeScrim {
    pub veil: [u8; 3],
    /// `(position 0..1 across the banner, veil alpha)`, linear between stops:
    /// steady over the label zone (0..16%), gone by 52%, back to a faint
    /// veil behind the avatars (78..100%).
    pub stops: [(f32, f32); 6],
}

pub fn livery_edge_scrim(family: LiveryFamily, seed: u32) -> LiveryEdgeScrim {
    let dark = livery_is_dark(family, seed);
    let veil = if dark { [10, 12, 16] } else { [248, 247, 244] };
    let left_peak = match (family, dark) {
        (LiveryFamily::Stars | LiveryFamily::Signal, _) => 0.18,
        (LiveryFamily::Topo | LiveryFamily::Crackle, _) => 0.26,
        (LiveryFamily::Camo | LiveryFamily::Tartan, true) => 0.48,
        (LiveryFamily::Camo | LiveryFamily::Tartan, false) => 0.52,
    };
    let right_peak = left_peak * 0.42;
    LiveryEdgeScrim {
        veil,
        stops: [
            (0.0, left_peak),
            (0.16, left_peak),
            (0.34, left_peak * 0.5),
            (0.52, 0.0),
            (0.78, 0.0),
            (1.0, right_peak),
        ],
    }
}

fn paint_camo(canvas: &mut BgraCanvas, seed: u32) -> [u8; 3] {
    let mut r = Mulberry32::new(seed);
    let pal = CAMO_PALETTES[(seed as usize) % CAMO_PALETTES.len()];
    let digital = (seed / 7) % 2 == 1;
    let n1 = ValueNoise2::new(seed);
    let n2 = ValueNoise2::new(seed + 101);
    let ox = r.next_f64() * 500.0;
    let oy = r.next_f64() * 500.0;
    let cell = if digital { (3 * DPR) as f64 } else { 1.0 };
    let dpr = DPR as f64;
    let oct = if digital { 3 } else { 4 };
    let mut vals = vec![0.0f32; canvas.w * canvas.h];
    for y in 0..canvas.h {
        let cy = if digital {
            ((y as f64 / cell).floor() + 0.5) * cell
        } else {
            y as f64
        };
        let sy = (cy / dpr + oy) / 17.0;
        for x in 0..canvas.w {
            let cx = if digital {
                ((x as f64 / cell).floor() + 0.5) * cell
            } else {
                x as f64
            };
            let sx = (cx / dpr + ox) / 30.0;
            let q = n2.fbm(sx * 0.6, sy * 0.6, 3);
            vals[y * canvas.w + x] = n1.fbm(sx + 2.1 * q, sy + 2.1 * q, oct) as f32;
        }
    }
    let t1 = quantile(&vals, 0.3);
    let t2 = quantile(&vals, 0.58);
    let t3 = quantile(&vals, 0.82);
    for y in 0..canvas.h {
        for x in 0..canvas.w {
            let v = vals[y * canvas.w + x];
            let col = if v < t1 {
                pal[0]
            } else if v < t2 {
                pal[1]
            } else if v < t3 {
                pal[2]
            } else {
                pal[3]
            };
            canvas.set_opaque(x, y, col);
        }
    }
    pal[1]
}

fn paint_tartan(canvas: &mut BgraCanvas, seed: u32) -> [u8; 3] {
    let mut r = Mulberry32::new(seed);
    let mut pick = Vec::with_capacity(4);
    while pick.len() < 4 {
        let idx = (r.next_f64() * TARTAN_THREADS.len() as f64).floor() as usize;
        let idx = idx.min(TARTAN_THREADS.len() - 1);
        if !pick.contains(&idx) {
            pick.push(idx);
        }
    }
    const WIDTHS: [usize; 10] = [2, 2, 4, 4, 6, 8, 10, 14, 18, 24];
    let k = 5 + (r.next_f64() * 3.0).floor() as usize;
    let mut sett: Vec<(usize, usize)> = Vec::with_capacity(k);
    for _ in 0..k {
        let col = loop {
            let candidate = pick[(r.next_f64() * pick.len() as f64).floor() as usize % pick.len()];
            if sett.last().is_none_or(|&(prev, _)| prev != candidate) {
                break candidate;
            }
        };
        let w = WIDTHS[(r.next_f64() * WIDTHS.len() as f64).floor() as usize % WIDTHS.len()];
        sett.push((col, w));
    }
    let mut full = sett.clone();
    if sett.len() > 2 {
        for &entry in sett[1..sett.len() - 1].iter().rev() {
            full.push(entry);
        }
    }
    let mut line: Vec<[u8; 3]> = Vec::new();
    for (c_idx, w) in full {
        let rgb = TARTAN_THREADS[c_idx];
        for _ in 0..w {
            line.push(rgb);
        }
    }
    let period = line.len().max(1);
    let off = (r.next_f64() * period as f64).floor() as usize % period;
    for y in 0..canvas.h {
        let ty = y / DPR;
        for x in 0..canvas.w {
            let tx = x / DPR;
            let warp = ((tx + ty) % 4) < 2;
            let base = if warp {
                line[(tx + off) % period]
            } else {
                line[(ty + off) % period]
            };
            let col = if warp {
                base
            } else {
                [
                    (base[0] as f32 * 0.9).round() as u8,
                    (base[1] as f32 * 0.9).round() as u8,
                    (base[2] as f32 * 0.9).round() as u8,
                ]
            };
            canvas.set_opaque(x, y, col);
        }
    }
    TARTAN_THREADS[pick[0]]
}

fn paint_stars(
    canvas: &mut BgraCanvas,
    lw: f32,
    lh: f32,
    seed: u32,
    opt: &LiveryPaintOptions<'_>,
) -> ([u8; 3], Vec<(f32, f32)>) {
    let mut r = Mulberry32::new(seed);
    let dpr = DPR as f32;
    canvas.fill_linear_gradient([0x0B, 0x11, 0x20], [0x14, 0x1C, 0x33]);

    // Declination arcs
    let arc_rgb = [130, 160, 220];
    for i in 0..3 {
        let cx = lw * (0.3 + r.next_f64() as f32 * 0.4);
        let cy = lh + 160.0 + i as f32 * 34.0;
        let rad = 190.0 + i as f32 * 34.0;
        let steps = 28;
        let a0 = std::f32::consts::PI * 1.1;
        let a1 = std::f32::consts::PI * 1.9;
        let pts: Vec<(f32, f32)> = (0..=steps)
            .map(|s| {
                let a = a0 + (a1 - a0) * (s as f32 / steps as f32);
                ((cx + rad * a.cos()) * dpr, (cy + rad * a.sin()) * dpr)
            })
            .collect();
        canvas.draw_polyline_aa(&pts, 0.6 * dpr, arc_rgb, 0.16);
    }

    // Right-ascension quadratic curves
    for i in 0..5 {
        let x = ((i as f32 + r.next_f64() as f32) * lw) / 5.0;
        let steps = 12;
        let pts: Vec<(f32, f32)> = (0..=steps)
            .map(|s| {
                let t = s as f32 / steps as f32;
                let inv = 1.0 - t;
                let px = inv * inv * x + 2.0 * inv * t * (x + 14.0) + t * t * (x + 4.0);
                let py = t * lh;
                (px * dpr, py * dpr)
            })
            .collect();
        canvas.draw_polyline_aa(&pts, 0.6 * dpr, arc_rgb, 0.16);
    }

    // Background starfield
    let star_count = ((lw * lh) / 55.0).floor() as usize;
    for _ in 0..star_count {
        let a = 0.15 + r.next_f64() as f32 * 0.55;
        let s = if r.next_f64() < 0.9 { 0.55 } else { 1.0 };
        let sx = r.next_f64() as f32 * lw;
        let sy = r.next_f64() as f32 * lh;
        canvas.fill_rect_f(sx * dpr, sy * dpr, s * dpr, s * dpr, [235, 240, 255], a);
    }

    let mut live_stars = Vec::new();
    if lh <= STAR_CHIP_MAX_HEIGHT {
        // Swatches see only the middle of the picture: one star just right of it.
        let x = lw * 0.5 + 1.5;
        let y = lh * 0.45;
        canvas.fill_radial_glow(x * dpr, y * dpr, 7.0 * dpr, [255, 236, 180], 0.95);
        canvas.fill_circle_aa(x * dpr, y * dpr, 1.4 * dpr, [0xFF, 0xF6, 0xDC], 1.0);
        return ([0xE8, 0xC4, 0x6A], live_stars);
    }

    let fallback = [
        LiveryStarMember {
            id: "s0".into(),
            here: true,
            working: false,
        },
        LiveryStarMember {
            id: "s1".into(),
            here: false,
            working: false,
        },
        LiveryStarMember {
            id: "s2".into(),
            here: false,
            working: false,
        },
    ];
    let members: &[LiveryStarMember] = if opt.members.is_empty() {
        &fallback
    } else {
        opt.members
    };

    // Banners show the middle of the picture, between the label and the
    // avatars; the constellation spreads with the banner's height (126 px
    // either side on the 48 px composer banner).
    let half_span = (lh - 12.0).max(8.0) * 3.5;
    let (left, right) = (lw * 0.5 - half_span, lw * 0.5 + half_span);
    let min_y = (lh * 0.18).max(6.0);
    let span_y = (lh * 0.64).max(8.0);
    let pts: Vec<(f32, f32)> = members
        .iter()
        .map(|member| {
            let mut mr = Mulberry32::new(hash_livery_str(&format!("{seed}:{}", member.id)));
            (
                left + mr.next_f64() as f32 * (right - left),
                min_y + mr.next_f64() as f32 * span_y,
            )
        })
        .collect();

    // Prim's MST constellation lines
    if pts.len() >= 2 {
        let mut in_tree = vec![0usize];
        let mut edges: Vec<(usize, usize)> = Vec::with_capacity(pts.len() - 1);
        while in_tree.len() < pts.len() {
            let mut best: Option<(usize, usize, f32)> = None;
            for &a in &in_tree {
                for b in 0..pts.len() {
                    if in_tree.contains(&b) {
                        continue;
                    }
                    let d = (pts[a].0 - pts[b].0).hypot(pts[a].1 - pts[b].1);
                    if best.is_none_or(|(_, _, bd)| d < bd) {
                        best = Some((a, b, d));
                    }
                }
            }
            let Some((a, b, _)) = best else { break };
            edges.push((a, b));
            in_tree.push(b);
        }
        for (a, b) in edges {
            canvas.draw_line_aa(
                pts[a].0 * dpr,
                pts[a].1 * dpr,
                pts[b].0 * dpr,
                pts[b].1 * dpr,
                0.7 * dpr,
                [170, 190, 235],
                0.42,
            );
        }
    }

    for (i, m) in members.iter().enumerate() {
        let (x, y) = pts[i];
        if m.here {
            canvas.fill_radial_glow(x * dpr, y * dpr, 6.0 * dpr, [255, 236, 180], 0.9);
            canvas.fill_circle_aa(x * dpr, y * dpr, 1.6 * dpr, [0xFF, 0xF6, 0xDC], 1.0);
        } else {
            canvas.fill_circle_aa(x * dpr, y * dpr, 0.9 * dpr, [200, 210, 235], 0.45);
        }
        if m.working {
            live_stars.push((x, y));
        }
    }

    ([0xE8, 0xC4, 0x6A], live_stars)
}

fn paint_topo(canvas: &mut BgraCanvas, seed: u32) -> [u8; 3] {
    let n = ValueNoise2::new(seed);
    let mut r = Mulberry32::new(seed);
    let ox = r.next_f64() * 400.0;
    let oy = r.next_f64() * 400.0;
    let (paper, ink) = TOPO_INKS[(seed as usize) % TOPO_INKS.len()];
    const LEVELS: f64 = 11.0;
    let dpr = DPR as f64;
    let mut band = vec![0i16; canvas.w * canvas.h];
    for y in 0..canvas.h {
        let sy = (y as f64 / dpr + oy) / 70.0;
        for x in 0..canvas.w {
            let sx = (x as f64 / dpr + ox) / 70.0;
            band[y * canvas.w + x] = (n.fbm(sx, sy, 4) * LEVELS * 2.2).floor() as i16;
        }
    }
    for y in 0..canvas.h {
        for x in 0..canvas.w {
            let i = y * canvas.w + x;
            let b = band[i];
            let right_b = if x + 1 < canvas.w { band[i + 1] } else { b };
            let down_b = if y + 1 < canvas.h {
                band[i + canvas.w]
            } else {
                b
            };
            let edge = right_b != b || down_b != b;
            let is_index = edge && b.max(right_b).max(down_b).rem_euclid(5) == 0;
            let near = !edge
                && ((x > 0 && band[i - 1] != b && b.rem_euclid(5) == 0)
                    || (y > 0 && band[i - canvas.w] != b && b.rem_euclid(5) == 0));
            let a = if is_index || near {
                0.85f32
            } else if edge {
                0.50
            } else {
                0.0
            };
            let col = [
                (paper[0] as f32 * (1.0 - a) + ink[0] as f32 * a).round() as u8,
                (paper[1] as f32 * (1.0 - a) + ink[1] as f32 * a).round() as u8,
                (paper[2] as f32 * (1.0 - a) + ink[2] as f32 * a).round() as u8,
            ];
            canvas.set_opaque(x, y, col);
        }
    }
    ink
}

/// Crackle's cracks run where a pixel is about as near its second-nearest
/// point as its nearest. Points are bucketed in a grid of ~2 per cell and
/// looked up ring by ring, so a pixel checks a couple dozen points instead of
/// hundreds; the answer is the same as checking all of them.
struct NearestTwoGrid {
    cell: f32,
    cols: i32,
    rows: i32,
    starts: Vec<u32>,
    points: Vec<(f32, f32)>,
}

impl NearestTwoGrid {
    fn new(pts: &[(f32, f32)], width: f32, height: f32) -> Self {
        let cell = ((2.0 * width * height) / pts.len().max(1) as f32)
            .sqrt()
            .max(1.0);
        let cols = ((width / cell).ceil() as i32).max(1);
        let rows = ((height / cell).ceil() as i32).max(1);
        let cell_of = |(x, y): (f32, f32)| -> usize {
            let col = ((x / cell).floor() as i32).clamp(0, cols - 1);
            let row = ((y / cell).floor() as i32).clamp(0, rows - 1);
            (row * cols + col) as usize
        };
        let mut starts = vec![0u32; (cols * rows) as usize + 1];
        for &p in pts {
            starts[cell_of(p) + 1] += 1;
        }
        for i in 1..starts.len() {
            starts[i] += starts[i - 1];
        }
        let mut fill = starts.clone();
        let mut points = vec![(0.0, 0.0); pts.len()];
        for &p in pts {
            let c = cell_of(p);
            points[fill[c] as usize] = p;
            fill[c] += 1;
        }
        Self {
            cell,
            cols,
            rows,
            starts,
            points,
        }
    }

    /// `sqrt(second-nearest squared distance) - sqrt(nearest squared distance)`.
    fn gap(&self, x: f32, y: f32) -> f32 {
        let cx = ((x / self.cell).floor() as i32).clamp(0, self.cols - 1);
        let cy = ((y / self.cell).floor() as i32).clamp(0, self.rows - 1);
        let mut near = (1e9f32, 1e9f32);
        let mut ring = 0i32;
        loop {
            if ring == 0 {
                self.visit(cx, cy, x, y, &mut near);
            } else {
                for col in cx - ring..=cx + ring {
                    self.visit(col, cy - ring, x, y, &mut near);
                    self.visit(col, cy + ring, x, y, &mut near);
                }
                for row in cy - ring + 1..cy + ring {
                    self.visit(cx - ring, row, x, y, &mut near);
                    self.visit(cx + ring, row, x, y, &mut near);
                }
            }
            let covers_all = cx - ring <= 0
                && cy - ring <= 0
                && cx + ring >= self.cols - 1
                && cy + ring >= self.rows - 1;
            // Any point not seen yet lies outside the searched square of cells.
            let reach = (x - (cx - ring) as f32 * self.cell)
                .min((cx + ring + 1) as f32 * self.cell - x)
                .min(y - (cy - ring) as f32 * self.cell)
                .min((cy + ring + 1) as f32 * self.cell - y);
            if covers_all || (reach > 0.0 && near.1 <= reach * reach) {
                break;
            }
            ring += 1;
        }
        near.1.sqrt() - near.0.sqrt()
    }

    /// Folds one cell's points into the `(nearest, second-nearest)` squared distances.
    fn visit(&self, col: i32, row: i32, x: f32, y: f32, near: &mut (f32, f32)) {
        if col < 0 || col >= self.cols || row < 0 || row >= self.rows {
            return;
        }
        let c = (row * self.cols + col) as usize;
        for &(px, py) in &self.points[self.starts[c] as usize..self.starts[c + 1] as usize] {
            let dx = px - x;
            let dy = py - y;
            let d = dx * dx + dy * dy;
            if d < near.0 {
                near.1 = near.0;
                near.0 = d;
            } else if d < near.1 {
                near.1 = d;
            }
        }
    }
}

fn paint_crackle(canvas: &mut BgraCanvas, lw: f32, lh: f32, seed: u32) -> [u8; 3] {
    let mut r = Mulberry32::new(seed);
    let n = ValueNoise2::new(seed + 3);
    let (g0, g1) = CRACKLE_GLAZES[(seed as usize) % CRACKLE_GLAZES.len()];
    let big_count = ((lw * lh) / 700.0).round().max(4.0) as usize;
    let small_count = ((lw * lh) / 110.0).round().max(10.0) as usize;
    let big: Vec<(f32, f32)> = (0..big_count)
        .map(|_| (r.next_f64() as f32 * lw, r.next_f64() as f32 * lh))
        .collect();
    let small: Vec<(f32, f32)> = (0..small_count)
        .map(|_| (r.next_f64() as f32 * lw, r.next_f64() as f32 * lh))
        .collect();
    let big = NearestTwoGrid::new(&big, lw, lh);
    let small = NearestTwoGrid::new(&small, lw, lh);
    const IRON: [u8; 3] = [0x3B, 0x37, 0x2F];
    const GOLD: [u8; 3] = [0xB9, 0x8A, 0x3E];
    let dpr = DPR as f64;
    for y in 0..canvas.h {
        let ly = y as f64 / dpr;
        for x in 0..canvas.w {
            let lx = x as f64 / dpr;
            let m = n.fbm(lx / 26.0, ly / 26.0, 3) as f32;
            let wx = lx as f32 + (m - 0.5) * 7.0;
            let wy = ly as f32 + (n.fbm(lx / 26.0 + 40.0, ly / 26.0, 3) as f32 - 0.5) * 7.0;
            let c0 = g0[0] as f32 + (g1[0] as f32 - g0[0] as f32) * m;
            let c1 = g0[1] as f32 + (g1[1] as f32 - g0[1] as f32) * m;
            let c2 = g0[2] as f32 + (g1[2] as f32 - g0[2] as f32) * m;
            let mut a = 0.0f32;
            let mut ink = IRON;
            let db = big.gap(wx, wy);
            if db < 0.75 {
                a = 0.78 * (1.0 - db / 0.75) + 0.2;
            } else {
                let ds = small.gap(wx, wy);
                if ds < 0.45 {
                    a = 0.55 * (1.0 - ds / 0.45);
                    ink = GOLD;
                }
            }
            let col = [
                (c0 * (1.0 - a) + ink[0] as f32 * a).round() as u8,
                (c1 * (1.0 - a) + ink[1] as f32 * a).round() as u8,
                (c2 * (1.0 - a) + ink[2] as f32 * a).round() as u8,
            ];
            canvas.set_opaque(x, y, col);
        }
    }
    GOLD
}

fn paint_signal(
    canvas: &mut BgraCanvas,
    lw: f32,
    lh: f32,
    seed: u32,
    opt: &LiveryPaintOptions<'_>,
) -> [u8; 3] {
    let dpr = DPR as f32;
    canvas.fill_solid([0x12, 0x14, 0x18]);

    // Oscilloscope grid
    let mut gx = 6.0;
    while gx < lw {
        canvas.draw_line_aa(
            gx * dpr,
            0.0,
            gx * dpr,
            lh * dpr,
            0.6 * dpr,
            [255, 255, 255],
            0.05,
        );
        gx += 12.0;
    }
    let mut gy = 6.0;
    while gy < lh {
        canvas.draw_line_aa(
            0.0,
            gy * dpr,
            lw * dpr,
            gy * dpr,
            0.6 * dpr,
            [255, 255, 255],
            0.05,
        );
        gy += 12.0;
    }

    let samples = (lw / SIGNAL_SAMPLE_STEP).floor() as usize + 1;
    let working_count = opt.members.iter().filter(|m| m.working).count();
    let mut data = Vec::with_capacity(samples);
    if !opt.preview_mode && !opt.activity_buckets.is_empty() {
        let len = opt.activity_buckets.len();
        let baseline = if working_count > 0 { 0.14 } else { 0.06 };
        for i in 0..samples {
            let pos = (i as f32 / (samples - 1) as f32) * (len.saturating_sub(1) as f32);
            let lo = (pos.floor() as usize).min(len - 1);
            let hi = (lo + 1).min(len - 1);
            let frac = pos - lo as f32;
            let sample = opt.activity_buckets[lo] * (1.0 - frac) + opt.activity_buckets[hi] * frac;
            data.push(sample.clamp(baseline, 1.0));
        }
    } else {
        let busy = if opt.preview_mode {
            2
        } else {
            working_count.max(1)
        };
        let mut rr = Mulberry32::new(seed);
        let mut level = 0.1f32;
        for _ in 0..samples {
            if rr.next_f64() < 0.07 {
                level = 0.25 + rr.next_f64() as f32 * 0.75 * (busy as f32 / 2.0).min(1.0);
            }
            level *= 0.93;
            data.push(level);
        }
    }

    let color = SIGNAL_HUES[(seed as usize) % SIGNAL_HUES.len()];
    let max_amp = (lh * 0.5 - 5.0).max(2.0);
    let pts: Vec<(f32, f32)> = (0..samples)
        .map(|i| {
            let x = (i as f32 / (samples - 1) as f32) * lw;
            let amp = data[i] * max_amp;
            let y = lh * 0.5 + (i as f32 * 1.7 + seed as f32).sin() * amp;
            (x * dpr, y * dpr)
        })
        .collect();
    // Soft phosphor glow + crisp core trace
    canvas.draw_polyline_aa(&pts, 4.6 * dpr, color, 0.14);
    canvas.draw_polyline_aa(&pts, 2.4 * dpr, color, 0.30);
    canvas.draw_polyline_aa(&pts, 1.15 * dpr, color, 0.96);
    color
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn deterministic_hash_resolution_and_reroll_match_ts_engine() {
        assert_eq!(hash_livery_str("space:org-1"), 0xf756_71af);
        let spec = resolve_machine_livery("org-1", None, None);
        assert_eq!(spec.seed, hash_livery_str("space:org-1") % 10_000);
        assert_eq!(
            spec.family,
            LiveryFamily::ALL[(hash_livery_str("family:org-1") as usize) % 6]
        );
        assert_eq!(reroll_livery_seed(42), (42 * 48_271 + 7) % 10_000);
        assert_eq!(format_livery_serial(7), "No.0007");
        assert_eq!(format_livery_serial(4821), "No.4821");
    }

    #[test]
    fn explicit_overrides_and_out_of_range_seed_fallback() {
        let explicit = resolve_machine_livery("org-1", Some(LiveryFamily::Crackle), Some(321));
        assert_eq!(explicit.family, LiveryFamily::Crackle);
        assert_eq!(explicit.seed, 321);

        let fallback = resolve_machine_livery("org-1", Some(LiveryFamily::Tartan), Some(99_999));
        assert_eq!(fallback.family, LiveryFamily::Tartan);
        assert_eq!(fallback.seed, hash_livery_str("space:org-1") % 10_000);
    }

    #[test]
    fn rasterizes_all_six_families_at_2x_dpi() {
        let members = vec![
            LiveryStarMember {
                id: "u-1".into(),
                here: true,
                working: true,
            },
            LiveryStarMember {
                id: "u-2".into(),
                here: true,
                working: false,
            },
            LiveryStarMember {
                id: "u-3".into(),
                here: false,
                working: false,
            },
        ];
        let buckets = vec![0.1, 0.4, 0.8, 0.5, 0.2];
        let opt = LiveryPaintOptions {
            members: &members,
            activity_buckets: &buckets,
            preview_mode: false,
        };
        for family in LiveryFamily::ALL {
            let raster = rasterize_livery(LiverySpec { family, seed: 1234 }, 40, &opt);
            // One picture per livery and height, always the canvas width.
            assert_eq!(raster.pixel_width, LIVERY_CANVAS_WIDTH * 2);
            assert_eq!(raster.pixel_height, 80);
            assert_eq!(
                raster.bgra.len(),
                (LIVERY_CANVAS_WIDTH * 2 * 80 * 4) as usize
            );
            assert_eq!(raster.accent, resolve_livery_accent(family, 1234));
            if family == LiveryFamily::Stars {
                assert_eq!(raster.live_stars.len(), 1);
                // The constellation sits in the middle band banners show.
                let (x, _) = raster.live_stars[0];
                assert!((x - LIVERY_CANVAS_WIDTH as f32 / 2.0).abs() <= (40.0 - 12.0) * 3.5);
            }
        }
        // Swatches (<= 28 px tall) show one star, no constellation.
        let swatch = rasterize_livery(
            LiverySpec {
                family: LiveryFamily::Stars,
                seed: 1234,
            },
            26,
            &opt,
        );
        assert!(swatch.live_stars.is_empty());
        assert_eq!(livery_anchor(LiveryFamily::Signal), LiveryAnchor::End);
        assert_eq!(livery_anchor(LiveryFamily::Crackle), LiveryAnchor::Center);

        // Dark/light polarity picks the edge scrim's veil.
        assert!(livery_is_dark(LiveryFamily::Stars, 0));
        assert!(livery_is_dark(LiveryFamily::Signal, 0));
        assert!(!livery_is_dark(LiveryFamily::Topo, 0));
        assert!(!livery_is_dark(LiveryFamily::Crackle, 0));
        assert!(livery_is_dark(LiveryFamily::Camo, 0)); // woodland
        assert!(!livery_is_dark(LiveryFamily::Camo, 3)); // arctic
        let scrim = livery_edge_scrim(LiveryFamily::Camo, 0);
        assert_eq!(scrim.veil, [10, 12, 16]);
        assert_eq!(scrim.stops[0], (0.0, 0.48));
        assert_eq!(scrim.stops[3], (0.52, 0.0));
        assert!((scrim.stops[5].1 - 0.48 * 0.42).abs() < 1e-6);
    }

    /// The grid finds the same two nearest points as checking every point.
    #[test]
    fn crackle_grid_matches_checking_every_point() {
        let brute = |pts: &[(f32, f32)], x: f32, y: f32| {
            let (mut d1, mut d2) = (1e9f32, 1e9f32);
            for &(px, py) in pts {
                let (dx, dy) = (px - x, py - y);
                let d = dx * dx + dy * dy;
                if d < d1 {
                    d2 = d1;
                    d1 = d;
                } else if d < d2 {
                    d2 = d;
                }
            }
            d2.sqrt() - d1.sqrt()
        };
        let mut r = Mulberry32::new(99);
        for (w, h, count) in [
            (960.0, 48.0, 66),
            (960.0, 48.0, 419),
            (28.0, 14.0, 10),
            (300.0, 24.0, 4),
        ] {
            let pts: Vec<(f32, f32)> = (0..count)
                .map(|_| (r.next_f64() as f32 * w, r.next_f64() as f32 * h))
                .collect();
            let grid = NearestTwoGrid::new(&pts, w, h);
            for _ in 0..4000 {
                // Warped pixels land up to 3.5 px outside the picture.
                let x = r.next_f64() as f32 * (w + 8.0) - 4.0;
                let y = r.next_f64() as f32 * (h + 8.0) - 4.0;
                assert_eq!(grid.gap(x, y), brute(&pts, x, y), "{w}x{h} at ({x}, {y})");
            }
        }
    }
}
