//! Settings' directory, Agents first (`settings-ade-first/v1.2.html`):
//! the Agents and their models untitled at the top, then Computers and App
//! (General absorbs Privacy; Appearance absorbs Typography). The legacy IDE
//! `Files & Git` group appears only in IDE view (`ide_view`). The space
//! Settings manages sits at the foot, as the account row sits at the foot of
//! the ADE sidebar: its switcher, and in its menu the space's own pages.
//! Personal is the person: their account and plan. A team space has its
//! members, its plan and, for its owner, its settings. Page order and
//! visibility only, independent from the GPUI sidebar.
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
    CreateNew,
    OtherAppImports,
    Integrations,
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
    /// IDE (`WorkspaceView::Files`) offers Experimental and the Files & Git group.
    pub ide_view: bool,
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
            Self::CreateNew => "settings.createNew.title",
            Self::OtherAppImports => "settings.experimental.otherAppImports.title",
            Self::Integrations => "native.chatApps.integrations",
            Self::Privacy => "settings.privacy.title",
            Self::OtherComputers => "settings.sidebar.otherComputers",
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
/// The directory, top to bottom. A group with nothing to show is left out.
/// `Privacy` lives inside `General`, `Typography` lives inside `Appearance`,
/// `Integrations` is hidden while only Slack exists, and only the IDE offers
/// `Experimental` and `Files & Git`.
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
    let mut app = vec![
        item(General, "settings.sidebar.general", "settings"),
        item(Appearance, "settings.sidebar.appearance", "monitor"),
    ];
    let mut files = vec![];
    if visibility.ide_view {
        app.push(item(
            Experimental,
            "settings.sidebar.experimental",
            "flask-conical",
        ));
        files.extend([
            item(CreateNew, "settings.sidebar.createNew", "list-plus"),
            item(Files, "settings.nav.files", "file-text"),
        ]);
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
    } else if visibility.other_app_imports {
        app.push(item(
            OtherAppImports,
            "settings.sidebar.otherAppImports",
            "folder-input",
        ));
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
/// Where an unavailable page lands: merged pages (`Privacy` → `General`,
/// `Typography` → `Appearance`) land on their new home, a space's pages fall
/// to its Plan, and the rest to Account where the build has accounts, else
/// General.
pub fn fallback(page: Page, visibility: Visibility) -> Page {
    match page {
        Page::Privacy | Page::Experimental => Page::General,
        Page::Typography => Page::Appearance,
        Page::Space | Page::SpaceSettings if available(Page::Plan, visibility) => Page::Plan,
        _ if available(Page::Account, visibility) => Page::Account,
        _ => Page::General,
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
#[path = "../../../../../../tests/regression/settings/unit/po_app/settings/sidebar/settings_sidebar_model.rs"]
mod unit_tests;
