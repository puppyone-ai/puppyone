//! Canonical provider specification for GitHub Copilot.
use po_contracts::agent::contract::provider_catalog::{
    CliVersionRange, CloudCliMeta, ProviderBillingMode, ProviderBrandSpec, ProviderCapabilities,
    ProviderId, ProviderSpec,
};
use std::borrow::Cow;

pub const CANONICAL_ID: &str = "github-copilot";
pub const DISPLAY_NAME: &str = "GitHub Copilot";

const ALIASES: &[Cow<'static, str>] = &[
    Cow::Borrowed("copilot"),
    Cow::Borrowed("cloud-byo-copilot"),
    Cow::Borrowed("Copilot"),
];

const BRAND_ALIASES: &[Cow<'static, str>] = &[Cow::Borrowed("github-copilot")];

pub fn provider_spec() -> ProviderSpec {
    ProviderSpec {
        id: ProviderId::new(CANONICAL_ID),
        display_name: Cow::Borrowed(DISPLAY_NAME),
        icon_key: Cow::Borrowed(CANONICAL_ID),
        billing: ProviderBillingMode::BringOwn,
        aliases: Cow::Borrowed(ALIASES),
        capabilities: ProviderCapabilities {
            chat: false,
            terminal: false,
            hook: false,
            local_install: false,
            cloud: true,
            history_import: false,
        },
        brand: ProviderBrandSpec {
            light_asset: Cow::Borrowed("github-copilot.svg"),
            dark_asset: Some(Cow::Borrowed("github-copilot-dark.svg")),
            monochrome_svg: Some(Cow::Borrowed("agents/github-copilot.svg")),
            launcher_svg: Some(Cow::Borrowed("agents/github-copilot.svg")),
            launcher_svg_scale: 0.92,
            tile_svg_scale: 1.0,
            optical_scale: 1.0,
            tile_optical_scale: 1.19,
            launcher_opacity: Some(0.9),
            brand_aliases: Cow::Borrowed(BRAND_ALIASES),
            brand_sort_order: 15,
            ..Default::default()
        },
        cli_version_range: Some(CliVersionRange {
            min_inclusive: Some(Cow::Borrowed("1.0.0")),
            max_exclusive: Some(Cow::Borrowed("2.0.0")),
        }),
        chat_variants: Cow::Borrowed(&[]),
        cloud: Some(CloudCliMeta {
            account_name: Cow::Borrowed("GitHub"),
            plan_name: Cow::Borrowed("GitHub Copilot"),
            prefers_device_code: true,
            cloud_sort_order: 2,
        }),
        invitable: true,
        invitable_sort_order: 5,
        // Its token lives in `~/.copilot/config.json`.
        credential_dirs: Cow::Borrowed(&[Cow::Borrowed(".copilot")]),
        remote_sign_in_args: &["login", "--device-code"],
        ..Default::default()
    }
}
