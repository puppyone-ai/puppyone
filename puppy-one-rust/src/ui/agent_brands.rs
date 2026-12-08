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
pub(crate) mod unit_tests {
    use super::*;
    use crate::provider_catalog::{
        ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities, ProviderId, ProviderSpec,
        register_providers,
    };
    use core::prelude::v1::test;

    pub(crate) fn register_ui_test_providers() {
        register_providers(vec![
            ProviderSpec {
                id: ProviderId::new("claude"),
                display_name: Cow::Borrowed("Claude Code"),
                icon_key: Cow::Borrowed("claude"),
                billing: ProviderBillingMode::BringOwn,
                aliases: Cow::Borrowed(&[Cow::Borrowed("claude-code")]),
                capabilities: ProviderCapabilities::default(),
                brand: ProviderBrandSpec {
                    light_asset: Cow::Borrowed("claude-code.svg"),
                    brand_monochrome_svg: Some(Cow::Borrowed("agents/claude-code.svg")),
                    optical_scale: 0.84,
                    brand_aliases: Cow::Borrowed(&[
                        Cow::Borrowed("claude"),
                        Cow::Borrowed("anthropic"),
                    ]),
                    brand_sort_order: 1,
                    ..Default::default()
                },
                cli_version_range: None,
                chat_variants: Cow::Borrowed(&[]),
                cloud: None,
                ..Default::default()
            },
            ProviderSpec {
                id: ProviderId::new("codex"),
                display_name: Cow::Borrowed("Codex"),
                icon_key: Cow::Borrowed("codex"),
                billing: ProviderBillingMode::BringOwn,
                aliases: Cow::Borrowed(&[]),
                capabilities: ProviderCapabilities::default(),
                brand: ProviderBrandSpec {
                    light_asset: Cow::Borrowed("codex-light.png"),
                    dark_asset: Some(Cow::Borrowed("codex-dark.png")),
                    brand_light_asset: Some(Cow::Borrowed("chatgpt.png")),
                    brand_dark_asset: Some(None),
                    brand_monochrome_svg: Some(Cow::Borrowed("agents/chatgpt-mark.svg")),
                    brand_aliases: Cow::Borrowed(&[
                        Cow::Borrowed("codex"),
                        Cow::Borrowed("openai"),
                    ]),
                    brand_sort_order: 2,
                    ..Default::default()
                },
                cli_version_range: None,
                chat_variants: Cow::Borrowed(&[]),
                cloud: None,
                ..Default::default()
            },
            ProviderSpec {
                id: ProviderId::new("cursor"),
                display_name: Cow::Borrowed("Cursor"),
                icon_key: Cow::Borrowed("cursor"),
                billing: ProviderBillingMode::BringOwn,
                aliases: Cow::Borrowed(&[Cow::Borrowed("cursor-cli")]),
                capabilities: ProviderCapabilities::default(),
                brand: ProviderBrandSpec {
                    light_asset: Cow::Borrowed("cursor.svg"),
                    dark_asset: Some(Cow::Borrowed("cursor-dark.svg")),
                    brand_monochrome_svg: Some(Cow::Borrowed("agents/cursor-monochrome.svg")),
                    optical_scale: 0.84,
                    brand_aliases: Cow::Borrowed(&[Cow::Borrowed("cursor")]),
                    brand_sort_order: 3,
                    ..Default::default()
                },
                cli_version_range: None,
                chat_variants: Cow::Borrowed(&[]),
                cloud: None,
                ..Default::default()
            },
            ProviderSpec {
                id: ProviderId::new("pi"),
                display_name: Cow::Borrowed("Pi"),
                icon_key: Cow::Borrowed("pi"),
                billing: ProviderBillingMode::BringOwn,
                aliases: Cow::Borrowed(&[]),
                capabilities: ProviderCapabilities::default(),
                brand: ProviderBrandSpec {
                    light_asset: Cow::Borrowed("pi.svg"),
                    dark_asset: Some(Cow::Borrowed("pi-dark.svg")),
                    brand_monochrome_svg: Some(Cow::Borrowed("agents/pi-monochrome.svg")),
                    optical_scale: 1.28,
                    brand_aliases: Cow::Borrowed(&[Cow::Borrowed("pi")]),
                    brand_display_name: Some(Cow::Borrowed("Pi Agent")),
                    brand_sort_order: 8,
                    ..Default::default()
                },
                cli_version_range: None,
                chat_variants: Cow::Borrowed(&[]),
                cloud: None,
                ..Default::default()
            },
            ProviderSpec {
                id: ProviderId::new("workbuddy"),
                display_name: Cow::Borrowed("WorkBuddy"),
                icon_key: Cow::Borrowed("workbuddy"),
                billing: ProviderBillingMode::BringOwn,
                aliases: Cow::Borrowed(&[
                    Cow::Borrowed("workbuddy-china"),
                    Cow::Borrowed("workbuddy-international"),
                ]),
                capabilities: ProviderCapabilities::default(),
                brand: ProviderBrandSpec {
                    light_asset: Cow::Borrowed("workbuddy.png"),
                    brand_aliases: Cow::Borrowed(&[
                        Cow::Borrowed("workbuddy"),
                        Cow::Borrowed("codebuddy"),
                    ]),
                    brand_sort_order: 9,
                    ..Default::default()
                },
                cli_version_range: None,
                chat_variants: Cow::Borrowed(&[]),
                cloud: None,
                ..Default::default()
            },
            ProviderSpec {
                id: ProviderId::new("puppyone-agent"),
                display_name: Cow::Borrowed("PuppyOne Agent"),
                icon_key: Cow::Borrowed("puppyone-agent"),
                billing: ProviderBillingMode::ManagedBilled,
                aliases: Cow::Borrowed(&[
                    Cow::Borrowed("built-in-agent"),
                    Cow::Borrowed("workspace-agent"),
                ]),
                capabilities: ProviderCapabilities::default(),
                brand: ProviderBrandSpec {
                    light_asset: Cow::Borrowed("built-in-agent.svg"),
                    dark_asset: Some(Cow::Borrowed("built-in-agent-dark.svg")),
                    brand_id: Some(Cow::Borrowed("built-in-agent")),
                    brand_aliases: Cow::Borrowed(&[
                        Cow::Borrowed("built-in-agent"),
                        Cow::Borrowed("built-in"),
                    ]),
                    brand_display_name: Some(Cow::Borrowed("Built-in Agent")),
                    brand_sort_order: 10,
                    ..Default::default()
                },
                cli_version_range: None,
                chat_variants: Cow::Borrowed(&[]),
                cloud: None,
                ..Default::default()
            },
            ProviderSpec {
                id: ProviderId::new("github-copilot"),
                display_name: Cow::Borrowed("GitHub Copilot"),
                icon_key: Cow::Borrowed("github-copilot"),
                billing: ProviderBillingMode::BringOwn,
                aliases: Cow::Borrowed(&[Cow::Borrowed("copilot")]),
                capabilities: ProviderCapabilities::default(),
                brand: ProviderBrandSpec {
                    light_asset: Cow::Borrowed("github-copilot.svg"),
                    dark_asset: Some(Cow::Borrowed("github-copilot-dark.svg")),
                    brand_aliases: Cow::Borrowed(&[Cow::Borrowed("github-copilot")]),
                    brand_sort_order: 15,
                    ..Default::default()
                },
                cli_version_range: None,
                chat_variants: Cow::Borrowed(&[]),
                cloud: None,
                ..Default::default()
            },
        ]);
    }

    /// O-9: whole words, and several of them.
    #[test]
    fn brands_are_recognized_by_whole_words() {
        register_ui_test_providers();
        let id = |label: &str| resolve(None, None, Some(label)).map(|b| b.id.into_owned());
        assert_eq!(id("Grok Bot").as_deref(), Some("grok-bot"));
        assert_eq!(id("GROK_BOT").as_deref(), Some("grok-bot"));
        assert_eq!(id("Groq"), None);
        assert_eq!(id("My Claude helper").as_deref(), Some("claude"));
        assert_eq!(
            id("GitHub Copilot agent").as_deref(),
            Some("github-copilot")
        );
        assert_eq!(id("github-copilot").as_deref(), Some("github-copilot"));
        assert_eq!(
            resolve(Some("workspace-agent"), None, None)
                .map(|b| b.id.into_owned())
                .as_deref(),
            Some("built-in-agent")
        );
        assert_eq!(
            resolve(None, Some("Cursor"), None)
                .map(|b| b.id.into_owned())
                .as_deref(),
            Some("cursor")
        );
        assert_eq!(id("pipeline"), None);
    }

    /// `recognizes a brand however an Agent writes its name`.
    #[test]
    fn recognizes_a_brand_however_an_agent_writes_its_name() {
        register_ui_test_providers();
        for (label, brand) in [
            ("Grok Bot", "grok-bot"),
            ("grok-bot", "grok-bot"),
            ("GROK_BOT", "grok-bot"),
            ("Grok", "grok-bot"),
            ("xAI Grok CLI", "grok-bot"),
            ("GitHub Copilot", "github-copilot"),
            ("github-copilot", "github-copilot"),
            ("Microsoft Copilot Studio", "copilot-studio"),
            ("Built-in Agent", "built-in-agent"),
            ("Claude Code", "claude"),
        ] {
            assert_eq!(
                resolve(None, None, Some(label))
                    .map(|b| b.id.into_owned())
                    .as_deref(),
                Some(brand),
                "{label}"
            );
        }
    }

    /// `claims no brand from part of a word or from a word two brands
    /// share`.
    #[test]
    fn claims_no_brand_from_part_of_a_word_or_a_shared_word() {
        register_ui_test_providers();
        for label in [
            "Groq",
            "Grokking Notes",
            "Copilot",
            "GitHub",
            "Research helper",
            "我的小助手",
        ] {
            assert_eq!(resolve(None, None, Some(label)), None, "{label}");
        }
    }

    /// `resolves runtime aliases without confusing Pi with ordinary words`.
    #[test]
    fn resolves_runtime_aliases_without_confusing_pi_with_ordinary_words() {
        register_ui_test_providers();
        let id = |id: Option<&str>, icon: Option<&str>, label: Option<&str>| {
            resolve(id, icon, label).map(|b| b.id.into_owned())
        };
        assert_eq!(
            id(Some("claude-code"), None, None).as_deref(),
            Some("claude")
        );
        assert_eq!(
            id(Some("cursor-cli"), None, None).as_deref(),
            Some("cursor")
        );
        assert_eq!(
            id(None, Some("openai"), Some("Codex session")).as_deref(),
            Some("codex")
        );
        assert_eq!(id(None, None, Some("Pi Agent")).as_deref(), Some("pi"));
        for workbuddy in ["workbuddy", "workbuddy-china", "workbuddy-international"] {
            assert_eq!(
                id(Some(workbuddy), None, None).as_deref(),
                Some("workbuddy")
            );
        }
        assert_eq!(
            id(None, None, Some("CodeBuddy session")).as_deref(),
            Some("workbuddy")
        );
        assert_eq!(
            id(Some("puppyone-agent"), Some("built-in-agent"), None).as_deref(),
            Some("built-in-agent")
        );
        assert_eq!(
            get("workspace-agent").map(|b| b.id.into_owned()).as_deref(),
            Some("built-in-agent")
        );
        assert_eq!(id(None, None, Some("API session")), None);
        assert_eq!(
            get("PI").map(|b| b.name.into_owned()).as_deref(),
            Some("Pi Agent")
        );
    }

    /// `renders Built-in Agent with its own themed mark instead of the
    /// PuppyOne product mark`; `renders WorkBuddy with the supplied local
    /// color mark`; `renders Pi's existing light and dark repository marks`.
    #[test]
    fn colour_marks_follow_the_theme_from_their_own_assets() {
        register_ui_test_providers();
        let built_in = get("built-in-agent").unwrap();
        assert_eq!(
            (built_in.light.as_ref(), built_in.dark.as_deref()),
            ("built-in-agent.svg", Some("built-in-agent-dark.svg"))
        );
        let workbuddy = get("workbuddy").unwrap();
        assert_eq!(
            (workbuddy.light.as_ref(), workbuddy.dark.as_deref()),
            ("workbuddy.png", None)
        );
        let pi = get("pi").unwrap();
        assert_eq!(
            (pi.light.as_ref(), pi.dark.as_deref(), pi.scale),
            ("pi.svg", Some("pi-dark.svg"), 1.28)
        );
    }
}
