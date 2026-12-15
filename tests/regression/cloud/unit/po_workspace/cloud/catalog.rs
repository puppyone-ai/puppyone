use super::*;
use crate::workspace::cloud::locator::Locator;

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
        host_folder: None,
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
        &Default::default(),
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
        &[cloud("p", "Project", Some(5))],
        &[("p".to_string(), 40)].into_iter().collect(),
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
    let items = build(&[], &[entry], &Default::default());
    assert_eq!(
        items[0].actions,
        Some(Actions {
            rename: true,
            delete: false
        })
    );
    let unknown = local("/x/unknown", None, locator("gone", None));
    let items = build(&[unknown], &[], &Default::default());
    assert_eq!(items[0].location(), Location::Local);
}

#[test]
fn activity_reads_are_bounded() {
    assert_eq!(ACTIVITY_CONCURRENCY, 4);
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
        &Default::default(),
    );
    let ids: Vec<_> = items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["cloud:z", "cloud:a", "cloud:b"]);
    assert_eq!(label_order("alpha", "Alpha"), std::cmp::Ordering::Less);
    assert_eq!(label_order("Alpha", "same"), std::cmp::Ordering::Less);
    assert_eq!(latest([None, Some(3), Some(9)]), Some(9));
    assert_eq!(latest([None, None]), None);
}
