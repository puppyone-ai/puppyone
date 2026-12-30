//! `agentBrandCatalog`: visual identity of Agent products and invite-only
//! external Agent brands.
//!
//! Provider and invite artwork come from the shared catalog.
use crate::provider_catalog::{ProviderSpec, all_providers};
use gpui::{prelude::*, *};
use po_provider_catalog::external_brands::{EXTERNAL_BRANDS, ExternalBrand};
use po_provider_catalog::lookup_mark;
use std::borrow::Cow;

#[derive(Clone, Debug, PartialEq)]
pub struct Brand {
    pub id: Cow<'static, str>,
    pub name: Cow<'static, str>,
    pub aliases: Vec<Cow<'static, str>>,
    /// Compensates for the transparent safety area in the source asset.
    pub scale: f32,
    pub light: Cow<'static, str>,
    pub dark: Option<Cow<'static, str>>,
    pub tile_full_bleed: bool,
    pub monochrome_svg: Option<Cow<'static, str>>,
    /// On a small avatar disc, the monochrome mark is drawn in the disc's ink.
    pub disc_monochrome: bool,
    sort_order: u16,
}

fn brand_from_external(ext: &ExternalBrand) -> Brand {
    Brand {
        id: Cow::Borrowed(ext.id),
        name: Cow::Borrowed(ext.name),
        aliases: ext.aliases.iter().copied().map(Cow::Borrowed).collect(),
        scale: ext.scale,
        light: Cow::Borrowed(ext.light),
        dark: ext.dark.map(Cow::Borrowed),
        tile_full_bleed: ext.tile_full_bleed,
        monochrome_svg: ext.monochrome_svg.map(Cow::Borrowed),
        disc_monochrome: ext.disc_monochrome,
        sort_order: ext.sort_order,
    }
}

fn brand_from_spec(spec: &ProviderSpec) -> Brand {
    let mut aliases: Vec<Cow<'static, str>> = spec.brand.brand_aliases.iter().cloned().collect();
    if aliases.is_empty() {
        aliases.push(Cow::Owned(spec.id.0.clone()));
    }
    Brand {
        id: Cow::Owned(spec.brand_id().to_owned()),
        name: Cow::Owned(spec.brand_name().to_owned()),
        aliases,
        scale: spec.brand.optical_scale,
        light: Cow::Owned(spec.brand_light_asset().to_owned()),
        dark: spec.brand_dark_asset().map(|s| Cow::Owned(s.to_owned())),
        tile_full_bleed: spec.brand.tile_full_bleed,
        monochrome_svg: spec.brand.brand_monochrome_svg.clone(),
        disc_monochrome: spec.brand.disc_monochrome,
        sort_order: spec.brand.brand_sort_order,
    }
}

/// Fixed compositions use the product artwork, including before runtime discovery.
pub mod illustration {
    use super::*;
    use po_provider_catalog::{
        builtin_specs, claude, codex, copilot, cursor, external_brands::GEMINI, hermes,
        opencode_native, pi,
    };
    use std::sync::LazyLock;

    #[derive(Clone, Copy)]
    pub struct Chip {
        id: &'static str,
        pub border: u32,
    }

    const CLAUDE: Chip = Chip {
        id: claude::CANONICAL_ID,
        border: 0xd97757,
    };
    const CODEX: Chip = Chip {
        id: codex::CANONICAL_ID,
        border: 0x999999,
    };
    const CURSOR: Chip = Chip {
        id: cursor::CANONICAL_ID,
        border: 0x999999,
    };
    const GOOGLE: Chip = Chip {
        id: GEMINI.id,
        border: 0x3186ff,
    };

    pub const DEVICE_LEFT: &[Chip] = &[CLAUDE, CODEX];
    pub const DEVICE_RIGHT: &[Chip] = &[CODEX, GOOGLE];
    pub const TEAM: &[Chip] = &[CLAUDE, CURSOR];
    // Data-defined ACP product, identified by its bundled directory name.
    const ANTIGRAVITY: &str = "antigravity";
    pub const WELCOME_DESKTOP: &[&str] = &[CLAUDE.id, CODEX.id, ANTIGRAVITY];
    pub const WELCOME_CLOUD: &[&str] = &[CURSOR.id, GOOGLE.id];
    pub const WELCOME_LAPTOP: &[&str] = &[CODEX.id, CLAUDE.id];

    /// Exact native IDs in scene order. The onboarding bridge accepts only
    /// this set, never artwork aliases or additional discovered providers.
    pub const ONBOARDING_PRODUCTS: &[&str] = &[
        claude::CANONICAL_ID,
        codex::CANONICAL_ID,
        ANTIGRAVITY,
        cursor::CANONICAL_ID,
        opencode_native::CANONICAL_ID,
        copilot::CANONICAL_ID,
        pi::CANONICAL_ID,
        hermes::CANONICAL_ID,
    ];

    impl Chip {
        pub fn source(self, dark: bool) -> ImageSource {
            source(self.id, dark)
        }
    }

    pub fn source(id: &str, dark: bool) -> ImageSource {
        static PRODUCTS: LazyLock<Vec<ProviderSpec>> = LazyLock::new(builtin_specs);
        if let Some(spec) = PRODUCTS.iter().find(|s| s.matches_key(id)) {
            return brand_asset_source(spec.brand.artwork(dark));
        }
        if let Some(brand) = EXTERNAL_BRANDS.iter().find(|b| b.id == id) {
            let file = if dark {
                brand.dark.unwrap_or(brand.light)
            } else {
                brand.light
            };
            return brand_asset_source(file);
        }
        ImageSource::from(SharedString::default())
    }
}

/// All known brands (registered Agent Providers + invite-only external brands),
/// ordered in `AGENT_BRAND_IDS` resolution order.
pub fn all_brands() -> Vec<Brand> {
    let mut brands: Vec<Brand> = all_providers().iter().map(brand_from_spec).collect();
    for ext in EXTERNAL_BRANDS {
        if !brands.iter().any(|b| b.id.eq_ignore_ascii_case(ext.id)) {
            brands.push(brand_from_external(ext));
        }
    }
    brands.sort_by_key(|b| b.sort_order);
    brands
}

/// `getAgentBrand`: a brand id, current or retired.
pub fn get(id: &str) -> Option<Brand> {
    let needle = id.trim();
    if needle.is_empty() {
        return None;
    }
    if let Some(spec) = lookup_mark(needle) {
        return Some(brand_from_spec(&spec));
    }
    EXTERNAL_BRANDS
        .iter()
        .find(|ext| ext.id.eq_ignore_ascii_case(needle))
        .map(brand_from_external)
}

/// `nameWords`: a name as whole words, so "Grok Bot", "grok-bot" and
/// "GROK_BOT" are one name and "Groq" is not "Grok".
fn name_words(value: &str) -> String {
    let words: Vec<String> = value
        .to_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    format!(" {} ", words.join(" "))
}

/// `resolveAgentBrand`: an exact id or icon key, else the first brand one
/// of whose aliases appears in the identity as whole words.
pub fn resolve(id: Option<&str>, icon_key: Option<&str>, label: Option<&str>) -> Option<Brand> {
    if let Some(found) = id.and_then(get).or_else(|| icon_key.and_then(get)) {
        return Some(found);
    }
    let words = name_words(
        &[id, icon_key, label]
            .into_iter()
            .flatten()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
    );
    all_brands().into_iter().find(|b| {
        b.aliases
            .iter()
            .any(|alias| words.contains(&name_words(alias)))
    })
}

/// `AgentBrandImage`: the theme's mark at its optical scale in a `size` slot.
pub fn image(brand: &Brand, dark: bool, size: f32) -> Div {
    div()
        .size(px(size))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .child(artwork(brand, dark, size * brand.scale))
}

/// The theme's artwork alone, `size` square.
pub fn artwork(brand: &Brand, dark: bool, size: f32) -> Img {
    let file = if dark {
        brand.dark.as_deref().unwrap_or(brand.light.as_ref())
    } else {
        brand.light.as_ref()
    };
    img(brand_asset_source(file))
        .size(px(size))
        .flex_none()
        .object_fit(ObjectFit::Contain)
}

/// A brand asset as an image: bundled artwork under `agents/`, or the icon
/// file of a product defined by data (an absolute path).
pub fn brand_asset_source(file: &str) -> ImageSource {
    if std::path::Path::new(file).is_absolute() {
        ImageSource::from(std::path::PathBuf::from(file))
    } else if file.starts_with("agents/") {
        ImageSource::from(SharedString::from(file.to_owned()))
    } else {
        ImageSource::from(SharedString::from(format!("agents/{file}")))
    }
}

/// Square tiles whose ground runs to the asset's edge: in a round mark the
/// tile becomes the mark (`.desktop-project-reach-mark:is([data-reach-brand=…])`).
pub fn tile(brand: &Brand) -> bool {
    brand.tile_full_bleed
}

/// Brand faces shown before the person's own Agents are known.
pub const PLACEHOLDER_FACES: [&str; 4] = ["claude", "codex", "cursor", "grok-bot"];
/// The Agents the invite card's drawing shows in turn, one on each pass.
pub const INVITE_DRAWING: [&str; 4] = ["claude", "codex", "cursor", "gemini"];
/// The single-colour mark a small avatar disc draws in its ink, if the brand
/// asks for one.
pub fn disc_mark(brand: &Brand) -> Option<&str> {
    brand.disc_monochrome.then(|| monochrome(brand)).flatten()
}

/// `MONOCHROME_AGENT_BRAND_IDS`: single-colour marks drawn in the surface's
/// text colour.
pub fn monochrome(brand: &Brand) -> Option<&str> {
    brand.monochrome_svg.as_deref()
}

#[cfg(test)]
#[path = "../../../../tests/regression/ui/unit/po_ui/agent_brands.rs"]
pub(crate) mod unit_tests;
