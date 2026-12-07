//! Canonical provider specification for Claude Code.
use crate::agent::contract::provider_catalog::{
    CliVersionRange, CloudCliMeta, ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities,
    ProviderId, ProviderSpec,
};
use std::borrow::Cow;

pub const CANONICAL_ID: &str = "claude";
pub const DISPLAY_NAME: &str = "Claude Code";

const ALIASES: &[Cow<'static, str>] = &[
    Cow::Borrowed("claude-code"),
    Cow::Borrowed("cloud-byo-claude"),
    Cow::Borrowed("Claude"),
];

const BRAND_ALIASES: &[Cow<'static, str>] = &[Cow::Borrowed("claude"), Cow::Borrowed("anthropic")];

pub fn provider_spec() -> ProviderSpec {
    ProviderSpec {
        id: ProviderId::new(CANONICAL_ID),
        display_name: Cow::Borrowed(DISPLAY_NAME),
        icon_key: Cow::Borrowed(CANONICAL_ID),
        billing: ProviderBillingMode::BringOwn,
        aliases: Cow::Borrowed(ALIASES),
        capabilities: ProviderCapabilities {
            chat: true,
            terminal: true,
            hook: true,
            local_install: true,
            cloud: true,
            history_import: true,
        },
        brand: ProviderBrandSpec {
            light_asset: Cow::Borrowed("claude-code.svg"),
            dark_asset: None,
            monochrome_svg: Some(Cow::Borrowed("agents/claude-code.svg")),
            brand_monochrome_svg: Some(Cow::Borrowed("agents/claude-code.svg")),
            optical_scale: 0.84,
            tile_optical_scale: 1.0,
            minimap_rgb_light: Some(0xD97757),
            minimap_rgb_dark: Some(0xD97757),
            brand_aliases: Cow::Borrowed(BRAND_ALIASES),
            brand_sort_order: 1,
            ..Default::default()
        },
        cli_version_range: Some(CliVersionRange {
            min_inclusive: Some(Cow::Borrowed("2.0.0")),
            max_exclusive: Some(Cow::Borrowed("3.0.0")),
        }),
        chat_variants: Cow::Borrowed(&[]),
        cloud: Some(CloudCliMeta {
            account_name: Cow::Borrowed("Claude"),
            plan_name: Cow::Borrowed("Claude"),
            prefers_device_code: false,
            cloud_sort_order: 1,
        }),
    }
}
