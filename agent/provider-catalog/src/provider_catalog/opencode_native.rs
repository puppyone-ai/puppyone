//! Canonical provider specification for OpenCode.
use po_contracts::agent::contract::provider_catalog::{
    ChatRecipeVariant, ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities, ProviderId,
    ProviderSpec,
};
use std::borrow::Cow;

pub const CANONICAL_ID: &str = "opencode";
pub const DISPLAY_NAME: &str = "OpenCode";

const ALIASES: &[Cow<'static, str>] =
    &[Cow::Borrowed("opencode-native"), Cow::Borrowed("OpenCode")];

const BRAND_ALIASES: &[Cow<'static, str>] = &[Cow::Borrowed("opencode")];
const CREDENTIAL_DIRS: &[Cow<'static, str>] = &[
    Cow::Borrowed(".config/opencode"),
    Cow::Borrowed(".local/share/opencode"),
    Cow::Borrowed(".local/state/opencode"),
];
const EXTRA_HOME_PATHS: &[Cow<'static, str>] = &[Cow::Borrowed(".opencode/bin")];

const CHAT_VARIANTS: &[ChatRecipeVariant] = &[ChatRecipeVariant {
    runtime_id: Cow::Borrowed("opencode-native"),
    local_agent_id: Cow::Borrowed("opencode"),
    label: Cow::Borrowed(DISPLAY_NAME),
}];

const SANDBOX_ENV_PREFIXES: &[Cow<'static, str>] = &[Cow::Borrowed("OPENCODE_")];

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
            history_import: false,
        },
        brand: ProviderBrandSpec {
            light_asset: Cow::Borrowed("opencode.svg"),
            dark_asset: None,
            optical_scale: 1.3,
            tile_optical_scale: 1.3,
            backing_rgb: Some(0x111418),
            monochrome_on_canvas: true,
            tile_full_bleed: true,
            minimap_rgb_light: Some(0x3DA672),
            minimap_rgb_dark: Some(0x3DA672),
            brand_aliases: Cow::Borrowed(BRAND_ALIASES),
            brand_sort_order: 7,
            ..Default::default()
        },
        cli_version_range: None,
        chat_variants: Cow::Borrowed(CHAT_VARIANTS),
        cloud: None,
        credential_dirs: Cow::Borrowed(CREDENTIAL_DIRS),
        extra_home_paths: Cow::Borrowed(EXTRA_HOME_PATHS),
        terminal_launcher_name_key: Some(Cow::Borrowed("terminal.launcher.opencode.name")),
        terminal_sort_order: 4,
        picker_order: 4,
        invitable: true,
        invitable_sort_order: 6,
        sandbox_env_prefixes: Cow::Borrowed(SANDBOX_ENV_PREFIXES),
        sign_in_args: &["auth", "login"],
        ..Default::default()
    }
}
