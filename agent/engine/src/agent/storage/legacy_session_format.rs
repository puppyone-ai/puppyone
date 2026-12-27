//! `migrations/legacy-session-format.mjs`.
use crate::agent::contract::js::{self, Obj};
use crate::agent::contract::provider_catalog;
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, RwLock};

/// The composition root's answers for records older than runtime selection.
struct LegacyRuntimeIds {
    /// The runtime a v1 journal record without a runtime id ran on.
    default_runtime_id: &'static str,
    /// Runtime IDs that once meant another product: `(old, current)`.
    renamed: &'static [(&'static str, &'static str)],
}
static LEGACY_RUNTIME_IDS: std::sync::OnceLock<LegacyRuntimeIds> = std::sync::OnceLock::new();
/// Registers the historical runtime IDs from the composition root.
pub fn register_legacy_runtime_ids(
    default_runtime_id: &'static str,
    renamed: &'static [(&'static str, &'static str)],
) {
    let _ = LEGACY_RUNTIME_IDS.set(LegacyRuntimeIds {
        default_runtime_id,
        renamed,
    });
}
fn legacy_runtime_ids() -> &'static LegacyRuntimeIds {
    static NONE: LegacyRuntimeIds = LegacyRuntimeIds {
        default_runtime_id: "",
        renamed: &[],
    };
    crate::agent::bootstrap::provider_registry::ensure_builtin_providers_registered();
    LEGACY_RUNTIME_IDS.get().unwrap_or(&NONE)
}
static RUNTIME_ID_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9-]{1,39}$").expect("runtime id"));

type ChannelResolveFn =
    fn(Option<&str>, Option<&str>, &dyn Fn(&str) -> Option<String>, &Path) -> String;

#[derive(Clone, Copy)]
struct LegacyChannelHook {
    default_channel_id: &'static str,
    resolve: ChannelResolveFn,
}

static LEGACY_CHANNEL_HOOKS: RwLock<Option<HashMap<&'static str, LegacyChannelHook>>> =
    RwLock::new(None);

/// Registers a provider-specific legacy channel migration hook from the
/// composition root so persistence migration never imports concrete runtimes.
pub fn register_legacy_channel_resolver(
    legacy_id: &'static str,
    default_channel_id: &'static str,
    resolve: ChannelResolveFn,
) {
    if let Ok(mut guard) = LEGACY_CHANNEL_HOOKS.write() {
        guard.get_or_insert_with(HashMap::new).insert(
            legacy_id,
            LegacyChannelHook {
                default_channel_id,
                resolve,
            },
        );
    }
}

fn lookup_channel_hook(legacy_id: &str) -> Option<LegacyChannelHook> {
    crate::agent::bootstrap::provider_registry::ensure_builtin_providers_registered();
    LEGACY_CHANNEL_HOOKS
        .read()
        .ok()
        .and_then(|guard| guard.as_ref()?.get(legacy_id).copied())
}

/// `resolvePersistedRuntimeId(record, requestedRuntimeId)`: session journal
/// v1 predated runtime selection and therefore omitted a runtime id. Keep
/// that historical default at the persistence edge instead of leaking a
/// concrete runtime into the application service or domain model.
pub fn resolve_persisted_runtime_id(record: &Value, requested_runtime_id: Option<&str>) -> String {
    let environment = |key: &str| std::env::var(key).ok();
    let home = crate::platform::paths::home_dir();
    let candidates = [
        record.get("runtimeId").and_then(Value::as_str),
        record.get("provider").and_then(Value::as_str),
        requested_runtime_id,
    ];
    for value in candidates.into_iter().flatten() {
        if !RUNTIME_ID_PATTERN.is_match(value) {
            continue;
        }
        if let Some(hook) = lookup_channel_hook(value) {
            return (hook.resolve)(
                record.get("sourceScopeId").and_then(Value::as_str),
                requested_runtime_id,
                &environment,
                &home,
            );
        }
        return canonical_runtime_id(value).to_string();
    }
    legacy_runtime_ids().default_runtime_id.to_string()
}

/// `migratedRuntimeDescriptor(record, runtimeId)`.
pub fn migrated_runtime_descriptor(record: &Value, runtime_id: &str) -> Value {
    crate::agent::bootstrap::provider_registry::ensure_builtin_providers_registered();
    let previous = record
        .get("runtime")
        .filter(|r| r.is_object())
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let field = |key: &str| previous.get(key).filter(|v| js::truthy(v)).cloned();
    let base = Obj::from(&previous).set("id", runtime_id);
    if let Some(spec) = provider_catalog::lookup_provider(runtime_id) {
        if spec.billing.is_billed() {
            return base
                .set("displayName", spec.brand_name())
                .set("kind", "managed-harness")
                .build();
        }
        if let Some(variant) = spec
            .chat_variants
            .iter()
            .find(|v| v.runtime_id.as_ref() == runtime_id)
        {
            return base
                .set("displayName", variant.label.as_ref())
                .set("kind", field("kind").unwrap_or(Value::from("native-cli")))
                .build();
        }
        if runtime_id == legacy_runtime_ids().default_runtime_id {
            return base
                .set(
                    "displayName",
                    field("displayName").unwrap_or_else(|| Value::from(spec.display_name.as_ref())),
                )
                .set("kind", field("kind").unwrap_or(Value::from("native-cli")))
                .build();
        }
    }
    base.set(
        "displayName",
        field("displayName").unwrap_or_else(|| Value::from(humanize_runtime_id(runtime_id))),
    )
    .set("kind", field("kind").unwrap_or(Value::from("native-cli")))
    .build()
}

/// `canonicalRuntimeId(value)`.
pub fn canonical_runtime_id(value: &str) -> &str {
    if let Some((_, current)) = legacy_runtime_ids()
        .renamed
        .iter()
        .find(|(old, _)| *old == value)
    {
        return current;
    }
    if let Some(hook) = lookup_channel_hook(value) {
        return hook.default_channel_id;
    }
    value
}

/// `humanizeRuntimeId(value)`.
pub fn humanize_runtime_id(value: &str) -> String {
    let spaced = Regex::new(r"[-_.]+")
        .expect("separators")
        .replace_all(value, " ");
    Regex::new(r"\b\w")
        .expect("word starts")
        .replace_all(&spaced, |c: &regex::Captures| c[0].to_uppercase())
        .into_owned()
}
