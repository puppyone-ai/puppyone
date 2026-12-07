//! Canonical provider specification for Hermes.
use crate::agent::contract::provider_catalog::{
    ChatRecipeVariant, ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities, ProviderId,
    ProviderSpec,
};
use std::borrow::Cow;

pub const CANONICAL_ID: &str = "hermes";
pub const DISPLAY_NAME: &str = "Hermes";

const ALIASES: &[Cow<'static, str>] = &[Cow::Borrowed("Hermes")];
const BRAND_ALIASES: &[Cow<'static, str>] = &[Cow::Borrowed("hermes")];

const CHAT_VARIANTS: &[ChatRecipeVariant] = &[ChatRecipeVariant {
    runtime_id: Cow::Borrowed(CANONICAL_ID),
    local_agent_id: Cow::Borrowed(CANONICAL_ID),
    label: Cow::Borrowed("Hermes Agent"),
}];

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
            hook: false,
            local_install: true,
            cloud: false,
            history_import: true,
        },
        brand: ProviderBrandSpec {
            light_asset: Cow::Borrowed("hermes.png"),
            dark_asset: None,
            optical_scale: 0.82,
            compact_optical_scale: Some(0.94),
            tile_optical_scale: 0.98,
            launcher_radius: Some(4.0),
            tile_full_bleed: true,
            minimap_rgb_light: Some(0xC98A3D),
            minimap_rgb_dark: Some(0xC98A3D),
            brand_aliases: Cow::Borrowed(BRAND_ALIASES),
            brand_display_name: Some(Cow::Borrowed("Hermes Agent")),
            brand_sort_order: 4,
            ..Default::default()
        },
        cli_version_range: None,
        chat_variants: Cow::Borrowed(CHAT_VARIANTS),
        cloud: None,
    }
}
