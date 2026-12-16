use super::*;
fn pages(items: &[Item]) -> Vec<Page> {
    items.iter().map(|i| i.page).collect()
}
fn headings(visibility: Visibility) -> Vec<Option<&'static str>> {
    groups(visibility).iter().map(|g| g.key).collect()
}
#[test]
fn plan_navigation_keeps_price_reachable_without_a_project_and_follows_cloud() {
    let on = Visibility {
        cloud_enabled: true,
        payments_enabled: true,
        account_available: true,
        ..Default::default()
    };
    assert_eq!(pages(&foot(on).items), [Page::Account, Page::Plan]);
    assert!(!available(Page::Host, on));
    let payments_off = Visibility {
        payments_enabled: false,
        ..on
    };
    assert!(available(Page::Account, payments_off));
    assert!(!available(Page::Plan, payments_off));
    let off = Visibility {
        cloud_enabled: false,
        ..on
    };
    assert!(available(Page::Account, off));
    assert!(!available(Page::Plan, off));
    assert!(!available(
        Page::Account,
        Visibility {
            account_available: false,
            ..off
        }
    ));
}
/// Personal is the person: their account and plan, no members, no
/// space settings, behind the switcher at the foot.
#[test]
fn personal_scope_is_the_account_and_its_plan() {
    let personal = Visibility {
        cloud_enabled: true,
        payments_enabled: true,
        account_available: true,
        scope: Some(Scope::Personal { members: false }),
        ..Default::default()
    };
    let foot = foot(personal);
    assert!(foot.switcher);
    assert_eq!(pages(&foot.items), [Page::Account, Page::Plan]);
    assert!(!available(Page::Space, personal));
    assert_eq!(fallback(Page::Space, personal), Page::Plan);
    assert_eq!(first_page(personal), Page::Account);
    // Someone already invited keeps a way to be managed.
    let shared = Visibility {
        scope: Some(Scope::Personal { members: true }),
        ..personal
    };
    assert_eq!(
        pages(&super::foot(shared).items),
        [Page::Account, Page::Space, Page::Plan]
    );
}
/// A team space: its members and plan, and its settings for its owner;
/// the account is Personal's, so it is not here.
#[test]
fn team_scope_is_members_plan_and_the_owners_settings() {
    let member = Visibility {
        cloud_enabled: true,
        payments_enabled: true,
        account_available: true,
        scope: Some(Scope::Team { owner: false }),
        ..Default::default()
    };
    assert_eq!(pages(&foot(member).items), [Page::Space, Page::Plan]);
    assert!(!available(Page::Account, member));
    assert_eq!(fallback(Page::SpaceSettings, member), Page::Plan);
    assert_eq!(first_page(member), Page::Space);
    let owner = Visibility {
        scope: Some(Scope::Team { owner: true }),
        ..member
    };
    assert_eq!(
        pages(&foot(owner).items),
        [Page::Space, Page::Plan, Page::SpaceSettings]
    );
}
/// Without a space (no Cloud, signed out, or spaces still unknown) the
/// foot holds the account's own rows, with no switcher.
#[test]
fn account_follows_the_build_without_a_scope() {
    let off = Visibility {
        account_available: true,
        payments_enabled: true,
        ..Default::default()
    };
    assert!(!foot(off).switcher);
    assert!(available(Page::Account, off) && !available(Page::Plan, off));
    let on = Visibility {
        cloud_enabled: true,
        ..off
    };
    assert_eq!(pages(&foot(on).items), [Page::Account, Page::Plan]);
    assert!(!available(Page::Space, on));
    // No account in this build: the foot is empty.
    assert!(foot(Visibility::default()).items.is_empty());
}

#[test]
fn experimental_is_ide_only_even_with_an_account_and_cloud() {
    let ade = Visibility {
        cloud_enabled: true,
        account_available: true,
        other_app_imports: true,
        ..Default::default()
    };
    assert!(!available(Page::Experimental, ade));
    assert!(available(Page::OtherAppImports, ade));
    assert_eq!(fallback(Page::Experimental, ade), Page::General);
    let ide = Visibility {
        ide_view: true,
        ..ade
    };
    assert!(available(Page::Experimental, ide));
}

/// Agents first and untitled, then Computers and App; Privacy lives on
/// General, Typography lives on Appearance, Integrations is hidden, and
/// Files & Git shows only in IDE view (`ide_view`).
#[test]
fn the_directory_puts_agents_first_and_scopes_files_and_git_to_ide_view() {
    let ade = Visibility::default();
    assert!(!available(Page::Git, ade));
    assert!(!available(Page::Files, ade));
    assert!(!available(Page::CreateNew, ade));
    assert!(!available(Page::Project, ade));
    assert!(!available(Page::Host, ade));
    assert!(!available(Page::Privacy, ade));
    assert!(!available(Page::Typography, ade));
    assert!(!available(Page::Integrations, ade));
    assert!(!available(Page::OtherAppImports, ade));
    assert!(!available(Page::OtherComputers, ade));
    assert_eq!(fallback(Page::Privacy, ade), Page::General);
    assert_eq!(fallback(Page::Typography, ade), Page::Appearance);
    assert_eq!(headings(ade), [None, Some("settings.nav.app")]);

    let ade_all = Visibility {
        ide_view: false,
        local_workspace: true,
        other_app_imports: false,
        host_devices: true,
        cloud_enabled: true,
        payments_enabled: true,
        account_available: true,
        scope: Some(Scope::Team { owner: true }),
        cloud_computer_available: true,
    };
    let ade_groups = groups(ade_all);
    assert_eq!(
        ade_groups.iter().map(|g| g.key).collect::<Vec<_>>(),
        [
            None,
            Some("settings.nav.computers"),
            Some("settings.nav.app"),
        ]
    );
    assert_eq!(
        pages(&ade_groups[0].items),
        [Page::LocalAgents, Page::ModelConnections]
    );
    assert_eq!(
        pages(&ade_groups[1].items),
        [Page::OtherComputers, Page::CloudComputer]
    );
    assert_eq!(
        pages(&ade_groups[2].items),
        [Page::General, Page::Appearance]
    );

    let ide_all = Visibility {
        ide_view: true,
        other_app_imports: true,
        ..ade_all
    };
    let ide_groups = groups(ide_all);
    assert_eq!(
        ide_groups.iter().map(|g| g.key).collect::<Vec<_>>(),
        [
            None,
            Some("settings.nav.computers"),
            Some("settings.nav.app"),
            Some("settings.nav.filesGit"),
        ]
    );
    assert_eq!(
        pages(&ide_groups[2].items),
        [Page::General, Page::Appearance, Page::Experimental]
    );
    assert_eq!(
        pages(&ide_groups[3].items),
        [
            Page::CreateNew,
            Page::Files,
            Page::OtherAppImports,
            Page::Project,
            Page::Host,
            Page::Git
        ]
    );
}
