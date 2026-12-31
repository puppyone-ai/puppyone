//! Cloud computer setup owns one draft scoped to the active workspace.
//! Appearance, optional sharing and connection help are mutually exclusive
//! pages. Only the main page can submit. Once submitted, the existing boot
//! task can continue in the background.
mod view;

use crate::app::{
    agent_bench::{AgentBenchLauncher, CloudConnectionState},
    dialogs::{DialogKey, DialogLayer},
    sessions::Sessions,
};
use crate::features::cloud::{self, CloudCatalog, CreatingCloudMachine};
use crate::localization::t as tr;
use crate::ui::{
    components::{ComputerIdentity, ComputerShape},
    form_input::{InputEvent, TextInput},
};
use po_client::cloud_access::{
    organizations::{OrganizationMembership, Member},
    opening::BootStage,
    services::Error as ServiceError,

};
use gpui::{prelude::*, *};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

/// Events `NewCloudMachine` asks the window shell to execute.
pub(in crate::app) enum NewCloudMachineEvent {
    ProjectLimit(String),
    SeatReview(String),
    /// Machine record created & workspace configured: provision Compute Plane
    /// in the background while keeping the machine marked "Creating…".
    Connect {
        project_id: String,
    },
    /// The user left the organization after submitting. Finish provisioning
    /// without changing the visible machine, screen or focus.
    BackgroundConnect(String),
    /// Machine reached `Live`: flash its heading in `AgentSidebar`, and switch
    /// the composer tray to it when `switch_on_ready` is true (user stayed on
    /// the boot dialog rather than dismissing via "Keep working").
    Ready {
        project_id: String,
        switch_on_ready: bool,
    },
}
impl EventEmitter<NewCloudMachineEvent> for NewCloudMachine {}

use po_client::application::computers::cloud::{
    creation::{CreateProject, Destination}, projects::destination,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BootStep {
    GettingMachine,
    SettingUpWorkspace,
    Connecting,
}

impl BootStep {
    pub(super) fn rank(self) -> u8 {
        match self {
            Self::GettingMachine => 0,
            Self::SettingUpWorkspace => 1,
            Self::Connecting => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BootDetail {
    CreatingRecord,
    ConfiguringAccess,
    Queueing,
    ProvisioningVm,
    StartingServices,
    InitializingWorkspace,
    VerifyingConnection,
}

impl BootDetail {
    pub(super) fn label_key(self) -> &'static str {
        match self {
            Self::CreatingRecord => "ade.newMachine.detail.creatingRecord",
            Self::ConfiguringAccess => "ade.newMachine.detail.configuringAccess",
            Self::Queueing => "ade.newMachine.detail.queueing",
            Self::ProvisioningVm => "ade.newMachine.detail.provisioningVm",
            Self::StartingServices => "ade.newMachine.detail.startingServices",
            Self::InitializingWorkspace => "ade.newMachine.detail.initializingWorkspace",
            Self::VerifyingConnection => "ade.newMachine.detail.verifyingConnection",
        }
    }

    pub(super) fn rank(self) -> u8 {
        match self {
            Self::CreatingRecord => 0,
            Self::ConfiguringAccess => 1,
            Self::Queueing => 2,
            Self::ProvisioningVm => 3,
            Self::StartingServices => 4,
            Self::InitializingWorkspace => 5,
            Self::VerifyingConnection => 6,
        }
    }
}

pub(super) fn step_for_boot_stage(stage: BootStage) -> (BootStep, BootDetail) {
    match stage {
        BootStage::Checking | BootStage::Queued => (BootStep::GettingMachine, BootDetail::Queueing),
        BootStage::Allocating => (BootStep::GettingMachine, BootDetail::ProvisioningVm),
        BootStage::Connecting => (BootStep::SettingUpWorkspace, BootDetail::StartingServices),
        BootStage::Initializing => (
            BootStep::SettingUpWorkspace,
            BootDetail::InitializingWorkspace,
        ),
        BootStage::CheckingFiles => (BootStep::Connecting, BootDetail::VerifyingConnection),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Pick,
    Access {
        invalid_email: bool,
    },
    Guide {
        copied: bool,
    },
    Booting {
        step: BootStep,
        detail: BootDetail,
        project_id: Option<String>,
        connect_started: bool,
        started_at: Instant,
        name: String,
        shared_count: Option<usize>,
        error: Option<String>,
    },
}

pub(super) struct NewMachineSheet {
    pub focus: FocusHandle,
    pub name_input: Entity<TextInput>,
    pub editing_name: bool,
    pub named: bool,
    pub shape: ComputerShape,
    pub color: u32,
    pub swipe: crate::app::space_swipe::SpaceSwipeGesture,
    pub swap_gen: u64,
    pub organization_id: Option<String>,
    /// Runs Windows instead of Linux, where the organization offers it.
    pub windows: bool,
    pub invited_user_ids: HashSet<String>,
    pub invite_input: Entity<TextInput>,
    pub invited_emails: Vec<String>,
    pub cloud_operation: Option<(String, String)>,
    pub error: Option<String>,
    pub phase: Phase,
    /// `true` once the user clicks "Keep working" while booting: the modal is
    /// closed, while creation & wake finish silently in the background.
    pub minimized: bool,
    /// Monotonic token so a stale background boot cannot mutate a newer sheet.
    pub attempt: u64,
}

pub(in crate::app) struct NewCloudMachine {
    catalog: Entity<CloudCatalog>,
    sessions: Entity<Sessions>,
    launcher: Entity<AgentBenchLauncher>,
    dialogs: WeakEntity<DialogLayer>,
    pub(super) sheet: Option<NewMachineSheet>,
    member_authority: Option<String>,
    pub(super) team_members: HashMap<String, Vec<Member>>,
    loading_members: HashSet<String>,
    next_attempt: u64,
    last_roll: Option<(ComputerShape, u32)>,
}

impl NewCloudMachine {
    pub fn new(
        catalog: Entity<CloudCatalog>,
        sessions: Entity<Sessions>,
        launcher: Entity<AgentBenchLauncher>,
        dialogs: &Entity<DialogLayer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let machines = crate::features::cloud::global_machines(cx);
        cx.observe(&machines, |s, _, cx| {
            s.sync_organizations(cx);
            cx.notify();
        })
        .detach();
        cx.observe_in(&launcher, window, |s, _, _, cx| {
            s.observe_boot_connection(cx);
        })
        .detach();
        cx.observe(&catalog, |s, catalog, cx| {
            let creating_cleared = catalog.read(cx).creating.is_none();
            if creating_cleared
                && let Some(sheet) = s.sheet.as_ref()
                && matches!(sheet.phase, Phase::Booting { error: None, .. })
            {
                let minimized = sheet.minimized;
                s.sheet = None;
                if !minimized {
                    s.close_on_dialog_layer(cx);
                }
                cx.notify();
            }
        })
        .detach();
        Self {
            catalog,
            sessions,
            launcher,
            dialogs: dialogs.downgrade(),
            sheet: None,
            member_authority: None,
            team_members: HashMap::new(),
            loading_members: HashSet::new(),
            next_attempt: 0,
            last_roll: None,
        }
    }

    pub(in crate::app) fn foreground_boot(&self, project: &str, cx: &App) -> bool {
        self.dialogs
            .upgrade()
            .is_some_and(|d| d.read(cx).top_key() == Some(DialogKey::NewCloudMachine))
            && matches!(self.sheet.as_ref(), Some(NewMachineSheet {
                minimized: false,
                phase: Phase::Booting { project_id: Some(id), connect_started: true, error: None, .. },
                ..
            }) if id == project)
    }

    /// Brings the live provisioning status sheet for the currently creating
    /// Cloud Machine to the foreground immediately (never switches workspaces).
    /// If this window has not yet instantiated a local `NewMachineSheet` (e.g.
    /// creation started in another window), synthesizes a `Phase::Booting` sheet
    /// from [`CloudCatalog::creating`] so the user still sees live boot progress.
    pub fn show_creating_status(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sheet) = self.sheet.as_mut()
            && matches!(sheet.phase, Phase::Booting { .. })
        {
            sheet.minimized = false;
            sheet.focus.focus(window, cx);
            self.present_on_dialog_layer(cx);
            cx.notify();
            return;
        }
        let Some(cm) = self.catalog.read(cx).visible_creation(cx).cloned() else {
            return;
        };
        let (step, detail) = cm
            .project_id
            .as_deref()
            .and_then(|id| self.launcher.read(cx).cloud_boot_stage(id))
            .map(step_for_boot_stage)
            .unwrap_or_else(|| {
                if cm.project_id.is_some() {
                    (BootStep::GettingMachine, BootDetail::Queueing)
                } else {
                    (BootStep::GettingMachine, BootDetail::CreatingRecord)
                }
            });
        let name_input = cx.new(|cx| {
            let mut input = TextInput::new(
                tr("puppytwo.computer.namePlaceholder"),
                false,
                60,
                window,
                cx,
            );
            input.appearance = false;
            input.set_text(&cm.name, cx);
            input
        });
        let invite_input = cx.new(|cx| {
            let mut input = TextInput::new(
                tr("ade.newMachine.invitePlaceholder"),
                false,
                160,
                window,
                cx,
            );
            input.appearance = false;
            input
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let attempt = cm.attempt;
        self.sheet = Some(NewMachineSheet {
            focus,
            name_input,
            editing_name: false,
            named: true,
            shape: cm.shape,
            color: cm.color,
            swipe: Default::default(),
            swap_gen: 0,
            windows: false,
            organization_id: cloud::active_organization(cx).map(|m| m.id.clone()),
            invited_user_ids: HashSet::new(),
            invite_input,
            invited_emails: Vec::new(),
            cloud_operation: None,
            error: None,
            phase: Phase::Booting {
                step,
                detail,
                project_id: cm.project_id.clone(),
                connect_started: cm.project_id.is_some(),
                started_at: Instant::now(),
                name: cm.name,
                shared_count: None,
                error: None,
            },
            minimized: false,
            attempt,
        });
        self.present_on_dialog_layer(cx);
        self.start_boot_ticker(attempt, window, cx);
        self.observe_boot_connection(cx);
        cx.notify();
    }

    /// Opens the ADE "New cloud machine" modal sheet. If a machine is currently
    /// booting in the background (user previously clicked "Keep working"),
    /// brings its live boot progress card back to the foreground.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Read the current membership and catalog before pinning the draft.
        crate::features::cloud::global_machines(cx)
            .update(cx, |m, cx| m.ensure(true, true, false, cx));
        self.catalog.update(cx, |c, cx| c.ensure(true, false, cx));

        if let Some(sheet) = self.sheet.as_mut()
            && matches!(sheet.phase, Phase::Booting { .. })
        {
            sheet.minimized = false;
            self.present_on_dialog_layer(cx);
            cx.notify();
            return;
        }

        let (used_shapes, used_colors) = self.existing_cloud_appearances(cx);
        let (shape, color) = pick_random_appearance(
            &used_shapes,
            &used_colors,
            self.last_roll,
            random_u64(self.next_attempt.wrapping_mul(2).wrapping_add(1)),
            random_u64(self.next_attempt.wrapping_mul(2).wrapping_add(2)),
        );
        self.last_roll = Some((shape, color));
        let default_name = self.unique_default_name(shape, cx);
        let name_input = cx.new(|cx| {
            let mut input = TextInput::new(
                tr("puppytwo.computer.namePlaceholder"),
                false,
                60,
                window,
                cx,
            );
            input.appearance = false;
            input.submit_on_enter = true;
            input.prompt_text = Some((18., 24.));
            input.font_weight = Some(FontWeight::SEMIBOLD);
            input.text_align = TextAlign::Center;
            input.placeholder_color = Some(|t| t.subtle);
            input.set_text(&default_name, cx);
            input
        });
        cx.subscribe_in(&name_input, window, |s, _, event, window, cx| match event {
            InputEvent::Changed => {
                if let Some(sheet) = s.sheet.as_mut() {
                    sheet.named = true;
                    sheet.error = None;
                }
                cx.notify();
            }
            InputEvent::Submit => {
                let dialog_focus = s.sheet.as_mut().map(|sheet| {
                    sheet.editing_name = false;
                    sheet.focus.clone()
                });
                if let Some(focus) = dialog_focus {
                    focus.focus(window, cx);
                }
                cx.notify();
            }
        })
        .detach();
        let input_focus = name_input.read(cx).focus_handle(cx);
        cx.on_focus(&input_focus, window, |s, _, cx| {
            if let Some(sheet) = s.sheet.as_mut() {
                sheet.editing_name = true;
                cx.notify();
            }
        })
        .detach();
        cx.on_blur(&input_focus, window, |s, _, cx| {
            if let Some(sheet) = s.sheet.as_mut()
                && sheet.editing_name
            {
                sheet.editing_name = false;
                cx.notify();
            }
        })
        .detach();

        let invite_input = cx.new(|cx| {
            let mut input = TextInput::new(
                tr("ade.newMachine.invitePlaceholder"),
                false,
                160,
                window,
                cx,
            );
            input.appearance = false;
            input.submit_on_enter = true;
            input.prompt_text = Some((12., 18.));
            input
        });
        cx.subscribe_in(&invite_input, window, |s, _, event, w, cx| {
            if matches!(event, InputEvent::Submit) {
                s.add_invite_email(w, cx);
            } else if let Some(sheet) = &mut s.sheet
                && let Phase::Access { invalid_email } = &mut sheet.phase
                && *invalid_email
            {
                *invalid_email = false;
                cx.notify();
            }
        })
        .detach();

        let organizations = self.destinations(cx);
        let organization_id = organizations.first().map(|org| org.id.clone());

        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.next_attempt = self.next_attempt.wrapping_add(1).max(1);
        self.sheet = Some(NewMachineSheet {
            focus,
            name_input,
            editing_name: false,
            named: false,
            shape,
            color,
            swipe: Default::default(),
            swap_gen: 0,
            windows: false,
            organization_id,
            invited_user_ids: HashSet::new(),
            invite_input,
            invited_emails: Vec::new(),
            cloud_operation: None,
            error: None,
            phase: Phase::Pick,
            minimized: false,
            attempt: self.next_attempt,
        });
        self.present_on_dialog_layer(cx);
        cx.notify();
    }

    fn present_on_dialog_layer(&self, cx: &mut Context<Self>) {
        if let Some(dialogs) = self.dialogs.upgrade() {
            let owner = cx.weak_entity();
            dialogs.update(cx, |d, cx| {
                d.open_for(
                    DialogKey::NewCloudMachine,
                    owner,
                    Self::render_dialog,
                    Self::dismiss_dialog,
                    cx,
                )
            });
        }
    }

    fn close_on_dialog_layer(&self, cx: &mut Context<Self>) {
        if let Some(dialogs) = self.dialogs.upgrade() {
            dialogs.update(cx, |d, cx| {
                d.close(DialogKey::NewCloudMachine, cx);
            });
        }
    }

    fn dismiss_dialog(&mut self, _key: DialogKey, window: &mut Window, cx: &mut Context<Self>) {
        self.back_or_dismiss(window, cx);
    }

    pub(super) fn back_or_dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sheet) = self.sheet.as_mut()
            && matches!(sheet.phase, Phase::Guide { .. } | Phase::Access { .. })
        {
            sheet.phase = Phase::Pick;
            sheet.focus.focus(window, cx);
            cx.notify();
            return;
        }
        self.dismiss(cx);
    }

    /// Closes the modal: cancels if still picking, or switches to silent
    /// background boot ("Keep working") if a machine is already turning on.
    pub(super) fn dismiss(&mut self, cx: &mut Context<Self>) {
        let keep_running = self
            .sheet
            .as_ref()
            .is_some_and(|s| matches!(s.phase, Phase::Booting { error: None, .. }));
        if keep_running {
            if let Some(sheet) = self.sheet.as_mut() {
                sheet.minimized = true;
            }
        } else {
            if let Some(sheet) = self.sheet.take() {
                let attempt = sheet.attempt;
                self.catalog
                    .update(cx, |c, cx| c.clear_creating(attempt, cx));
            }
        }
        self.close_on_dialog_layer(cx);
        cx.notify();
    }

    /// Collects silhouettes and colors already claimed by existing Cloud
    /// Computers so newly opened sheets surprise the user with fresh picks.
    fn existing_cloud_appearances(&self, cx: &App) -> (HashSet<ComputerShape>, HashSet<u32>) {
        let mut shapes = HashSet::new();
        let mut colors = HashSet::new();
        for identity in self.sessions.read(cx).library().cloud_identities_in_use() {
            shapes.insert(identity.shape);
            colors.insert(identity.color);
        }
        (shapes, colors)
    }

    /// Builds a non-colliding default name for `shape` against existing Cloud
    /// Computer names (`"Bondi"`, `"Bondi 2"`, `"Bondi 3"`, …). Users can freely
    /// reuse any computer logo as long as the computer name is distinct.
    fn unique_default_name(&self, shape: ComputerShape, cx: &App) -> String {
        let base = tr(shape.label_key()).to_owned();
        let existing: HashSet<String> = self
            .catalog
            .read(cx)
            .visible_projects(cx)
            .iter()
            .map(|e| e.name.trim().to_lowercase())
            .collect();
        if !existing.contains(&base.to_lowercase()) {
            return base;
        }
        for n in 2..=999 {
            let candidate = format!("{base} {n}");
            if !existing.contains(&candidate.to_lowercase()) {
                return candidate;
            }
        }
        base
    }

    fn destinations(&self, cx: &App) -> Vec<OrganizationMembership> {
        cloud::creation_organization(cx)
            .cloned()
            .into_iter()
            .collect()
    }

    fn sync_organizations(&mut self, cx: &mut Context<Self>) {
        let organizations = self.destinations(cx);
        // Retain the draft during a temporary outage. A cached label
        // cannot make this organization a writable destination.
        let active = cloud::active_organization(cx).map(|m| m.id.as_str());
        let authority = cloud::current_memberships(cx)
            .and_then(|m| m.authority())
            .map(str::to_owned);
        let account_changed = self.member_authority.is_some() && self.member_authority != authority;
        if self.member_authority != authority {
            self.team_members.clear();
            self.loading_members.clear();
            self.member_authority = authority;
        }
        self.team_members
            .retain(|id, _| Some(id.as_str()) == active);
        let Some(sheet) = self.sheet.as_mut() else {
            return;
        };
        // Never transfer a draft, its invitations or an in-flight creation to
        // another organization. A submitted request keeps its original ID.
        if account_changed
            || (sheet.organization_id.is_some() && sheet.organization_id.as_deref() != active)
        {
            let attempt = sheet.attempt;
            let minimized = sheet.minimized;
            self.sheet = None;
            self.catalog.update(cx, |c, cx| {
                c.clear_creating(attempt, cx);
                c.ensure(true, true, cx);
            });
            if !minimized {
                self.close_on_dialog_layer(cx);
            }
            return;
        }
        if matches!(sheet.phase, Phase::Booting { .. }) {
            return;
        }
        if sheet.organization_id.is_none() {
            sheet.organization_id = active.map(str::to_owned);
        }
        let Some(org) = destination(&organizations, sheet.organization_id.as_deref()) else {
            sheet.invited_user_ids.clear();
            sheet.invited_emails.clear();
            if matches!(sheet.phase, Phase::Access { .. }) {
                sheet.phase = Phase::Pick;
            }
            return;
        };
        if matches!(sheet.phase, Phase::Access { .. }) {
            self.ensure_team_members(org.id.clone(), cx);
        }
    }

    fn ensure_team_members(&mut self, org_id: String, cx: &mut Context<Self>) {
        if self.team_members.contains_key(&org_id) || self.loading_members.contains(&org_id) {
            return;
        }
        let Some(space) = cloud::selected_space(&org_id, cx) else {
            return;
        };
        let Some((_, binding)) = cloud::account::broker_and_binding(cx) else {
            return;
        };
        self.loading_members.insert(org_id.clone());
        let worker = space.clone();
        let task = cx.background_spawn(async move { worker.members() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if !cloud::account::binding_is_current(cx, &binding) {
                    return;
                }
                s.loading_members.remove(&org_id);
                if space.current()
                    && cloud::creation_organization(cx).is_some_and(|org| org.id == org_id)
                    && let Ok(members) = result
                {
                    s.team_members.insert(org_id, members);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    #[cfg(test)]
    pub(crate) fn draft_identity(&self, cx: &App) -> Option<(ComputerShape, String)> {
        self.sheet
            .as_ref()
            .map(|s| (s.shape, self.display_name(cx)))
    }

    #[cfg(test)]
    pub(crate) fn name_cursor_bounds(&self, cx: &App) -> Option<Bounds<Pixels>> {
        self.sheet
            .as_ref()
            .and_then(|s| s.name_input.read(cx).cursor_bounds(cx))
    }

    pub(super) fn display_name(&self, cx: &App) -> String {
        let Some(sheet) = self.sheet.as_ref() else {
            return String::new();
        };
        let typed = sheet.name_input.read(cx).text().trim().to_owned();
        if sheet.named {
            typed
        } else if typed.is_empty() {
            tr(sheet.shape.label_key()).to_owned()
        } else {
            typed
        }
    }

    pub(super) fn can_connect_existing(&self, cx: &App) -> bool {
        cloud::account::has_account(cx) && crate::features::flags::personal_computers_available(cx)
    }

    /// Submit a solo computer only in the workspace identified on the form.
    /// Sharing still goes through the native access review.
    pub(in crate::app) fn prefill_intro(
        &mut self,
        draft: &crate::app::ade_intro::Draft,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(sheet) = self.sheet.as_mut() else {
            return;
        };
        if !matches!(sheet.phase, Phase::Pick) {
            return;
        }
        if let Some(shape) = ComputerShape::parse_id(&draft.shape)
            && ComputerShape::CLOUD_PICKER_ORDER.contains(&shape)
        {
            sheet.shape = shape;
        }
        if let Ok(color) = u32::from_str_radix(&draft.color, 16)
            && po_client::application::computers::identity::COMPUTER_COLORS.contains(&color)
        {
            sheet.color = color;
        }
        let name = draft.name.trim();
        if !name.is_empty() && name.chars().count() <= 24 {
            sheet.name_input.update(cx, |i, cx| i.set_text(name, cx));
            sheet.named = true;
        }
        if !draft.emails.is_empty() && draft.emails.len() <= 3 {
            sheet
                .invite_input
                .update(cx, |i, cx| i.set_text(draft.emails.join(", "), cx));
            self.open_access(window, cx);
        } else if draft.workspace.is_some() && sheet.organization_id == draft.workspace {
            self.submit(window, cx);
        }
        cx.notify();
    }

    pub(super) fn open_access(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let teams = self.destinations(cx);
        let Some(sheet) = self.sheet.as_mut() else {
            return;
        };
        if !matches!(sheet.phase, Phase::Pick) {
            return;
        }
        let Some(org) = destination(&teams, sheet.organization_id.as_deref()) else {
            return;
        };
        sheet.phase = Phase::Access {
            invalid_email: false,
        };
        sheet
            .invite_input
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx);
        self.ensure_team_members(org.id.clone(), cx);
        cx.notify();
    }

    pub(super) fn open_guide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.can_connect_existing(cx)
            && let Some(sheet) = self.sheet.as_mut()
            && matches!(sheet.phase, Phase::Pick)
        {
            sheet.phase = Phase::Guide { copied: false };
            sheet.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn adjacent(shape: ComputerShape, step: isize) -> ComputerShape {
        let order = ComputerShape::CLOUD_PICKER_ORDER;
        let index = order.iter().position(|s| *s == shape).unwrap_or_default();
        order[(index as isize + step).rem_euclid(order.len() as isize) as usize]
    }

    pub(super) fn step_shape(&mut self, step: isize, cx: &mut Context<Self>) {
        if let Some(sheet) = self.sheet.as_ref() {
            self.select_shape(Self::adjacent(sheet.shape, step), cx);
        }
    }

    pub(super) fn select_color(&mut self, color: u32, cx: &mut Context<Self>) {
        if let Some(sheet) = self.sheet.as_mut()
            && matches!(sheet.phase, Phase::Pick)
            && sheet.color != color
        {
            sheet.color = color;
            sheet.error = None;
            cx.notify();
        }
    }

    pub(super) fn select_windows(&mut self, windows: bool, cx: &mut Context<Self>) {
        if let Some(sheet) = self.sheet.as_mut()
            && matches!(sheet.phase, Phase::Pick)
            && sheet.windows != windows
        {
            sheet.windows = windows;
            sheet.error = None;
            cx.notify();
        }
    }

    pub(super) fn select_shape(&mut self, shape: ComputerShape, cx: &mut Context<Self>) {
        let (should_rename, input) = {
            let Some(sheet) = self.sheet.as_mut() else {
                return;
            };
            if !matches!(sheet.phase, Phase::Pick) || sheet.shape == shape {
                return;
            }
            sheet.shape = shape;
            sheet.swap_gen = sheet.swap_gen.wrapping_add(1);
            sheet.error = None;
            (!sheet.named, sheet.name_input.clone())
        };
        if should_rename {
            let nick = self.unique_default_name(shape, cx);
            input.update(cx, |i, cx| i.set_text(nick, cx));
        }
        cx.notify();
    }

    pub(super) fn focus_name_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.sheet.as_mut() else {
            return;
        };
        if !matches!(sheet.phase, Phase::Pick) {
            return;
        }
        let focus = sheet.name_input.read(cx).focus_handle(cx);
        if !focus.is_focused(window) {
            sheet.editing_name = true;
            focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn finish_edit_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sheet) = self.sheet.as_mut() else {
            return;
        };
        let input_focus = sheet.name_input.read(cx).focus_handle(cx);
        if sheet.editing_name || input_focus.is_focused(window) {
            sheet.editing_name = false;
            if input_focus.is_focused(window) {
                sheet.focus.focus(window, cx);
            }
            cx.notify();
        }
    }

    /// Teammates in `team_id` other than the signed-in account, sorted by label.
    pub(super) fn invitable_members(&self, team_id: &str, cx: &App) -> Vec<Member> {
        let my_account =
            crate::features::cloud::account::snapshot(cx).and_then(|snap| snap.account);
        let my_user_id = my_account.as_ref().map(|a| a.binding.user.as_str());
        let my_email = my_account.as_ref().map(|a| a.email.as_str());
        let mut list: Vec<Member> = self
            .team_members
            .get(team_id)
            .into_iter()
            .flatten()
            .filter(|m| {
                let same_id = my_user_id.is_some_and(|id| !id.is_empty() && id == m.user_id);
                let same_email = my_email.is_some_and(|email| {
                    m.email
                        .as_deref()
                        .is_some_and(|me| !email.is_empty() && me.eq_ignore_ascii_case(email))
                });
                !same_id && !same_email
            })
            .cloned()
            .collect();
        list.sort_by_key(|a| a.label().to_lowercase());
        list
    }

    pub(super) fn toggle_member(&mut self, user_id: String, cx: &mut Context<Self>) {
        if let Some(sheet) = self.sheet.as_mut()
            && matches!(sheet.phase, Phase::Access { .. })
        {
            if !sheet.invited_user_ids.remove(&user_id) {
                sheet.invited_user_ids.insert(user_id);
            }
            sheet.error = None;
            cx.notify();
        }
    }

    // Only the access page can commit recipients. A hidden input must
    // never grant access when the user creates a computer.
    pub(super) fn add_invite_email(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(sheet) = self.sheet.as_mut() else {
            return false;
        };
        let Phase::Access { invalid_email } = &mut sheet.phase else {
            return false;
        };
        let raw = sheet.invite_input.read(cx).text().to_owned();
        let emails: Vec<_> = raw
            .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
            .filter(|token| !token.is_empty())
            .map(str::to_lowercase)
            .collect();
        *invalid_email = emails.iter().any(|email| {
            !email.split_once('@').is_some_and(|(local, domain)| {
                !local.is_empty()
                    && !domain.contains('@')
                    && domain.contains('.')
                    && !domain.starts_with('.')
                    && !domain.ends_with('.')
            })
        });
        cx.notify();
        if *invalid_email {
            sheet
                .invite_input
                .read(cx)
                .focus_handle(cx)
                .focus(window, cx);
            return false;
        }
        for email in emails {
            if !sheet.invited_emails.contains(&email) {
                sheet.invited_emails.push(email);
            }
        }
        sheet.invite_input.update(cx, |i, cx| i.set_text("", cx));
        true
    }

    pub(super) fn remove_invite_email(&mut self, email: String, cx: &mut Context<Self>) {
        if let Some(sheet) = self.sheet.as_mut()
            && matches!(sheet.phase, Phase::Access { .. })
        {
            sheet.invited_emails.retain(|e| e != &email);
            cx.notify();
        }
    }

    fn expire_creation(&mut self, attempt: u64, cx: &mut Context<Self>) {
        self.catalog
            .update(cx, |c, cx| c.clear_creating(attempt, cx));
        if let Some(sheet) = self.sheet.as_mut().filter(|s| s.attempt == attempt) {
            sheet.phase = Phase::Pick;
            sheet.error = Some(tr("ade.newMachine.noSpaceAvailable").into());
            if sheet.minimized {
                sheet.minimized = false;
                self.present_on_dialog_layer(cx);
            }
            cx.notify();
        }
    }

    pub(super) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let organizations = self.destinations(cx);
        let Some(sheet) = self.sheet.as_mut() else {
            return;
        };
        if !matches!(sheet.phase, Phase::Pick) {
            return;
        }
        let raw_name = sheet.name_input.read(cx).text().to_owned();
        let name = match crate::platform::templates::require_project_name(&raw_name) {
            Ok(valid) => valid.to_owned(),
            Err(err) => {
                sheet.error = Some(err);
                cx.notify();
                return;
            }
        };
        let target_space = destination(&organizations, sheet.organization_id.as_deref())
            .map(|org| (org.id.clone(), sheet.windows && org.offers_windows));
        let Some((space_id, windows)) = target_space else {
            sheet.error = Some(tr("ade.newMachine.noSpaceAvailable").into());
            cx.notify();
            return;
        };
        let Some(client) = crate::features::cloud::services_client(cx) else {
            sheet.error = Some(tr("cloud.auth.signInRequired").into());
            cx.notify();
            return;
        };

        let op_key = format!("{space_id}\n{name}");
        if sheet.cloud_operation.as_ref().map(|(k, _)| k) != Some(&op_key) {
            sheet.cloud_operation = Some((op_key, uuid::Uuid::new_v4().to_string()));
        }
        let op_id = sheet
            .cloud_operation
            .as_ref()
            .map(|(_, id)| id.clone())
            .unwrap_or_default();

        let shape = sheet.shape;
        let color = sheet.color;
        let appearance = ComputerIdentity {
            name: None, shape, color, banner_color: None, banner: None,
        };
        let Some(creation) = cloud::current_memberships(cx).and_then(|store| {
            CreateProject::prepare(
                client,
                store,
                Destination::Selected(&space_id),
                &name,
                &op_id,
                Some(appearance),
            )
        }) else {
            sheet.error = Some(tr("ade.newMachine.noSpaceAvailable").into());
            cx.notify();
            return;
        };
        let attempt = sheet.attempt;
        let invited_user_ids: Vec<String> = sheet.invited_user_ids.iter().cloned().collect();
        let invited_emails = sheet.invited_emails.clone();
        let shared_count = Some(invited_user_ids.len());
        sheet.editing_name = false;
        sheet.error = None;
        sheet.phase = Phase::Booting {
            step: BootStep::GettingMachine,
            detail: BootDetail::CreatingRecord,
            project_id: None,
            connect_started: false,
            started_at: Instant::now(),
            name: name.clone(),
            shared_count,
            error: None,
        };
        let creating = CreatingCloudMachine {
            attempt,
            project_id: None,
            name: name.clone(),
            shape,
            color,
        };
        self.catalog
            .update(cx, |c, cx| c.set_creating(creating, cx));
        cx.notify();
        self.start_boot_ticker(attempt, window, cx);

        let scope = crate::features::cloud::account::broker_and_binding(cx).map(|(_, b)| b);
        let same_account = move |cx: &App| {
            scope.is_some()
                && scope == crate::features::cloud::account::broker_and_binding(cx).map(|(_, b)| b)
        };
        let destination = creation.scope();
        let create_task = cx.background_executor().spawn(async move { creation.create_private() });

        cx.spawn_in(window, async move |this, cx| {
            let project = match create_task.await {
                Ok(project) => project,
                Err(error) => {
                    let _ = this.update(cx, |s, cx| {
                        s.catalog.update(cx, |c, cx| c.clear_creating(attempt, cx));
                        if let Some(sheet) = s.sheet.as_mut()
                            && sheet.attempt == attempt
                        {
                            sheet.phase = Phase::Pick;
                            sheet.error = Some(create_error(&error));
                            if sheet.minimized {
                                sheet.minimized = false;
                                s.present_on_dialog_layer(cx);
                            } else if matches!(error, ServiceError::ProjectLimitReached)
                                && same_account(cx)
                                && cloud::active_organization(cx)
                                    .is_some_and(|org| org.id == space_id)
                            {
                                cx.emit(NewCloudMachineEvent::ProjectLimit(space_id.clone()));
                            }
                            cx.notify();
                        }
                    });
                    return;
                }
            };

            let project_id = project.id().to_owned();
            let identity = ComputerIdentity {
                name: Some(name.clone()),
                shape,
                color,
                banner_color: None,
                banner: None,
            };

            // Save local computer identity and record project_id while remaining
            // on Step 1 (Getting a machine) until the cloud VM is actually provisioned.
            let still_active = this
                .update(cx, |s, cx| {
                    if !same_account(cx) || !destination.current() {
                        s.expire_creation(attempt, cx);
                        return false;
                    }
                    // Completing the submitted access policy belongs to the original
                    // organization even if the visible dialog has been dismissed.
                    if !cloud::active_organization(cx).is_some_and(|org| org.id == space_id)
                        || s.sheet
                            .as_ref()
                            .is_none_or(|sheet| sheet.attempt != attempt)
                    {
                        return true;
                    }
                    s.sessions.update(cx, |sess, cx| {
                        sess.set_computer_identity_local(project_id.clone(), identity, cx);
                    });
                    s.catalog.update(cx, |c, cx| {
                        c.set_creating_project_id(attempt, project_id.clone(), cx);
                    });
                    if let Some(sheet) = s.sheet.as_mut()
                        && sheet.attempt == attempt
                    {
                        if let Phase::Booting {
                            detail,
                            project_id: slot,
                            ..
                        } = &mut sheet.phase
                        {
                            *slot = Some(project_id.clone());
                            *detail = BootDetail::ConfiguringAccess;
                        }
                        cx.notify();
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if !still_active {
                return;
            }

            // The system is fixed by the first start; then invite only the selected
            // collaborators to the confirmed private project.
            let access = cx.background_executor()
                .spawn(async move {
                    if windows {
                        project.run_windows()?;
                    }
                    project.invite_selected(&invited_user_ids, &invited_emails)
                })
                .await;

            // Refresh catalog & start Compute Plane provisioning; steps now track
            // real server `operation.phase` transitions via `observe_boot_connection`.
            let _ = this.update(cx, |s, cx| {
                if !same_account(cx) || !destination.current() {
                    s.expire_creation(attempt, cx);
                    return;
                }
                s.catalog.update(cx, |c, cx| c.ensure(true, true, cx));
                let Some(sheet) = s.sheet.as_mut().filter(|v| {
                    v.attempt == attempt
                        && cloud::active_organization(cx).is_some_and(|org| org.id == space_id)
                }) else {
                    if matches!(access, Ok(false))
                        && cloud::current_memberships(cx)
                            .is_some_and(|m| m.organizations().iter().any(|org| org.id == space_id))
                    {
                        cx.emit(NewCloudMachineEvent::BackgroundConnect(project_id));
                    }
                    return;
                };
                let Phase::Booting {
                    detail,
                    connect_started,
                    project_id: Some(id),
                    error,
                    shared_count,
                    ..
                } = &mut sheet.phase
                else {
                    return;
                };
                if *id != project_id {
                    return;
                }
                if let Err(ref failure) = access {
                    *shared_count = None;
                    *error = Some(create_error(failure));
                    cx.notify();
                    return;
                }
                if matches!(access, Ok(true)) {
                    *detail = BootDetail::Queueing;
                    // The project already exists. Retry only connects it; never replay invites.
                    *shared_count = None;
                    *error = Some(tr("native.billing.seatTitle").to_owned());
                    if sheet.minimized {
                        s.sheet = None;
                        s.catalog.update(cx, |c, cx| c.clear_creating(attempt, cx));
                    } else {
                        cx.emit(NewCloudMachineEvent::SeatReview(space_id.clone()));
                    }
                    cx.notify();
                    return;
                }
                *detail = BootDetail::Queueing;
                *connect_started = true;
                cx.emit(NewCloudMachineEvent::Connect {
                    project_id: project_id.clone(),
                });
                s.observe_boot_connection(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn start_boot_ticker(&self, attempt: u64, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            for _ in 0..600 {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_going = this
                    .update(cx, |s, cx| {
                        let active = s.sheet.as_ref().is_some_and(|sheet| {
                            sheet.attempt == attempt
                                && !sheet.minimized
                                && matches!(sheet.phase, Phase::Booting { error: None, .. })
                        });
                        if active {
                            cx.notify();
                        }
                        active
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn retry_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A failed privacy update must succeed before connecting. Replay the
        // same idempotent creation and verify its destination again.
        if let Some(sheet) = self.sheet.as_mut()
            && matches!(
                sheet.phase,
                Phase::Booting {
                    detail: BootDetail::ConfiguringAccess,
                    error: Some(_),
                    ..
                }
            )
            && sheet.cloud_operation.is_some()
        {
            sheet.phase = Phase::Pick;
            self.submit(window, cx);
            return;
        }
        let (project_id, attempt) = match self.sheet.as_mut() {
            Some(sheet) => match &mut sheet.phase {
                Phase::Booting {
                    project_id: Some(id),
                    step,
                    detail,
                    connect_started,
                    started_at,
                    error,
                    ..
                } => {
                    *step = BootStep::GettingMachine;
                    *detail = BootDetail::Queueing;
                    *connect_started = true;
                    *started_at = Instant::now();
                    *error = None;
                    (id.clone(), sheet.attempt)
                }
                _ => return,
            },
            None => return,
        };
        self.start_boot_ticker(attempt, window, cx);
        cx.emit(NewCloudMachineEvent::Connect { project_id });
        cx.notify();
    }

    fn observe_boot_connection(&mut self, cx: &mut Context<Self>) {
        let project_id = match self.sheet.as_ref().map(|s| &s.phase) {
            Some(Phase::Booting {
                connect_started: true,
                project_id: Some(id),
                ..
            }) => id.clone(),
            _ => return,
        };
        let state = self.launcher.read(cx).cloud_state(&project_id);
        let stage = self.launcher.read(cx).cloud_boot_stage(&project_id);
        match state {
            CloudConnectionState::Live => {
                let (minimized, attempt) = self
                    .sheet
                    .as_ref()
                    .map(|s| (s.minimized, s.attempt))
                    .unwrap_or((false, 0));
                self.sheet = None;
                self.catalog
                    .update(cx, |c, cx| c.clear_creating(attempt, cx));
                if !minimized {
                    self.close_on_dialog_layer(cx);
                }
                cx.emit(NewCloudMachineEvent::Ready {
                    project_id,
                    switch_on_ready: !minimized,
                });
                cx.notify();
            }
            CloudConnectionState::Failed(failure) => {
                let reason = failure.message;
                let (minimized, attempt) = self
                    .sheet
                    .as_ref()
                    .map(|s| (s.minimized, s.attempt))
                    .unwrap_or((false, 0));
                if minimized {
                    self.sheet = None;
                    self.catalog
                        .update(cx, |c, cx| c.clear_creating(attempt, cx));
                } else if let Some(sheet) = self.sheet.as_mut()
                    && let Phase::Booting { error, .. } = &mut sheet.phase
                {
                    *error = Some(if reason.trim().is_empty() {
                        tr("cloud.message.connection-unreachable").into()
                    } else {
                        reason
                    });
                }
                cx.notify();
            }
            CloudConnectionState::Cold | CloudConnectionState::Connecting { .. } => {
                if let Some(stage) = stage
                    && let Some(sheet) = self.sheet.as_mut()
                    && let Phase::Booting {
                        step,
                        detail,
                        error: None,
                        ..
                    } = &mut sheet.phase
                {
                    let (next_step, next_detail) = step_for_boot_stage(stage);
                    let mut changed = false;
                    if next_step.rank() > step.rank() {
                        *step = next_step;
                        *detail = next_detail;
                        changed = true;
                    } else if next_step == *step && next_detail.rank() > detail.rank() {
                        *detail = next_detail;
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                }
            }
        }
    }
}

fn random_u64(salt: u64) -> u64 {
    getrandom::u64().unwrap_or_else(|_| {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        nanos
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(salt)
    })
}

/// Picks a random retro silhouette and color for the "New cloud machine"
/// sheet so every open feels like a fresh surprise:
/// - Prefers silhouettes not yet claimed by existing cloud machines (falling
///   back to all 11 retro silhouettes once every shape is owned).
/// - Prefers vibrant palette colors (`COMPUTER_COLORS[1..]`, keeping `This Mac`'s
///   neutral Slate distinct) not yet claimed by existing cloud machines (falling
///   back to all 8 colors once exhausted).
/// - Avoids repeating the immediately preceding roll when reopening the sheet.
fn pick_random_appearance(
    used_shapes: &HashSet<ComputerShape>,
    used_colors: &HashSet<u32>,
    last: Option<(ComputerShape, u32)>,
    shape_roll: u64,
    color_roll: u64,
) -> (ComputerShape, u32) {
    let last_shape = last.map(|(s, _)| s);
    let last_color = last.map(|(_, c)| c);

    let mut shape_pool: Vec<ComputerShape> = ComputerShape::CLOUD_PICKER_ORDER
        .iter()
        .copied()
        .filter(|s| !used_shapes.contains(s) && Some(*s) != last_shape)
        .collect();
    if shape_pool.is_empty() {
        shape_pool = ComputerShape::CLOUD_PICKER_ORDER
            .iter()
            .copied()
            .filter(|s| !used_shapes.contains(s))
            .collect();
    }
    if shape_pool.is_empty() {
        shape_pool = ComputerShape::CLOUD_PICKER_ORDER
            .iter()
            .copied()
            .filter(|s| Some(*s) != last_shape)
            .collect();
    }
    if shape_pool.is_empty() {
        shape_pool = ComputerShape::CLOUD_PICKER_ORDER.to_vec();
    }
    let shape = shape_pool[(shape_roll as usize) % shape_pool.len()];

    let vibrant_colors = &crate::ui::components::COMPUTER_COLORS[1..];
    let all_colors = &crate::ui::components::COMPUTER_COLORS;
    let mut color_pool: Vec<u32> = vibrant_colors
        .iter()
        .copied()
        .filter(|c| !used_colors.contains(c) && Some(*c) != last_color)
        .collect();
    if color_pool.is_empty() {
        color_pool = vibrant_colors
            .iter()
            .copied()
            .filter(|c| !used_colors.contains(c))
            .collect();
    }
    if color_pool.is_empty() {
        color_pool = all_colors
            .iter()
            .copied()
            .filter(|c| Some(*c) != last_color)
            .collect();
    }
    if color_pool.is_empty() {
        color_pool = all_colors.to_vec();
    }
    let color = color_pool[(color_roll as usize) % color_pool.len()];

    (shape, color)
}

fn create_error(error: &ServiceError) -> String {
    match error {
        ServiceError::Status(401) => tr("cloud.auth.signInRequired").into(),
        ServiceError::ProjectLimitReached => tr("cloud.catalog.projectLimitReached").into(),
        ServiceError::Status(403) => tr("cloud.initialize.permissionDenied").into(),
        ServiceError::Unavailable => tr("cloud.message.connection-unreachable").into(),
        _ => tr("cloud.catalog.createFailed").into(),
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/workbench/unit/po_app/app/agent_bench/new_machine/mod.rs"]
mod unit_tests;
