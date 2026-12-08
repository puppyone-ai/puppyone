//! "Create a project" (`OnboardingProjectEntryDialog`): a name, prefilled,
//! who can open it, and where it is kept, which follows: this computer and
//! all my devices keep a folder here (prefilled with the built-in
//! `Documents/PuppyOne` folder), the latter opened to my other computers; a
//! team's project is an empty Cloud project in that team's space. The
//! default path is a single Create. A new folder starts with the built-in
//! Getting started guide in the app's language, which opens first
//! (`project-catalog.mjs`). A local project is made under an operation the
//! dialog keeps for that name and place (`requestRef`), so a retry is the
//! same creation, never a second project.
use super::*;
use crate::{
    platform::templates::{
        self, builtin,
        initialization::{Initializer, Request},
    },
    ui::{
        components::{Dialog, Icon, Switch},
        form_input::{InputEvent, TextInput},
    },
    workspace::cloud::sandbox::SandboxSettings,
};
use std::path::Path;

/// `PROJECT_NAME_MAX_LENGTH`.
const NAME_MAX: usize = templates::NAME_MAX;
/// `DEFAULT_PROJECTS_FOLDER_NAME`, under the user's Documents folder.
const DEFAULT_FOLDER: &str = "PuppyOne";

/// Where a new project goes: its name and the folder it goes in.
pub(in crate::app) struct Destination {
    pub(in crate::app) name: Entity<TextInput>,
    pub(in crate::app) location: Option<PathBuf>,
    pub(in crate::app) choosing: bool,
    /// `(place and name, operation)` of the local creation: a retry of
    /// the same name in the same place repeats its operation.
    pub(in crate::app) operation: Option<(String, String)>,
}
impl Destination {
    /// The operation that makes `name` in `location`.
    pub(in crate::app) fn operation(&mut self, location: &Path, name: &str) -> String {
        operation(&mut self.operation, &location.to_string_lossy(), name)
    }
}
pub(in crate::app) struct CreateProject {
    pub(in crate::app) destination: Destination,
    pub(in crate::app) error: Option<String>,
    pub(in crate::app) audience: Audience,
    /// The team chosen among several; the first one otherwise.
    pub(in crate::app) team: Option<String>,
    /// `cloudOperationRef`: `(space and name, operation)`; a retry of the
    /// same project repeats its operation, so the Cloud makes it once.
    pub(in crate::app) cloud_operation: Option<(String, String)>,
    pub(in crate::app) submitting: bool,
    /// The hidden settings under a Cloud project's space are shown.
    pub(in crate::app) advanced_open: bool,
    /// The project's Cloud Computer comes with a desktop and its screen.
    pub(in crate::app) cloud_desktop: bool,
    /// Computer Mode's "Create a computer" (`ComputerModeEntryDialog`):
    /// where it runs instead of who can open it; one made on this computer
    /// becomes one of its computers.
    pub(in crate::app) computer: bool,
    /// Started from a CloudMachine's own New project tile: where it goes already
    /// follows from that CloudMachine, so the dialog asks for nothing but the name
    /// (and, on this computer, shows the folder picked first).
    pub(in crate::app) scoped: bool,
}

/// Who can open the new project: the Homepage's three audiences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum Audience {
    Local,
    Devices,
    Team,
}
impl Audience {
    fn label(self) -> &'static str {
        match self {
            Self::Local => "onboarding.entry.create.audience.local",
            Self::Devices => "onboarding.entry.create.audience.devices",
            Self::Team => "onboarding.entry.create.audience.team",
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Devices => "devices",
            Self::Team => "team",
        }
    }
}
/// The audiences offered: this computer always; my devices when this
/// window can open the folder to them; a team when one can take projects.
pub(in crate::app) fn audiences(devices: bool, teams: usize) -> Vec<Audience> {
    let mut list = vec![Audience::Local];
    if devices {
        list.push(Audience::Devices);
    }
    if teams > 0 {
        list.push(Audience::Team);
    }
    list
}
/// The team spaces a project can start in, `(id, name)`.
pub(in crate::app) fn creatable_teams(
    spaces: &[crate::workspace::cloud::machines::CloudMachine],
) -> Vec<(String, String)> {
    spaces
        .iter()
        .filter(|s| s.can_create_projects)
        .map(|s| (s.id.clone(), s.name.clone()))
        .collect()
}
/// The creation's operation: the same for the same space and name, a new
/// one otherwise.
fn operation(current: &mut Option<(String, String)>, space: &str, name: &str) -> String {
    let attempt = format!("{space}\n{name}");
    if current.as_ref().map(|(a, _)| a) != Some(&attempt) {
        *current = Some((attempt, uuid::Uuid::new_v4().to_string()));
    }
    current
        .as_ref()
        .map(|(_, id)| id.clone())
        .unwrap_or_default()
}
/// What stopped a Cloud project's creation.
enum CloudCreateError {
    /// The project was not made.
    Project(crate::workspace::cloud::services::Error),
    /// The project was made; its Cloud Computer choice was not saved.
    Computer,
}
/// What the server's answer means to the person creating it.
fn create_error(error: &crate::workspace::cloud::services::Error) -> String {
    use crate::workspace::cloud::services::Error;
    match error {
        Error::Status(401) => tr("cloud.auth.signInRequired").into(),
        Error::ProjectLimitReached => tr("cloud.catalog.projectLimitReached").into(),
        Error::Status(403) => tr("cloud.initialize.permissionDenied").into(),
        Error::Unavailable => tr("cloud.message.connection-unreachable").into(),
        _ => tr("cloud.catalog.createFailed").into(),
    }
}

/// `requireProjectName`.
fn validate_name(value: &str) -> Result<&str, String> {
    templates::require_project_name(value)
}
/// The destination owner. Each test window owns and removes its own temporary
/// Documents tree and initialization journal; tests never consult HOME or
/// mutate process-wide environment.
pub(super) struct ProjectLocations {
    documents: Option<PathBuf>,
    initializer: std::sync::Arc<Initializer>,
    #[cfg(test)]
    _fixture: tempfile::TempDir,
}
impl ProjectLocations {
    pub(super) fn new() -> Self {
        #[cfg(test)]
        {
            let fixture = tempfile::tempdir().expect("isolated project locations");
            Self {
                documents: Some(fixture.path().join("Documents")),
                initializer: std::sync::Arc::new(Initializer::new(Some(
                    fixture.path().join("project-initialization"),
                ))),
                _fixture: fixture,
            }
        }
        #[cfg(not(test))]
        {
            Self {
                documents: crate::platform::paths::documents_dir(),
                initializer: templates::initialization::shared(),
            }
        }
    }
    /// `Documents/PuppyOne`, created if missing.
    pub(super) fn default_location(&self) -> Option<PathBuf> {
        let folder = self.documents.as_ref()?.join(DEFAULT_FOLDER);
        std::fs::create_dir_all(&folder).ok()?;
        crate::platform::paths::canonical_user_path(&folder).ok()
    }
    /// Where new projects are made (`project-initialization-service`).
    pub(super) fn initializer(&self) -> std::sync::Arc<Initializer> {
        self.initializer.clone()
    }
}
/// `createProject` with Getting started under `operation`: the project
/// folder, made whole, and the document it opens on.
fn create_folder(
    initializer: &Initializer,
    parent: &Path,
    name: &str,
    locale: &str,
    operation: &str,
) -> Result<(PathBuf, Option<String>), String> {
    let plan = builtin::getting_started(locale, builtin::GETTING_STARTED_VERSION)?;
    let source = format!(
        "builtin:{}@{}",
        builtin::GETTING_STARTED,
        builtin::GETTING_STARTED_VERSION
    );
    let receipt = initializer.create(Request {
        parent,
        name,
        operation_id: operation,
        plan: &plan,
        template: Some(&source),
        number_if_taken: false,
    })?;
    Ok((receipt.path, receipt.initial_open_path))
}

impl Homepage {
    /// The project name field, `text` selected for replacing.
    pub(in crate::app) fn project_name_input(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
        submit: fn(&mut Self, &mut Window, &mut Context<Self>),
    ) -> Entity<TextInput> {
        let name = cx.new(|cx| {
            let mut input = TextInput::new("", false, NAME_MAX, window, cx);
            input.submit_on_enter = true;
            input.appearance = false;
            input.prompt_text = Some((theme::ty().ui.control, 18.));
            input.set_text(text, cx);
            input
        });
        cx.subscribe_in(&name, window, move |s, _, event, w, cx| {
            if matches!(event, InputEvent::Submit) {
                submit(s, w, cx)
            }
        })
        .detach();
        name
    }
    /// `openCreate`: the dialog with a fresh name in the default folder.
    pub(in crate::app) fn begin_create_project(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let suffix = format!("{:04X}", rand_suffix());
        let computer = crate::features::flags::computer_mode_enabled(&self.preferences, cx);
        let name = self.project_name_input(
            format!(
                "{} {suffix}",
                tr(if computer {
                    "onboarding.computerMode.dialog.defaultName"
                } else {
                    "onboarding.entry.create.defaultName"
                })
            ),
            window,
            cx,
            Self::submit_create_project,
        );
        // Default to the active CloudMachine tab when it accepts new projects, else
        // this computer (or Cloud in Computer Mode when available).
        let active_team = match &self.active_group {
            Some(groups::GroupId::Space(id))
                if self.creatable_teams(cx).iter().any(|(tid, _)| tid == id) =>
            {
                Some(id.clone())
            }
            _ => None,
        };
        let (audience, team) = if let Some(team_id) = active_team {
            (Audience::Team, Some(team_id))
        } else if computer && !self.creatable_teams(cx).is_empty() {
            (Audience::Team, None)
        } else {
            (Audience::Local, None)
        };
        name.read(cx).focus_handle(cx).focus(window, cx);
        self.create = Some(CreateProject {
            destination: Destination {
                name,
                location: self.project_locations.default_location(),
                choosing: false,
                operation: None,
            },
            error: None,
            audience,
            team,
            cloud_operation: None,
            submitting: false,
            advanced_open: false,
            // A Cloud computer comes with its desktop and screen.
            cloud_desktop: computer,
            computer,
            scoped: false,
        });
        self.open_dialog(DialogKey::CreateProject, cx);
        cx.notify();
    }
    /// New project from a CloudMachine's dashed tile.
    /// - In a Cloud CloudMachine: asks only for the name, created directly in that CloudMachine.
    /// - On this computer: opens the create dialog immediately, prefilled with
    ///   the default `Documents/PuppyOne` folder (changeable inline), without
    ///   asking local vs Cloud, and with detected local Agents / Open folder /
    ///   Import right inside the creation flow.
    pub(in crate::app) fn begin_new_project_in(
        &mut self,
        group: groups::GroupId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.create.is_some()
            || crate::features::flags::computer_mode_enabled(&self.preferences, cx)
        {
            return self.begin_create_project(window, cx);
        }
        self.begin_create_project(window, cx);
        if let Some(create) = self.create.as_mut() {
            match group {
                groups::GroupId::Space(space) => {
                    create.audience = Audience::Team;
                    create.team = Some(space);
                }
                _ => {
                    create.audience = Audience::Local;
                    create.team = None;
                }
            }
            create.scoped = true;
        }
        cx.notify();
    }
    /// The destination of the entry dialog on top.
    pub(in crate::app) fn destination(&mut self, cx: &App) -> Option<&mut Destination> {
        match self.top_dialog(cx)? {
            DialogKey::CreateProject => self.create.as_mut().map(|c| &mut c.destination),
            DialogKey::AgentStart => self.agent_start.as_mut().map(|s| &mut s.destination),
            DialogKey::TemplateImport => self.template.as_mut().map(|t| &mut t.destination),
            _ => None,
        }
    }
    fn set_destination_error(&mut self, error: Option<String>, cx: &App) {
        match self.top_dialog(cx) {
            Some(DialogKey::CreateProject) => {
                if let Some(create) = self.create.as_mut() {
                    create.error = error
                }
            }
            Some(DialogKey::AgentStart) => {
                if let Some(start) = self.agent_start.as_mut() {
                    start.error = error
                }
            }
            Some(DialogKey::TemplateImport) => {
                if let Some(import) = self.template.as_mut() {
                    import.error = error
                }
            }
            _ => {}
        }
    }
    pub(in crate::app) fn close_create_project(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.create.as_ref().is_some_and(|c| c.submitting) {
            return;
        }
        self.create = None;
        if self.close_dialog(DialogKey::CreateProject, cx) {
            self.window_focus.focus(window, cx);
            cx.notify();
        }
    }
    /// Browse for another parent folder.
    pub(in crate::app) fn choose_project_location(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(destination) = self.destination(cx) else {
            return;
        };
        if destination.choosing {
            return;
        }
        destination.choosing = true;
        self.set_destination_error(None, cx);
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr("onboarding.entry.create.locationLabel").into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = prompt.await;
            let _ = this.update(cx, |s, cx| {
                let mut error = None;
                if let Some(destination) = s.destination(cx) {
                    destination.choosing = false;
                    match result {
                        Ok(Ok(Some(paths))) => {
                            if let Some(path) = paths.into_iter().next() {
                                destination.location = Some(
                                    crate::platform::paths::canonical_user_path_or_self(&path),
                                );
                            }
                        }
                        Ok(Err(e)) => error = Some(e.to_string()),
                        Err(e) => error = Some(e.to_string()),
                        _ => {}
                    }
                }
                if error.is_some() {
                    s.set_destination_error(error, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    /// The teams this account can start a project in.
    pub(in crate::app) fn creatable_teams(&self, cx: &App) -> Vec<(String, String)> {
        if !crate::features::cloud::account::has_account(cx)
            || !crate::features::flags::cloud_enabled(&self.preferences, cx)
        {
            return vec![];
        }
        creatable_teams(self.spaces.read(cx).machines())
    }
    /// The audiences the dialog offers now.
    pub(in crate::app) fn create_audiences(&self, cx: &App) -> Vec<Audience> {
        audiences(self.local_share, self.creatable_teams(cx).len())
    }
    pub(in crate::app) fn choose_create_audience(
        &mut self,
        audience: Audience,
        team: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(create) = self.create.as_mut().filter(|c| !c.submitting) {
            create.audience = audience;
            if team.is_some() {
                create.team = team;
            }
            create.error = None;
            self.menu = None;
            cx.notify();
        }
    }
    /// Show or hide the settings under a Cloud project's space.
    pub(in crate::app) fn toggle_create_advanced(&mut self, cx: &mut Context<Self>) {
        if let Some(create) = self.create.as_mut() {
            create.advanced_open = !create.advanced_open;
            cx.notify();
        }
    }
    pub(in crate::app) fn choose_cloud_desktop(&mut self, on: bool, cx: &mut Context<Self>) {
        if let Some(create) = self.create.as_mut().filter(|c| !c.submitting) {
            create.cloud_desktop = on;
            create.error = None;
            cx.notify();
        }
    }
    /// Every Cloud Computer now ships with the unified desktop-ready image and
    /// lazy-start screen, so project creation no longer offers a separate
    /// desktop-profile toggle.
    fn cloud_computer_offered(&self, _cx: &App) -> bool {
        false
    }
    /// The team the dialog would create in, when it is one of the teams.
    fn create_team(&self, cx: &App) -> Option<(String, String)> {
        let create = self.create.as_ref()?;
        let teams = self.creatable_teams(cx);
        create
            .team
            .as_ref()
            .and_then(|id| teams.iter().find(|(t, _)| t == id).cloned())
            .or_else(|| teams.into_iter().next())
    }
    pub(in crate::app) fn submit_create_project(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let team = self.create_team(cx);
        let offered = self.cloud_computer_offered(cx);
        let initializer = self.project_locations.initializer();
        let Some(create) = self.create.as_mut() else {
            return;
        };
        if create.destination.choosing || create.submitting {
            return;
        }
        let value = create.destination.name.read(cx).text().to_owned();
        if create.audience == Audience::Team {
            let name = match validate_name(&value) {
                Ok(name) => name.to_owned(),
                Err(error) => {
                    create.error = Some(error);
                    cx.notify();
                    return;
                }
            };
            let Some((space, _)) = team else {
                return;
            };
            let Some(client) = crate::features::cloud::services_client(cx) else {
                create.error = Some(tr("cloud.auth.signInRequired").into());
                cx.notify();
                return;
            };
            let id = operation(&mut create.cloud_operation, &space, &name);
            let desktop = offered && create.cloud_desktop;
            create.submitting = true;
            create.error = None;
            // The desktop choice is saved before the project first opens:
            // its first Cloud Computer is the one that gets it. A retry
            // repeats the operation, so the Cloud hands back the same project.
            let task = cx.background_executor().spawn(async move {
                let project = client
                    .create_project(&name, &space, &id)
                    .map_err(CloudCreateError::Project)?;
                if desktop {
                    let choice = SandboxSettings {
                        desktop: Some(true),
                        ..Default::default()
                    };
                    client
                        .update_project_sandbox(&project.id, &choice)
                        .map_err(|_| CloudCreateError::Computer)?;
                }
                Ok(project)
            });
            cx.spawn_in(window, async move |this, cx| {
                let result = task.await;
                let _ = this.update_in(cx, |s, w, cx| {
                    let Some(create) = s.create.as_mut() else {
                        return;
                    };
                    create.submitting = false;
                    match result {
                        // An empty Cloud project, opened at once like any other.
                        Ok(project) => {
                            s.create = None;
                            s.close_dialog(DialogKey::CreateProject, cx);
                            s.catalog.update(cx, |c, cx| c.ensure(true, true, cx));
                            s.window_focus.focus(w, cx);
                            cx.emit(HomeEvent::OpenCloud(project.id));
                        }
                        Err(CloudCreateError::Project(error)) => {
                            create.error = Some(create_error(&error))
                        }
                        Err(CloudCreateError::Computer) => {
                            create.error = Some(tr("cloud.settings.computer.failed").into());
                            s.catalog.update(cx, |c, cx| c.ensure(true, true, cx));
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
            cx.notify();
            return;
        }
        let Some(location) = create.destination.location.clone() else {
            return;
        };
        let devices = create.audience == Audience::Devices;
        let computer = create.computer;
        let created = validate_name(&value).and_then(|name| {
            let id = create.destination.operation(&location, name);
            let locale = crate::localization::current_code();
            create_folder(&initializer, &location, name, &locale, &id)
                .map(|(path, open)| (path, open, name.to_owned()))
        });
        match created {
            Ok((path, open, name)) => {
                self.create = None;
                self.close_dialog(DialogKey::CreateProject, cx);
                // `registerComputer`: the new folder is one of this
                // computer's computers, running.
                if computer {
                    crate::features::computer_mode::global(&self.preferences, cx)
                        .update(cx, |c, cx| c.register(&path, Some(&name), cx));
                }
                self.open_created_project(path.clone(), open.map(PathBuf::from), false, cx);
                // Offered from this window, as the folder it now shows.
                if devices {
                    cx.emit(HomeEvent::ShareFolder { path });
                }
            }
            Err(error) => {
                create.error = Some(error);
                cx.notify();
            }
        }
    }
    /// A project just created opens here — or, when `new_window`, in a
    /// window of its own — on its first document.
    pub(in crate::app) fn open_created_project(
        &mut self,
        path: PathBuf,
        open: Option<PathBuf>,
        new_window: bool,
        cx: &mut Context<Self>,
    ) {
        cx.emit(HomeEvent::OpenCreated {
            path,
            open,
            new_window,
        });
    }
    /// `.onboarding-entry-create-fields`: the name, and the folder it goes in.
    pub(in crate::app) fn destination_fields(
        &self,
        destination: &Destination,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        v_flex()
            .gap(px(18.))
            .child(self.name_field(destination, locked, cx))
            .child(self.location_field(
                destination,
                locked,
                "onboarding.entry.create.locationLabel",
                cx,
            ))
    }
    /// `.onboarding-entry-create-label`.
    fn field_label(&self, text: &'static str, cx: &App) -> Div {
        let t = cx.palette();
        div()
            .text_size(px(theme::ty().ui.body))
            .line_height(px(18.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(t.text)
            .child(tr(text))
    }
    /// `.onboarding-entry-create-input` / `.onboarding-entry-location-picker`.
    fn field_box(&self, locked: bool, cx: &App) -> Div {
        let t = cx.palette();
        h_flex()
            .w_full()
            .h(px(theme::control()))
            .border_1()
            .border_color(t.border_strong)
            .rounded(px(8.))
            .bg(t.input)
            .text_size(px(theme::ty().ui.body))
            .when(locked, |d| d.opacity(0.58))
    }
    pub(in crate::app::home) fn name_field(
        &self,
        destination: &Destination,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        self.labelled_name_field(destination, locked, "onboarding.entry.create.nameLabel", cx)
    }
    fn labelled_name_field(
        &self,
        destination: &Destination,
        locked: bool,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = cx.palette();
        v_flex()
            .gap(px(8.))
            .child(self.field_label(label, cx))
            .child(
                self.field_box(locked, cx).px(px(8.)).child(
                    div()
                        .w_full()
                        .text_color(t.text)
                        .child(destination.name.clone()),
                ),
            )
    }
    pub(in crate::app::home) fn location_field(
        &self,
        destination: &Destination,
        locked: bool,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = cx.palette();
        let ty = theme::ty();
        let location = destination
            .location
            .as_ref()
            .map(|path| path.display().to_string());
        v_flex()
            .gap(px(8.))
            .child(self.field_label(label, cx))
            .child(
                self.field_box(locked, cx)
                    .id("create-project-location")
                    .px(px(11.))
                    .gap(px(10.))
                    .when(!destination.choosing && !locked, |d| {
                        d.cursor(theme::clickable_cursor())
                            .on_click(cx.listener(|s, _, w, cx| s.choose_project_location(w, cx)))
                    })
                    .child(
                        Icon::product(crate::ui::components::ProductIcon::Folder)
                            .with_size(px(17.))
                            .stroke(1.8)
                            .color(t.muted),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(if location.is_some() { t.text } else { t.subtle })
                            .child(location.unwrap_or_else(|| {
                                tr("onboarding.entry.create.locationPlaceholder").into()
                            })),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(ty.ui.meta))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.muted)
                            .child(tr(if destination.choosing {
                                "onboarding.entry.create.browsing"
                            } else if destination.location.is_some() {
                                "onboarding.entry.create.change"
                            } else {
                                "onboarding.entry.create.browse"
                            })),
                    ),
            )
    }
    /// `.onboarding-entry-location-picker.is-fixed`: a place that follows
    /// from the audience, shown, not chosen.
    fn cloud_location(&self, cx: &App) -> Div {
        let t = cx.palette();
        v_flex()
            .gap(px(8.))
            .child(self.field_label("onboarding.entry.create.storedLabel", cx))
            .child(
                h_flex()
                    .id("create-project-stored-cloud")
                    .debug_selector(|| "create-project-stored-cloud".into())
                    .gap(px(8.))
                    .text_size(px(theme::ty().ui.body))
                    .text_color(t.text)
                    .child(
                        Icon::product(crate::ui::components::ProductIcon::Cloud)
                            .with_size(px(17.))
                            .stroke(1.8)
                            .color(t.muted),
                    )
                    .child(tr("onboarding.entry.create.stored.cloud")),
            )
    }
    /// `.onboarding-entry-choice-field`: plain choices, a dot and words.
    fn audience_choices(&self, create: &CreateProject, cx: &mut Context<Self>) -> Div {
        let t = cx.palette();
        let ty = theme::ty();
        let teams = self.creatable_teams(cx);
        let team = self.create_team(cx);
        let locked = create.submitting;
        let label = self.field_label("onboarding.entry.create.audienceLabel", cx);
        let choices: Vec<_> = self
            .create_audiences(cx)
            .into_iter()
            .map(|option| {
                let checked = create.audience == option;
                // A native radio in the text's own colour.
                let dot = div()
                    .size(px(14.))
                    .flex_shrink_0()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .map(|d| {
                        if checked {
                            d.bg(t.text)
                                .child(div().size(px(6.)).rounded_full().bg(t.text_inverse))
                        } else {
                            d.border_1().border_color(t.border_strong).bg(t.input)
                        }
                    });
                let selector = (option == Audience::Team && teams.len() > 1)
                    .then(|| self.create_team_selector(teams.clone(), team.clone(), locked, cx));
                h_flex()
                    .id(SharedString::from(format!(
                        "create-audience-{}",
                        option.key()
                    )))
                    .debug_selector(move || format!("create-audience:{}", option.key()))
                    .min_w_0()
                    .gap(px(8.))
                    .text_size(px(ty.ui.body))
                    .line_height(px(20.))
                    .text_color(if checked { t.text } else { t.muted })
                    .when(!locked, |d| {
                        d.cursor(theme::clickable_cursor())
                            .hover(|d| d.text_color(t.text))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.choose_create_audience(option, None, cx)
                            }))
                    })
                    .child(dot)
                    .child(div().flex_none().child(tr(option.label())))
                    .children(selector)
            })
            .collect();
        v_flex()
            .gap(px(8.))
            .child(label)
            .child(v_flex().gap(px(6.)).children(choices))
    }
    /// `.onboarding-entry-team-select`: which team, when there are several.
    fn create_team_selector(
        &self,
        teams: Vec<(String, String)>,
        chosen: Option<(String, String)>,
        locked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let open = self.menu == Some(HomeMenu::CreateTeam) && !locked;
        let (chosen, name) = chosen.unwrap_or_default();
        let host = self.weak.clone();
        let trigger = Button::new("create-team-selector")
            .variant(ButtonVariant::Ghost)
            .label(name)
            .trailing(Icon::new("chevron-down").with_size(px(11.)).stroke(1.85))
            .accessibility_label(tr("onboarding.sharing.selectTeam"))
            .disabled(locked)
            .h(px(22.))
            .px(px(4.))
            .max_w(px(180.))
            .text_size(px(theme::ty().ui.meta))
            .text_color(t.subtle);
        PopoverMenu::new("create-team-selector-menu")
            .anchor(Anchor::TopLeft)
            .offset(px(theme::metric::MENU_PADDING))
            .open(open)
            .on_open_change(move |opened, _, cx| {
                let _ = host.update(cx, |s, cx| {
                    let is = s.menu == Some(HomeMenu::CreateTeam);
                    if *opened != is {
                        s.menu = opened.then_some(HomeMenu::CreateTeam);
                        cx.notify();
                    }
                });
            })
            .trigger(trigger)
            .menu({
                let host = self.weak.clone();
                move |surface, _, _| {
                    surface.items(teams.iter().map(|(id, name)| {
                        let host = host.clone();
                        let id = id.clone();
                        super::projects::checked_item(MenuItem::new(name.clone()), id == chosen)
                            .on_click(move |_, cx| {
                                let _ = host.update(cx, |s, cx| {
                                    s.choose_create_audience(Audience::Team, Some(id.clone()), cx)
                                });
                            })
                    }))
                }
            })
            .into_any_element()
    }
    /// Hidden settings under a Cloud project's space: what its Cloud
    /// Computer comes with. A computer's Profile is fixed when it is first
    /// created, so a desktop is chosen here, before the project opens.
    fn create_advanced(&self, create: &CreateProject, cx: &mut Context<Self>) -> Div {
        let t = cx.palette();
        let ty = theme::ty();
        let open = create.advanced_open;
        let host = self.weak.clone();
        let summary = h_flex()
            .id("create-project-advanced")
            .debug_selector(|| "create-project-advanced".into())
            .gap(px(4.))
            .text_size(px(ty.ui.meta))
            .line_height(px(18.))
            .text_color(t.muted)
            .cursor(theme::clickable_cursor())
            .hover(|d| d.text_color(t.text))
            .on_click(cx.listener(|s, _, _, cx| s.toggle_create_advanced(cx)))
            .child(if open { "▾" } else { "▸" })
            .child(tr("native.create.advanced"));
        let desktop = h_flex()
            .debug_selector(|| "create-project-cloud-desktop".into())
            .gap(px(12.))
            .items_center()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(ty.ui.body))
                            .line_height(px(18.))
                            .text_color(t.text)
                            .child(tr("native.create.cloudDesktop")),
                    )
                    .child(
                        div()
                            .text_size(px(ty.ui.meta))
                            .line_height(px(16.))
                            .text_color(t.muted)
                            .child(tr("native.create.cloudDesktopHelp")),
                    ),
            )
            .child(
                Switch::new(
                    "create-project-cloud-desktop",
                    tr("native.create.cloudDesktop"),
                )
                .checked(create.cloud_desktop)
                .disabled(create.submitting)
                .on_change(move |on, _, cx| {
                    let _ = host.update(cx, |s, cx| s.choose_cloud_desktop(on, cx));
                }),
            );
        v_flex()
            .gap(px(10.))
            .child(summary)
            .when(open, |d| d.child(desktop))
    }
    /// The scoped local dialog's footer start: the other ways in, quiet text
    /// on the same row as Cancel / Create — open a folder, import, and (only
    /// with the Experimental switch) start with a detected Agent.
    fn scoped_footer_links(&self, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::base::Selectable as _;
        let t = cx.palette();
        let link = |id: &'static str, icon: Icon, label: &'static str| {
            Button::new(id)
                .debug_selector(move || id.into())
                .variant(ButtonVariant::Ghost)
                .icon(icon.small().stroke(1.75))
                .label(tr(label))
                .text_size(px(theme::ty().ui.meta))
                .px(px(6.))
                .disabled(busy)
        };
        let agents = if self
            .preferences
            .read(cx)
            .state
            .experimental
            .start_with_agent
        {
            self.visible_local_agents(cx)
        } else {
            vec![]
        };
        let agent_menu = (!agents.is_empty()).then(|| {
            let open = self.menu == Some(HomeMenu::CreateAgent) && !busy;
            let host = self.weak.clone();
            let opened = host.clone();
            let label = tr("home.create.startWithAgent");
            let trigger = Button::new("create-start-with-agent")
                .debug_selector(|| "create-start-with-agent".into())
                .variant(ButtonVariant::Ghost)
                .icon(Icon::new("sparkles").small().stroke(1.75))
                .trailing(Icon::new("chevron-down").with_size(px(10.)).stroke(2.))
                .accessibility_label(label)
                .tooltip(label)
                .px(px(6.))
                .disabled(busy)
                .selected(open);
            PopoverMenu::new("create-start-with-agent-menu")
                .anchor(Anchor::TopLeft)
                .offset(px(theme::metric::MENU_PADDING))
                .open(open)
                .on_open_change(move |now, _, cx| {
                    let _ = opened.update(cx, |s, cx| {
                        let is = s.menu == Some(HomeMenu::CreateAgent);
                        if *now != is {
                            s.menu = now.then_some(HomeMenu::CreateAgent);
                            cx.notify();
                        }
                    });
                })
                .trigger(trigger)
                .menu(move |surface, _, _| {
                    let rows: Vec<MenuItem> = agents
                        .into_iter()
                        .map(|agent| {
                            let mark = super::components::HomepageAgentBrandMark::new(
                                Some(&agent.icon_key),
                                agent.label.clone(),
                            )
                            .size(16.);
                            let host = host.clone();
                            MenuItem::new(agent.label.clone())
                                .icon_element(mark)
                                .on_click(move |w, cx| {
                                    let agent = agent.clone();
                                    let _ = host.update(cx, |s, cx| {
                                        s.menu = None;
                                        s.close_create_project(w, cx);
                                        s.begin_agent_start(agent, w, cx);
                                    });
                                })
                        })
                        .collect();
                    surface.min_w(px(184.)).keyboard_navigation().items(rows)
                })
        });
        h_flex()
            .flex_1()
            .min_w_0()
            .ml(px(-6.))
            .items_center()
            .gap(px(2.))
            .text_color(t.muted)
            .child(
                link(
                    "create-open-folder",
                    Icon::product(ProductIcon::Folder),
                    "home.create.openFolder",
                )
                .on_click(cx.listener(|s, _, w, cx| {
                    s.close_create_project(w, cx);
                    s.command(Command::OpenFolder, cx);
                })),
            )
            .child(
                link("create-import", Icon::new("download"), "home.create.import").on_click(
                    cx.listener(|s, _, w, cx| {
                        s.close_create_project(w, cx);
                        s.begin_import(w, cx);
                    }),
                ),
            )
            .children(agent_menu)
            .into_any_element()
    }

    /// The scoped local dialog's place: one quiet line under the name, the
    /// folder it goes in and Change.
    fn scoped_location_line(&self, destination: &Destination, cx: &mut Context<Self>) -> Div {
        let t = cx.palette();
        let place = destination
            .location
            .as_deref()
            .map(path_for_display)
            .unwrap_or_else(|| tr("onboarding.entry.create.locationPlaceholder").into());
        h_flex()
            .debug_selector(|| "create-project-location-line".into())
            .w_full()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .pl(px(2.))
            .text_size(px(theme::ty().ui.meta))
            .line_height(px(18.))
            .text_color(t.subtle)
            .child(
                Icon::product(ProductIcon::Folder)
                    .with_size(px(13.))
                    .stroke(1.75)
                    .color(t.subtle),
            )
            .child(div().flex_1().min_w_0().truncate().child(place))
            .child(
                Button::new("create-project-location")
                    .debug_selector(|| "create-project-location".into())
                    .variant(ButtonVariant::Ghost)
                    .label(tr(if destination.choosing {
                        "onboarding.entry.create.browsing"
                    } else {
                        "onboarding.entry.create.change"
                    }))
                    .text_size(px(theme::ty().ui.meta))
                    .px(px(6.))
                    .disabled(destination.choosing)
                    .on_click(cx.listener(|s, _, w, cx| s.choose_project_location(w, cx))),
            )
    }

    pub(in crate::app) fn create_project_dialog(
        &self,
        create: &CreateProject,
        cx: &mut Context<Self>,
    ) -> Dialog {
        if create.computer {
            return self.create_computer_dialog(create, cx);
        }
        let t = cx.palette();
        let ty = theme::ty();
        let host = self.weak.clone();
        let destination = &create.destination;
        let several = !create.scoped && self.create_audiences(cx).len() > 1;
        let in_cloud = create.audience == Audience::Team;
        let busy = destination.choosing || create.submitting;
        let can_create = !busy
            && if in_cloud {
                self.create_team(cx).is_some()
            } else {
                destination.location.is_some()
            };
        // A CloudMachine's own tile already says where: a Cloud project needs no
        // place row, a local one defaults to `Documents/PuppyOne`.
        let location = if in_cloud {
            (!create.scoped).then(|| self.cloud_location(cx))
        } else {
            Some(self.location_field(
                destination,
                create.submitting,
                if several {
                    "onboarding.entry.create.storedLabel"
                } else {
                    "onboarding.entry.create.locationLabel"
                },
                cx,
            ))
        };
        let scoped_local = create.scoped && !in_cloud;
        // From a CloudMachine's own tile: just the name (and on this computer one
        // quiet line for where it goes); the other ways in sit on the
        // footer row beside Cancel / Create.
        let fields = if create.scoped {
            v_flex()
                .gap(px(10.))
                .child(
                    self.field_box(create.submitting, cx).px(px(8.)).child(
                        div()
                            .w_full()
                            .text_color(t.text)
                            .child(destination.name.clone()),
                    ),
                )
                .when(scoped_local, |d| {
                    d.child(self.scoped_location_line(destination, cx))
                })
                .when(in_cloud && self.cloud_computer_offered(cx), |d| {
                    d.child(self.create_advanced(create, cx))
                })
        } else {
            v_flex()
                .gap(px(18.))
                .child(self.name_field(destination, create.submitting, cx))
                .when(several, |d| d.child(self.audience_choices(create, cx)))
                .children(location)
                .when(in_cloud && self.cloud_computer_offered(cx), |d| {
                    d.child(self.create_advanced(create, cx))
                })
        };
        let mut dialog = Dialog::new("create-project")
            .width(if scoped_local { 460. } else { 400. })
            .inset(24.)
            .body_padding(10., if create.scoped { 16. } else { 22. })
            .title(tr("onboarding.entry.create.title"))
            .on_close(move |w, cx| {
                let _ = host.update(cx, |s, cx| s.close_create_project(w, cx));
            })
            .child(
                v_flex()
                    .child(fields)
                    .children(create.error.clone().map(|error| {
                        div()
                            .mt(px(8.))
                            .text_size(px(ty.ui.meta))
                            .line_height(px(18.))
                            .text_color(t.danger)
                            .child(error)
                    })),
            );
        if !create.scoped {
            dialog = dialog.leading(Icon::new("folder-plus").stroke(1.8), t.accent);
        }
        if scoped_local {
            dialog = dialog.footer(self.scoped_footer_links(busy, cx));
        }
        dialog
            .footer(
                Button::new("create-project-cancel")
                    .debug_selector(|| "create-project-cancel".into())
                    .variant(ButtonVariant::Secondary)
                    .label(tr("common.action.cancel"))
                    .disabled(busy)
                    .on_click(cx.listener(|s, _, w, cx| s.close_create_project(w, cx))),
            )
            .footer(
                Button::new("create-project-submit")
                    .variant(ButtonVariant::Solid)
                    .label(tr(if create.submitting {
                        "onboarding.entry.create.submitting"
                    } else if create.scoped {
                        "home.create.submit"
                    } else {
                        "onboarding.entry.create.submit"
                    }))
                    .disabled(!can_create)
                    .on_click(cx.listener(|s, _, w, cx| s.submit_create_project(w, cx))),
            )
    }
}

impl Homepage {
    /// `ComputerModeEntryDialog`: where the computer runs, its name, and
    /// its team or the folder it is kept in.
    fn create_computer_dialog(&self, create: &CreateProject, cx: &mut Context<Self>) -> Dialog {
        let t = cx.palette();
        let ty = theme::ty();
        let host = self.weak.clone();
        let destination = &create.destination;
        let teams = self.creatable_teams(cx);
        let in_cloud = create.audience == Audience::Team && !teams.is_empty();
        let busy = destination.choosing || create.submitting;
        let can_create = !busy
            && if in_cloud {
                self.create_team(cx).is_some()
            } else {
                destination.location.is_some()
            };
        let ready = crate::features::computer_mode::read(cx).is_some_and(|c| c.runtime_available());
        let cards = h_flex()
            .gap(px(10.))
            .items_stretch()
            .child(self.computer_destination(
                Audience::Team,
                in_cloud,
                busy || teams.is_empty(),
                "onboarding.computerMode.dialog.cloudTitle",
                if teams.is_empty() {
                    "onboarding.computerMode.dialog.cloudUnavailable"
                } else {
                    "onboarding.computerMode.dialog.cloudDetail"
                },
                None,
                cx,
            ))
            .child(self.computer_destination(
                Audience::Local,
                !in_cloud,
                busy,
                "onboarding.computerMode.dialog.onDeviceTitle",
                "onboarding.computerMode.dialog.onDeviceDetail",
                Some(if ready {
                    "onboarding.computerMode.dialog.runtimeReady"
                } else {
                    "onboarding.computerMode.dialog.runtimeManaged"
                }),
                cx,
            ));
        let team = (in_cloud && teams.len() > 1).then(|| {
            v_flex()
                .gap(px(8.))
                .child(self.field_label("onboarding.sharing.selectTeam", cx))
                .child(h_flex().child(self.create_team_selector(
                    teams.clone(),
                    self.create_team(cx),
                    create.submitting,
                    cx,
                )))
        });
        let location = (!in_cloud).then(|| {
            self.location_field(
                destination,
                create.submitting,
                "onboarding.entry.create.locationLabel",
                cx,
            )
        });
        Dialog::new("create-computer")
            .width(460.)
            .inset(24.)
            .body_padding(10., 22.)
            .leading(Icon::new("monitor").stroke(1.85), t.accent)
            .title(tr("onboarding.computerMode.dialog.title"))
            .on_close(move |w, cx| {
                let _ = host.update(cx, |s, cx| s.close_create_project(w, cx));
            })
            .child(
                v_flex()
                    .child(
                        v_flex()
                            .gap(px(18.))
                            .child(
                                v_flex()
                                    .gap(px(8.))
                                    .child(self.field_label(
                                        "onboarding.computerMode.dialog.whereLabel",
                                        cx,
                                    ))
                                    .child(cards),
                            )
                            .child(self.labelled_name_field(
                                destination,
                                create.submitting,
                                "onboarding.computerMode.dialog.nameLabel",
                                cx,
                            ))
                            .children(team)
                            .children(location),
                    )
                    .children(create.error.clone().map(|error| {
                        div()
                            .mt(px(8.))
                            .text_size(px(ty.ui.meta))
                            .line_height(px(18.))
                            .text_color(t.danger)
                            .child(error)
                    })),
            )
            .footer(
                Button::new("create-project-cancel")
                    .variant(ButtonVariant::Secondary)
                    .label(tr("common.action.cancel"))
                    .disabled(busy)
                    .on_click(cx.listener(|s, _, w, cx| s.close_create_project(w, cx))),
            )
            .footer(
                Button::new("create-project-submit")
                    .variant(ButtonVariant::Solid)
                    .label(tr(if create.submitting {
                        "onboarding.computerMode.dialog.submitting"
                    } else {
                        "onboarding.computerMode.dialog.submit"
                    }))
                    .disabled(!can_create)
                    .on_click(cx.listener(|s, _, w, cx| s.submit_create_project(w, cx))),
            )
    }

    /// `.computer-mode-destination-card`: one place a computer can run.
    #[allow(clippy::too_many_arguments)]
    fn computer_destination(
        &self,
        audience: Audience,
        selected: bool,
        disabled: bool,
        title: &'static str,
        detail: &'static str,
        badge: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = cx.palette();
        let ty = theme::ty().ui;
        let cloud = audience == Audience::Team;
        let key = if cloud { "cloud" } else { "on-device" };
        let accent = t.accent;
        v_flex()
            .id(SharedString::from(format!("create-computer-{key}")))
            .debug_selector(move || format!("create-computer:{key}"))
            .flex_1()
            .min_w_0()
            .gap(px(6.))
            .px(px(13.))
            .py(px(12.))
            .rounded(px(10.))
            .border_1()
            .map(|d| {
                if selected {
                    d.border_color(accent)
                        .bg(theme::mix(accent, t.panel, 0.07))
                        .shadow(vec![crate::ui::moments::paint::ring(
                            theme::alpha(accent, 0.35),
                            px(1.),
                        )])
                } else {
                    d.border_color(t.border)
                        .bg(theme::mix(t.panel, t.canvas, 0.75))
                }
            })
            .when(disabled && !selected, |d| d.opacity(0.56))
            .when(!disabled, |d| {
                d.cursor(theme::clickable_cursor())
                    .when(!selected, |d| {
                        d.hover(|s| {
                            s.border_color(theme::mix(t.text, t.border, 0.26))
                                .bg(t.panel)
                        })
                    })
                    .on_click(
                        cx.listener(move |s, _, _, cx| {
                            s.choose_create_audience(audience, None, cx)
                        }),
                    )
            })
            .child(
                h_flex()
                    .gap(px(8.))
                    .items_center()
                    .child(
                        div()
                            .size(px(26.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.))
                            .bg(if cloud {
                                theme::alpha(accent, 0.12)
                            } else {
                                theme::alpha(t.text, 0.07)
                            })
                            .child(
                                if cloud {
                                    Icon::product(crate::ui::components::ProductIcon::Cloud)
                                } else {
                                    Icon::new("cpu")
                                }
                                .with_size(px(16.))
                                .stroke(1.8)
                                .color(if cloud {
                                    accent
                                } else {
                                    t.text
                                }),
                            ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_size(px(ty.body))
                            .line_height(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .child(tr(title)),
                    ),
            )
            .child(
                div()
                    .text_size(px(ty.meta))
                    .line_height(relative(1.4))
                    .text_color(t.muted)
                    .child(tr(detail)),
            )
            .children(badge.map(|badge| {
                div()
                    .self_start()
                    .mt(px(2.))
                    .px(px(7.))
                    .py(px(2.))
                    .rounded_full()
                    .bg(theme::alpha(t.text, 0.07))
                    .text_size(px(ty.caption))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.muted)
                    .child(tr(badge))
            }))
            .into_any_element()
    }
}

/// Four hex digits to tell default names apart (`crypto.randomUUID().slice(0, 4)`).
pub(in crate::app::home) fn rand_suffix() -> u16 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default(),
    );
    hasher.finish() as u16
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn project_names_follow_the_product_rules() {
        assert_eq!(validate_name("  My project  "), Ok("My project"));
        // Like `requireProjectName`, surrounding spaces are trimmed first.
        assert_eq!(validate_name("name "), Ok("name"));
        for bad in [
            "",
            "  ",
            ".",
            "..",
            "../escape",
            "a/b",
            "a:b",
            "trailing.",
            "CON",
            "lpt1.txt",
        ] {
            assert!(validate_name(bad).is_err(), "{bad:?}");
        }
        assert!(validate_name(&"x".repeat(121)).is_err());
        assert!(validate_name("COM0").is_ok());
    }

    /// `OnboardingProjectEntryDialog`: who can open it decides what is
    /// offered; a retry of the same project repeats its operation.
    #[test]
    fn the_audience_decides_where_a_new_project_is_kept() {
        use crate::workspace::cloud::machines::CloudMachine;
        assert_eq!(audiences(false, 0), vec![Audience::Local]);
        assert_eq!(
            audiences(true, 2),
            vec![Audience::Local, Audience::Devices, Audience::Team]
        );
        let space = |id: &str, own, can| CloudMachine {
            id: id.into(),
            name: id.into(),
            is_default: own,
            can_create_projects: can,
            ..Default::default()
        };
        let teams = creatable_teams(&[
            space("me", true, true),
            space("a", false, true),
            space("b", false, false),
        ]);
        // Every space this account can add to, its own included (v0.4.4).
        assert_eq!(
            teams,
            vec![
                ("me".to_owned(), "me".to_owned()),
                ("a".to_owned(), "a".to_owned())
            ]
        );
        let mut current = None;
        let first = operation(&mut current, "a", "Notes");
        assert_eq!(operation(&mut current, "a", "Notes"), first);
        assert_ne!(operation(&mut current, "a", "Notes 2"), first);
        assert_ne!(operation(&mut current, "b", "Notes"), first);
    }

    /// A new project starts with Getting started v2 (its guide and three
    /// samples), in the app's language, and opens on the guide; an
    /// existing folder is never reused.
    #[test]
    fn a_new_project_starts_with_its_guide() {
        let temp = tempfile::tempdir().unwrap();
        let initializer = Initializer::new(None);
        let id = || uuid::Uuid::new_v4().to_string();
        let (created, open) =
            create_folder(&initializer, temp.path(), "Notes", "zh-Hans", &id()).unwrap();
        assert_eq!(open.as_deref(), Some("Getting Started.md"));
        let guide = std::fs::read_to_string(created.join("Getting Started.md")).unwrap();
        assert!(guide.starts_with("# "));
        let mut files: Vec<String> = std::fs::read_dir(&created)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        assert_eq!(
            files,
            [
                "Formats.csv",
                "Getting Started.md",
                "How It Works.html",
                "Workspace Map.excalidraw"
            ]
        );
        assert!(
            create_folder(&initializer, temp.path(), "Notes", "en", &id())
                .unwrap_err()
                .contains("already exists")
        );
    }

    mod location_tests {
        use super::*;
        use core::prelude::v1::test;
        #[test]
        fn project_destination_fixtures_are_unique_owned_and_removed_on_drop() {
            let a = ProjectLocations::new();
            let b = ProjectLocations::new();
            let first = a.default_location().unwrap();
            let second = b.default_location().unwrap();
            assert_ne!(first, second);
            assert_eq!(a.default_location().unwrap(), first);
            std::fs::write(first.join("owned.txt"), b"fixture").unwrap();
            drop(a);
            assert!(!first.exists());
            assert!(second.is_dir());
            drop(b);
            assert!(!second.exists());
        }
        #[test]
        fn unavailable_default_destinations_do_not_fall_back_to_the_real_home() {
            let mut owner = ProjectLocations::new();
            let file = owner._fixture.path().join("not-a-directory");
            std::fs::write(&file, b"keep").unwrap();
            owner.documents = Some(file.clone());
            assert!(owner.default_location().is_none());
            assert_eq!(std::fs::read(file).unwrap(), b"keep");
            owner.documents = None;
            assert!(owner.default_location().is_none());
        }
    }
}
