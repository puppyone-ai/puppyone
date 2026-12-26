use super::*;
use core::prelude::v1::test;

/// `resolveProjectPlaceMenu` and `useProjectPlaceName` (v0.4.4): a Cloud
/// project names the space that holds it once it is known, a folder
/// states its link, and without Cloud a folder's place stands alone.
#[test]
fn the_place_names_a_space_or_this_computer_and_states_a_link() {
    crate::localization::set_current("en");
    let space = po_client::cloud_access::organizations::OrganizationMembership {
        id: "s".into(),
        name: "Design".into(),
        role: Some("owner".into()),
        can_create_projects: true,
        ..Default::default()
    };
    let cloud = resolve(
        Place::Cloud,
        cloud_address(Some("Design")),
        Some(space),
        true,
        None,
        false,
    );
    assert_eq!(
        place_name(&cloud),
        (
            "Design".to_owned(),
            vec!["Design".to_owned(), "Owner".to_owned()]
        )
    );
    let unknown = resolve(Place::Cloud, None, None, true, None, false);
    assert_eq!(place_name(&unknown).0, "Cloud project");
    let local = resolve(Place::Local, None, None, true, Some(Notice::Missing), true);
    assert!(link_has_problem(local.link.as_ref()));
    assert!(!link_has_problem(Some(&(Notice::SignIn, false))));
    assert_eq!(
        link_problem(&Notice::OtherEnvironment {
            origin: Some("http://localhost:9090".into())
        })
        .as_deref(),
        Some("In another environment: localhost:9090")
    );
    let off = resolve(Place::Local, None, None, false, Some(Notice::Missing), true);
    assert_eq!((off.place, &off.link), (Place::Local, &None));
    assert!(place_name(&off).0.starts_with("This "));
}

/// `ProjectPlaceMenu`: the place button says this computer, the
/// folder's path and its Cloud link or what is wrong with it; a Cloud
/// folder by its organization until its space is known, then by the
/// organization and the account's role.
#[test]
fn the_place_button_says_the_place_its_path_or_role_and_its_link() {
    use po_client::cloud_access::organizations::OrganizationMembership;
    crate::localization::set_current("en");
    let device = if cfg!(target_os = "macos") {
        "This Mac"
    } else {
        "This computer"
    };
    let local = |address: Option<Address>, notice| {
        spoken_place(&resolve(Place::Local, address, None, true, notice, false))
    };
    let linked = Notice::Linked {
        project: "p1".into(),
        name: Some("Vault".into()),
        openable: true,
    };
    assert_eq!(
        local(
            local_address(std::path::Path::new("/tmp/one")),
            Some(linked)
        ),
        format!("{device}, /tmp/one, Linked to a Cloud project, Places and account")
    );
    assert_eq!(
        local(None, Some(Notice::Missing)),
        format!("{device}, No longer in the Cloud, Places and account")
    );
    assert_eq!(
        local(
            None,
            Some(Notice::OtherEnvironment {
                origin: Some("http://localhost:9090".into())
            })
        ),
        format!("{device}, In another environment: localhost:9090, Places and account")
    );
    let cloud =
        |address, space| spoken_place(&resolve(Place::Cloud, address, space, true, None, false));
    assert_eq!(
        cloud(cloud_address(Some("Acme")), None),
        "Cloud project, Acme, Places and account"
    );
    let acme = OrganizationMembership {
        id: "acme".into(),
        name: "Acme".into(),
        role: Some("owner".into()),
        can_create_projects: true,
        ..Default::default()
    };
    assert_eq!(
        cloud(cloud_address(Some("Acme org")), Some(acme)),
        "Acme, Owner, Places and account"
    );
    let own = OrganizationMembership {
        id: "mine".into(),
        name: "Shared Research".into(),
        is_default: true,
        can_create_projects: true,
        ..Default::default()
    };
    let menu = resolve(Place::Cloud, None, Some(own), true, None, false);
    assert_eq!(place_name(&menu).0, "Shared Research");
}

#[test]
fn a_local_address_is_the_folder_that_holds_it_shortened() {
    let home = crate::platform::paths::home_dir();
    let home_text = home.to_string_lossy();
    if home_text.starts_with("/Users/") {
        let address = local_address(&home.join("Documents/Clients/Acme")).unwrap();
        assert_eq!(address.short, "~/Documents/Clients");
        assert_eq!(address.full, "~/Documents/Clients/Acme");
    }
    let win_address =
        local_address(std::path::Path::new(r"C:\Users\dev\Documents\Clients\Acme")).unwrap();
    assert_eq!(win_address.short, r"C:\…\Documents\Clients");
    assert_eq!(win_address.full, r"C:\Users\dev\Documents\Clients\Acme");
    assert_eq!(compact_display_path("~/a/b/c/d", 2), "~/…/c/d");
    assert_eq!(compact_display_path("~/a/b", 2), "~/a/b");
    assert_eq!(compact_display_path("/x/y/z/w", 2), "/…/z/w");
    assert_eq!(
        local_address(std::path::Path::new("/x")).unwrap().short,
        "/"
    );
    assert!(cloud_address(Some("  ")).is_none());
}

/// `localFolderCloudNoticeState`: every association has its notice, an
/// unnamed project and an origin-less environment stay presentable, a
/// linked folder opens its Cloud project unless a first publication is
/// pending, and the dismissal key follows the folder and the meaning.
#[test]
fn every_association_has_its_notice() {
    let resolved = Association::Resolved {
        project: "p1".into(),
        name: " Vault ".into(),
        scope: None,
    };
    assert_eq!(
        notice_of(&resolved),
        Some(Notice::Linked {
            project: "p1".into(),
            name: Some("Vault".into()),
            openable: true
        })
    );
    assert_eq!(
        notice_of(&Association::WrongHost {
            origin: "http://api.puppyone.ai".into()
        }),
        Some(Notice::OtherEnvironment {
            origin: Some("http://api.puppyone.ai".into())
        })
    );
    assert_eq!(
        notice_of(&Association::WrongHost { origin: " ".into() }),
        Some(Notice::OtherEnvironment { origin: None })
    );
    assert_eq!(
        notice_of(&Association::NotFound {
            project: "p1".into()
        }),
        Some(Notice::Missing)
    );
    assert_eq!(
        notice_of(&Association::NotAuthorized),
        Some(Notice::NoAccess)
    );
    assert_eq!(
        notice_of(&Association::LocatorConflict),
        Some(Notice::Ambiguous)
    );
    for unreachable in [
        Association::TemporarilyUnavailable,
        Association::Unresolvable,
        Association::Mismatch,
    ] {
        assert!(
            matches!(
                notice_of(&unreachable),
                Some(Notice::Unreachable { cause: Some(_) })
            ),
            "{unreachable:?}"
        );
    }
    let linked = notice_of(&resolved).unwrap();
    let other = Notice::OtherEnvironment { origin: None };
    let (a, b) = (std::path::Path::new("/a"), std::path::Path::new("/b"));
    assert_ne!(notice_key(a, &linked), notice_key(b, &linked));
    assert_ne!(notice_key(a, &linked), notice_key(a, &other));
}

/// `LocalFolderCloudNotice`: each notice offers the one action that
/// helps, and only explains what this app cannot end by itself.
#[test]
fn each_notice_offers_only_the_action_that_helps() {
    let linked = |openable| Notice::Linked {
        project: "p".into(),
        name: None,
        openable,
    };
    assert_eq!(notice_act(&linked(true), true), Some(NoticeAct::Open));
    assert_eq!(notice_act(&linked(false), true), None);
    assert_eq!(notice_act(&Notice::SignIn, false), Some(NoticeAct::SignIn));
    for notice in [
        Notice::OtherEnvironment { origin: None },
        Notice::Missing,
        Notice::NoAccess,
    ] {
        assert_eq!(notice_act(&notice, true), Some(NoticeAct::Disconnect));
        assert_eq!(notice_act(&notice, false), None, "{notice:?}");
    }
    assert_eq!(notice_act(&Notice::Ambiguous, true), None);
    assert_eq!(
        notice_act(&Notice::Unreachable { cause: None }, true),
        Some(NoticeAct::Retry)
    );
}

#[test]
fn notices_follow_the_association() {
    assert_eq!(notice_of(&Association::LocalOnly), None);
    assert_eq!(notice_of(&Association::Resolving), None);
    assert_eq!(notice_of(&Association::WrongAccount), Some(Notice::SignIn));
    assert_eq!(
        notice_of(&Association::Resolved {
            project: "p".into(),
            name: "  ".into(),
            scope: None,
        }),
        Some(Notice::Linked {
            project: "p".into(),
            name: None,
            openable: true
        })
    );
    assert!(matches!(
        notice_of(&Association::TemporarilyUnavailable),
        Some(Notice::Unreachable { .. })
    ));
    let root = std::path::Path::new("/x/a");
    assert_ne!(
        notice_key(root, &Notice::SignIn),
        notice_key(root, &Notice::Missing)
    );
}
