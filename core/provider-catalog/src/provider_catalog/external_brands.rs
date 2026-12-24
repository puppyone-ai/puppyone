//! Artwork used for external product identities, independent of installed runtimes.
use po_contracts::agent::contract::provider_catalog::{
    ProviderBrandSpec, ProviderId, ProviderSpec,
};
use std::borrow::Cow;
use std::sync::LazyLock;

#[derive(Clone, Copy)]
pub struct ExternalBrand {
    pub id: &'static str,
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub scale: f32,
    pub light: &'static str,
    pub dark: Option<&'static str>,
    pub tile_full_bleed: bool,
    pub monochrome_svg: Option<&'static str>,
    pub disc_monochrome: bool,
    pub sort_order: u16,
}

/// Invite-only external Agent brands that are not executable Agent Providers.
pub const EXTERNAL_BRANDS: &[ExternalBrand] = &[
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
    GEMINI,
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

/// Display-only artwork. Its presence never grants a launch capability.
pub const GEMINI: ExternalBrand = ExternalBrand {
    id: "gemini",
    name: "Gemini",
    aliases: &["gemini", "gemini-cli"],
    scale: 1.,
    light: "gemini.svg",
    dark: None,
    tile_full_bleed: false,
    monochrome_svg: None,
    disc_monochrome: false,
    sort_order: 14,
};

/// Artwork for historical chats. Never add these entries to the runtime registry.
pub(super) static HISTORICAL_MARKS: LazyLock<Vec<ProviderSpec>> = LazyLock::new(|| {
    [GEMINI]
        .into_iter()
        .map(|ext| ProviderSpec {
            id: ProviderId::new(ext.id),
            display_name: Cow::Borrowed(ext.name),
            brand: ProviderBrandSpec {
                light_asset: Cow::Borrowed(ext.light),
                dark_asset: ext.dark.map(Cow::Borrowed),
                optical_scale: ext.scale,
                tile_full_bleed: ext.tile_full_bleed,
                brand_aliases: Cow::Owned(ext.aliases.iter().copied().map(Cow::Borrowed).collect()),
                brand_monochrome_svg: ext.monochrome_svg.map(Cow::Borrowed),
                disc_monochrome: ext.disc_monochrome,
                brand_sort_order: ext.sort_order,
                ..Default::default()
            },
            ..Default::default()
        })
        .collect()
});
