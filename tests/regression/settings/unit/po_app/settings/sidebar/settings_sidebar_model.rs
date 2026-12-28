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
    assert!(!available(Page::CloudHosting, on));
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
#[test]
fn every_organization_keeps_the_account_and_checks_the_membership_role() {
    let member = Visibility {
        cloud_enabled: true,
        payments_enabled: true,
        account_available: true,
        scope: Some(Scope { owner: false }),
        ..Default::default()
    };
    assert_eq!(
        pages(&foot(member).items),
        [Page::Account, Page::Space, Page::Plan]
    );
    assert!(available(Page::Account, member));
    assert_eq!(fallback(Page::SpaceSettings, member), Page::Plan);
    assert_eq!(first_page(member), Page::Account);
    let owner = Visibility {
        scope: Some(Scope { owner: true }),
        ..member
    };
    assert_eq!(
        pages(&foot(owner).items),
        [Page::Account, Page::Space, Page::Plan, Page::SpaceSettings]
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

/// The first two groups are separated visually, without repeating Computers.
#[test]
fn preferences_then_computers_and_tools_keep_ide_pages_separate() {
    let ade = Visibility::default();
    assert!(!available(Page::Git, ade));
    assert!(!available(Page::Files, ade));
    assert!(!available(Page::CreateNew, ade));
    assert!(!available(Page::Project, ade));
    assert!(!available(Page::CloudHosting, ade));
    assert!(!available(Page::Privacy, ade));
    assert!(!available(Page::Typography, ade));
    assert!(!available(Page::Integrations, ade));
    assert!(!available(Page::OtherAppImports, ade));
    assert!(!available(Page::OtherComputers, ade));
    assert_eq!(fallback(Page::Privacy, ade), Page::General);
    assert_eq!(fallback(Page::Typography, ade), Page::Appearance);
    assert_eq!(headings(ade), [None, None]);
    assert_eq!(
        pages(&groups(ade)[1].items),
        [Page::LocalAgents, Page::ModelConnections]
    );

    let ade_all = Visibility {
        ide_view: false,
        local_workspace: true,
        other_app_imports: false,
        personal_computers: true,
        cloud_enabled: true,
        payments_enabled: true,
        account_available: true,
        scope: Some(Scope { owner: true }),
        cloud_computer_available: true,
    };
    let ade_groups = groups(ade_all);
    assert_eq!(headings(ade_all), [None, None]);
    assert_eq!(
        pages(&ade_groups[0].items),
        [Page::General, Page::Appearance]
    );
    assert_eq!(
        pages(&ade_groups[1].items),
        [
            Page::OtherComputers,
            Page::LocalAgents,
            Page::ModelConnections
        ]
    );
    assert!(available(Page::CloudComputer, ade_all));
    assert!(!available(
        Page::CloudComputer,
        Visibility {
            cloud_computer_available: false,
            ..ade_all
        }
    ));
    assert!(available(
        Page::OtherComputers,
        Visibility {
            personal_computers: false,
            ..ade_all
        }
    ));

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
            None,
            Some("settings.nav.app"),
            Some("settings.nav.filesGit"),
        ]
    );
    assert_eq!(pages(&ide_groups[2].items), [Page::Experimental]);
    assert_eq!(
        pages(&ide_groups[3].items),
        [
            Page::CreateNew,
            Page::Files,
            Page::OtherAppImports,
            Page::Project,
            Page::CloudHosting,
            Page::Git
        ]
    );
}
