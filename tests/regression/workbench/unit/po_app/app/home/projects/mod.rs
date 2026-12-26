use super::*;
use core::prelude::v1::test;

fn item(id: &str, local: bool, modified: Option<i64>) -> Item {
    Item {
        id: id.into(),
        label: id.into(),
        local_path: local.then(|| format!("/x/{id}")),
        cloud_project: (!local).then(|| id.into()),
        linked: None,
        actions: None,
        modified,
        cloud_organization: None,
        shared_folder_id: None,
        remote: None,
    }
}

#[test]
fn the_view_orders_like_the_product() {
    let items = vec![
        item("b", true, Some(10)),
        item("a10", false, None),
        item("a2", true, Some(30)),
    ];
    let all = view_items(items.clone(), HomepageSort::Modified, "Untitled");
    let ids: Vec<_> = all.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["a2", "b", "a10"], "unknown dates last");
    let named = view_items(items, HomepageSort::Name, "Untitled");
    let ids: Vec<_> = named.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, ["a2", "a10", "b"], "numeric collation");
    assert_eq!(collate("Équipe", "equipe"), std::cmp::Ordering::Equal);
}

#[test]
fn dates_learned_after_a_project_shows_wait_for_the_next_visit() {
    let mut shown = HashMap::new();
    let mut first = vec![item("a", true, Some(5)), item("b", true, None)];
    settle_dates(&mut shown, &mut first);
    let mut later = vec![item("a", true, Some(50)), item("b", true, Some(40))];
    settle_dates(&mut shown, &mut later);
    assert_eq!(later[0].modified, Some(5), "a keeps its first date");
    assert_eq!(later[1].modified, Some(40), "b had none to keep");
}

#[test]
fn keys_walk_rows_and_cells_like_the_product() {
    assert_eq!(key_target("down", 0, 3, 1, false), Some(1));
    assert_eq!(key_target("up", 0, 3, 1, false), None);
    assert_eq!(key_target("right", 0, 3, 1, false), None);
    assert_eq!(key_target("down", 1, 7, 3, false), Some(4));
    assert_eq!(
        key_target("down", 5, 7, 3, false),
        Some(7),
        "clamped to the last"
    );
    assert_eq!(key_target("down", 6, 7, 3, false), None);
    assert_eq!(key_target("right", 2, 7, 3, false), Some(3));
    assert_eq!(key_target("right", 2, 7, 3, true), Some(1), "RTL");
    assert_eq!(key_target("end", 0, 7, 3, false), Some(7));
    assert_eq!(grid_column_gap(900.), 14.);
    assert_eq!(grid_column_gap(820.), 10.);
    assert!((grid_cell_width(760., 14.) - 140.8).abs() < 0.01);
}
