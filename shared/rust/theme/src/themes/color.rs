//! Colours: sRGB with straight (not premultiplied) alpha, channels 0–1.

/// One sRGB colour.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    /// Straight-alpha sRGB in 0xRRGGBBAA order.
    pub fn from_packed(value: u32) -> Self {
        let [r, g, b, a] = value.to_be_bytes().map(|c| c as f32 / 255.);
        Self { r, g, b, a }
    }
    pub fn packed(self) -> u32 {
        u32::from_be_bytes(self.bytes())
    }

    pub const TRANSPARENT: Self = Self {
        r: 0.,
        g: 0.,
        b: 0.,
        a: 0.,
    };

    /// `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.
    pub fn parse_hex(text: &str) -> Option<Self> {
        let hex = text.trim().strip_prefix('#')?;
        let digits: Vec<u8> = hex
            .chars()
            .map(|c| c.to_digit(16).map(|d| d as u8))
            .collect::<Option<_>>()?;
        let pair = |hi: u8, lo: u8| f32::from(hi * 16 + lo) / 255.;
        let [r, g, b, a] = match digits[..] {
            [r, g, b] => [pair(r, r), pair(g, g), pair(b, b), 1.],
            [r, g, b, a] => [pair(r, r), pair(g, g), pair(b, b), pair(a, a)],
            [r1, r2, g1, g2, b1, b2] => [pair(r1, r2), pair(g1, g2), pair(b1, b2), 1.],
            [r1, r2, g1, g2, b1, b2, a1, a2] => {
                [pair(r1, r2), pair(g1, g2), pair(b1, b2), pair(a1, a2)]
            }
            _ => return None,
        };
        Some(Self { r, g, b, a })
    }

    /// Several colours mixed in sRGB with premultiplied alpha: weights that
    /// sum below 1 leave the rest transparent (a nested `color-mix` is one
    /// such list); a larger sum is scaled down.
    pub fn mix_all(parts: &[(Self, f32)]) -> Self {
        let sum: f64 = parts.iter().map(|(_, w)| f64::from(*w)).sum();
        if sum <= 0. {
            return Self::TRANSPARENT;
        }
        let scale = if sum > 1. { 1. / sum } else { 1. };
        let weight = |w: f32| f64::from(w) * scale;
        let alpha: f64 = parts.iter().map(|(c, w)| f64::from(c.a) * weight(*w)).sum();
        let channel = |pick: fn(&Self) -> f32| {
            if alpha == 0. {
                return 0.;
            }
            let premultiplied: f64 = parts
                .iter()
                .map(|(c, w)| f64::from(pick(c)) * f64::from(c.a) * weight(*w))
                .sum();
            (premultiplied / alpha) as f32
        };
        Self {
            r: channel(|c| c.r),
            g: channel(|c| c.g),
            b: channel(|c| c.b),
            a: alpha as f32,
        }
    }

    /// `color-mix(in srgb, a wa, b wb)` with premultiplied alpha, weights
    /// as fractions: a sum above 1 is scaled down, a smaller sum scales the
    /// alpha. (The product's themes were written with these semantics.)
    pub fn mix(a: Self, wa: f32, b: Self, wb: f32) -> Self {
        let (wa, wb) = (f64::from(wa), f64::from(wb));
        let sum = wa + wb;
        if sum <= 0. {
            return Self::TRANSPARENT;
        }
        let multiplier = sum.min(1.);
        let (wa, wb) = (wa / sum, wb / sum);
        let (aa, ba) = (f64::from(a.a), f64::from(b.a));
        let alpha = aa * wa + ba * wb;
        let channel = |x: f32, y: f32| {
            if alpha == 0. {
                0.
            } else {
                ((f64::from(x) * aa * wa + f64::from(y) * ba * wb) / alpha) as f32
            }
        };
        Self {
            r: channel(a.r, b.r),
            g: channel(a.g, b.g),
            b: channel(a.b, b.b),
            a: (alpha * multiplier) as f32,
        }
    }

    fn bytes(self) -> [u8; 4] {
        [self.r, self.g, self.b, self.a].map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
    }

    /// `#rrggbb` when opaque, else `#rrggbbaa`: how theme files write it.
    pub fn to_hex(self) -> String {
        let [r, g, b, a] = self.bytes();
        if a == 255 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }

    /// `#rrggbb` when opaque, otherwise `rgba(r,g,b,a)` with whole channels
    /// and four alpha decimals: the CSS value web content receives.
    pub fn to_css(self) -> String {
        let [r, g, b, _] = self.bytes();
        if self.a >= 0.999 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            let a: f64 = format!("{:.4}", self.a).parse().unwrap_or(0.);
            format!("rgba({r},{g},{b},{a})")
        }
    }
}
