//! `OnboardingProjectGroups`, `onboardingBaseGroups`, `useCloudProjectGroups`
//! and the place half of `HomepageComputers`: the Homepage's projects by the
//! place that holds them. This computer leads with every registered folder
//! (shared ones and Cloud checkouts too), then every space the account
//! reaches, each shown even when empty, then Cloud projects whose space is
//! unknown, then the owner's other computers. A folder joins a space by
//! being dragged onto it; New project starts one anywhere.
//!
//! Computer Mode (`useComputerModeHomepage`) turns the order round: the
//! spaces lead, then the computers on this computer, then the other
//! computers, and the plain folders last, quietly.
use crate::localization::t as tr;
use po_client::cloud_access::{catalog::Item, organizations::OrganizationMembership};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::app) enum GroupId {
    LocalOnly,
    Space(String),
    SharedUnresolved,
    OtherComputers,
    /// Computer Mode: the computers on this computer.
    LocalComputers,
    /// Computer Mode: the folders that are not computers.
    PlainFolders,
}
impl GroupId {
    /// `data-project-group`.
    pub fn key(&self) -> String {
        match self {
            Self::LocalOnly => "local-only".into(),
            Self::Space(id) => format!("space:{id}"),
            Self::SharedUnresolved => "shared-unresolved".into(),
            Self::OtherComputers => "other-computers".into(),
            Self::LocalComputers => "local-computers".into(),
            Self::PlainFolders => "plain-folders".into(),
        }
    }
    /// `placeGroupId`: the group a navigation place brings into view.
    pub fn of_place(place: &str) -> Self {
        if place == crate::app::chrome::navigation::LOCAL_PLACE {
            Self::LocalOnly
        } else {
            Self::Space(place.to_owned())
        }
    }
}

/// What letting go of a dragged folder over a group does. A space takes
/// no drop: files reach a Cloud computer only by uploading them there.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum DropAction {
    /// Open it to my other computers (the confirmed Server sharing).
    ShareDevices,
}
/// `dropTarget`: present only for a trusted in-page drag.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct DropTarget {
    pub enabled: bool,
    /// What letting go here does, said at the end of the heading.
    pub hint: String,
    pub action: DropAction,
}
/// The place's shape before its name.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) enum Mark {
    Computer,
    Space(OrganizationMembership),
    /// The computers on this computer (`Cpu`).
    Computers,
}
/// `OnboardingProjectGroup`.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct Group {
    pub id: GroupId,
    pub title: String,
    pub mark: Option<Mark>,
    pub items: Vec<Item>,
    /// The line an empty destination shows in place of projects.
    pub empty_text: Option<String>,
    pub empty: bool,
    pub keep_empty: bool,
    pub drop: Option<DropTarget>,
    /// A space's heading: the plan its projects use, and whether this
    /// account owns a shared space.
    pub plan: Option<String>,
    pub owner: bool,
    /// "Members & plan" opens Settings on this space.
    pub manage: Option<String>,
    /// This computer's sharing, said at the end of its heading
    /// (`ThisComputerDetail`), and whether it offers Resume.
    pub presence: Option<(String, bool)>,
    /// New computer, at the end of the heading (or in the empty line).
    pub create: bool,
}
impl Group {
    fn new(id: GroupId, title: String) -> Self {
        Self {
            id,
            title,
            mark: None,
            items: vec![],
            empty_text: None,
            empty: false,
            keep_empty: false,
            drop: None,
            plan: None,
            owner: false,
            manage: None,
            presence: None,
            create: false,
        }
    }
}

/// What the groups are made from.
pub(in crate::app) struct Inputs<'a> {
    pub spaces: &'a [OrganizationMembership],
    /// The visible projects, in the order the page shows them.
    pub items: Vec<Item>,
    /// The local folder being dragged in the page, by its absolute path.
    pub dragging_path: Option<&'a str>,
    pub busy: bool,
    /// Each space's heading opens its members and plan.
    pub can_manage: bool,
    /// Folders this computer already offers its other computers.
    pub shared: &'a dyn Fn(&Item) -> bool,
    /// Opening a folder to my other computers is offered.
    pub local_share: bool,
    /// The folders my other computers offer, each computer's by name.
    pub remote: Vec<Item>,
    /// This computer's sharing, when it shares anything.
    pub presence: Option<(String, bool)>,
    /// Computer Mode: whether a local folder is one of this computer's
    /// computers.
    pub computers: Option<&'a dyn Fn(&Item) -> bool>,
    /// A project (or a computer) can be started here.
    pub can_create: bool,
}

/// The groups in page order, without the empty ones that do not stay.
pub(in crate::app) fn groups(inputs: Inputs) -> Vec<Group> {
    let (local, cloud): (Vec<Item>, Vec<Item>) = inputs
        .items
        .into_iter()
        .partition(|item| item.local_path.is_some());
    let dragging = inputs.dragging_path.map(str::trim);
    let mut groups = vec![];
    // Every registered local folder stays on this computer.
    if !local.is_empty() && inputs.computers.is_none() {
        let mut group = Group::new(
            GroupId::LocalOnly,
            tr(crate::platform::conventions::Conventions::current().onboarding_local_only_key)
                .to_owned(),
        );
        group.mark = Some(Mark::Computer);
        group.items = local.clone();
        group.presence = inputs.presence.clone();
        groups.push(group);
    }
    // `useCloudProjectGroups`: one group per space, always shown.
    for space in inputs.spaces {
        let items: Vec<Item> = cloud
            .iter()
            .filter(|item| item.cloud_organization.as_deref() == Some(space.id.as_str()))
            .cloned()
            .collect();
        let mut group = Group::new(
            GroupId::Space(space.id.clone()),
            crate::features::cloud::machine_name(space),
        );
        group.mark = Some(Mark::Space(space.clone()));
        group.empty = items.is_empty();
        group.empty_text = group.empty.then(|| {
            tr(if space.can_create_projects {
                "onboarding.spaces.empty"
            } else {
                "onboarding.spaces.readOnly"
            })
            .to_owned()
        });
        group.items = items;
        group.keep_empty = true;
        group.plan = space.plan_id.clone();
        group.owner = space.role.as_deref() == Some("owner");
        group.manage = inputs.can_manage.then(|| space.id.clone());
        groups.push(group);
    }
    // Unresolved ownership is not evidence of a place: keep it reachable
    // without guessing.
    let unknown: Vec<Item> = cloud
        .into_iter()
        .filter(|item| {
            !inputs
                .spaces
                .iter()
                .any(|s| item.cloud_organization.as_deref() == Some(s.id.as_str()))
        })
        .collect();
    if !unknown.is_empty() {
        let mut group = Group::new(
            GroupId::SharedUnresolved,
            tr("onboarding.sharing.unresolved").to_owned(),
        );
        group.items = unknown;
        groups.push(group);
    }
    // Computer Mode: the computers on this computer, after the spaces; the
    // plain folders go last.
    let plain = inputs.computers.map(|is_computer| {
        let (computers, plain): (Vec<Item>, Vec<Item>) =
            local.iter().cloned().partition(|item| is_computer(item));
        if !computers.is_empty() || !plain.is_empty() {
            let mut group = Group::new(
                GroupId::LocalComputers,
                tr(crate::platform::conventions::Conventions::current()
                    .onboarding_computer_mode_title_key)
                .to_owned(),
            );
            group.mark = Some(Mark::Computers);
            group.empty = computers.is_empty();
            group.empty_text = group
                .empty
                .then(|| tr("onboarding.computerMode.emptyOnDevice").to_owned());
            group.keep_empty = true;
            group.items = computers;
            group.presence = inputs.presence.clone();
            group.create = inputs.can_create;
            groups.push(group);
        }
        plain
    });
    // `HomepageComputers`: my other computers' folders, and the place a
    // folder is dragged to open it to them.
    if !inputs.remote.is_empty() || inputs.local_share {
        let source = dragging.filter(|path| {
            local.iter().any(|item| {
                item.local_path.as_deref().map(str::trim) == Some(*path) && !(inputs.shared)(item)
            })
        });
        let mut group = Group::new(
            GroupId::OtherComputers,
            tr("hosts.settings.others").to_owned(),
        );
        group.items = inputs.remote;
        group.drop = dragging.filter(|_| inputs.local_share).map(|_| DropTarget {
            enabled: source.is_some() && !inputs.busy,
            hint: tr("onboarding.drop.personal").to_owned(),
            action: DropAction::ShareDevices,
        });
        groups.push(group);
    }
    if let Some(plain) = plain.filter(|plain| !plain.is_empty()) {
        let mut group = Group::new(
            GroupId::PlainFolders,
            tr("onboarding.computerMode.plainFolders.title").to_owned(),
        );
        group.items = plain;
        groups.push(group);
    }
    groups
        .into_iter()
        .filter(|g| !g.empty || g.keep_empty)
        .collect()
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/home/groups.rs"]
mod unit_tests;
