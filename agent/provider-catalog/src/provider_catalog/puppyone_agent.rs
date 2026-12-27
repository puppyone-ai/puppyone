//! Canonical provider specification for the Built-in PuppyOne Agent.
use po_contracts::agent::contract::provider_catalog::{
    ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities, ProviderId, ProviderSpec,
};
use std::borrow::Cow;

pub const CANONICAL_ID: &str = "puppyone-agent";
pub const DISPLAY_NAME: &str = "PuppyOne Agent";

const ALIASES: &[Cow<'static, str>] = &[
    Cow::Borrowed("built-in-agent"),
    Cow::Borrowed("cloud-pi"),
    Cow::Borrowed("puppyone"),
    Cow::Borrowed("PuppyOne"),
    Cow::Borrowed("workspace-agent"),
];

const BRAND_ALIASES: &[Cow<'static, str>] =
    &[Cow::Borrowed("built-in-agent"), Cow::Borrowed("built-in")];

const SANDBOX_ENV_PREFIXES: &[Cow<'static, str>] = &[Cow::Borrowed("PI_")];

pub fn provider_spec() -> ProviderSpec {
    ProviderSpec {
        id: ProviderId::new(CANONICAL_ID),
        display_name: Cow::Borrowed(DISPLAY_NAME),
        icon_key: Cow::Borrowed(CANONICAL_ID),
        billing: ProviderBillingMode::ManagedBilled,
        aliases: Cow::Borrowed(ALIASES),
        capabilities: ProviderCapabilities {
            chat: true,
            terminal: false,
            hook: false,
            local_install: false,
            cloud: true,
            history_import: true,
        },
        brand: ProviderBrandSpec {
            icon_aliases: Cow::Owned(vec![
                Cow::Borrowed("puppy"),
                Cow::Borrowed("hosted"),
                Cow::Borrowed("cloud_pi"),
                Cow::Borrowed("puppyone_agent"),
            ]),
            light_asset: Cow::Borrowed("built-in-agent.svg"),
            dark_asset: Some(Cow::Borrowed("built-in-agent-dark.svg")),
            brand_id: Some(Cow::Borrowed("built-in-agent")),
            monochrome_svg: Some(Cow::Borrowed("agents/built-in-agent.svg")),
            optical_scale: 1.0,
            tile_optical_scale: 1.19,
            launcher_radius: Some(5.0),
            launcher_opacity: Some(1.0),
            minimap_rgb_light: Some(0xE8862A),
            minimap_rgb_dark: Some(0xF29D4B),
            brand_aliases: Cow::Borrowed(BRAND_ALIASES),
            brand_display_name: Some(Cow::Borrowed("Built-in Agent")),
            brand_sort_order: 10,
            ..Default::default()
        },
        cli_version_range: None,
        chat_variants: Cow::Borrowed(&[]),
        cloud: None,
        sandbox_env_prefixes: Cow::Borrowed(SANDBOX_ENV_PREFIXES),
        ..Default::default()
    }
}
