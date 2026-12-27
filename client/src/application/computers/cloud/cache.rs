//! Account-owned display cache. Cached rows cannot authorize a project.
use crate::cloud_access::catalog::CloudEntry;
use serde_json::{Value, json};
use std::{collections::HashMap, path::Path};

const CATALOG: &str = "cloud-project-catalog.v1.json";
const ACTIVITY: &str = "cloud-project-activity.v1.json";

fn read(dir: &Path, name: &str, scope: &str) -> Option<Value> {
    let bytes = std::fs::read(dir.join(name)).ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    (value["scope"].as_str() == Some(scope)).then_some(value)
}
fn write(dir: &Path, name: &str, value: &Value) {
    // Without the cache the next launch waits for the catalog.
    if std::fs::create_dir_all(dir).is_ok()
        && let Ok(bytes) = serde_json::to_vec(value)
    {
        let _ = std::fs::write(dir.join(name), bytes);
    }
}
pub fn catalog(dir: &Path, scope: &str) -> Option<Vec<CloudEntry>> {
    let value = read(dir, CATALOG, scope)?;
    Some(
        value["projects"]
            .as_array()?
            .iter()
            .filter_map(|p| {
                Some(CloudEntry {
                    id: p["id"].as_str()?.to_owned(),
                    name: p["name"].as_str()?.to_owned(),
                    org: p["org_id"].as_str().map(str::to_owned),
                    updated: p["updated"].as_i64(),
                    can_rename: p["can_rename"].as_bool().unwrap_or(false),
                    can_delete: p["can_delete"].as_bool().unwrap_or(false),
                    can_manage_members: p["can_manage_members"].as_bool().unwrap_or(false),
                    appearance: p
                        .get("appearance")
                        .filter(|v| v.is_object())
                        .and_then(|v| serde_json::from_value(v.clone()).ok()),
                })
            })
            .collect(),
    )
}
pub fn activity(dir: &Path, scope: &str) -> Option<HashMap<String, i64>> {
    let value = read(dir, ACTIVITY, scope)?;
    Some(
        value["activity"]
            .as_object()?
            .iter()
            .filter_map(|(id, at)| Some((id.clone(), at.as_i64()?)))
            .collect(),
    )
}
pub fn write_catalog(dir: &Path, scope: &str, entries: &[CloudEntry]) {
    let projects: Vec<Value> = entries
        .iter()
        .map(|e| {
            json!({"id": e.id, "name": e.name, "org_id": e.org, "updated": e.updated,
                    "can_rename": e.can_rename, "can_delete": e.can_delete,
                    "can_manage_members": e.can_manage_members,
                    "appearance": e.appearance})
        })
        .collect();
    write(dir, CATALOG, &json!({"scope": scope, "projects": projects}));
}
pub fn write_activity(dir: &Path, scope: &str, activity: &HashMap<String, i64>) {
    write(
        dir,
        ACTIVITY,
        &json!({"scope": scope, "activity": activity}),
    );
}
pub fn clear(dir: &Path) {
    for name in [CATALOG, ACTIVITY] {
        let _ = std::fs::remove_file(dir.join(name));
    }
}
