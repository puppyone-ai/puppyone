use super::*;
use crate::cloud_access::locator::Locator;

fn locator(project: &str, scope: Option<&str>) -> Option<Locator> {
    Some(Locator {
        origin: "https://api.puppyone.ai".into(),
        project: project.into(),
        scope: scope.map(Into::into),
    })
}
fn local(path: &str, modified: Option<i64>, l: Option<Locator>) -> LocalEntry {
    LocalEntry {
        path: path.into(),
        name: path.rsplit('/').next().unwrap().into(),
        modified,
        trusted_locator: l,
        shared_folder_id: None,
    }
}
fn cloud(id: &str, name: &str, updated: Option<i64>) -> CloudEntry {
    CloudEntry {
        id: id.into(),
        name: name.into(),
        updated,
        ..Default::default()
    }
}

#[test]
fn one_flat_list_ordered_by_actual_modification() {
    let items = build(
        &[
            local("/a/notes", Some(300), None),
            local("/a/old", None, None),
        ],
        &[cloud("c1", "Hosted", Some(500)), cloud("c2", "Quiet", None)],
    );
    let ids: Vec<_> = items.iter().map(|i| i.id.as_str()).collect();
    // Unknown times tie; names compare like `localeCompare` ("old" <
    // "Quiet").
    assert_eq!(
        ids,
        ["cloud:c1", "local:/a/notes", "local:/a/old", "cloud:c2"]
    );
    assert_eq!(items[0].location(), Location::CloudOnly);
    assert_eq!(items[1].location(), Location::Local);
}

#[test]
fn a_folder_and_its_cloud_project_are_two_entries() {
    let items = build(
        &[
            local("/x/older", Some(10), locator("p", None)),
            local("/x/newer", Some(20), locator("p", None)),
            local("/x/scoped", Some(30), locator("p", Some("s"))),
        ],
        &[cloud("p", "Project", Some(40))],
    );
    let ids: Vec<_> = items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "cloud:p",
            "local:/x/scoped",
            "local:/x/newer",
            "local:/x/older"
        ]
    );
    // Every folder whose root locator names the Project links to it, and
    // keeps its own time; the Project keeps its entry.
    for path in ["local:/x/newer", "local:/x/older"] {
        let folder = items.iter().find(|i| i.id == path).unwrap();
        assert_eq!(folder.location(), Location::Linked);
        assert_eq!(folder.cloud_project, None);
        assert_eq!(
            folder.linked,
            Some(Linked {
                id: "p".into(),
                name: "Project".into()
            })
        );
    }
    assert_eq!(items[2].modified, Some(20));
    assert_eq!(items[0].location(), Location::CloudOnly);
    assert_eq!(items[0].modified, Some(40));
    assert_eq!(
        items
            .iter()
            .find(|i| i.id == "local:/x/scoped")
            .unwrap()
            .location(),
        Location::Local
    );
}

#[test]
fn a_cloud_entry_offers_only_what_the_account_may_do() {
    let mut entry = cloud("p", "Project", None);
    entry.can_rename = true;
    let items = build(&[], &[entry]);
    assert_eq!(
        items[0].actions,
        Some(Actions {
            rename: true,
            delete: false
        })
    );
    let unknown = local("/x/unknown", None, locator("gone", None));
    let items = build(&[unknown], &[]);
    assert_eq!(items[0].location(), Location::Local);
}

#[test]
fn unknown_times_sort_last_and_ties_use_name_then_identity() {
    let items = build(
        &[],
        &[
            cloud("b", "Same", None),
            cloud("a", "Same", None),
            cloud("z", "Alpha", None),
        ],
    );
    let ids: Vec<_> = items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["cloud:z", "cloud:a", "cloud:b"]);
    assert_eq!(label_order("alpha", "Alpha"), std::cmp::Ordering::Less);
    assert_eq!(label_order("Alpha", "same"), std::cmp::Ordering::Less);
    assert_eq!(latest([None, Some(3), Some(9)]), Some(9));
    assert_eq!(latest([None, None]), None);
}

#[test]
fn computer_routes_keep_the_legacy_id_and_never_route_to_an_organization() {
    use crate::application::computers::ConnectionTarget;
    let rows = parse_projects(&serde_json::json!({"data":[
        {"id":"one", "org_id":"org", "name":"same"},
        {"id":"two", "org_id":"org", "name":"same",
         "computer":{"kind":"cloud","id":"two","organization_id":"org"}},
        {"id":"legacy"}
    ]}));
    assert_eq!(rows.len(), 3);
    for (row, id) in rows.iter().zip(["one", "two", "legacy"]) {
        assert_eq!(row.connection_target(), Some(ConnectionTarget::cloud(id)));
    }
    assert_eq!(rows[2].org, None);
}

#[test]
fn computer_capabilities_distinguish_incomplete_grants_from_a_verified_denial() {
    let rows = parse_projects(&serde_json::json!({"data":[
        {"id":"legacy", "org_id":"A"},
        {"id":"partial", "org_id":"A", "capabilities":["project.delete", null]},
        {"id":"reader", "org_id":"A", "capabilities":[]},
        {"id":"admin", "org_id":"A", "capabilities":["project.delete"]}
    ]}));
    assert_eq!(
        rows.iter()
            .map(|c| (c.capabilities_known, c.can_delete))
            .collect::<Vec<_>>(),
        [(false, false), (false, false), (true, false), (true, true)]
    );
}

#[test]
fn computer_directory_rejects_conflicting_owners_routes_and_duplicates() {
    let rows = parse_projects(&serde_json::json!({"data":[
        {"id":"one","org_id":"A"},
        {"id":"one","org_id":"B"},
        {"id":"mismatch","org_id":"A","computer":{"kind":"cloud","id":"mismatch","organization_id":"B"}},
        {"id":"wrong","org_id":"A","computer":{"kind":"cloud","id":"other","organization_id":"A"}},
        {"id":"ok","org_id":"A"},{"id":"ok","org_id":"A"}
    ]}));
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "ok");
}

#[test]
fn the_catalog_says_which_computers_run_windows() {
    let row = |id: &str, system: Option<&str>| {
        let mut row = serde_json::json!({"id": id, "name": id, "org_id": "o"});
        if let Some(system) = system {
            row["computer_platform"] = system.into();
        }
        row
    };
    let list = serde_json::json!({
        "data": [row("a", Some("windows")), row("b", Some("linux")), row("c", None)]
    });
    let windows: Vec<bool> = parse_projects(&list).iter().map(|e| e.windows).collect();
    assert_eq!(windows, [true, false, false]);
}
