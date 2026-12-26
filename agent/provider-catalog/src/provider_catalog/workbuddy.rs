//! Canonical provider specification for WorkBuddy (China & International channels).
use po_contracts::agent::contract::provider_catalog::{
    ChatRecipeVariant, ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities, ProviderId,
    ProviderSpec,
};
use std::borrow::Cow;

pub const CANONICAL_ID: &str = "workbuddy";
pub const DISPLAY_NAME: &str = "WorkBuddy";

const ALIASES: &[Cow<'static, str>] = &[
    Cow::Borrowed("workbuddy-china"),
    Cow::Borrowed("workbuddy-international"),
    Cow::Borrowed("WorkBuddy"),
];

const CREDENTIAL_DIRS: &[Cow<'static, str>] =
    &[Cow::Borrowed(".workbuddy"), Cow::Borrowed(".workbuddy-ai")];

const BRAND_ALIASES: &[Cow<'static, str>] =
    &[Cow::Borrowed("workbuddy"), Cow::Borrowed("codebuddy")];

const CHAT_VARIANTS: &[ChatRecipeVariant] = &[
    ChatRecipeVariant {
        runtime_id: Cow::Borrowed("workbuddy-china"),
        local_agent_id: Cow::Borrowed("workbuddy-china"),
        label: Cow::Borrowed("WorkBuddy (China)"),
    },
    ChatRecipeVariant {
        runtime_id: Cow::Borrowed("workbuddy-international"),
        local_agent_id: Cow::Borrowed("workbuddy-international"),
        label: Cow::Borrowed("WorkBuddy (International)"),
    },
];

const SANDBOX_ENV_PREFIXES: &[Cow<'static, str>] = &[
    Cow::Borrowed("WORKBUDDY_"),
    Cow::Borrowed("CODEBUDDY_"),
    Cow::Borrowed("ACC_PRODUCT_"),
];

pub fn provider_spec() -> ProviderSpec {
    ProviderSpec {
        id: ProviderId::new(CANONICAL_ID),
        display_name: Cow::Borrowed(DISPLAY_NAME),
        icon_key: Cow::Borrowed(CANONICAL_ID),
        billing: ProviderBillingMode::BringOwn,
        aliases: Cow::Borrowed(ALIASES),
        capabilities: ProviderCapabilities {
            chat: true,
            terminal: false,
            hook: false,
            local_install: true,
            cloud: false,
            history_import: true,
        },
        brand: ProviderBrandSpec {
            light_asset: Cow::Borrowed("workbuddy.png"),
            dark_asset: None,
            optical_scale: 1.0,
            tile_optical_scale: 1.19,
            minimap_rgb_light: Some(0x3B9BB8),
            minimap_rgb_dark: Some(0x3B9BB8),
            brand_aliases: Cow::Borrowed(BRAND_ALIASES),
            brand_sort_order: 9,
            ..Default::default()
        },
        cli_version_range: None,
        chat_variants: Cow::Borrowed(CHAT_VARIANTS),
        cloud: None,
        credential_dirs: Cow::Borrowed(CREDENTIAL_DIRS),
        sandbox_env_prefixes: Cow::Borrowed(SANDBOX_ENV_PREFIXES),
        ..Default::default()
    }
}
