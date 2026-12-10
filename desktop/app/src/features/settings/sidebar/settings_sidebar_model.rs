//! Settings' directory, Agents first (`settings-ade-first/v1.2.html`), the
//! same in the IDE and ADE views: the Agents and their models untitled at
//! the top, then Computers, App, and Files & Git (with the open project's
//! pages). The space Settings manages sits at the foot, as the account row
//! sits at the foot of the ADE sidebar: its switcher, and in its menu the
//! space's own pages. Personal is the person: their account and plan. A team
//! space has its members, its plan and, for its owner, its settings. Page
//! order and visibility only, independent from the GPUI sidebar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    Account,
    /// The Settings space's members (`space`).
    Space,
    Plan,
    /// The Settings space's name and owner.
    SpaceSettings,
    #[default]
    General,
    Appearance,
    Typography,
    /// The keyboard shortcut reference.
    KeyboardShortcuts,
    CreateNew,
    OtherAppImports,
    Privacy,
    /// Computer access (`other-computers`), behind `HOST_DEVICES_AVAILABLE`.
    OtherComputers,
    Experimental,
    LocalAgents,
    ModelConnections,
    CloudComputer,
    Project,
    Host,
    Git,
    Files,
}
#[derive(Clone, Copy)]
pub struct Item {
    pub page: Page,
    pub key: &'static str,
    pub icon: &'static str,
}
pub struct Group {
    /// The heading; the first group has none.
    pub key: Option<&'static str>,
    pub items: Vec<Item>,
}
/// The directory's foot: the space Settings manages, as a switcher whose
/// menu holds the space's pages, or the account's pages as plain rows
/// while no space is known.
pub struct Foot {
    pub switcher: bool,
    pub items: Vec<Item>,
}
/// The space Settings manages, as its pages see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The account's own space. It lists Members only while someone else is
    /// already in it, so nobody already invited is stranded.
    Personal { members: bool },
    /// A space people share; its settings are its owner's.
    Team { owner: bool },
}
#[derive(Clone, Copy, Default)]
pub struct Visibility {
    pub local_workspace: bool,
    pub other_app_imports: bool,
    /// `hostDevicesEnabled`: the other computers' release gate.
    pub host_devices: bool,
    /// `useCloudEnabled()`: Space settings and the "Cloud" heading.
    pub cloud_enabled: bool,
    /// `usePaymentsExperience()`: Plan page visibility (never show a blank Plan panel).
    pub payments_enabled: bool,
    /// `useAccountAvailable()`: Account, with or without Cloud.
    pub account_available: bool,
    /// The space Settings manages, once it is known.
    pub scope: Option<Scope>,
    /// Open Cloud project with Cloud Computer Screen enabled (`CloudComputerSettings`).
    pub cloud_computer_available: bool,
}
impl Page {
    /// `SettingsSectionHeader` title of the page.
    pub fn title(self) -> &'static str {
        match self {
            Self::Account => "settings.account.title",
            Self::Space => "settings.space.membersAndSettings",
            Self::Plan => "settings.seats.title",
            Self::SpaceSettings => "settings.space.settings",
            Self::General => "settings.general.title",
            Self::Appearance => "settings.appearance.title",
            Self::Typography => "settings.typography.title",
            Self::KeyboardShortcuts => "settings.shortcuts.title",
            Self::CreateNew => "settings.createNew.title",
            Self::OtherAppImports => "settings.experimental.otherAppImports.title",
            Self::Privacy => "settings.privacy.title",
            Self::OtherComputers => "hosts.settings.title",
            Self::Experimental => "settings.experimental.title",
            Self::LocalAgents => "settings.localAgents.title",
            Self::ModelConnections => "settings.modelConnections.title",
            Self::CloudComputer => "cloud.settings.computer.title",
            Self::Project => "settings.localProject.title",
            Self::Host => "settings.cloud.title",
            Self::Git => "settings.git.title",
            Self::Files => "settings.nav.files",
        }
    }
}
const fn item(page: Page, key: &'static str, icon: &'static str) -> Item {
    Item { page, key, icon }
}
/// The directory, top to bottom. Every group holds the same pages in the
/// IDE and ADE views; a group with nothing to show is left out.
pub fn groups(visibility: Visibility) -> Vec<Group> {
    use Page::*;
    let mut computers = vec![];
    if visibility.host_devices {
        computers.push(item(
            OtherComputers,
            "settings.sidebar.otherComputers",
            "product-local",
        ));
    }
    if visibility.cloud_computer_available {
        computers.push(item(
            CloudComputer,
            "cloud.settings.tab.computer",
            "monitor",
        ));
    }
    let app = vec![
        item(General, "settings.sidebar.general", "settings"),
        item(Appearance, "settings.sidebar.appearance", "monitor"),
        item(Typography, "settings.sidebar.typography", "type"),
        item(
            KeyboardShortcuts,
            "settings.sidebar.keyboardShortcuts",
            "keyboard",
        ),
        item(Privacy, "settings.sidebar.privacy", "shield-check"),
        item(
            Experimental,
            "settings.sidebar.experimental",
            "flask-conical",
        ),
    ];
    let mut files = vec![
        item(CreateNew, "settings.sidebar.createNew", "list-plus"),
        item(Files, "settings.nav.files", "file-text"),
    ];
    if visibility.other_app_imports {
        files.push(item(
            OtherAppImports,
            "settings.sidebar.otherAppImports",
            "folder-input",
        ));
    }
    if visibility.local_workspace {
        files.extend([
            item(Project, "settings.sidebar.projectInfo", "folder-cog"),
            item(Host, "settings.sidebar.hostServer", "server"),
            item(Git, "settings.sidebar.git", "git-branch"),
        ]);
    }
    let mut groups = vec![
        Group {
            key: None,
            items: vec![
                item(LocalAgents, "settings.nav.agents", "bot"),
                item(ModelConnections, "settings.nav.models", "plug"),
            ],
        },
        Group {
            key: Some("settings.nav.computers"),
            items: computers,
        },
        Group {
            key: Some("settings.nav.app"),
            items: app,
        },
        Group {
            key: Some("settings.nav.filesGit"),
            items: files,
        },
    ];
    groups.retain(|g| !g.items.is_empty());
    groups
}
/// The foot: the space's pages behind its switcher. Personal is the person:
/// their account and plan; a team space its members, its plan and, for its
/// owner, its settings. Without a space, the account (and with Cloud +
/// Payments the plans, which read as prices with a way to sign in).
pub fn foot(visibility: Visibility) -> Foot {
    use Page::*;
    let mut items = vec![];
    let switcher = match visibility.scope.filter(|_| visibility.cloud_enabled) {
        Some(Scope::Personal { members }) => {
            if visibility.account_available {
                items.push(item(Account, "settings.sidebar.account", "user-round"));
            }
            if members {
                items.push(item(Space, "settings.space.membersAndSettings", "users"));
            }
            if visibility.payments_enabled {
                items.push(item(Plan, "settings.sidebar.seats", "credit-card"));
            }
            true
        }
        Some(Scope::Team { owner }) => {
            items.push(item(Space, "settings.space.membersAndSettings", "users"));
            if visibility.payments_enabled {
                items.push(item(Plan, "settings.sidebar.seats", "credit-card"));
            }
            if owner {
                items.push(item(
                    SpaceSettings,
                    "settings.space.settings",
                    "sliders-horizontal",
                ));
            }
            true
        }
        None => {
            if visibility.account_available {
                items.push(item(Account, "settings.sidebar.account", "user-round"));
            }
            if visibility.cloud_enabled && visibility.payments_enabled {
                items.push(item(Plan, "settings.sidebar.seats", "credit-card"));
            }
            false
        }
    };
    Foot { switcher, items }
}
/// `isSettingsSectionAvailable`.
pub fn available(page: Page, visibility: Visibility) -> bool {
    groups(visibility)
        .iter()
        .flat_map(|g| &g.items)
        .chain(&foot(visibility).items)
        .any(|i| i.page == page)
}
/// Where an unavailable page lands: a space's pages fall to its Plan (the
/// one every scope has), the rest to Account where the build has accounts,
/// else General.
pub fn fallback(page: Page, visibility: Visibility) -> Page {
    if matches!(page, Page::Space | Page::SpaceSettings) && available(Page::Plan, visibility) {
        Page::Plan
    } else if available(Page::Account, visibility) {
        Page::Account
    } else {
        Page::General
    }
}
/// The page a scope opens on when it is chosen: its first.
pub fn first_page(visibility: Visibility) -> Page {
    foot(visibility)
        .items
        .first()
        .map_or(Page::General, |i| i.page)
}
#[cfg(test)]
mod unit_tests {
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
    /// Agents first and untitled, then Computers, App, and Files & Git with
    /// the open project's pages; an empty group is left out.
    #[test]
    fn the_directory_puts_agents_first_and_files_and_git_last() {
        let none = Visibility::default();
        assert!(!available(Page::Git, none));
        assert!(!available(Page::OtherAppImports, none));
        assert!(!available(Page::OtherComputers, none));
        assert!(
            available(Page::Files, none),
            "Files is the app's, not the project's"
        );
        assert_eq!(
            headings(none),
            [
                None,
                Some("settings.nav.app"),
                Some("settings.nav.filesGit")
            ]
        );
        let all = Visibility {
            local_workspace: true,
            other_app_imports: true,
            host_devices: true,
            cloud_enabled: true,
            payments_enabled: true,
            account_available: true,
            scope: Some(Scope::Team { owner: true }),
            cloud_computer_available: true,
        };
        let groups = groups(all);
        assert_eq!(
            groups.iter().map(|g| g.key).collect::<Vec<_>>(),
            [
                None,
                Some("settings.nav.computers"),
                Some("settings.nav.app"),
                Some("settings.nav.filesGit")
            ]
        );
        assert_eq!(
            pages(&groups[0].items),
            [Page::LocalAgents, Page::ModelConnections]
        );
        assert_eq!(
            pages(&groups[1].items),
            [Page::OtherComputers, Page::CloudComputer]
        );
        assert_eq!(
            pages(&groups[2].items),
            [
                Page::General,
                Page::Appearance,
                Page::Typography,
                Page::KeyboardShortcuts,
                Page::Privacy,
                Page::Experimental
            ]
        );
        assert_eq!(
            pages(&groups[3].items),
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
}
