use super::*;
use serde_json::json;

#[test]
fn invalidate_runtime_evicts_only_the_target_runtime_across_workspaces_and_fences_generation() {
    let store = RuntimeReadinessStore::new(Some(Rc::new(|| 1_000)), Some(60_000));
    let ready = json!({ "status": "ready" });
    let inspection = json!({ "models": [] });

    store.set("puppyone-agent", "/ws-a", ready.clone(), inspection.clone());
    store.set("puppyone-agent", "/ws-b", ready.clone(), inspection.clone());
    store.set("external-cli", "/ws-a", ready.clone(), inspection.clone());

    let builtin_before = store.runtime_generation("puppyone-agent");
    let external_before = store.runtime_generation("external-cli");

    let builtin_after = store.invalidate_runtime("puppyone-agent");
    assert_ne!(builtin_after, builtin_before);
    assert_eq!(store.runtime_generation("puppyone-agent"), builtin_after);
    assert_eq!(store.runtime_generation("external-cli"), external_before);

    assert!(store.get("puppyone-agent", "/ws-a").is_none());
    assert!(store.get("puppyone-agent", "/ws-b").is_none());
    assert!(
        store.get("external-cli", "/ws-a").is_some(),
        "invalidating built-in agent must not evict external CLI readiness caches"
    );
}
