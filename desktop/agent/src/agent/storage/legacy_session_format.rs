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
    crate::agent::host::provider_registry::ensure_builtin_providers_registered();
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
    crate::agent::host::provider_registry::ensure_builtin_providers_registered();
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
    crate::agent::host::provider_registry::ensure_builtin_providers_registered();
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

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;
    use serde_json::json;

    #[test]
    fn legacy_records_resolve_to_canonical_runtimes() {
        assert_eq!(resolve_persisted_runtime_id(&json!({}), None), "codex");
        assert_eq!(
            resolve_persisted_runtime_id(&json!({"provider": "opencode"}), None),
            "puppyone-agent"
        );
        assert_eq!(
            resolve_persisted_runtime_id(&json!({"runtimeId": "BAD"}), Some("claude")),
            "claude"
        );
        assert_eq!(
            resolve_persisted_runtime_id(
                &json!({"runtimeId": "workbuddy"}),
                Some("workbuddy-china")
            ),
            "workbuddy-china"
        );
        assert_eq!(
            migrated_runtime_descriptor(&json!({}), "my-agent")["displayName"],
            "My Agent"
        );
        assert_eq!(
            migrated_runtime_descriptor(&json!({}), "puppyone-agent")["displayName"],
            "Built-in Agent"
        );
    }

    #[test]
    fn restores_both_former_managed_labels_to_the_current_public_identity() {
        for label in ["PuppyOne Agent", "Workspace Agent"] {
            let record = json!({"runtimeId": "puppyone-agent", "runtime": {
                "id": "puppyone-agent", "displayName": label, "kind": "managed-harness",
            }});
            assert_eq!(
                resolve_persisted_runtime_id(&record, None),
                "puppyone-agent"
            );
            assert_eq!(
                migrated_runtime_descriptor(&record, "puppyone-agent"),
                json!({
                    "id": "puppyone-agent", "displayName": "Built-in Agent", "kind": "managed-harness",
                })
            );
        }
    }

    #[test]
    fn restores_each_legacy_workbuddy_channel_from_its_native_history_scope() {
        use crate::agent::runtimes::workbuddy::workbuddy_channels::{
            WORKBUDDY_CHINA_CHANNEL, WORKBUDDY_INTERNATIONAL_CHANNEL,
        };
        use crate::agent::runtimes::workbuddy::workbuddy_history_source::work_buddy_history_source;
        let home = crate::platform::paths::home_dir();
        for channel in [WORKBUDDY_CHINA_CHANNEL, WORKBUDDY_INTERNATIONAL_CHANNEL] {
            let scope = work_buddy_history_source(&channel, &|key| std::env::var(key).ok(), &home);
            let record = json!({"runtimeId": "workbuddy", "sourceScopeId": scope, "runtime": {
                "id": "workbuddy", "displayName": "WorkBuddy", "kind": "native-cli",
            }});
            assert_eq!(resolve_persisted_runtime_id(&record, None), channel.id);
            assert_eq!(
                migrated_runtime_descriptor(&record, channel.id),
                json!({
                    "id": channel.id, "displayName": channel.display_name, "kind": "native-cli",
                })
            );
        }
    }
}
