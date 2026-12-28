//! Canonical Agent Provider contract types and runtime-populated registry.
//!
//! Layer L0 (`po-contracts`): defines only product-agnostic types (`ProviderId`,
//! `ProviderSpec`, capabilities, branding metadata, CLI version range) and the
//! process registry API. Concrete product specifications live strictly in each
//! product's own folder under `src/agent/runtimes/<product>/` and are registered
//! by the composition root.
//!
//! Enforces two orthogonal axes:
//! - **Execution location**: Local / RemoteComputer / Cloud
//! - **Agent Provider (Who & Billing)**:
//!   - [`ProviderBillingMode::ManagedBilled`]: Built-in provider billed through
//!     PuppyOne's compute/model-connections layer across every host.
//!   - [`ProviderBillingMode::BringOwn`]: Third-party providers using the user's
//!     own credentials/billing across every host.
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::fmt;
use std::sync::{OnceLock, RwLock};

/// Canonical string identifier for one Agent product (e.g. `"codex"`, `"claude"`).
///
/// Execution location (local / remote / cloud) is a separate parameter and is
/// never encoded into `ProviderId`.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProviderId(pub String);

impl ProviderId {
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.trim().is_empty()
    }
}

impl From<&str> for ProviderId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

impl From<String> for ProviderId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl AsRef<str> for ProviderId {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProviderId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl PartialEq<str> for ProviderId {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for ProviderId {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl PartialEq<String> for ProviderId {
    fn eq(&self, other: &String) -> bool {
        self.0 == *other
    }
}

/// Whether an Agent Provider is billed through PuppyOne's Built-in compute
/// system or uses the user's own third-party credentials.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderBillingMode {
    /// Managed Built-in Agent Provider — billed across Local, Remote, and Cloud.
    ManagedBilled,
    /// Third-party BYO Provider — never billed by PuppyOne regardless of host.
    #[default]
    BringOwn,
}

impl ProviderBillingMode {
    pub const fn is_billed(self) -> bool {
        matches!(self, Self::ManagedBilled)
    }
}

/// Product-level capability flags declared in a [`ProviderSpec`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderCapabilities {
    pub chat: bool,
    pub terminal: bool,
    pub hook: bool,
    pub local_install: bool,
    pub cloud: bool,
    pub history_import: bool,
}

/// Supported CLI version range verified against remote/cloud installations.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliVersionRange {
    pub min_inclusive: Option<Cow<'static, str>>,
    pub max_exclusive: Option<Cow<'static, str>>,
}

/// Visual branding metadata for one Agent product.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderBrandSpec {
    /// Presentation aliases only. Do not use these to select a runtime.
    pub icon_aliases: Cow<'static, [Cow<'static, str>]>,
    /// Default asset filename under `assets/agents/` (light theme).
    pub light_asset: Cow<'static, str>,
    /// Optional dark-theme asset filename under `assets/agents/`.
    pub dark_asset: Option<Cow<'static, str>>,
    /// Optional brand-catalog light asset override (when distinct from workbench mark).
    pub brand_light_asset: Option<Cow<'static, str>>,
    /// Optional brand-catalog dark asset override.
    pub brand_dark_asset: Option<Option<Cow<'static, str>>>,
    /// Optional brand-catalog id override (when legacy UI keys differ from canonical ProviderId).
    pub brand_id: Option<Cow<'static, str>>,
    /// Single-colour SVG path (e.g. `"agents/mark.svg"`) for workbench monochrome marks.
    pub monochrome_svg: Option<Cow<'static, str>>,
    /// Optional single-colour SVG path for invite/connection monochrome brand cards.
    pub brand_monochrome_svg: Option<Cow<'static, str>>,
    /// Optional single-colour SVG path used in launcher/tile slots instead of raster.
    pub launcher_svg: Option<Cow<'static, str>>,
    /// Optical scale for `launcher_svg` in launcher slots.
    pub launcher_svg_scale: f32,
    /// Optical scale for `launcher_svg` in sidebar tile slots.
    pub tile_svg_scale: f32,
    /// Optical scale compensating for asset safety area in standard slots.
    pub optical_scale: f32,
    /// Optional optical scale override in compact launcher slots.
    pub compact_optical_scale: Option<f32>,
    /// Optical scale in sidebar tile slots.
    pub tile_optical_scale: f32,
    /// Optional corner radius override for launcher slots.
    pub launcher_radius: Option<f32>,
    /// Optional resting opacity override for launcher slots.
    pub launcher_opacity: Option<f32>,
    /// Optional solid RGB backing color behind the mark (e.g. `0x111418`).
    pub backing_rgb: Option<u32>,
    /// Whether monochrome raster fallback sits on `--po-canvas`.
    pub monochrome_on_canvas: bool,
    /// Whether square artwork fills a circular tile edge-to-edge.
    pub tile_full_bleed: bool,
    /// Brand tint RGB in light mode for sidebar split minimaps.
    pub minimap_rgb_light: Option<u32>,
    /// Brand tint RGB in dark mode for sidebar split minimaps.
    pub minimap_rgb_dark: Option<u32>,
    /// Neutral text-alpha tint for sidebar split minimaps (when no RGB tint is set).
    pub minimap_text_alpha: Option<f32>,
    /// Extra whole-word matching aliases for connection/invite brand recognition.
    pub brand_aliases: Cow<'static, [Cow<'static, str>]>,
    /// Optional brand-catalog display name override (defaults to `ProviderSpec::display_name`).
    pub brand_display_name: Option<Cow<'static, str>>,
    /// Sort priority in brand resolution lists (lower searches earlier).
    pub brand_sort_order: u16,
    /// On a small avatar disc, draw the single-colour brand mark in the disc's
    /// ink instead of the artwork.
    pub disc_monochrome: bool,
}

impl ProviderBrandSpec {
    pub fn artwork(&self, dark: bool) -> &str {
        if dark {
            self.dark_asset.as_deref().unwrap_or(&self.light_asset)
        } else {
            &self.light_asset
        }
    }

    pub fn navigation_svg(&self, dark: bool) -> Option<&str> {
        let source = self.artwork(dark);
        self.monochrome_svg
            .as_deref()
            .or_else(|| (source.ends_with(".svg") && !self.monochrome_on_canvas).then_some(source))
    }

    pub fn navigation_scale(&self) -> f32 {
        if self.tile_full_bleed {
            self.optical_scale
        } else {
            1.0
        }
    }

    pub fn launcher_scale(&self, compact: bool) -> f32 {
        if self.launcher_svg.is_some() {
            self.launcher_svg_scale
        } else if compact {
            self.compact_optical_scale.unwrap_or(self.optical_scale)
        } else {
            self.optical_scale
        }
    }
}

impl Default for ProviderBrandSpec {
    fn default() -> Self {
        Self {
            icon_aliases: Cow::Borrowed(&[]),
            light_asset: Cow::Borrowed(""),
            dark_asset: None,
            brand_light_asset: None,
            brand_dark_asset: None,
            brand_id: None,
            monochrome_svg: None,
            brand_monochrome_svg: None,
            launcher_svg: None,
            launcher_svg_scale: 1.0,
            tile_svg_scale: 1.0,
            optical_scale: 1.0,
            compact_optical_scale: None,
            tile_optical_scale: 1.19,
            launcher_radius: None,
            launcher_opacity: None,
            backing_rgb: None,
            monochrome_on_canvas: false,
            tile_full_bleed: false,
            minimap_rgb_light: None,
            minimap_rgb_dark: None,
            minimap_text_alpha: None,
            brand_aliases: Cow::Borrowed(&[]),
            brand_display_name: None,
            brand_sort_order: 100,
            disc_monochrome: false,
        }
    }
}

/// Optional chat launch variant for products that expose multiple regional or
/// channel-specific runtime IDs under one canonical `ProviderId`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatRecipeVariant {
    pub runtime_id: Cow<'static, str>,
    pub local_agent_id: Cow<'static, str>,
    pub label: Cow<'static, str>,
}

/// Cloud Computer sign-in & presentation metadata for cloud-capable providers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloudCliMeta {
    pub account_name: Cow<'static, str>,
    pub plan_name: Cow<'static, str>,
    pub prefers_device_code: bool,
    pub cloud_sort_order: u16,
}

/// Authoritative specification for one Agent product across the desktop app.
#[derive(Clone, Debug, PartialEq)]
pub struct ProviderSpec {
    pub id: ProviderId,
    /// Optional official registry identifier (e.g. ACP registry `id`), stored
    /// separately from PuppyOne's own canonical [`ProviderId`].
    pub registry_id: Option<Cow<'static, str>>,
    pub display_name: Cow<'static, str>,
    pub icon_key: Cow<'static, str>,
    pub billing: ProviderBillingMode,
    pub aliases: Cow<'static, [Cow<'static, str>]>,
    pub capabilities: ProviderCapabilities,
    pub brand: ProviderBrandSpec,
    pub cli_version_range: Option<CliVersionRange>,
    pub chat_variants: Cow<'static, [ChatRecipeVariant]>,
    pub cloud: Option<CloudCliMeta>,
    /// Home-relative credential/state directories writable by this CLI under host sandboxes.
    pub credential_dirs: Cow<'static, [Cow<'static, str>]>,
    /// Extra home-relative `PATH` entries appended when discovering executables.
    pub extra_home_paths: Cow<'static, [Cow<'static, str>]>,
    /// Environment variables preserved when sanitizing child process environments.
    pub preserved_env_vars: Cow<'static, [Cow<'static, str>]>,
    /// Environment-variable prefixes the CLI reads its own settings from; they
    /// survive when its process is sandboxed on a folder's computer.
    pub sandbox_env_prefixes: Cow<'static, [Cow<'static, str>]>,
    /// Localization key for this provider's terminal launcher label (when `capabilities.terminal`).
    pub terminal_launcher_name_key: Option<Cow<'static, str>>,
    /// Sort order for terminal/host launcher lists (lower appears earlier).
    pub terminal_sort_order: u16,
    /// Order in the Agent lists that lead with the default Agent: another
    /// computer's Agent picker (whose first entry is the default) and
    /// Settings › Local Agents (lower appears earlier).
    pub picker_order: u16,
    /// Whether this provider can follow hosted workspace agent invite links.
    pub invitable: bool,
    /// Sort order in hosted workspace invite lists (lower appears earlier).
    pub invitable_sort_order: u16,
    /// The arguments after the CLI that start its own sign-in, when it has one
    /// that needs no further choice (`login`, `auth login`); empty when its
    /// sign-in names a provider or there is no CLI to sign in to. Built-in
    /// products only: a data-defined ACP product has none.
    pub sign_in_args: &'static [&'static str],
    /// The arguments after the CLI that start its sign-in for a person at
    /// another computer (a cloud computer's CLI): one that needs no browser
    /// on this computer, a device code or a link whose code is pasted back.
    /// Empty when it has none.
    pub remote_sign_in_args: &'static [&'static str],
}

impl Default for ProviderSpec {
    fn default() -> Self {
        Self {
            id: ProviderId::default(),
            registry_id: None,
            display_name: Cow::Borrowed(""),
            icon_key: Cow::Borrowed(""),
            billing: ProviderBillingMode::BringOwn,
            aliases: Cow::Borrowed(&[]),
            capabilities: ProviderCapabilities::default(),
            brand: ProviderBrandSpec::default(),
            cli_version_range: None,
            chat_variants: Cow::Borrowed(&[]),
            cloud: None,
            credential_dirs: Cow::Borrowed(&[]),
            extra_home_paths: Cow::Borrowed(&[]),
            preserved_env_vars: Cow::Borrowed(&[]),
            sandbox_env_prefixes: Cow::Borrowed(&[]),
            terminal_launcher_name_key: None,
            terminal_sort_order: 100,
            picker_order: 100,
            invitable: false,
            invitable_sort_order: 100,
            sign_in_args: &[],
            remote_sign_in_args: &[],
        }
    }
}

impl ProviderSpec {
    pub fn brand_id(&self) -> &str {
        self.brand.brand_id.as_deref().unwrap_or(self.id.as_str())
    }

    pub fn brand_name(&self) -> &str {
        self.brand
            .brand_display_name
            .as_deref()
            .unwrap_or(self.display_name.as_ref())
    }

    pub fn brand_light_asset(&self) -> &str {
        self.brand
            .brand_light_asset
            .as_deref()
            .unwrap_or(self.brand.light_asset.as_ref())
    }

    pub fn brand_dark_asset(&self) -> Option<&str> {
        match &self.brand.brand_dark_asset {
            Some(override_dark) => override_dark.as_deref(),
            None => self.brand.dark_asset.as_deref(),
        }
    }

    fn runtime_keys(&self) -> impl Iterator<Item = &str> {
        [self.id.as_str(), self.icon_key.as_ref()]
            .into_iter()
            .chain(self.aliases.iter().map(AsRef::as_ref))
            .chain(
                self.chat_variants
                    .iter()
                    .flat_map(|v| [v.runtime_id.as_ref(), v.local_agent_id.as_ref()]),
            )
    }

    /// All presentation keys shared by desktop and the Web/mobile exporter.
    /// Never use this set to decide whether a provider can run.
    pub fn icon_keys(&self) -> impl Iterator<Item = &str> {
        self.runtime_keys()
            .chain([self.brand_id()])
            .chain(self.brand.icon_aliases.iter().map(AsRef::as_ref))
            .chain(self.brand.brand_aliases.iter().map(AsRef::as_ref))
            .filter(|key| !key.is_empty())
    }

    pub fn matches_key(&self, needle: &str) -> bool {
        let needle = needle.trim();
        !needle.is_empty()
            && self
                .runtime_keys()
                .any(|key| key.eq_ignore_ascii_case(needle))
    }
}

/// Derived chat recipe entry returned by [`local_chat_recipes`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalChatRecipeEntry {
    pub provider_id: ProviderId,
    pub runtime_id: String,
    pub local_agent_id: String,
    pub label: String,
    pub icon_key: String,
}

static PROVIDER_SPECS: RwLock<Vec<ProviderSpec>> = RwLock::new(Vec::new());
static DEFAULT_PROVIDER_LOADER: OnceLock<fn() -> Vec<ProviderSpec>> = OnceLock::new();

/// Installs the composition root's lazy default loader so callers in lower
/// crates can read registered specs without depending on the provider layer.
pub fn install_default_provider_loader(loader: fn() -> Vec<ProviderSpec>) {
    let _ = DEFAULT_PROVIDER_LOADER.set(loader);
}

fn ensure_loaded() {
    let empty = PROVIDER_SPECS
        .read()
        .map(|guard| guard.is_empty())
        .unwrap_or(true);
    if !empty {
        return;
    }
    if let Some(loader) = DEFAULT_PROVIDER_LOADER.get() {
        let specs = loader();
        if let Ok(mut guard) = PROVIDER_SPECS.write()
            && guard.is_empty()
        {
            *guard = specs;
        }
    }
}

/// Replaces the active provider specification table (called by the composition
/// root or tests).
pub fn register_providers(specs: Vec<ProviderSpec>) {
    if let Ok(mut guard) = PROVIDER_SPECS.write() {
        *guard = specs;
    }
}

/// Appends or updates a single provider specification by canonical [`ProviderId`].
pub fn register_provider(spec: ProviderSpec) {
    ensure_loaded();
    if let Ok(mut guard) = PROVIDER_SPECS.write() {
        if let Some(existing) = guard.iter_mut().find(|entry| entry.id == spec.id) {
            *existing = spec;
        } else {
            guard.push(spec);
        }
    }
}

/// Clears all registered provider specifications (intended for isolated tests).
pub fn clear_providers() {
    if let Ok(mut guard) = PROVIDER_SPECS.write() {
        guard.clear();
    }
}

/// Returns all registered provider specifications in registration order.
pub fn all_providers() -> Vec<ProviderSpec> {
    ensure_loaded();
    PROVIDER_SPECS
        .read()
        .map(|guard| guard.clone())
        .unwrap_or_default()
}

/// Resolves any canonical ID, icon key, chat variant ID, or legacy alias to its
/// registered [`ProviderSpec`].
pub fn lookup_provider(id_or_alias: &str) -> Option<ProviderSpec> {
    lookup(id_or_alias, false)
}

/// Resolve presentation aliases only for artwork. A runtime key always takes precedence.
pub fn lookup_provider_mark(key: &str) -> Option<ProviderSpec> {
    lookup(key, true)
}

fn lookup(key: &str, include_marks: bool) -> Option<ProviderSpec> {
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    ensure_loaded();
    let specs = PROVIDER_SPECS.read().ok()?;
    let direct = specs.iter().find(|entry| entry.matches_key(key));
    if direct.is_some() || !include_marks {
        return direct.cloned();
    }
    specs
        .iter()
        .find(|entry| {
            entry
                .icon_keys()
                .any(|alias| alias.eq_ignore_ascii_case(key))
        })
        .cloned()
}

/// Resolves any canonical ID or legacy alias to its canonical [`ProviderId`].
pub fn resolve_provider_id(id_or_alias: &str) -> Option<ProviderId> {
    lookup_provider(id_or_alias).map(|entry| entry.id)
}

/// Resolves a raw persisted ID or legacy enum name to its canonical [`ProviderId`],
/// preserving the raw string intact when the provider is no longer registered.
pub fn resolve_provider_id_or_keep(raw: &str) -> ProviderId {
    resolve_provider_id(raw).unwrap_or_else(|| ProviderId::new(raw.trim()))
}

/// Whether `id_or_alias` belongs to a currently registered Agent provider.
pub fn is_registered_provider(id_or_alias: &str) -> bool {
    lookup_provider(id_or_alias).is_some()
}

/// Returns the billing mode for `id_or_alias` (defaults to [`ProviderBillingMode::BringOwn`]
/// for unknown third-party providers).
pub fn provider_billing_mode(id_or_alias: &str) -> ProviderBillingMode {
    lookup_provider(id_or_alias)
        .map(|entry| entry.billing)
        .unwrap_or(ProviderBillingMode::BringOwn)
}

/// Whether `id_or_alias` is a Managed-Billed Built-in Provider
/// (independent of Local, Remote computer, or Cloud execution).
pub fn is_billed_provider(id_or_alias: &str) -> bool {
    provider_billing_mode(id_or_alias).is_billed()
}

/// Canonical brand-mark icon key for `id_or_alias`.
pub fn canonical_icon_key(id_or_alias: &str) -> Option<String> {
    lookup_provider(id_or_alias).map(|entry| entry.icon_key.into_owned())
}

/// Canonical display name for `id_or_alias`.
pub fn canonical_display_name(id_or_alias: &str) -> Option<String> {
    lookup_provider(id_or_alias).map(|entry| entry.display_name.into_owned())
}

/// All registered cloud-capable BYO providers, sorted by `cloud_sort_order`.
pub fn cloud_providers() -> Vec<ProviderSpec> {
    let mut list: Vec<ProviderSpec> = all_providers()
        .into_iter()
        .filter(|spec| spec.capabilities.cloud && !spec.billing.is_billed())
        .collect();
    list.sort_by_key(|spec| {
        (
            spec.cloud
                .as_ref()
                .map(|c| c.cloud_sort_order)
                .unwrap_or(u16::MAX),
            spec.id.0.clone(),
        )
    });
    list
}

/// All non-billed local chat recipes in alphabetical label order, derived from
/// registered [`ProviderSpec`] entries.
pub fn local_chat_recipes() -> Vec<LocalChatRecipeEntry> {
    let mut entries = Vec::new();
    for spec in all_providers() {
        if spec.billing.is_billed() || !spec.capabilities.chat {
            continue;
        }
        if spec.chat_variants.is_empty() {
            entries.push(LocalChatRecipeEntry {
                provider_id: spec.id.clone(),
                runtime_id: spec.id.0.clone(),
                local_agent_id: spec.id.0.clone(),
                label: spec.display_name.into_owned(),
                icon_key: spec.icon_key.into_owned(),
            });
        } else {
            for variant in spec.chat_variants.iter() {
                entries.push(LocalChatRecipeEntry {
                    provider_id: spec.id.clone(),
                    runtime_id: variant.runtime_id.clone().into_owned(),
                    local_agent_id: variant.local_agent_id.clone().into_owned(),
                    label: variant.label.clone().into_owned(),
                    icon_key: spec.icon_key.clone().into_owned(),
                });
            }
        }
    }
    entries.sort_by_key(|entry| entry.label.to_ascii_lowercase());
    entries
}

/// Canonical [`ProviderId`] of the managed-billed built-in provider, if registered.
pub fn managed_billed_provider_id() -> Option<ProviderId> {
    all_providers()
        .into_iter()
        .find(|spec| spec.billing.is_billed())
        .map(|spec| spec.id)
}

/// Canonical provider IDs that expose a terminal launcher, sorted by `terminal_sort_order`.
pub fn terminal_provider_ids() -> Vec<String> {
    let mut specs: Vec<ProviderSpec> = all_providers()
        .into_iter()
        .filter(|spec| spec.capabilities.terminal)
        .collect();
    specs.sort_by_key(|spec| (spec.terminal_sort_order, spec.id.0.clone()));
    specs.into_iter().map(|spec| spec.id.0).collect()
}

/// Terminal launchers in another computer's Agent picker order (the first is
/// the default).
pub fn remote_launcher_ids() -> Vec<String> {
    let mut specs: Vec<ProviderSpec> = all_providers()
        .into_iter()
        .filter(|spec| spec.capabilities.terminal)
        .collect();
    specs.sort_by_key(|spec| (spec.picker_order, spec.id.0.clone()));
    specs.into_iter().map(|spec| spec.id.0).collect()
}

/// How `id_or_alias` signs in for a person at another computer
/// ([`ProviderSpec::remote_sign_in_args`]), when it can.
pub fn remote_sign_in_args(id_or_alias: &str) -> Option<&'static [&'static str]> {
    lookup_provider(id_or_alias)
        .map(|spec| spec.remote_sign_in_args)
        .filter(|args| !args.is_empty())
}

/// Home-relative credential/state directories for `id_or_alias`.
pub fn credential_dirs(id_or_alias: &str) -> Vec<String> {
    lookup_provider(id_or_alias)
        .map(|spec| {
            spec.credential_dirs
                .iter()
                .map(|dir| dir.as_ref().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Extra home-relative `PATH` entries contributed by all registered providers.
pub fn all_extra_home_paths() -> Vec<String> {
    let mut result = Vec::new();
    for spec in all_providers() {
        for path in spec.extra_home_paths.iter() {
            let owned = path.as_ref().to_owned();
            if !result.contains(&owned) {
                result.push(owned);
            }
        }
    }
    result
}

/// The environment-variable prefixes `id_or_alias` reads its own settings from.
pub fn sandbox_env_prefixes(id_or_alias: &str) -> Vec<String> {
    lookup_provider(id_or_alias)
        .map(|spec| {
            spec.sandbox_env_prefixes
                .iter()
                .map(|prefix| prefix.as_ref().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// Extra environment variable names preserved by all registered providers.
pub fn all_preserved_env_vars() -> Vec<String> {
    let mut result = Vec::new();
    for spec in all_providers() {
        for key in spec.preserved_env_vars.iter() {
            let owned = key.as_ref().to_owned();
            if !result.contains(&owned) {
                result.push(owned);
            }
        }
    }
    result
}

/// Registered provider IDs that can accept hosted workspace agent invite links,
/// sorted by `invitable_sort_order`.
pub fn invitable_provider_ids() -> Vec<String> {
    let mut specs: Vec<ProviderSpec> = all_providers()
        .into_iter()
        .filter(|spec| spec.invitable)
        .collect();
    specs.sort_by_key(|spec| (spec.invitable_sort_order, spec.id.0.clone()));
    specs.into_iter().map(|spec| spec.id.0).collect()
}

/// Local installation / setup IDs derived from registered providers (`capabilities.local_install`).
/// Products with regional/channel `chat_variants` expand to each variant's `local_agent_id`.
pub fn local_installation_ids() -> Vec<String> {
    let mut ids = Vec::new();
    for spec in all_providers() {
        if !spec.capabilities.local_install {
            continue;
        }
        if spec.chat_variants.is_empty() {
            ids.push(spec.id.0);
        } else {
            for variant in spec.chat_variants.iter() {
                ids.push(variant.local_agent_id.as_ref().to_owned());
            }
        }
    }
    ids
}

/// The channels a canonical ID stands for when its product is only usable
/// through them (every chat variant names its own runtime); `None` for a
/// product that is usable under its own ID.
pub fn channel_variants(canonical_id: &str) -> Option<Vec<ChatRecipeVariant>> {
    let spec = all_providers()
        .into_iter()
        .find(|spec| spec.id.as_str() == canonical_id)?;
    (!spec.chat_variants.is_empty()
        && spec
            .chat_variants
            .iter()
            .all(|variant| variant.runtime_id != spec.id.as_str()))
    .then(|| spec.chat_variants.to_vec())
}

/// Whether `id` matches a registered provider's local installation/setup ID.
pub fn is_known_installation_id(id: &str) -> bool {
    local_installation_ids().iter().any(|known| known == id)
}

/// Whether `name` is an Agent launcher this computer accepts (never the shell).
pub fn is_agent_launcher(name: &str) -> bool {
    name != "shell"
        && terminal_provider_ids()
            .iter()
            .any(|id| id == name)
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/agent/unit/po_contracts/contract/provider_catalog.rs"]
mod unit_tests;
