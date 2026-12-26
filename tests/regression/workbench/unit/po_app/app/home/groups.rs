use super::*;
use core::prelude::v1::test;

fn item(id: &str, local: Option<&str>, project: Option<&str>, org: Option<&str>) -> Item {
    Item {
        id: id.into(),
        label: id.into(),
        local_path: local.map(Into::into),
        cloud_project: project.map(Into::into),
        linked: None,
        actions: None,
        modified: None,
        cloud_organization: org.map(Into::into),
        shared_folder_id: None,
        remote: None,
    }
}
fn space(id: &str, name: &str, create: bool) -> OrganizationMembership {
    OrganizationMembership {
        id: id.into(),
        name: name.into(),
        can_create_projects: create,
        ..Default::default()
    }
}
fn spaces() -> Vec<OrganizationMembership> {
    vec![
        space("personal", "Alex", true),
        space("team", "Design", true),
        space("read", "Guests", false),
    ]
}
fn items() -> Vec<Item> {
    let mut linked = item("linked", Some("/fixture/linked"), None, None);
    linked.linked = Some(po_client::cloud_access::catalog::Linked {
        id: "remote".into(),
        name: "Remote".into(),
    });
    vec![
        item("local", Some("/fixture/draft"), None, None),
        linked,
        item("cloud", None, Some("remote"), Some("team")),
    ]
}
fn inputs<'a>(
    spaces: &'a [OrganizationMembership],
    items: Vec<Item>,
    dragging: Option<&'a str>,
) -> Inputs<'a> {
    Inputs {
        spaces,
        items,
        dragging_path: dragging,
        busy: false,
        can_manage: false,
        shared: &|_| false,
        local_share: false,
        remote: vec![],
        presence: None,
        computers: None,
        can_create: true,
    }
}
fn keys(groups: &[Group]) -> Vec<String> {
    groups.iter().map(|g| g.id.key()).collect()
}

/// `onboardingBaseGroups` in Computer Mode: the spaces lead, then this
/// computer's computers (with New computer), the other computers, and
/// the plain folders last; a folder still publishes by drag.
#[test]
fn computer_mode_leads_with_the_spaces_and_keeps_plain_folders_last() {
    crate::localization::set_current("en");
    let spaces = spaces();
    let is_computer = |item: &Item| item.id == "linked";
    let mut input = inputs(&spaces, items(), Some("/fixture/draft"));
    input.computers = Some(&is_computer);
    input.local_share = true;
    let groups = groups(input);
    assert_eq!(
        keys(&groups),
        [
            "space:personal",
            "space:team",
            "space:read",
            "local-computers",
            "other-computers",
            "plain-folders"
        ]
    );
    let computers = &groups[3];
    assert_eq!(computers.mark, Some(Mark::Computers));
    assert!(computers.create);
    assert_eq!(computers.items.len(), 1);
    assert_eq!(groups[5].items[0].id, "local");
    // The plain folder being dragged is never published to a space.
    assert!(groups[1].drop.is_none());
    // No computers yet: the line says so, under its New computer.
    let none = |_: &Item| false;
    let mut input = inputs(&spaces, items(), None);
    input.computers = Some(&none);
    let groups = super::groups(input);
    let computers = groups
        .iter()
        .find(|g| g.id == GroupId::LocalComputers)
        .unwrap();
    assert!(computers.items.is_empty());
    assert_eq!(
        computers.empty_text.as_deref(),
        Some(tr("onboarding.computerMode.emptyOnDevice"))
    );
    // Nothing on this computer: no computers group at all.
    let mut input = inputs(
        &spaces,
        vec![item("cloud", None, Some("p"), Some("team"))],
        None,
    );
    input.computers = Some(&none);
    assert!(!keys(&super::groups(input)).contains(&"local-computers".to_owned()));
}

/// `homepageCloudMachines.test.tsx`: every space together, empty and
/// read-only ones included, after this computer.
#[test]
fn every_space_shows_after_this_computer_even_empty_or_read_only() {
    crate::localization::set_current("en");
    let spaces = spaces();
    let groups = groups(inputs(&spaces, items(), None));
    assert_eq!(
        keys(&groups),
        ["local-only", "space:personal", "space:team", "space:read"]
    );
    assert_eq!(groups[0].items.len(), 2);
    assert_eq!(groups[2].items[0].id, "cloud");
    assert_eq!(
        groups[3].empty_text.as_deref(),
        Some(tr("onboarding.spaces.readOnly"))
    );
    // No projects at all: the spaces still stand.
    assert_eq!(keys(&super::groups(inputs(&spaces, vec![], None))).len(), 3);
}

#[test]
fn a_space_heading_names_its_plan_and_says_which_shared_spaces_this_account_owns() {
    crate::localization::set_current("en");
    let mut spaces = spaces();
    spaces[0].is_default = true;
    spaces[0].role = Some("owner".into());
    spaces[0].plan_id = Some("free".into());
    spaces[1].role = Some("owner".into());
    spaces[1].plan_id = Some("team_v2".into());
    spaces[2].role = Some("viewer".into());
    let mut input = inputs(&spaces, vec![], None);
    input.can_manage = true;
    let groups = groups(input);
    assert_eq!(
        groups
            .iter()
            .map(|g| (g.title.clone(), g.owner, g.plan.clone()))
            .collect::<Vec<_>>(),
        [
            ("Alex".to_owned(), true, Some("free".to_owned())),
            ("Design".to_owned(), true, Some("team_v2".to_owned())),
            ("Guests".to_owned(), false, None)
        ]
    );
    assert_eq!(groups[1].manage.as_deref(), Some("team"));
}

/// A dragged folder is never copied to a space: no space group offers
/// a drop, whether it can create projects or not.
#[test]
fn a_dragged_folder_is_never_published_to_a_space() {
    let spaces = spaces();
    let groups = groups(inputs(&spaces, items(), Some("/fixture/draft")));
    assert!(
        groups
            .iter()
            .filter(|g| g.id.key().starts_with("space:"))
            .all(|g| g.drop.is_none())
    );
}

/// Unresolved ownership stays reachable without a guessed destination.
#[test]
fn unresolved_cloud_projects_keep_their_own_group() {
    let groups = groups(inputs(&[], items(), None));
    assert_eq!(keys(&groups), ["local-only", "shared-unresolved"]);
    assert!(groups[1].drop.is_none());
}

/// `homepageHostGroups.test.tsx`: shared folders stay on this computer;
/// the other computers' folders and the place to share to follow.
#[test]
fn shared_folders_stay_here_and_other_computers_follow() {
    let mut shared = item("shared", Some("/fixture/shared"), None, None);
    shared.shared_folder_id = Some("f1".into());
    let mut remote = item("remote-folder", None, None, None);
    remote.id = "device:f2".into();
    let mut input = inputs(&[], vec![shared], Some("/fixture/shared"));
    input.shared = &|i: &Item| i.shared_folder_id.is_some();
    input.local_share = true;
    input.remote = vec![remote];
    let groups = groups(input);
    assert_eq!(keys(&groups), ["local-only", "other-computers"]);
    assert_eq!(groups[0].items[0].id, "shared");
    // Already offered: the drag is not taken again.
    assert!(!groups[1].drop.as_ref().unwrap().enabled);
}
