//! Canonical provider specification for Pi.
use po_contracts::agent::contract::provider_catalog::{
    ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities, ProviderId, ProviderSpec,
};
use std::borrow::Cow;

pub const CANONICAL_ID: &str = "pi";
pub const DISPLAY_NAME: &str = "Pi";

const ALIASES: &[Cow<'static, str>] = &[Cow::Borrowed("Pi")];
const BRAND_ALIASES: &[Cow<'static, str>] = &[Cow::Borrowed("pi")];
const CREDENTIAL_DIRS: &[Cow<'static, str>] = &[Cow::Borrowed(".pi")];

const SANDBOX_ENV_PREFIXES: &[Cow<'static, str>] = &[Cow::Borrowed("PI_")];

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
            light_asset: Cow::Borrowed("pi.svg"),
            dark_asset: Some(Cow::Borrowed("pi-dark.svg")),
            monochrome_svg: Some(Cow::Borrowed("agents/pi-monochrome.svg")),
            brand_monochrome_svg: Some(Cow::Borrowed("agents/pi-monochrome.svg")),
            optical_scale: 1.28,
            tile_optical_scale: 1.52,
            launcher_radius: Some(3.0),
            minimap_rgb_light: Some(0x9B6CE0),
            minimap_rgb_dark: Some(0x9B6CE0),
            brand_aliases: Cow::Borrowed(BRAND_ALIASES),
            brand_display_name: Some(Cow::Borrowed("Pi Agent")),
            brand_sort_order: 8,
            ..Default::default()
        },
        cli_version_range: None,
        chat_variants: Cow::Borrowed(&[]),
        cloud: None,
        credential_dirs: Cow::Borrowed(CREDENTIAL_DIRS),
        terminal_launcher_name_key: Some(Cow::Borrowed("terminal.launcher.pi.name")),
        terminal_sort_order: 5,
        picker_order: 5,
        sandbox_env_prefixes: Cow::Borrowed(SANDBOX_ENV_PREFIXES),
        ..Default::default()
    }
}
