//! Canonical provider specification for Codex.
use po_contracts::agent::contract::provider_catalog::{
    CliVersionRange, CloudCliMeta, ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities,
    ProviderId, ProviderSpec,
};
use std::borrow::Cow;

pub const CANONICAL_ID: &str = "codex";
pub const DISPLAY_NAME: &str = "Codex";
/// Single source of truth for the oldest supported Codex CLI version
/// (shared by local discovery, local probe, and cloud CLI version checks).
pub const MIN_SUPPORTED_CLI_VERSION: &str = "0.144.1";

const ALIASES: &[Cow<'static, str>] = &[Cow::Borrowed("cloud-byo-codex"), Cow::Borrowed("Codex")];

const BRAND_ALIASES: &[Cow<'static, str>] = &[Cow::Borrowed("codex"), Cow::Borrowed("openai")];
const CREDENTIAL_DIRS: &[Cow<'static, str>] = &[Cow::Borrowed(".codex")];

const SANDBOX_ENV_PREFIXES: &[Cow<'static, str>] =
    &[Cow::Borrowed("CODEX_"), Cow::Borrowed("OPENAI_")];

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
            light_asset: Cow::Borrowed("codex-light.png"),
            dark_asset: Some(Cow::Borrowed("codex-dark.png")),
            brand_light_asset: Some(Cow::Borrowed("chatgpt.png")),
            brand_dark_asset: Some(None),
            monochrome_svg: Some(Cow::Borrowed("agents/chatgpt-mark.svg")),
            brand_monochrome_svg: Some(Cow::Borrowed("agents/chatgpt-mark.svg")),
            launcher_svg: Some(Cow::Borrowed("agents/chatgpt-mark.svg")),
            launcher_svg_scale: 1.0,
            tile_svg_scale: 11.0 / 12.0,
            optical_scale: 1.0,
            tile_optical_scale: 1.19,
            launcher_radius: Some(4.0),
            launcher_opacity: Some(0.9),
            minimap_text_alpha: Some(0.45),
            brand_aliases: Cow::Borrowed(BRAND_ALIASES),
            brand_sort_order: 2,
            disc_monochrome: true,
            ..Default::default()
        },
        cli_version_range: Some(CliVersionRange {
            min_inclusive: Some(Cow::Borrowed(MIN_SUPPORTED_CLI_VERSION)),
            max_exclusive: Some(Cow::Borrowed("1.0.0")),
        }),
        chat_variants: Cow::Borrowed(&[]),
        cloud: Some(CloudCliMeta {
            account_name: Cow::Borrowed("ChatGPT"),
            plan_name: Cow::Borrowed("ChatGPT"),
            prefers_device_code: true,
            cloud_sort_order: 0,
        }),
        credential_dirs: Cow::Borrowed(CREDENTIAL_DIRS),
        terminal_launcher_name_key: Some(Cow::Borrowed("terminal.launcher.codex.name")),
        terminal_sort_order: 1,
        picker_order: 2,
        invitable: true,
        invitable_sort_order: 2,
        sandbox_env_prefixes: Cow::Borrowed(SANDBOX_ENV_PREFIXES),
        sign_in_args: &["login"],
        remote_sign_in_args: &["login", "--device-auth"],
        ..Default::default()
    }
}
