//! The ADE retro computer family (`ade-drawer-cleanup/v1.html`, Direction B —
//! "统一画法：名人的外形，通用款的画法"):
//!
//! 12 iconic Hall-of-Fame computer silhouettes (`MacBook`, `AppleII`, `Lisa`,
//! `Mac1984`, `NextCube`, `IMacG3`, `IMacG4`, `MacPro13`, `ThinkPad`,
//! `Spectrum`, `Cray1`, `Alto`) painted in one unified flat style — solid body
//! color from the quiet product palette with true vector hollow cutouts
//! (`FillRule::EvenOdd`) for screens and chassis details so every silhouette
//! adapts cleanly to light, dark, hover, selected and themed surfaces, plus a
//! blinking screen cursor (or green chassis LED on headless machines) whenever
//! an Agent is actively working on that computer.
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    f32::consts::PI,
    sync::OnceLock,
    time::Duration,
};

/// The 12 Hall-of-Fame computer silhouettes in unified flat style (`v1.html` B).
///
/// Legacy kebab-case names (`laptop`, `imac`, `classic`, `crt`, `tower`,
/// `mini`, `handheld`, `tablet`) deserialize seamlessly onto their closest
/// retro sibling so existing saved library files never break.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ComputerShape {
    /// Modern MacBook silhouette (`This Mac` default).
    #[default]
    #[serde(rename = "macbook", alias = "laptop")]
    MacBook,
    /// Apple II (1977) — "Green screen".
    #[serde(rename = "apple2", alias = "crt")]
    AppleII,
    /// Apple Lisa (1983) — "Lisa".
    #[serde(rename = "lisa")]
    Lisa,
    /// Macintosh 128K (1984) — "1984".
    #[serde(rename = "mac1984", alias = "classic")]
    Mac1984,
    /// NeXT Cube (1988) — "Cube".
    #[serde(rename = "nextcube")]
    NextCube,
    /// iMac G3 (1998) — "Bondi".
    #[serde(rename = "imacg3", alias = "imac")]
    IMacG3,
    /// iMac G4 (2002) — "Lamp".
    #[serde(rename = "imacg4")]
    IMacG4,
    /// Mac Pro (2013) — "Trash can".
    #[serde(rename = "macpro13", alias = "tower")]
    MacPro13,
    /// IBM ThinkPad (1992) — "Red dot".
    #[serde(rename = "thinkpad")]
    ThinkPad,
    /// ZX Spectrum (1982) — "Rainbow".
    #[serde(rename = "spectrum", alias = "mini")]
    Spectrum,
    /// Cray-1 (1976) — "Love seat".
    #[serde(rename = "cray1", alias = "handheld")]
    Cray1,
    /// Xerox Alto (1973) — "Portrait".
    #[serde(rename = "alto", alias = "tablet")]
    Alto,
}

impl ComputerShape {
    /// Display order matching `v1.html` `fameKeys` (2 rows of 6 or 3 rows of 4).
    pub const ALL: [Self; 12] = [
        Self::MacBook,
        Self::AppleII,
        Self::Lisa,
        Self::Mac1984,
        Self::NextCube,
        Self::IMacG3,
        Self::IMacG4,
        Self::MacPro13,
        Self::ThinkPad,
        Self::Spectrum,
        Self::Cray1,
        Self::Alto,
    ];

    /// Cloud-computer auto-assignment order matching `v1.html` `FLEET` & `v3.html`
    /// (`Bondi`, `Cube`, `Lamp`, `1984`, `Green screen`, `Rainbow`, `Love seat`,
    /// `Red dot`, `Portrait`, `Lisa`, `Trash can`, `This Mac`).
    const CLOUD_ORDER: [Self; 12] = [
        Self::IMacG3,
        Self::NextCube,
        Self::IMacG4,
        Self::Mac1984,
        Self::AppleII,
        Self::Spectrum,
        Self::Cray1,
        Self::ThinkPad,
        Self::Alto,
        Self::Lisa,
        Self::MacPro13,
        Self::MacBook,
    ];

    /// The 11 Hall-of-Fame retro computers offered in ADE's "New cloud machine"
    /// picker strip (`ade-new-machine/v1.html` `ORDER`).
    pub const CLOUD_PICKER_ORDER: [Self; 11] = [
        Self::IMacG3,
        Self::NextCube,
        Self::IMacG4,
        Self::AppleII,
        Self::Lisa,
        Self::Mac1984,
        Self::ThinkPad,
        Self::MacPro13,
        Self::Spectrum,
        Self::Cray1,
        Self::Alto,
    ];

    /// Historical model name shown under the editable name (`ade-new-machine/v1.html`).
    pub const fn real_name(self) -> &'static str {
        match self {
            Self::MacBook => "MacBook",
            Self::AppleII => "Apple II",
            Self::Lisa => "Lisa",
            Self::Mac1984 => "Macintosh",
            Self::NextCube => "NeXT Cube",
            Self::IMacG3 => "iMac G3",
            Self::IMacG4 => "iMac G4",
            Self::MacPro13 => "Mac Pro",
            Self::ThinkPad => "ThinkPad",
            Self::Spectrum => "ZX Spectrum",
            Self::Cray1 => "Cray-1",
            Self::Alto => "Xerox Alto",
        }
    }

    /// Release year shown alongside [`Self::real_name`] (`"{real} · {year}"`).
    pub const fn year(self) -> u16 {
        match self {
            Self::MacBook => 2006,
            Self::AppleII => 1977,
            Self::Lisa => 1983,
            Self::Mac1984 => 1984,
            Self::NextCube => 1988,
            Self::IMacG3 => 1998,
            Self::IMacG4 => 2002,
            Self::MacPro13 => 2013,
            Self::ThinkPad => 1992,
            Self::Spectrum => 1982,
            Self::Cray1 => 1976,
            Self::Alto => 1973,
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::MacBook => "puppytwo.computer.shape.macbook",
            Self::AppleII => "puppytwo.computer.shape.apple2",
            Self::Lisa => "puppytwo.computer.shape.lisa",
            Self::Mac1984 => "puppytwo.computer.shape.mac1984",
            Self::NextCube => "puppytwo.computer.shape.nextcube",
            Self::IMacG3 => "puppytwo.computer.shape.imacg3",
            Self::IMacG4 => "puppytwo.computer.shape.imacg4",
            Self::MacPro13 => "puppytwo.computer.shape.macpro13",
            Self::ThinkPad => "puppytwo.computer.shape.thinkpad",
            Self::Spectrum => "puppytwo.computer.shape.spectrum",
            Self::Cray1 => "puppytwo.computer.shape.cray1",
            Self::Alto => "puppytwo.computer.shape.alto",
        }
    }

    pub const fn id(self) -> &'static str {
        match self {
            Self::MacBook => "macbook",
            Self::AppleII => "apple2",
            Self::Lisa => "lisa",
            Self::Mac1984 => "mac1984",
            Self::NextCube => "nextcube",
            Self::IMacG3 => "imacg3",
            Self::IMacG4 => "imacg4",
            Self::MacPro13 => "macpro13",
            Self::ThinkPad => "thinkpad",
            Self::Spectrum => "spectrum",
            Self::Cray1 => "cray1",
            Self::Alto => "alto",
        }
    }

    /// Parses a persisted shape identifier (case-insensitive, including legacy
    /// aliases) back into a [`ComputerShape`].
    pub fn parse_id(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "macbook" | "laptop" => Some(Self::MacBook),
            "apple2" | "crt" => Some(Self::AppleII),
            "lisa" => Some(Self::Lisa),
            "mac1984" | "classic" => Some(Self::Mac1984),
            "nextcube" => Some(Self::NextCube),
            "imacg3" | "imac" => Some(Self::IMacG3),
            "imacg4" => Some(Self::IMacG4),
            "macpro13" | "tower" => Some(Self::MacPro13),
            "thinkpad" => Some(Self::ThinkPad),
            "spectrum" | "mini" => Some(Self::Spectrum),
            "cray1" | "handheld" => Some(Self::Cray1),
            "alto" | "tablet" => Some(Self::Alto),
            _ => None,
        }
    }

    /// Screen rect `(x, y, w, h)` in 24×24 coordinates for screen-bearing shapes.
    const fn screen(self) -> Option<(f32, f32, f32, f32)> {
        match self {
            Self::MacBook => Some((4.6, 5.0, 14.8, 9.4)),
            Self::AppleII => Some((7.6, 3.4, 8.8, 7.4)),
            Self::Lisa => Some((3.2, 5.7, 10.6, 8.4)),
            Self::Mac1984 => Some((6.4, 3.6, 11.2, 9.0)),
            Self::IMacG3 => Some((5.0, 4.0, 14.0, 9.6)),
            Self::IMacG4 => Some((4.9, 3.4, 14.2, 8.0)),
            Self::ThinkPad => Some((4.6, 5.0, 14.8, 9.4)),
            Self::Alto => Some((7.4, 2.8, 9.2, 12.4)),
            Self::NextCube | Self::MacPro13 | Self::Spectrum | Self::Cray1 => None,
        }
    }

    /// Status LED center `(cx, cy)` in 24×24 coordinates for headless chassis shapes.
    const fn led(self) -> Option<(f32, f32)> {
        match self {
            Self::NextCube => Some((7.0, 15.6)),
            Self::MacPro13 => Some((12.0, 17.6)),
            Self::Spectrum => Some((4.2, 15.6)),
            Self::Cray1 => Some((12.0, 9.0)),
            _ => None,
        }
    }

    /// Detects the local computer's real hardware form factor once (`MacBook` →
    /// `MacBook`, `iMac` → `IMacG4`, `MacPro`/`MacStudio` → `MacPro13`).
    pub fn detect_local() -> Self {
        static DETECTED: OnceLock<ComputerShape> = OnceLock::new();
        *DETECTED.get_or_init(|| {
            crate::platform::os::hardware_model()
                .as_deref()
                .map(Self::from_hardware_model)
                .unwrap_or(Self::MacBook)
        })
    }

    fn from_hardware_model(model: &str) -> Self {
        if model.starts_with("imac") {
            Self::IMacG4
        } else if model.starts_with("macpro") || model.starts_with("macstudio") {
            Self::MacPro13
        } else {
            Self::MacBook
        }
    }
}

/// The 8 quiet curated computer palette colors (`v1.html` `QUIET`).
pub const COMPUTER_COLORS: [u32; 8] = [
    0x5F6670, // Slate (This Mac default)
    0x5D7D9C, // Steel Blue (Personal default in v1/v3)
    0x8C71A8, // Muted Violet
    0x618F78, // Sage Green
    0x9C7C57, // Warm Ochre
    0x9C616E, // Dusty Rose
    0x7A8C5C, // Olive
    0x5C8A8A, // Muted Teal
];

/// Localization key for one of [`COMPUTER_COLORS`].
pub const fn computer_color_label_key(color: u32) -> &'static str {
    match color {
        0x5F6670 => "puppytwo.computer.color.slate",
        0x5D7D9C => "puppytwo.computer.color.steel",
        0x8C71A8 => "puppytwo.computer.color.violet",
        0x618F78 => "puppytwo.computer.color.sage",
        0x9C7C57 => "puppytwo.computer.color.ochre",
        0x9C616E => "puppytwo.computer.color.rose",
        0x7A8C5C => "puppytwo.computer.color.olive",
        0x5C8A8A => "puppytwo.computer.color.teal",
        _ => "puppytwo.computer.color",
    }
}

/// Cloud-computer auto-color order matching `v1.html` `QUIET[1..]` so the first
/// Cloud Computer receives Steel Blue (`#5D7D9C`), then Muted Violet, Sage
/// Green, Warm Ochre, Dusty Rose, Olive, Muted Teal, Slate.
const CLOUD_COLOR_ORDER: [u32; 8] = [
    0x5D7D9C,
    0x8C71A8,
    0x618F78,
    0x9C7C57,
    0x9C616E,
    0x7A8C5C,
    0x5C8A8A,
    0x5F6670,
];

use crate::workspace::cloud::livery::{LiveryFamily, LiverySpec, resolve_machine_livery};

/// Sentinel stored in legacy [`ComputerIdentity::banner_color`] to explicitly
/// keep the composer banner neutral gray instead of inheriting color.
pub const BANNER_COLOR_NONE: u32 = 0;

/// Per-computer banner appearance shown directly above the ADE initial
/// new-chat composer (`launcher-place`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ComputerBanner {
    /// Clean neutral gray tray (no tint or pattern).
    Neutral,
    /// Soft tinted solid color banner (`0xRRGGBB`).
    Color { color: u32 },
    /// Procedural livery pattern (`camo`, `stars`, `tartan`, `topo`, `crackle`, `signal`) + seed.
    Livery { family: LiveryFamily, seed: u32 },
}

impl ComputerBanner {
    pub const fn livery_spec(self) -> Option<LiverySpec> {
        match self {
            Self::Livery { family, seed } => Some(LiverySpec { family, seed }),
            _ => None,
        }
    }

    pub const fn solid_color(self) -> Option<u32> {
        match self {
            Self::Color { color } => Some(color),
            _ => None,
        }
    }
}

/// User-editable visual identity for one computer (`This Mac` or a Cloud Computer).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComputerIdentity {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub shape: ComputerShape,
    #[serde(default = "default_local_color")]
    pub color: u32,
    /// Legacy explicit banner color (seamlessly migrated by [`Self::resolved_banner`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner_color: Option<u32>,
    /// Explicit per-computer composer banner appearance (`None` uses this
    /// computer's default: deterministic per-computer livery on Cloud Computers,
    /// calm neutral gray on `This Mac`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<ComputerBanner>,
}

fn default_local_color() -> u32 {
    COMPUTER_COLORS[0]
}

impl ComputerIdentity {
    /// Default identity for This Mac: hardware form factor + calm slate.
    pub fn local_default() -> Self {
        Self {
            name: None,
            shape: ComputerShape::detect_local(),
            color: COMPUTER_COLORS[0],
            banner_color: None,
            banner: None,
        }
    }

    /// Assigns a distinct default `(shape, color)` for a Cloud Computer at
    /// `slot_index`, skipping shapes and colors already taken by earlier computers.
    pub fn cloud_default(
        slot_index: usize,
        used_shapes: &HashSet<ComputerShape>,
        used_colors: &HashSet<u32>,
    ) -> Self {
        let shape = ComputerShape::CLOUD_ORDER
            .iter()
            .copied()
            .find(|s| !used_shapes.contains(s))
            .unwrap_or(ComputerShape::CLOUD_ORDER[slot_index % ComputerShape::CLOUD_ORDER.len()]);
        let color = CLOUD_COLOR_ORDER
            .iter()
            .copied()
            .find(|c| !used_colors.contains(c))
            .unwrap_or(CLOUD_COLOR_ORDER[slot_index % CLOUD_COLOR_ORDER.len()]);
        Self {
            name: None,
            shape,
            color,
            banner_color: None,
            banner: None,
        }
    }

    /// Effective per-computer composer banner appearance.
    ///
    /// Precedence:
    /// 1. Explicit `banner` (`Neutral`, `Color`, or `Livery`).
    /// 2. Legacy `banner_color` (`BANNER_COLOR_NONE` -> `Neutral`, `hex` -> `Color`).
    /// 3. Per-computer default:
    ///    - Cloud Computers: deterministic per-computer livery seeded by `computer_key`.
    ///    - `This Mac`: calm `Neutral` gray (or `Color` if the user customized
    ///      `This Mac`'s color away from default Slate).
    pub fn resolved_banner(&self, computer_key: &str, hosted: bool) -> ComputerBanner {
        if let Some(banner) = self.banner {
            return banner;
        }
        if let Some(color) = self.banner_color {
            return if color == BANNER_COLOR_NONE {
                ComputerBanner::Neutral
            } else {
                ComputerBanner::Color { color }
            };
        }
        if hosted {
            let spec = resolve_machine_livery(computer_key, None, None);
            ComputerBanner::Livery {
                family: spec.family,
                seed: spec.seed,
            }
        } else if self.color != COMPUTER_COLORS[0] {
            ComputerBanner::Color { color: self.color }
        } else {
            ComputerBanner::Neutral
        }
    }

    /// Deterministic, order-independent fallback `(shape, color)` derived purely
    /// from `project_id` so legacy Cloud Machines without a cloud-persisted
    /// `appearance` render identically on every device and regardless of list order.
    pub fn cloud_deterministic(project_id: &str) -> Self {
        let seed = crate::workspace::cloud::services::deterministic_appearance_seed(project_id);
        let shape_hash = u32::from_le_bytes([seed[0], seed[1], seed[2], seed[3]]) as usize;
        let color_hash = u32::from_le_bytes([seed[4], seed[5], seed[6], seed[7]]) as usize;
        let shape = ComputerShape::CLOUD_PICKER_ORDER[shape_hash % ComputerShape::CLOUD_PICKER_ORDER.len()];
        let vibrant = &COMPUTER_COLORS[1..];
        let color = vibrant[color_hash % vibrant.len()];
        Self {
            name: None,
            shape,
            color,
            banner_color: None,
            banner: None,
        }
    }

    /// Converts this local [`ComputerIdentity`] into the cloud-persisted
    /// [`ProjectAppearance`](crate::workspace::cloud::services::ProjectAppearance)
    /// wire contract.
    pub fn to_cloud_appearance(&self) -> crate::workspace::cloud::services::ProjectAppearance {
        use crate::workspace::cloud::services::{
            ProjectAppearance, ProjectAppearanceBanner, format_hex_color,
        };
        let explicit_banner = self.banner.or_else(|| {
            self.banner_color.map(|c| {
                if c == BANNER_COLOR_NONE {
                    ComputerBanner::Neutral
                } else {
                    ComputerBanner::Color { color: c }
                }
            })
        });
        let banner = explicit_banner.map(|b| match b {
            ComputerBanner::Neutral => ProjectAppearanceBanner {
                kind: "neutral".into(),
                ..Default::default()
            },
            ComputerBanner::Color { color } => ProjectAppearanceBanner {
                kind: "color".into(),
                color: Some(format_hex_color(color)),
                ..Default::default()
            },
            ComputerBanner::Livery { family, seed } => ProjectAppearanceBanner {
                kind: "livery".into(),
                family: Some(family.key().to_owned()),
                seed: Some(seed),
                ..Default::default()
            },
        });
        ProjectAppearance {
            version: 1,
            shape: Some(self.shape.id().to_owned()),
            color: Some(format_hex_color(self.color)),
            banner,
            ..Default::default()
        }
    }

    /// Hydrates a [`ComputerIdentity`] from cloud-persisted `projects.appearance`,
    /// preserving any local nickname alias and falling back deterministically for
    /// omitted or unrecognized fields.
    pub fn from_cloud_appearance(
        project_id: &str,
        appearance: &crate::workspace::cloud::services::ProjectAppearance,
        existing_local: Option<&Self>,
    ) -> Self {
        let mut resolved = existing_local
            .cloned()
            .unwrap_or_else(|| Self::cloud_deterministic(project_id));
        if let Some(shape) = appearance.shape.as_deref().and_then(ComputerShape::parse_id) {
            resolved.shape = shape;
        }
        if let Some(color) = appearance
            .color
            .as_deref()
            .and_then(crate::workspace::cloud::services::parse_hex_color)
        {
            resolved.color = color;
        }
        if let Some(banner) = appearance.banner.as_ref() {
            match banner.kind.trim().to_ascii_lowercase().as_str() {
                "neutral" => {
                    resolved.banner = Some(ComputerBanner::Neutral);
                    resolved.banner_color = None;
                }
                "color" => {
                    if let Some(color) = banner
                        .color
                        .as_deref()
                        .and_then(crate::workspace::cloud::services::parse_hex_color)
                    {
                        resolved.banner = Some(ComputerBanner::Color { color });
                        resolved.banner_color = None;
                    }
                }
                "livery" => {
                    if let Some(family) = banner.family.as_deref().and_then(LiveryFamily::parse) {
                        let seed = banner
                            .seed
                            .unwrap_or_else(|| resolve_machine_livery(project_id, None, None).seed);
                        resolved.banner = Some(ComputerBanner::Livery { family, seed });
                        resolved.banner_color = None;
                    }
                }
                _ => {}
            }
        }
        resolved
    }

    /// Sets an explicit per-computer banner and clears legacy `banner_color`.
    pub fn set_banner(&mut self, banner: ComputerBanner) {
        self.banner = Some(banner);
        self.banner_color = None;
    }
}

/// Crisp vector icon for a computer in the unified flat retro family (`v1.html` B).
#[derive(IntoElement)]
pub struct ComputerMark {
    shape: ComputerShape,
    color: u32,
    size: f32,
    busy: bool,
    still: bool,
    anim_id: Option<SharedString>,
    ink_override: Option<(Rgba, bool)>,
}

impl ComputerMark {
    pub fn new(shape: ComputerShape, color: u32) -> Self {
        Self {
            shape,
            color,
            size: 16.,
            busy: false,
            still: false,
            anim_id: None,
            ink_override: None,
        }
    }

    pub fn from_identity(identity: &ComputerIdentity) -> Self {
        Self::new(identity.shape, identity.color)
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// Overrides the silhouette fill color & surface polarity (used when
    /// placing the icon directly on a patterned livery banner without a pill).
    pub fn ink(mut self, color: Rgba, on_dark: bool) -> Self {
        self.ink_override = Some((color, on_dark));
        self
    }

    /// Shows the blinking screen cursor (or chassis LED) while an Agent works
    /// on this computer. Pass a stable `anim_id` per slot.
    pub fn busy(mut self, busy: bool, anim_id: impl Into<SharedString>) -> Self {
        self.busy = busy;
        self.anim_id = Some(anim_id.into());
        self
    }

    /// Suppresses the busy blink indicator (e.g. in picker previews or crumbs).
    pub fn still(mut self, still: bool) -> Self {
        self.still = still;
        self
    }
}

fn with_alpha(c: Rgba, a: f32) -> Rgba {
    Rgba { a, ..c }
}

enum ShapeLayer {
    Quad {
        bounds: Bounds<Pixels>,
        corner_radius: Pixels,
        color: Rgba,
    },
    Path {
        path: Path<Pixels>,
        color: Rgba,
    },
}

impl ShapeLayer {
    #[cfg(test)]
    fn color(&self) -> Rgba {
        match self {
            Self::Quad { color, .. } | Self::Path { color, .. } => *color,
        }
    }

    fn paint(self, window: &mut Window) {
        match self {
            Self::Quad {
                bounds,
                corner_radius,
                color,
            } => window.paint_quad(fill(bounds, color).corner_radii(corner_radius)),
            Self::Path { path, color } => window.paint_path(path, color),
        }
    }
}

fn even_odd_builder() -> PathBuilder {
    PathBuilder::fill().with_style(PathStyle::Fill(
        FillOptions::even_odd().with_tolerance(0.05),
    ))
}

fn map_pt(origin: Point<Pixels>, scale: f32, x: f32, y: f32) -> Point<Pixels> {
    point(origin.x + px(x * scale), origin.y + px(y * scale))
}

#[allow(clippy::too_many_arguments)]
fn push_rounded_rect(
    pb: &mut PathBuilder,
    origin: Point<Pixels>,
    scale: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    rx: f32,
) {
    let pt = |px_x: f32, px_y: f32| map_pt(origin, scale, px_x, px_y);
    let r = rx.min(w * 0.5).min(h * 0.5).max(0.0);
    if r <= 1e-3 {
        pb.move_to(pt(x, y));
        pb.line_to(pt(x + w, y));
        pb.line_to(pt(x + w, y + h));
        pb.line_to(pt(x, y + h));
        pb.close();
        return;
    }
    let rad = point(px(r * scale), px(r * scale));
    let flat_w = w > r * 2. + 1e-3;
    let flat_h = h > r * 2. + 1e-3;
    pb.move_to(pt(x + r, y));
    if flat_w {
        pb.line_to(pt(x + w - r, y));
    }
    pb.arc_to(rad, px(0.), false, true, pt(x + w, y + r));
    if flat_h {
        pb.line_to(pt(x + w, y + h - r));
    }
    pb.arc_to(rad, px(0.), false, true, pt(x + w - r, y + h));
    if flat_w {
        pb.line_to(pt(x + r, y + h));
    }
    pb.arc_to(rad, px(0.), false, true, pt(x, y + h - r));
    if flat_h {
        pb.line_to(pt(x, y + r));
    }
    pb.arc_to(rad, px(0.), false, true, pt(x + r, y));
    pb.close();
}

fn push_ellipse(
    pb: &mut PathBuilder,
    origin: Point<Pixels>,
    scale: f32,
    cx_p: f32,
    cy_p: f32,
    rx: f32,
    ry: f32,
) {
    const SEGMENTS: usize = 32;
    pb.move_to(map_pt(origin, scale, cx_p + rx, cy_p));
    for i in 1..SEGMENTS {
        let theta = (i as f32 / SEGMENTS as f32) * 2. * PI;
        pb.line_to(map_pt(
            origin,
            scale,
            cx_p + rx * theta.cos(),
            cy_p + ry * theta.sin(),
        ));
    }
    pb.close();
}

fn push_polygon(pb: &mut PathBuilder, origin: Point<Pixels>, scale: f32, pts: &[(f32, f32)]) {
    if let Some(&(first_x, first_y)) = pts.first() {
        pb.move_to(map_pt(origin, scale, first_x, first_y));
        for &(x, y) in &pts[1..] {
            pb.line_to(map_pt(origin, scale, x, y));
        }
        pb.close();
    }
}

/// Traces a front-facing cylinder wall bounded at the top by the lower arc of
/// the cap ellipse `(cx, top_y, rx, top_ry)` and at the bottom either by a flat
/// edge (`bottom_ry == 0`) or the lower arc of `(cx, bottom_y, rx, bottom_ry)`.
#[allow(clippy::too_many_arguments)]
fn push_cylinder_wall(
    pb: &mut PathBuilder,
    origin: Point<Pixels>,
    scale: f32,
    cx_p: f32,
    top_y: f32,
    bottom_y: f32,
    rx: f32,
    top_ry: f32,
    bottom_ry: f32,
) {
    const HALF_SEGMENTS: usize = 16;
    pb.move_to(map_pt(origin, scale, cx_p - rx, top_y));
    for i in 1..=HALF_SEGMENTS {
        let theta = PI * (1. - i as f32 / HALF_SEGMENTS as f32);
        pb.line_to(map_pt(
            origin,
            scale,
            cx_p + rx * theta.cos(),
            top_y + top_ry * theta.sin(),
        ));
    }
    pb.line_to(map_pt(origin, scale, cx_p + rx, bottom_y));
    if bottom_ry > 1e-3 {
        for i in 1..=HALF_SEGMENTS {
            let theta = PI * (i as f32 / HALF_SEGMENTS as f32);
            pb.line_to(map_pt(
                origin,
                scale,
                cx_p + rx * theta.cos(),
                bottom_y + bottom_ry * theta.sin(),
            ));
        }
    } else {
        pb.line_to(map_pt(origin, scale, cx_p - rx, bottom_y));
    }
    pb.close();
}

/// Builds the flat silhouette layers for `shape` with true transparent
/// (`FillRule::EvenOdd`) cutouts for every screen, floppy slot, keyboard row,
/// stripe, flute, TrackPoint and vent so the mark adapts to any surface.
// Path coordinates such as `3.14` are drawing points, not π.
#[allow(clippy::approx_constant)]
fn build_shape_layers(
    shape: ComputerShape,
    origin: Point<Pixels>,
    scale: f32,
    body_color: Rgba,
    dark: bool,
) -> Vec<ShapeLayer> {
    let mut layers = Vec::with_capacity(6);
    let pt = |x: f32, y: f32| map_pt(origin, scale, x, y);
    let push_quad = |layers: &mut Vec<ShapeLayer>, x: f32, y: f32, w: f32, h: f32, rx: f32, c: Rgba| {
        layers.push(ShapeLayer::Quad {
            bounds: Bounds::new(pt(x, y), gpui::size(px(w * scale), px(h * scale))),
            corner_radius: px(rx * scale),
            color: c,
        });
    };
    let push_built = |layers: &mut Vec<ShapeLayer>, pb: PathBuilder, c: Rgba| {
        if let Ok(path) = pb.build() {
            layers.push(ShapeLayer::Path { path, color: c });
        }
    };
    let push_poly = |layers: &mut Vec<ShapeLayer>, pts: &[(f32, f32)], c: Rgba| {
        let mut pb = PathBuilder::fill();
        push_polygon(&mut pb, origin, scale, pts);
        push_built(layers, pb, c);
    };

    match shape {
        ComputerShape::MacBook => {
            let mut lid = even_odd_builder();
            push_rounded_rect(&mut lid, origin, scale, 3.0, 3.5, 18.0, 12.5, 2.0);
            push_rounded_rect(&mut lid, origin, scale, 4.6, 5.0, 14.8, 9.4, 1.0);
            push_built(&mut layers, lid, body_color);
            push_quad(&mut layers, 1.0, 17.0, 22.0, 2.6, 1.3, body_color);
        }
        ComputerShape::AppleII => {
            let mut monitor = even_odd_builder();
            push_rounded_rect(&mut monitor, origin, scale, 6.0, 1.8, 12.0, 10.6, 1.6);
            push_rounded_rect(&mut monitor, origin, scale, 7.6, 3.4, 8.8, 7.4, 0.9);
            push_built(&mut layers, monitor, body_color);
            push_quad(
                &mut layers,
                8.4,
                12.4,
                7.2,
                2.2,
                0.0,
                with_alpha(body_color, 0.7),
            );
            let mut wedge = even_odd_builder();
            wedge.move_to(pt(2.6, 14.6));
            wedge.line_to(pt(21.4, 14.6));
            wedge.arc_to(
                point(px(1.0 * scale), px(1.0 * scale)),
                px(0.),
                false,
                true,
                pt(22.36, 15.87),
            );
            wedge.line_to(pt(20.86, 21.07));
            wedge.arc_to(
                point(px(1.0 * scale), px(1.0 * scale)),
                px(0.),
                false,
                true,
                pt(19.90, 21.80),
            );
            wedge.line_to(pt(4.10, 21.80));
            wedge.arc_to(
                point(px(1.0 * scale), px(1.0 * scale)),
                px(0.),
                false,
                true,
                pt(3.14, 21.07),
            );
            wedge.line_to(pt(1.64, 15.87));
            wedge.arc_to(
                point(px(1.0 * scale), px(1.0 * scale)),
                px(0.),
                false,
                true,
                pt(2.6, 14.6),
            );
            wedge.close();
            // Keyboard bar cutouts punched through the wedge chassis.
            push_rounded_rect(&mut wedge, origin, scale, 5.2, 16.8, 13.6, 1.1, 0.55);
            push_rounded_rect(&mut wedge, origin, scale, 5.8, 19.0, 12.4, 1.1, 0.55);
            push_built(&mut layers, wedge, body_color);
        }
        ComputerShape::Lisa => {
            let mut body = even_odd_builder();
            push_rounded_rect(&mut body, origin, scale, 1.5, 4.0, 21.0, 13.0, 1.8);
            push_rounded_rect(&mut body, origin, scale, 3.2, 5.7, 10.6, 8.4, 0.8);
            // Dual Twiggy floppy slots punched cleanly through the bezel.
            push_rounded_rect(&mut body, origin, scale, 15.6, 6.6, 5.0, 1.3, 0.4);
            push_rounded_rect(&mut body, origin, scale, 15.6, 10.8, 5.0, 1.3, 0.4);
            push_built(&mut layers, body, body_color);
            push_quad(&mut layers, 4.0, 18.6, 16.0, 3.0, 1.0, body_color);
        }
        ComputerShape::Mac1984 => {
            // Paint the recessed foot first so the opaque chassis sits cleanly over its top edge.
            push_quad(
                &mut layers,
                5.5,
                19.4,
                13.0,
                3.0,
                1.0,
                with_alpha(body_color, 0.7),
            );
            let mut body = even_odd_builder();
            push_rounded_rect(&mut body, origin, scale, 4.0, 1.5, 16.0, 18.5, 2.6);
            push_rounded_rect(&mut body, origin, scale, 6.4, 3.6, 11.2, 9.0, 1.4);
            push_rounded_rect(&mut body, origin, scale, 12.6, 15.3, 4.8, 1.2, 0.6);
            push_built(&mut layers, body, body_color);
        }
        ComputerShape::NextCube => {
            // Keep top-down 3D lighting natural on both light and dark surfaces:
            // on light grounds lower alpha reads brighter; on dark grounds higher alpha reads brighter.
            let (top_alpha, left_alpha, right_alpha) = if dark {
                (1.0, 0.76, 0.52)
            } else {
                (0.55, 1.0, 0.80)
            };
            push_poly(
                &mut layers,
                &[(12.0, 2.0), (21.0, 6.6), (12.0, 11.2), (3.0, 6.6)],
                with_alpha(body_color, top_alpha),
            );
            push_poly(
                &mut layers,
                &[(3.0, 6.6), (12.0, 11.2), (12.0, 22.0), (3.0, 17.4)],
                with_alpha(body_color, left_alpha),
            );
            push_poly(
                &mut layers,
                &[(12.0, 11.2), (21.0, 6.6), (21.0, 17.4), (12.0, 22.0)],
                with_alpha(body_color, right_alpha),
            );
        }
        ComputerShape::IMacG3 => {
            push_poly(
                &mut layers,
                &[(8.6, 19.4), (15.4, 19.4), (16.4, 22.0), (7.6, 22.0)],
                with_alpha(body_color, 0.7),
            );
            let mut shell = even_odd_builder();
            shell.move_to(pt(6.0, 2.0));
            shell.line_to(pt(18.0, 2.0));
            shell.arc_to(
                point(px(4.0 * scale), px(4.0 * scale)),
                px(0.),
                false,
                true,
                pt(22.0, 6.0),
            );
            shell.line_to(pt(22.0, 14.4));
            shell.cubic_bezier_to(pt(16.0, 19.6), pt(22.0, 17.4), pt(19.4, 19.6));
            shell.line_to(pt(8.0, 19.6));
            shell.cubic_bezier_to(pt(2.0, 14.4), pt(4.6, 19.6), pt(2.0, 17.4));
            shell.line_to(pt(2.0, 6.0));
            shell.arc_to(
                point(px(4.0 * scale), px(4.0 * scale)),
                px(0.),
                false,
                true,
                pt(6.0, 2.0),
            );
            shell.close();
            push_rounded_rect(&mut shell, origin, scale, 5.0, 4.0, 14.0, 9.6, 1.4);
            push_built(&mut layers, shell, body_color);
        }
        ComputerShape::IMacG4 => {
            // Half-dome base: M5 22.2 a7 4.4 0 0 1 14 0 z
            const STEPS: usize = 24;
            let mut dome = Vec::with_capacity(STEPS + 1);
            for i in 0..=STEPS {
                let theta = PI * (1. - i as f32 / STEPS as f32);
                dome.push((12.0 + 7.0 * theta.cos(), 22.2 - 4.4 * theta.sin()));
            }
            push_poly(&mut layers, &dome, with_alpha(body_color, 0.7));
            // Stem sits strictly inside the bottom bezel (`11.4..12.8`) so it never crosses the hollow screen.
            push_quad(&mut layers, 11.2, 12.2, 1.6, 6.4, 0.8, body_color);
            let mut display = even_odd_builder();
            push_rounded_rect(&mut display, origin, scale, 3.5, 2.0, 17.0, 10.8, 1.6);
            push_rounded_rect(&mut display, origin, scale, 4.9, 3.4, 14.2, 8.0, 0.8);
            push_built(&mut layers, display, body_color);
        }
        ComputerShape::MacPro13 => {
            let mut top_ring = even_odd_builder();
            push_ellipse(&mut top_ring, origin, scale, 12.0, 3.6, 5.5, 1.7);
            push_ellipse(&mut top_ring, origin, scale, 12.0, 3.6, 2.6, 0.8);
            let mut wall = PathBuilder::fill();
            push_cylinder_wall(&mut wall, origin, scale, 12.0, 3.6, 20.4, 5.5, 1.55, 1.7);
            // Draw the translucent face before the opaque one so the tiny rim tuck leaves zero seam.
            if dark {
                push_built(&mut layers, wall, with_alpha(body_color, 0.78));
                push_built(&mut layers, top_ring, body_color);
            } else {
                push_built(&mut layers, top_ring, with_alpha(body_color, 0.60));
                push_built(&mut layers, wall, body_color);
            }
        }
        ComputerShape::ThinkPad => {
            let mut lid = even_odd_builder();
            push_rounded_rect(&mut lid, origin, scale, 3.0, 3.5, 18.0, 12.5, 1.0);
            push_rounded_rect(&mut lid, origin, scale, 4.6, 5.0, 14.8, 9.4, 0.5);
            push_built(&mut layers, lid, body_color);
            let mut base = even_odd_builder();
            push_rounded_rect(&mut base, origin, scale, 1.0, 17.0, 22.0, 2.6, 0.9);
            // Iconic center TrackPoint punched through the deck.
            push_ellipse(&mut base, origin, scale, 12.0, 18.3, 0.95, 0.95);
            push_built(&mut layers, base, body_color);
        }
        ComputerShape::Spectrum => {
            let mut body = even_odd_builder();
            push_rounded_rect(&mut body, origin, scale, 1.5, 7.5, 21.0, 10.0, 1.6);
            push_rounded_rect(&mut body, origin, scale, 3.5, 9.4, 11.0, 1.1, 0.5);
            push_rounded_rect(&mut body, origin, scale, 3.5, 11.6, 11.0, 1.1, 0.5);
            push_rounded_rect(&mut body, origin, scale, 5.6, 13.8, 8.9, 1.1, 0.5);
            // Four diagonal rainbow stripes tucked cleanly inside the right deck.
            for i in 0..4 {
                let x0 = 15.1 + i as f32 * 1.25;
                push_polygon(
                    &mut body,
                    origin,
                    scale,
                    &[
                        (x0, 16.2),
                        (x0 + 1.65, 10.8),
                        (x0 + 2.37, 10.8),
                        (x0 + 0.72, 16.2),
                    ],
                );
            }
            push_built(&mut layers, body, body_color);
        }
        ComputerShape::Cray1 => {
            let mut cap = PathBuilder::fill();
            push_ellipse(&mut cap, origin, scale, 12.0, 2.6, 6.0, 1.4);
            let mut column = even_odd_builder();
            push_cylinder_wall(&mut column, origin, scale, 12.0, 2.6, 16.2, 6.0, 1.28, 0.0);
            // Three architectural column flutes strictly inside the front cylinder wall.
            push_rounded_rect(&mut column, origin, scale, 8.65, 4.25, 0.7, 11.45, 0.35);
            push_rounded_rect(&mut column, origin, scale, 11.65, 4.40, 0.7, 11.30, 0.35);
            push_rounded_rect(&mut column, origin, scale, 14.65, 4.25, 0.7, 11.45, 0.35);
            if dark {
                push_built(&mut layers, column, with_alpha(body_color, 0.78));
                push_built(&mut layers, cap, body_color);
            } else {
                push_built(&mut layers, cap, with_alpha(body_color, 0.65));
                push_built(&mut layers, column, body_color);
            }
            // Love-seat bench base: M3 16.2 h18 a1 1 0 0 1 1 1 v2.6 a2.6 2.6 0 0 1 -2.6 2.6 H4.6 A2.6 2.6 0 0 1 2 19.8 v-2.6 a1 1 0 0 1 1 -1 z
            let mut bench = PathBuilder::fill();
            bench.move_to(pt(3.0, 16.2));
            bench.line_to(pt(21.0, 16.2));
            bench.arc_to(
                point(px(1.0 * scale), px(1.0 * scale)),
                px(0.),
                false,
                true,
                pt(22.0, 17.2),
            );
            bench.line_to(pt(22.0, 19.8));
            bench.arc_to(
                point(px(2.6 * scale), px(2.6 * scale)),
                px(0.),
                false,
                true,
                pt(19.4, 22.4),
            );
            bench.line_to(pt(4.6, 22.4));
            bench.arc_to(
                point(px(2.6 * scale), px(2.6 * scale)),
                px(0.),
                false,
                true,
                pt(2.0, 19.8),
            );
            bench.line_to(pt(2.0, 17.2));
            bench.arc_to(
                point(px(1.0 * scale), px(1.0 * scale)),
                px(0.),
                false,
                true,
                pt(3.0, 16.2),
            );
            bench.close();
            push_built(&mut layers, bench, with_alpha(body_color, 0.60));
        }
        ComputerShape::Alto => {
            let mut monitor = even_odd_builder();
            push_rounded_rect(&mut monitor, origin, scale, 6.0, 1.4, 12.0, 15.4, 1.4);
            push_rounded_rect(&mut monitor, origin, scale, 7.4, 2.8, 9.2, 12.4, 0.6);
            push_built(&mut layers, monitor, body_color);
            push_quad(&mut layers, 3.0, 18.6, 18.0, 3.2, 1.0, body_color);
        }
    }

    layers
}

impl RenderOnce for ComputerMark {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let shape = self.shape;
        let size = self.size;
        let scale = size / 24.;
        let (body_color, dark) = match self.ink_override {
            Some((ink, on_dark)) => (ink, on_dark),
            None => {
                let dark = cx.is_dark();
                (theme::computer_mark_body(self.color, dark), dark)
            }
        };
        let show_busy = self.busy && !self.still;

        let art = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                for layer in build_shape_layers(shape, bounds.origin, scale, body_color, dark) {
                    layer.paint(window);
                }
            },
        )
        .size(px(size));

        let busy_overlay: Option<AnyElement> = if show_busy {
            let dot_el = if let Some((sx, sy, _, sh)) = shape.screen() {
                div()
                    .absolute()
                    .left(px((sx + 1.5) * scale))
                    .top(px((sy + sh - 3.4) * scale))
                    .w(px((2.4 * scale).max(1.5)))
                    .h(px((1.6 * scale).max(1.2)))
                    .rounded(px(0.4 * scale))
                    .bg(body_color)
            } else if let Some((lx, ly)) = shape.led() {
                let r = 1.15 * scale;
                div()
                    .absolute()
                    .left(px(lx * scale - r))
                    .top(px(ly * scale - r))
                    .size(px((r * 2.).max(2.)))
                    .rounded_full()
                    .bg(theme::computer_mark_led())
            } else {
                return div().size(px(size)).flex_none().child(art);
            };
            if cx.reduce_motion() {
                Some(dot_el.into_any_element())
            } else {
                let id = self
                    .anim_id
                    .unwrap_or_else(|| SharedString::from(format!("computer-busy-{}", shape.id())));
                Some(
                    dot_el
                        .with_animation(
                            ElementId::Name(id),
                            Animation::new(Duration::from_millis(1100)).repeat(),
                            |el, delta| el.opacity(if delta < 0.5 { 1. } else { 0. }),
                        )
                        .into_any_element(),
                )
            }
        } else {
            None
        };

        div()
            .relative()
            .size(px(size))
            .flex_none()
            .child(art)
            .children(busy_overlay)
    }
}

#[cfg(test)]
mod unit_tests {
    use super::{
        BANNER_COLOR_NONE, COMPUTER_COLORS, ComputerBanner, ComputerIdentity, ComputerShape,
        ShapeLayer, build_shape_layers,
    };
    use crate::workspace::cloud::livery::{LiveryFamily, resolve_machine_livery};
    use crate::theme;
    use gpui::{Point, point, px};
    use std::collections::HashSet;

    #[test]
    fn cloud_defaults_assign_distinct_shapes_and_colors() {
        let mut used_shapes = HashSet::new();
        let mut used_colors = HashSet::new();
        let local = ComputerIdentity::local_default();
        used_shapes.insert(local.shape);
        used_colors.insert(local.color);

        let first = ComputerIdentity::cloud_default(0, &used_shapes, &used_colors);
        assert_eq!(first.shape, ComputerShape::IMacG3);
        assert_eq!(first.color, COMPUTER_COLORS[1]);
        used_shapes.insert(first.shape);
        used_colors.insert(first.color);

        let second = ComputerIdentity::cloud_default(1, &used_shapes, &used_colors);
        assert_eq!(second.shape, ComputerShape::NextCube);
        assert_eq!(second.color, COMPUTER_COLORS[2]);
        assert_ne!(first.shape, second.shape);
        assert_ne!(first.color, second.color);
    }

    #[test]
    fn banner_defaults_to_per_computer_livery_on_cloud_and_neutral_on_local() {
        let mut local = ComputerIdentity::local_default();
        assert_eq!(local.resolved_banner("local", false), ComputerBanner::Neutral);

        // Explicit livery works on local too.
        local.set_banner(ComputerBanner::Livery {
            family: LiveryFamily::Stars,
            seed: 4242,
        });
        assert_eq!(
            local.resolved_banner("local", false),
            ComputerBanner::Livery {
                family: LiveryFamily::Stars,
                seed: 4242,
            }
        );

        // Explicit color & neutral overrides work on any computer.
        local.set_banner(ComputerBanner::Color {
            color: COMPUTER_COLORS[3],
        });
        assert_eq!(
            local.resolved_banner("local", false),
            ComputerBanner::Color {
                color: COMPUTER_COLORS[3],
            }
        );
        local.set_banner(ComputerBanner::Neutral);
        assert_eq!(local.resolved_banner("local", false), ComputerBanner::Neutral);

        // Cloud computers default to their own deterministic per-computer livery.
        let cloud = ComputerIdentity::cloud_default(0, &HashSet::new(), &HashSet::new());
        let expected_a = resolve_machine_livery("project-a", None, None);
        let expected_b = resolve_machine_livery("project-b", None, None);
        assert_eq!(
            cloud.resolved_banner("project-a", true),
            ComputerBanner::Livery {
                family: expected_a.family,
                seed: expected_a.seed,
            }
        );
        assert_ne!(
            cloud.resolved_banner("project-a", true),
            cloud.resolved_banner("project-b", true),
            "distinct cloud computers receive distinct per-computer default liveries"
        );
        assert_eq!(
            cloud.resolved_banner("project-b", true),
            ComputerBanner::Livery {
                family: expected_b.family,
                seed: expected_b.seed,
            }
        );

        // Legacy serialized identities (without `banner` or with `banner_color`) deserialize cleanly.
        let legacy: ComputerIdentity =
            serde_json::from_str(r#"{"shape":"lisa","color":10255447}"#).expect("legacy json");
        assert_eq!(legacy.banner, None);
        assert!(matches!(
            legacy.resolved_banner("project-lisa", true),
            ComputerBanner::Livery { .. }
        ));
        let legacy_color: ComputerIdentity =
            serde_json::from_str(r#"{"shape":"lisa","color":10255447,"banner_color":6393720}"#)
                .expect("legacy banner_color json");
        assert_eq!(
            legacy_color.resolved_banner("project-lisa", true),
            ComputerBanner::Color { color: 0x618F78 }
        );
        let legacy_none: ComputerIdentity =
            serde_json::from_str(&format!(
                r#"{{"shape":"lisa","color":10255447,"banner_color":{BANNER_COLOR_NONE}}}"#
            ))
            .expect("legacy banner_color=0 json");
        assert_eq!(
            legacy_none.resolved_banner("project-lisa", true),
            ComputerBanner::Neutral
        );

        // Round-trip serialization of explicit `ComputerBanner::Livery`.
        let mut custom = cloud.clone();
        custom.set_banner(ComputerBanner::Livery {
            family: LiveryFamily::Topo,
            seed: 1337,
        });
        let encoded = serde_json::to_string(&custom).expect("serialize");
        let decoded: ComputerIdentity = serde_json::from_str(&encoded).expect("deserialize");
        assert_eq!(
            decoded.resolved_banner("project-a", true),
            ComputerBanner::Livery {
                family: LiveryFamily::Topo,
                seed: 1337,
            }
        );
    }

    #[test]
    fn legacy_shape_names_deserialize_compatibly() {
        let cases = [
            ("\"laptop\"", ComputerShape::MacBook),
            ("\"imac\"", ComputerShape::IMacG3),
            ("\"classic\"", ComputerShape::Mac1984),
            ("\"crt\"", ComputerShape::AppleII),
            ("\"tower\"", ComputerShape::MacPro13),
            ("\"mini\"", ComputerShape::Spectrum),
            ("\"handheld\"", ComputerShape::Cray1),
            ("\"tablet\"", ComputerShape::Alto),
        ];
        for (json, expected) in cases {
            let parsed: ComputerShape = serde_json::from_str(json).expect(json);
            assert_eq!(parsed, expected, "legacy shape `{json}`");
        }
    }

    #[test]
    fn hardware_model_maps_to_expected_shape() {
        assert_eq!(
            ComputerShape::from_hardware_model("macbookpro18,1"),
            ComputerShape::MacBook
        );
        assert_eq!(
            ComputerShape::from_hardware_model("imac21,1"),
            ComputerShape::IMacG4
        );
        assert_eq!(
            ComputerShape::from_hardware_model("macstudio14,14"),
            ComputerShape::MacPro13
        );
    }

    #[test]
    fn all_shapes_tessellate_hollow_cutouts_without_white_fills() {
        let origin: Point<gpui::Pixels> = point(px(0.), px(0.));
        for dark in [false, true] {
            for &hex in &COMPUTER_COLORS {
                let body = theme::computer_mark_body(hex, dark);
                for &size in &[16.0_f32, 20.0, 24.0, 42.0] {
                    let scale = size / 24.;
                    for shape in ComputerShape::ALL {
                        let expected_layers = match shape {
                            ComputerShape::Spectrum => 1,
                            ComputerShape::MacBook
                            | ComputerShape::Lisa
                            | ComputerShape::Mac1984
                            | ComputerShape::IMacG3
                            | ComputerShape::MacPro13
                            | ComputerShape::ThinkPad
                            | ComputerShape::Alto => 2,
                            ComputerShape::AppleII
                            | ComputerShape::NextCube
                            | ComputerShape::IMacG4
                            | ComputerShape::Cray1 => 3,
                        };
                        let layers = build_shape_layers(shape, origin, scale, body, dark);
                        assert_eq!(
                            layers.len(),
                            expected_layers,
                            "{shape:?} dark={dark} size={size} tessellation dropped a layer"
                        );
                        for layer in &layers {
                            let c = layer.color();
                            // Every painted layer must carry the body hue (never painted white screens/slots).
                            assert!(
                                (c.r - body.r).abs() < 1e-4
                                    && (c.g - body.g).abs() < 1e-4
                                    && (c.b - body.b).abs() < 1e-4,
                                "{shape:?} dark={dark} painted non-body color {c:?} (body={body:?})"
                            );
                            if let ShapeLayer::Path { .. } = layer {
                                // Built successfully through Lyon even-odd tessellation.
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn dark_mode_lifts_all_computer_colors_for_crisp_contrast() {
        for &hex in &COMPUTER_COLORS {
            let light = theme::computer_mark_body(hex, false);
            let dark = theme::computer_mark_body(hex, true);
            assert!(
                dark.r > light.r && dark.g > light.g && dark.b > light.b,
                "expected dark lift for #{hex:06X}: light={light:?} dark={dark:?}"
            );
        }
    }

    #[test]
    fn cloud_deterministic_and_cloud_appearance_round_trip() {
        let a1 = ComputerIdentity::cloud_deterministic("01a25197-7860-7818-b275-5e4aead59cf1");
        let a2 = ComputerIdentity::cloud_deterministic("01a25197-7860-7818-b275-5e4aead59cf1");
        assert_eq!(a1, a2);
        assert_ne!(a1.color, COMPUTER_COLORS[0]);

        let mut custom = ComputerIdentity {
            name: Some("My Trash Can".into()),
            shape: ComputerShape::MacPro13,
            color: COMPUTER_COLORS[4],
            banner_color: None,
            banner: Some(ComputerBanner::Livery {
                family: LiveryFamily::Tartan,
                seed: 777,
            }),
        };
        let wire = custom.to_cloud_appearance();
        assert_eq!(wire.shape.as_deref(), Some("macpro13"));
        assert_eq!(wire.color.as_deref(), Some("#9C7C57"));

        // Hydrating on a fresh device (no local cache) restores exact logo, color & banner.
        let fresh = ComputerIdentity::from_cloud_appearance("proj-trash", &wire, None);
        assert_eq!(fresh.shape, ComputerShape::MacPro13);
        assert_eq!(fresh.color, COMPUTER_COLORS[4]);
        assert_eq!(fresh.banner, custom.banner);
        assert_eq!(fresh.name, None);

        // Hydrating when a local alias exists preserves the local alias while taking cloud visuals.
        custom.shape = ComputerShape::AppleII;
        let merged = ComputerIdentity::from_cloud_appearance("proj-trash", &wire, Some(&custom));
        assert_eq!(merged.shape, ComputerShape::MacPro13);
        assert_eq!(merged.name.as_deref(), Some("My Trash Can"));
    }
}
