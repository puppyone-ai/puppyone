//! Computer identity: the look every computer wears in the ADE (`This Mac`,
//! a Cloud Computer, another computer) — one of 12 retro silhouettes, a colour
//! from the quiet palette and a composer banner — and how a Cloud Computer's
//! look round-trips through `projects.appearance`. Pure data: desktop paints
//! it (`po-ui` `ComputerMark`), the phone apps draw the same marks.
use crate::workspace::cloud::catalog::CloudEntry;
use crate::workspace::cloud::livery::{LiveryFamily, LiverySpec, resolve_machine_livery};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::OnceLock;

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
    pub const CLOUD_ORDER: [Self; 12] = [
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
    pub const fn screen(self) -> Option<(f32, f32, f32, f32)> {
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
    pub const fn led(self) -> Option<(f32, f32)> {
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

    pub fn from_hardware_model(model: &str) -> Self {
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
pub const CLOUD_COLOR_ORDER: [u32; 8] = [
    0x5D7D9C,
    0x8C71A8,
    0x618F78,
    0x9C7C57,
    0x9C616E,
    0x7A8C5C,
    0x5C8A8A,
    0x5F6670,
];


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

/// Default looks for the listed Cloud Computers that have none of their own
/// (`own`): each gets its stable hashed colour and shape when free, else the
/// next free one in palette order. Computers are taken oldest first (ids sort
/// by creation), so a new computer never repaints the existing ones. Colours
/// repeat only once all of them are in use.
pub fn cloud_defaults<'a>(
    ids: impl IntoIterator<Item = &'a str>,
    own: &HashMap<String, ComputerIdentity>,
) -> HashMap<String, ComputerIdentity> {
    let mut ids: Vec<&str> = ids.into_iter().collect();
    ids.sort_unstable();
    ids.dedup();
    let mut colors = HashSet::new();
    let mut shapes = HashSet::new();
    for identity in ids.iter().filter_map(|id| own.get(*id)) {
        colors.insert(identity.color);
        shapes.insert(identity.shape);
    }
    let mut defaults = HashMap::new();
    for id in ids {
        if own.contains_key(id) {
            continue;
        }
        let mut identity = ComputerIdentity::cloud_deterministic(id);
        identity.color = first_unused(&COMPUTER_COLORS[1..], identity.color, &mut colors);
        identity.shape = first_unused(&ComputerShape::CLOUD_PICKER_ORDER, identity.shape, &mut shapes);
        defaults.insert(id.to_owned(), identity);
    }
    defaults
}

fn first_unused<T: Copy + Eq + std::hash::Hash>(palette: &[T], preferred: T, used: &mut HashSet<T>) -> T {
    if palette.iter().all(|item| used.contains(item)) {
        used.retain(|item| !palette.contains(item));
    }
    let start = palette.iter().position(|item| *item == preferred).unwrap_or(0);
    let pick = (0..palette.len())
        .map(|step| palette[(start + step) % palette.len()])
        .find(|item| !used.contains(item))
        .unwrap_or(preferred);
    used.insert(pick);
    pick
}

/// Normalizes a user-edited [`ComputerIdentity`] before persistence by trimming
/// its optional display alias and dropping blank aliases.
pub fn normalize_identity(mut identity: ComputerIdentity) -> ComputerIdentity {
    identity.name = identity
        .name
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty());
    identity
}

/// Hydrates cloud-persisted visual identities (`projects.appearance`) into
/// `identities`, queues local-only looks for manageable machines in `unsynced`,
/// and recomputes collision-free `defaults` for uncustomised Cloud Computers.
///
/// Cloud is the source of truth whenever `entry.appearance` is present, except
/// for an entry still listed in `unsynced`; local display aliases (`name`) are
/// preserved.
pub fn sync_cloud_appearances(
    identities: &mut HashMap<String, ComputerIdentity>,
    unsynced: &mut BTreeSet<String>,
    defaults: &mut HashMap<String, ComputerIdentity>,
    entries: &[CloudEntry],
) -> bool {
    let mut changed = false;
    for entry in entries {
        if unsynced.contains(&entry.id) {
            continue;
        }
        let Some(appearance) = entry.appearance.as_ref() else {
            if entry.can_rename && identities.contains_key(&entry.id) {
                unsynced.insert(entry.id.clone());
                changed = true;
            }
            continue;
        };
        let existing = identities.get(&entry.id);
        let hydrated = ComputerIdentity::from_cloud_appearance(&entry.id, appearance, existing);
        if existing != Some(&hydrated) {
            identities.insert(entry.id.clone(), hydrated);
            changed = true;
        }
    }
    let next_defaults = cloud_defaults(entries.iter().map(|e| e.id.as_str()), identities);
    if next_defaults != *defaults {
        *defaults = next_defaults;
        changed = true;
    }
    changed
}

/// Resolves the [`ComputerIdentity`] for `"local"` and every visible Cloud
/// Computer ID using:
/// 1. Persisted / cloud-synced identity in `identities`.
/// 2. Collision-free default in `defaults`.
/// 3. Deterministic order-independent hash fallback (`cloud_deterministic(id)`).
pub fn resolve_identities(
    identities: &HashMap<String, ComputerIdentity>,
    defaults: &HashMap<String, ComputerIdentity>,
    cloud_ids: &[&str],
) -> HashMap<String, ComputerIdentity> {
    let local = identities
        .get("local")
        .cloned()
        .unwrap_or_else(ComputerIdentity::local_default);
    let mut resolved = HashMap::with_capacity(cloud_ids.len() + 1);
    resolved.insert("local".to_owned(), local);
    for id in cloud_ids {
        let identity = identities
            .get(*id)
            .or_else(|| defaults.get(*id))
            .cloned()
            .unwrap_or_else(|| ComputerIdentity::cloud_deterministic(id));
        resolved.insert((*id).to_owned(), identity);
    }
    resolved
}

/// Stateless cloud-entry resolution for surfaces without local identity
/// persistence (such as the mobile bridge): hydrates each entry's saved cloud
/// appearance and assigns collision-free defaults to the rest.
pub fn resolve_cloud_entries(entries: &[CloudEntry]) -> HashMap<String, ComputerIdentity> {
    let mut own = HashMap::new();
    let mut unsynced = BTreeSet::new();
    let mut defaults = HashMap::new();
    sync_cloud_appearances(&mut own, &mut unsynced, &mut defaults, entries);
    let ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
    let mut resolved = resolve_identities(&own, &defaults, &ids);
    resolved.remove("local");
    resolved
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::workspace::cloud::services::ProjectAppearance;
    use core::prelude::v1::test;

    fn entry(id: &str, can_rename: bool, color: Option<u32>) -> CloudEntry {
        CloudEntry {
            id: id.into(),
            name: id.into(),
            can_rename,
            appearance: color.map(|c| ProjectAppearance {
                version: 1,
                shape: Some("macpro13".into()),
                color: Some(format!("#{c:06X}")),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn sync_and_resolve_identities_respect_unsynced_and_assign_distinct_defaults() {
        let mut own = HashMap::new();
        let mut unsynced = BTreeSet::new();
        let mut defaults = HashMap::new();

        own.insert(
            "mine".into(),
            normalize_identity(ComputerIdentity {
                name: Some("  Studio  ".into()),
                color: COMPUTER_COLORS[5],
                ..ComputerIdentity::cloud_deterministic("mine")
            }),
        );
        assert_eq!(own["mine"].name.as_deref(), Some("Studio"));
        unsynced.insert("mine".into());

        let entries = vec![
            entry("mine", true, Some(COMPUTER_COLORS[3])),
            entry("saved", true, Some(COMPUTER_COLORS[4])),
            entry("fresh-a", true, None),
            entry("fresh-b", true, None),
        ];

        assert!(sync_cloud_appearances(&mut own, &mut unsynced, &mut defaults, &entries));
        // Unsynced local choice is preserved even when the server still has an older color.
        assert_eq!(own["mine"].color, COMPUTER_COLORS[5]);
        assert_eq!(own["saved"].color, COMPUTER_COLORS[4]);
        assert_eq!(own["saved"].shape, ComputerShape::MacPro13);

        let resolved = resolve_identities(&own, &defaults, &["mine", "saved", "fresh-a", "fresh-b"]);
        assert!(resolved.contains_key("local"));
        assert_eq!(resolved["mine"].color, COMPUTER_COLORS[5]);
        assert_ne!(resolved["fresh-a"].color, resolved["fresh-b"].color);

        // Stateless helper resolves saved appearances and collision-free defaults identically.
        let stateless = resolve_cloud_entries(&entries);
        assert!(!stateless.contains_key("local"));
        assert_eq!(stateless["mine"].color, COMPUTER_COLORS[3]);
        assert_eq!(stateless["saved"].color, COMPUTER_COLORS[4]);
        assert_ne!(stateless["fresh-a"].color, stateless["fresh-b"].color);
    }
}
