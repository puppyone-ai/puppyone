//! `agentBrandCatalog`: visual identity of Agent products and invite-only
//! external Agent brands.
//!
//! All executable Agent Providers are read dynamically from
//! [`crate::provider_catalog::all_providers`]; this file only carries static
//! metadata for external invite-only brands that have no local/cloud runtime.
use crate::provider_catalog::{ProviderSpec, all_providers, lookup_provider};
use gpui::{prelude::*, *};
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

#[derive(Clone, Copy)]
struct ExternalBrand {
    id: &'static str,
    name: &'static str,
    aliases: &'static [&'static str],
    scale: f32,
    light: &'static str,
    dark: Option<&'static str>,
    tile_full_bleed: bool,
    monochrome_svg: Option<&'static str>,
    disc_monochrome: bool,
    sort_order: u16,
}

/// Invite-only external Agent brands that are not executable Agent Providers.
const EXTERNAL_BRANDS: &[ExternalBrand] = &[
    ExternalBrand {
        id: "chatgpt",
        name: "ChatGPT",
        aliases: &["chatgpt"],
        scale: 1.,
        light: "chatgpt.png",
        dark: None,
        tile_full_bleed: false,
        monochrome_svg: Some("agents/chatgpt-mark.svg"),
        disc_monochrome: true,
        sort_order: 0,
    },
    ExternalBrand {
        id: "manus",
        name: "Manus",
        aliases: &["manus"],
        scale: 1.,
        light: "manus.svg",
        dark: None,
        tile_full_bleed: true,
        monochrome_svg: None,
        disc_monochrome: false,
        sort_order: 5,
    },
    ExternalBrand {
        id: "muse",
        name: "Muse",
        aliases: &["muse"],
        scale: 1.,
        light: "muse.png",
        dark: None,
        tile_full_bleed: false,
        monochrome_svg: None,
        disc_monochrome: false,
        sort_order: 6,
    },
    ExternalBrand {
        id: "viktor",
        name: "Viktor",
        aliases: &["viktor"],
        scale: 1.,
        light: "viktor.png",
        dark: None,
        tile_full_bleed: false,
        monochrome_svg: None,
        disc_monochrome: false,
        sort_order: 11,
    },
    ExternalBrand {
        id: "grok-bot",
        name: "Grok Bot",
        aliases: &["grok"],
        scale: 1.,
        light: "grok-bot.webp",
        dark: None,
        tile_full_bleed: true,
        monochrome_svg: None,
        disc_monochrome: false,
        sort_order: 12,
    },
    ExternalBrand {
        id: "replit",
        name: "Replit Agent",
        aliases: &["replit"],
        scale: 1.,
        light: "replit.svg",
        dark: None,
        tile_full_bleed: false,
        monochrome_svg: None,
        disc_monochrome: false,
        sort_order: 13,
    },
    ExternalBrand {
        id: "gemini",
        name: "Gemini",
        aliases: &["gemini"],
        scale: 1.,
        light: "gemini.svg",
        dark: None,
        tile_full_bleed: false,
        monochrome_svg: None,
        disc_monochrome: false,
        sort_order: 14,
    },
    ExternalBrand {
        id: "devin",
        name: "Devin",
        aliases: &["devin"],
        scale: 1.,
        light: "devin.svg",
        dark: None,
        tile_full_bleed: false,
        monochrome_svg: None,
        disc_monochrome: false,
        sort_order: 16,
    },
    ExternalBrand {
        id: "copilot-studio",
        name: "Microsoft Copilot Studio",
        aliases: &["copilot-studio"],
        scale: 1.,
        light: "copilot-studio.svg",
        dark: None,
        tile_full_bleed: false,
        monochrome_svg: None,
        disc_monochrome: false,
        sort_order: 17,
    },
    ExternalBrand {
        id: "jules",
        name: "Jules",
        aliases: &["jules"],
        scale: 1.,
        light: "jules.svg",
        dark: None,
        tile_full_bleed: false,
        monochrome_svg: None,
        disc_monochrome: false,
        sort_order: 18,
    },
];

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
    if let Some(spec) = lookup_provider(needle) {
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
