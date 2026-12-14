//! Canonical provider specification for Cursor.
use po_contracts::agent::contract::provider_catalog::{
    ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities, ProviderId, ProviderSpec,
};
use std::borrow::Cow;

pub const CANONICAL_ID: &str = "cursor";
pub const DISPLAY_NAME: &str = "Cursor";

const ALIASES: &[Cow<'static, str>] = &[Cow::Borrowed("cursor-cli"), Cow::Borrowed("Cursor")];
const BRAND_ALIASES: &[Cow<'static, str>] = &[Cow::Borrowed("cursor")];
const CREDENTIAL_DIRS: &[Cow<'static, str>] =
    &[Cow::Borrowed(".cursor"), Cow::Borrowed(".config/cursor")];

const SANDBOX_ENV_PREFIXES: &[Cow<'static, str>] = &[Cow::Borrowed("CURSOR_")];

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
            cloud: false,
            history_import: true,
        },
        brand: ProviderBrandSpec {
            light_asset: Cow::Borrowed("cursor.svg"),
            dark_asset: Some(Cow::Borrowed("cursor-dark.svg")),
            monochrome_svg: Some(Cow::Borrowed("agents/cursor-monochrome.svg")),
            brand_monochrome_svg: Some(Cow::Borrowed("agents/cursor-monochrome.svg")),
            optical_scale: 0.84,
            tile_optical_scale: 1.0,
            minimap_rgb_light: Some(0x6E78FF),
            minimap_rgb_dark: Some(0x6E78FF),
            brand_aliases: Cow::Borrowed(BRAND_ALIASES),
            brand_sort_order: 3,
            ..Default::default()
        },
        cli_version_range: None,
        chat_variants: Cow::Borrowed(&[]),
        cloud: None,
        credential_dirs: Cow::Borrowed(CREDENTIAL_DIRS),
        terminal_launcher_name_key: Some(Cow::Borrowed("terminal.launcher.cursor.name")),
        terminal_sort_order: 3,
        picker_order: 3,
        invitable: true,
        invitable_sort_order: 3,
        sandbox_env_prefixes: Cow::Borrowed(SANDBOX_ENV_PREFIXES),
        sign_in_args: &["login"],
        ..Default::default()
    }
}
