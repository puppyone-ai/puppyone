use super::*;
use core::prelude::v1::test;

#[test]
fn the_menu_hangs_beside_its_trigger_else_under_it() {
    let viewport = size(px(1280.), px(800.));
    let trigger = Bounds::new(point(px(600.), px(200.)), size(px(22.), px(22.)));
    assert_eq!(beside(trigger, 224., viewport), point(px(626.), px(200.)));
    let edge = Bounds::new(point(px(1200.), px(200.)), size(px(22.), px(22.)));
    assert_eq!(beside(edge, 224., viewport), point(px(998.), px(226.)));
    let low = Bounds::new(point(px(1200.), px(700.)), size(px(22.), px(22.)));
    assert_eq!(beside(low, 224., viewport).y, px(516.));
}

#[test]
fn a_cloud_entry_offers_only_its_permitted_changes() {
    use po_client::cloud_access::catalog::{Actions, Item};
    let mut item = Item {
        id: "cloud:p".into(),
        label: "P".into(),
        local_path: None,
        cloud_project: Some("p".into()),
        linked: None,
        actions: Some(Actions::default()),
        modified: None,
        cloud_organization: None,
        shared_folder_id: None,
        remote: None,
    };
    assert_eq!(Target::of(&item), None);
    item.actions = Some(Actions {
        rename: false,
        delete: true,
    });
    assert!(matches!(
        Target::of(&item),
        Some(Target::Cloud {
            rename: false,
            delete: true,
            ..
        })
    ));
}
