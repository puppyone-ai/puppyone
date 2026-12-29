//! Product preferences are independent of a window, filesystem, and controls.
//! Field defaults mirror `src/preferences.ts` / `localAgentPreferences.ts`.
use crate::application::create_new::MenuSettings;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}
impl ThemeMode {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::System => "settings.appearance.theme.system",
            Self::Light => "settings.appearance.theme.light",
            Self::Dark => "settings.appearance.theme.dark",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Self::System => "monitor",
            Self::Light => "sun",
            Self::Dark => "moon",
        }
    }
}
/// Top-level outer shell of a project window:
/// - `Agent` (default): Agent-first outer shell (Sessions/Cards left, multi-pane
///   Agent Workbench center, Files/Preview/Changes Inspector Drawer right).
/// - `Files`: Puppy One's classic document/workspace shell
///   (Explorer left, Editor/MachineScreen center, Agent/Changes right).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceView {
    Files,
    #[default]
    Agent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GitSidebarLayout {
    #[default]
    Cards,
    Dividers,
}

pub use crate::model::DEFAULT_EXCLUDE_PATTERNS;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilesVisibility {
    pub show_hidden_files: bool,
    pub exclude_patterns: Vec<String>,
}
impl Default for FilesVisibility {
    fn default() -> Self {
        Self {
            show_hidden_files: false,
            exclude_patterns: DEFAULT_EXCLUDE_PATTERNS.map(String::from).to_vec(),
        }
    }
}
/// `normalizeExplorerExcludePatterns`: one pattern per line or comma,
/// trimmed, `\` → `/`, leading `/` dropped, comments and duplicates removed.
pub fn normalize_patterns(text: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    text.split(['\n', ','])
        .map(|line| {
            line.trim()
                .replace('\\', "/")
                .trim_start_matches('/')
                .to_owned()
        })
        .filter(|p| !p.is_empty() && !p.starts_with('#') && seen.insert(p.clone()))
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalAgents {
    /// Local agent ids hidden from Chat/Terminal launchers.
    pub hidden_agent_ids: Vec<String>,
    pub chat_history_discovery: bool,
    /// `localAgentsSettings.setupSuggestions`.
    pub setup_suggestions: SetupSuggestions,
}
impl LocalAgents {
    /// Product ids stay in first-seen order, expand the retired WorkBuddy id,
    /// and consume at most 16 slots after validation and deduplication.
    pub fn normalize_hidden_ids(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.hidden_agent_ids = std::mem::take(&mut self.hidden_agent_ids)
            .into_iter()
            .filter(|id| {
                !id.is_empty()
                    && id.len() <= 80
                    && (id.as_bytes()[0].is_ascii_lowercase() || id.as_bytes()[0].is_ascii_digit())
                    && id.bytes().all(|b| {
                        b.is_ascii_lowercase()
                            || b.is_ascii_digit()
                            || matches!(b, b'.' | b'_' | b'-')
                    })
            })
            // A product hidden as a whole hides each of its channels.
            .flat_map(|id| match channels(&id) {
                Some(channels) => channels,
                None => vec![id],
            })
            .filter(|id| seen.insert(id.clone()))
            .take(16)
            .collect();
    }
    /// `setTerminalAgentVisible`: shows or hides one launcher; the hidden ids
    /// stay sorted, so the same choices persist the same list.
    pub fn set_agent_visible(&mut self, id: &str, visible: bool) {
        self.hidden_agent_ids.retain(|hidden| hidden != id);
        if !visible {
            self.hidden_agent_ids.push(id.to_owned());
        }
        self.hidden_agent_ids.sort();
    }
}
/// `HeaderCoachmarkProgress`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HeaderCoachmarks {
    pub agent: bool,
    pub changes: bool,
}
/// `LocalAgentSetupPreferences`: Agent suggestions from installed apps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SetupSuggestions {
    pub enabled: bool,
    pub dismissed_setup_ids: Vec<String>,
    /// Setup id → milliseconds since the epoch.
    pub snoozed_until: std::collections::BTreeMap<String, u64>,
}
impl Default for SetupSuggestions {
    fn default() -> Self {
        Self {
            enabled: true,
            dismissed_setup_ids: vec![],
            snoozed_until: Default::default(),
        }
    }
}
/// The local-agent IDs each channel of `canonical_id` stands for, when the
/// product is only usable through its channels.
fn channels(canonical_id: &str) -> Option<Vec<String>> {
    crate::agent::contract::provider_catalog::channel_variants(canonical_id).map(|variants| {
        variants
            .into_iter()
            .map(|variant| variant.local_agent_id.into_owned())
            .collect()
    })
}
/// `LOCAL_AGENT_INSTALLATION_IDS`: the registered local installation IDs.
pub fn is_local_agent_installation_id(id: &str) -> bool {
    crate::agent::contract::provider_catalog::is_known_installation_id(id)
}
impl SetupSuggestions {
    /// `normalizeSetupPreferences`: known ids only, without duplicates.
    pub fn normalized(mut self) -> Self {
        let known = is_local_agent_installation_id;
        let mut seen = std::collections::HashSet::new();
        self.dismissed_setup_ids
            .retain(|id| known(id) && seen.insert(id.clone()));
        self.snoozed_until.retain(|id, _| known(id));
        self
    }
}

/// Experimental ADE View left-sidebar layout strategy:
/// routes the left sidebar's arrangement while preserving every existing Agent
/// brand mark, retro computer silhouette, theme token, and session workflow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftSidebarLayout {
    /// Scheme I, the first thing the ADE View shows: top 2-column computer
    /// tile grid + selected computer's chat list below. A stored `"default"`
    /// (every install that kept the old default) opens on it too.
    #[default]
    #[serde(alias = "default")]
    ComputerGrid,
    /// The default machine and chat list with a swipeable computer dock at the bottom.
    Arc,
    /// The computer tree with vertical indent guides and Spaces.
    Tree,
    /// Scheme H: vertical computer rail on the left + flat chat list on the right.
    ComputerRail,
    /// Scheme E: clean computer sections without vertical guides, showing up to
    /// 3 chats per section with an inline "More" toggle.
    MachineSections,
    /// Scheme E2: clean computer sections with two-line chat rows
    /// (leading dot + title on line 1; provider logo, status, and time on line 2).
    #[serde(alias = "machine_devin")]
    TwoLine,
}

/// Experimental left-sidebar multi-session card mark (`ade-card-marks/v1.html`):
/// how a card containing multiple split chats renders its leading 16×16 mark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LeftSidebarCardMark {
    /// Scheme A: keep the active session's Agent mark and attach a
    /// miniature split badge in the bottom-right corner with the last-used pane lit.
    Badge,
    /// Scheme D (default): replace the leading mark with a miniature split window
    /// map whose cells are filled with each Agent's brand tone.
    #[default]
    Minimap,
}

/// Experimental Home page Space switching layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HomeSpaceLayout {
    /// Legacy vertical stack of all places and spaces.
    Classic,
    /// Scheme A (default): Arc-style horizontal swipeable Spaces with
    /// restrained tint, bottom floating Space dock, and quiet `+` menu.
    #[default]
    Arc,
    /// Scheme B: single-row pure-text editorial Tabs with quiet `+` and view
    /// menus tucked at the end of the same row (no secondary toolbar).
    Tabs,
}

/// How the right side shows the computers while the left sidebar lists them
/// (`sidebar_computers`). The chat never decides which computer it shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ComputersPanel {
    /// The computer looked at is large, all the others are small below it.
    #[default]
    OnePage,
    /// Every computer first; selecting one goes inside it.
    TwoLevels,
}

/// How the page with every device looks on the right side (`ComputersPanel::TwoLevels`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeviceWall {
    /// Columns of large pictures with the words below them.
    #[default]
    Pictures,
    /// One device per row, its last chats beside the picture.
    Rows,
    /// The words are on the picture.
    Overlay,
}

/// `ExperimentalSettings` backed by native consumers (`project_switcher_rail`
/// keeps its earlier top-level field for stored-preference compatibility).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Experimental {
    /// Show a device home and list computers inline with the active computer's chats.
    pub sidebar_computers: bool,
    /// Only used together with `sidebar_computers`.
    pub computers_panel: ComputersPanel,
    /// Only used together with `ComputersPanel::TwoLevels`.
    pub device_wall: DeviceWall,
    /// Hide chat and terminal icons across the Default style's sidebar layouts.
    pub hide_sidebar_session_icons: bool,
    /// Opt in to local iPhone Mirroring and its startup permission check.
    pub iphone_mirroring: bool,
    pub always_show_onboarding_coachmarks: bool,
    pub editor_tabs_in_header: bool,
    /// Native only: no Header bar in a project window. The place and the
    /// project move to the bottom of the Explorer, the tools (Changes, the
    /// Agent entry, …) above the document, on its background.
    pub hidden_header: bool,
    /// Native only: experimental Home Space switching style (Classic / Arc / Tabs).
    pub home_space_layout: HomeSpaceLayout,
    /// Native only: experimental ADE View left-sidebar layout routing
    /// (`ComputerGrid` default, `Tree`, `ComputerRail`, `MachineSections`, or `TwoLine`).
    pub left_sidebar_layout: LeftSidebarLayout,
    /// Installed sidebar package and view. None uses the built-in layout above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_sidebar_template: Option<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workbench_template: Option<String>,
    /// Native only: hide computer logos on computer headings in
    /// `MachineSections` and `TwoLine` layouts for a quieter sidebar.
    pub left_sidebar_hide_computer_logo: bool,
    /// Native only: cap each computer section to 3 preview chats + "More (N)"
    /// in `MachineSections` and `TwoLine` layouts (default: true).
    pub left_sidebar_section_preview_cap: bool,
    /// Native only: use two-line chat rows inside `ComputerRail` when filtered
    /// to a single computer (default: false = single-line).
    pub left_sidebar_rail_two_line: bool,
    /// Native only: use two-line chat rows below the top computer grid in
    /// `ComputerGrid` layout (default: false = single-line).
    pub left_sidebar_grid_two_line: bool,
    /// Native only: how multi-session cards in ADE View's left sidebar mark
    /// their split layout (`ade-card-marks/v1.html`: Scheme D split minimap
    /// default, Scheme A corner badge).
    pub left_sidebar_card_mark: LeftSidebarCardMark,
    /// Native only: hide Grid/List layout and Sort controls on Home.
    pub hide_home_view_controls: bool,
    /// Native only: offer "Start with Agent" (detected Local Agents) when
    /// creating a project. Off by default.
    pub start_with_agent: bool,
    pub markdown_block_drag: bool,
    pub other_app_imports: bool,
    pub cloud_workspace: bool,
    pub cloud_computer_screen: bool,
    /// `enableIsolatedAgentSandboxes`: show the per-project Tier 2 isolated
    /// Agent sandbox switch in Cloud Computer settings.
    pub isolated_agent_sandboxes: bool,
    /// `enableComputerMode`: Cloud spaces and this computer's workspaces
    /// shown as miniature computers with screens, plain folders kept quiet.
    pub computer_mode: bool,
    pub payments: bool,
    pub puppy_flow_files: bool,
}
impl Default for Experimental {
    fn default() -> Self {
        Self {
            sidebar_computers: false,
            computers_panel: ComputersPanel::OnePage,
            device_wall: DeviceWall::Pictures,
            hide_sidebar_session_icons: false,
            iphone_mirroring: false,
            always_show_onboarding_coachmarks: false,
            editor_tabs_in_header: false,
            hidden_header: true,
            home_space_layout: HomeSpaceLayout::Arc,
            left_sidebar_layout: LeftSidebarLayout::ComputerGrid,
            left_sidebar_template: None,
        workbench_template: None,
            left_sidebar_hide_computer_logo: false,
            left_sidebar_section_preview_cap: true,
            left_sidebar_rail_two_line: false,
            left_sidebar_grid_two_line: false,
            left_sidebar_card_mark: LeftSidebarCardMark::Minimap,
            hide_home_view_controls: true,
            start_with_agent: false,
            markdown_block_drag: false,
            other_app_imports: false,
            // Cloud machine creation is available by default. A saved opt-out
            // still disables Cloud without changing the account or its plan.
            cloud_workspace: true,
            cloud_computer_screen: false,
            isolated_agent_sandboxes: false,
            computer_mode: false,
            // `DEFAULT_EXPERIMENTAL_SETTINGS.enablePayments`.
            payments: true,
            puppy_flow_files: false,
        }
    }
}

/// `requestedSubThemeIds` of the Default Root Theme.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubThemeIds {
    pub light: String,
    pub dark: String,
}
impl Default for SubThemeIds {
    fn default() -> Self {
        Self {
            light: crate::ui_preferences::DEFAULT_PACK.into(),
            dark: crate::ui_preferences::DEFAULT_PACK.into(),
        }
    }
}
impl SubThemeIds {
    pub fn get(&self, dark: bool) -> &str {
        if dark { &self.dark } else { &self.light }
    }
    pub fn set(&mut self, dark: bool, id: String) {
        *(if dark {
            &mut self.dark
        } else {
            &mut self.light
        }) = id;
    }
    /// Retired ids map to their successors; an invalid id is the default.
    pub fn normalized(self) -> Self {
        let fix = |id: String| {
            normalize_sub_theme_id(&id)
                .unwrap_or_else(|| crate::ui_preferences::DEFAULT_PACK.into())
        };
        Self {
            light: fix(self.light),
            dark: fix(self.dark),
        }
    }
}
/// `normalizeSubThemeId` + `isSubThemeId` (`subThemePreferences.ts`).
pub fn normalize_sub_theme_id(id: &str) -> Option<String> {
    let id = match id {
        "default" => "default.neutral",
        "builtin.markdown.newsprint"
        | "builtin.markdown.newspaper"
        | "builtin.pack.newsprint"
        | "builtin.pack.newspaper" => "default.newspaper",
        "builtin.pack.github" => "default.github",
        other => other,
    };
    // `^[a-z][a-z0-9-]*(?:\.[a-z][a-z0-9-]*)+$`
    let segments: Vec<&str> = id.split('.').collect();
    let valid = segments.len() >= 2
        && segments.iter().all(|s| {
            let mut chars = s.chars();
            chars.next().is_some_and(|c| c.is_ascii_lowercase())
                && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        });
    (valid && id != crate::platform::LEGACY_CUSTOM_THEME_ID).then(|| id.to_owned())
}

/// One entry of the project open history (`useProjectOpenHistory`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecentProject {
    pub path: std::path::PathBuf,
    pub name: String,
    /// Seconds since the Unix epoch.
    pub opened_at: u64,
    /// `hostFolderId` (workspace registry v8): the id this folder was opened
    /// to the owner's other computers under, as recorded when it was shared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(rename = "host_folder")]
    pub shared_folder_id: Option<String>,
    /// `fsIdentity` (`fs:<dev>:<ino>`), read while the folder is there, so a
    /// folder renamed where it was can be found again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fs_identity: Option<String>,
}
/// How the ADE View right-sidebar `Files` browser displays a folder (`ade-computer-identity` v2.1):
/// Icons (`Grid`), List (`List`), or Outline (`Tree` — the classic Explorer tree).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AdeFilesView {
    #[default]
    Grid,
    List,
    Tree,
}
/// `HOMEPAGE_PROJECT_LAYOUTS`: how the Homepage arranges its projects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HomepageLayout {
    List,
    #[default]
    Grid,
}
/// `RightSidebarSurface`: what the right sidebar shows, kept while it is
/// closed and across launches (whether it is open is not stored).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RightSidebarSurface {
    #[default]
    Chat,
    Changes,
    History,
}
/// `HOMEPAGE_PROJECT_SORTS`: how the Homepage orders its projects.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HomepageSort {
    #[default]
    Modified,
    Name,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub version: u32,
    /// A production locale id, or `system` to follow the OS language.
    pub locale: String,
    /// Legacy explicit theme flag; superseded by `theme_mode`.
    pub dark: bool,
    pub theme_mode: ThemeMode,
    /// `requestedSubThemeIds`: the Default interface's Sub Theme per colour
    /// mode (`default.neutral`, an installed `local.user.*`, …). An id that is
    /// missing or incompatible stays requested; the Neutral theme paints.
    pub sub_theme_ids: SubThemeIds,
    pub text_scale: crate::ui_preferences::Scale,
    /// The font half of `puppyone.desktop.typography` (no picker in the
    /// product; legacy and imported preferences still select).
    pub fonts: crate::ui_preferences::Selection,
    pub file_icon_theme: String,
    pub show_file_icons: bool,
    pub git_sidebar_layout: GitSidebarLayout,
    pub pointer_cursors: bool,
    pub header_changes: bool,
    pub header_terminal: bool,
    pub project_switcher_rail: bool,
    /// `explorerWidth` / `sidebarCollapsed` / `rightSidebarWidth`: the pane
    /// layout is one preference for every window, whichever folder is open.
    /// Widths are the expanded widths; the window's room bounds them above.
    /// None follows the active style. Explicit values include the old 320px default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explorer_width: Option<f32>,
    pub sidebar_collapsed: bool,
    pub right_sidebar_width: f32,
    /// Independent of the IDE agent column. Null means the style's ADE default.
    pub ade_drawer_width: Option<f32>,
    /// `puppyone.desktop.rightSidebarSurface`.
    pub right_sidebar_surface: RightSidebarSurface,
    pub create_new: MenuSettings,
    pub files: FilesVisibility,
    pub local_agents: LocalAgents,
    /// `agentFileActivityIndicatorsEnabled`: show which files a Hooked
    /// terminal Agent reads and writes. Turned on when a Hook is installed.
    pub agent_file_activity_indicators: bool,
    /// `puppyone.desktop.agentRoutingPreferences.v1`.
    pub agent_routing: super::agent_routing_preferences::AgentRoutingPreferences,
    /// `puppyone.desktop.headerCoachmarks.v1`: introductions acknowledged.
    pub header_coachmarks: HeaderCoachmarks,
    pub experimental: Experimental,
    #[serde(
        default,
        skip_serializing_if = "crate::application::computers::attached_devices::AttachedDevices::is_empty"
    )]
    pub attached_devices: crate::application::computers::attached_devices::AttachedDevices,
    /// Read once when upgrading the previous local-only format.
    #[serde(skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub local_iphone_owners: std::collections::BTreeSet<String>,
    /// Connect this computer after sign-in. Never gates viewing the owner's directory.
    pub automatic_computer_access: bool,
    /// Keep the native menu active after the last desktop window closes.
    pub run_in_background: bool,
    /// Every remembered project, most recent first; the list is never cut.
    pub recent_projects: Vec<RecentProject>,
    /// `puppyone.desktop.homepageProjectLayout`.
    pub homepage_project_layout: HomepageLayout,
    /// `puppyone.desktop.homepageProjectSort`.
    pub homepage_project_sort: HomepageSort,
    /// `puppyone.desktop.firstRunSignInCompleted.v1`.
    pub first_run_sign_in_completed: bool,
    /// Acknowledged via Get Started. Independent of sign-in and chat history.
    pub ade_onboarding_completed: bool,
    /// `puppyone.desktop.copiedTemplateChecked.v1`: the clipboard was
    /// looked at once for a store link copied before installing.
    pub copied_template_checked: bool,
    /// `puppyone.desktop.explorer-pins.v1:<project>`: each project's pinned
    /// files, by its folder path (or its Cloud storage).
    pub explorer_pins: std::collections::BTreeMap<String, ExplorerPins>,
    /// Active outer workspace shell (`files` or `agent`).
    #[serde(default)]
    pub workspace_view: WorkspaceView,
    /// Active ADE View right-sidebar `Files` browser mode (`grid`, `list`, `tree`).
    #[serde(default)]
    pub ade_files_view: AdeFilesView,
}
/// A file pinned above a project's tree: enough to open it again without
/// the tree loaded.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedFile {
    /// Workspace-relative, `/`-separated.
    pub path: String,
    pub name: String,
}
/// `ExplorerPinsState`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExplorerPins {
    pub files: Vec<PinnedFile>,
    /// The file tree under the pins is folded away.
    pub files_collapsed: bool,
}
fn same_or_under(path: &str, base: &str) -> bool {
    path == base
        || path
            .strip_prefix(base)
            .is_some_and(|rest| rest.starts_with('/'))
}
impl ExplorerPins {
    pub fn is_pinned(&self, path: &str) -> bool {
        self.files.iter().any(|f| f.path == path)
    }
    /// Pin, or unpin, a file.
    pub fn toggle(&mut self, path: &str) {
        if self.is_pinned(path) {
            self.files.retain(|f| f.path != path);
        } else {
            let name = path.rsplit('/').next().unwrap_or(path).to_owned();
            self.files.push(PinnedFile {
                path: path.to_owned(),
                name,
            });
        }
        self.settle();
    }
    /// A renamed or moved file, or anything under a moved folder, keeps its
    /// pin.
    pub fn rebase(&mut self, from: &str, to: &str) -> bool {
        let mut changed = false;
        for file in &mut self.files {
            if from != to && same_or_under(&file.path, from) {
                file.path = format!("{to}{}", &file.path[from.len()..]);
                file.name = file
                    .path
                    .rsplit('/')
                    .next()
                    .unwrap_or(&file.path)
                    .to_owned();
                changed = true;
            }
        }
        changed
    }
    /// A deleted file, or anything under a deleted folder, loses its pin.
    pub fn remove_under(&mut self, path: &str) -> bool {
        let before = self.files.len();
        self.files.retain(|f| !same_or_under(&f.path, path));
        self.settle();
        before != self.files.len()
    }
    pub fn set_files_collapsed(&mut self, collapsed: bool) {
        self.files_collapsed = collapsed;
        self.settle();
    }
    /// Folding the tree means nothing without pins.
    fn settle(&mut self) {
        self.files_collapsed &= !self.files.is_empty();
    }
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: 3,
            locale: "system".into(),
            dark: true,
            theme_mode: ThemeMode::System,
            sub_theme_ids: SubThemeIds::default(),
            text_scale: crate::ui_preferences::Scale::Medium,
            fonts: Default::default(),
            file_icon_theme: "default".into(),
            show_file_icons: true,
            git_sidebar_layout: GitSidebarLayout::Cards,
            pointer_cursors: false,
            header_changes: true,
            header_terminal: true,
            project_switcher_rail: false,
            explorer_width: None,
            sidebar_collapsed: false,
            right_sidebar_width: crate::ui_preferences::pane::DEFAULT_RIGHT_SIDEBAR_WIDTH,
            ade_drawer_width: None,
            right_sidebar_surface: RightSidebarSurface::Chat,
            create_new: MenuSettings::default(),
            files: FilesVisibility::default(),
            local_agents: LocalAgents::default(),
            agent_file_activity_indicators: false,
            agent_routing: Default::default(),
            header_coachmarks: HeaderCoachmarks::default(),
            experimental: Experimental::default(),
            attached_devices: Default::default(),
            local_iphone_owners: Default::default(),
            automatic_computer_access: crate::server_access::AVAILABLE,
            run_in_background: true,
            recent_projects: vec![],
            homepage_project_layout: HomepageLayout::Grid,
            homepage_project_sort: HomepageSort::Modified,
            first_run_sign_in_completed: false,
            ade_onboarding_completed: false,
            copied_template_checked: false,
            explorer_pins: Default::default(),
            workspace_view: WorkspaceView::Agent,
            ade_files_view: AdeFilesView::Grid,
        }
    }
}
impl Preferences {
    /// Read a stored value, upgrading version-1 files whose only theme
    /// choice was the explicit `dark` flag.
    pub fn from_stored(value: serde_json::Value) -> Result<Self, serde_json::Error> {
        // Before v3 every preference file included the default width even
        // when the user had never touched the edge. Preserve that behaviour
        // only when importing an old document, never after a v3 save.
        let legacy_width = value.get("version").and_then(|v| v.as_u64()).unwrap_or(0) < 3;
        let shared_drawer = value.get("ade_drawer_width").is_none();
        let legacy = value.get("theme_mode").is_none();
        let legacy_dark = value.get("dark").and_then(|v| v.as_bool());
        let legacy_locale = value.get("version").and_then(|v| v.as_u64()) == Some(1);
        // Before per-mode selections one `theme_pack` served both modes.
        let legacy_pack = value
            .get("sub_theme_ids")
            .is_none()
            .then(|| {
                value
                    .get("theme_pack")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned)
            })
            .flatten();
        // Older native builds stored this alongside experiments. An explicit
        // opt-out must never turn into consent after a restart or upgrade.
        let previous_access = value
            .get("automatic_computer_access")
            .is_none()
            .then(|| value.pointer("/experimental/host_devices"))
            .flatten()
            .map(|v| v.as_bool().unwrap_or(false));
        // Earlier builds hid session icons as part of the computer sidebar.
        // Keep that appearance once, then persist the two choices independently.
        let legacy_session_icons = value
            .pointer("/experimental/hide_sidebar_session_icons")
            .is_none();
        let mut p: Self = serde_json::from_value(value)?;
        if legacy_session_icons {
            p.experimental.hide_sidebar_session_icons = p.experimental.sidebar_computers;
        }
        if let Some(automatic) = previous_access {
            p.automatic_computer_access = automatic;
        }
        if let Some(pack) = legacy_pack {
            p.sub_theme_ids = SubThemeIds {
                light: pack.clone(),
                dark: pack,
            };
        }
        p.sub_theme_ids = std::mem::take(&mut p.sub_theme_ids).normalized();
        if legacy && let Some(dark) = legacy_dark {
            p.theme_mode = if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
        }
        if legacy_locale && p.locale.is_empty() {
            p.locale = "system".into();
        }
        p.version = 3;
        p.create_new.normalize();
        p.local_agents.normalize_hidden_ids();
        p.local_agents.setup_suggestions =
            std::mem::take(&mut p.local_agents.setup_suggestions).normalized();
        p.agent_routing = p.agent_routing.normalized();
        p.file_icon_theme = crate::file_kind::parse_theme(Some(&p.file_icon_theme))
            .unwrap_or(crate::file_kind::default_theme())
            .into();
        // `readInitialExplorerWidth` / `readInitialRightSidebarWidth`: whole
        // pixels, never below the pane's minimum.
        p.explorer_width = p
            .explorer_width
            .filter(|w| w.is_finite())
            .map(|w| {
                w.round()
                    .max(crate::ui_preferences::pane::MIN_EXPLORER_WIDTH)
            })
            .filter(|w| !legacy_width || *w != 320.);
        p.right_sidebar_width = stored_width(
            p.right_sidebar_width,
            crate::ui_preferences::pane::MIN_RIGHT_SIDEBAR_WIDTH,
            crate::ui_preferences::pane::DEFAULT_RIGHT_SIDEBAR_WIDTH,
        );
        // Older files always saved the IDE default even if the drawer had
        // never been resized. Carry over other widths only on first import.
        if shared_drawer
            && p.right_sidebar_width != crate::ui_preferences::pane::DEFAULT_RIGHT_SIDEBAR_WIDTH
        {
            p.ade_drawer_width = Some(p.right_sidebar_width);
        }
        p.ade_drawer_width = p.ade_drawer_width.filter(|w| w.is_finite()).map(|w| {
            w.round()
                .max(crate::ui_preferences::pane::MIN_RIGHT_SIDEBAR_WIDTH)
        });
        // Strip legacy Windows verbatim (`\\?\`) prefixes and deduplicate
        // `recent_projects` using canonical path identity.
        let mut seen_keys = std::collections::HashSet::new();
        let mut cleaned_recent = Vec::with_capacity(p.recent_projects.len());
        for mut project in p.recent_projects {
            project.path = crate::platform::paths::strip_verbatim(&project.path);
            let key = crate::platform::paths::canonical_identity_key(&project.path);
            if seen_keys.insert(key) {
                cleaned_recent.push(project);
            }
        }
        p.recent_projects = cleaned_recent;
        Ok(p)
    }
    /// Remember an opened folder at the head of the history; a name given
    /// with Rename stays (`withPreservedDisplayName`).
    /// `addRecentWorkspacePaths`: folders listed where they are, in the
    /// order given, ahead of the others; a folder already listed keeps its
    /// place.
    pub fn add_recent_projects(&mut self, paths: &[std::path::PathBuf], now: u64) {
        let mut added = Vec::new();
        for raw_path in paths {
            let path = crate::platform::paths::strip_verbatim(raw_path);
            let key = crate::platform::paths::canonical_identity_key(&path);
            if self
                .recent_projects
                .iter()
                .chain(&added)
                .any(|p: &RecentProject| {
                    crate::platform::paths::canonical_identity_key(&p.path) == key
                })
            {
                continue;
            }
            added.push(RecentProject {
                name: path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string()),
                path,
                opened_at: now,
                shared_folder_id: None,
                fs_identity: None,
            });
        }
        self.recent_projects.splice(0..0, added);
    }
    /// `relocateRecentWorkspacePath`: the project lives at `to` now, under
    /// its new name, in its place on the list. Sharing named the old place,
    /// so it does not follow; `true` when it had been shared.
    pub fn relocate_project(&mut self, from: &std::path::Path, to: &std::path::Path) -> bool {
        let from_clean = crate::platform::paths::strip_verbatim(from);
        let to_clean = crate::platform::paths::strip_verbatim(to);
        let from_key = crate::platform::paths::canonical_identity_key(&from_clean);
        let to_key = crate::platform::paths::canonical_identity_key(&to_clean);
        let Some(index) = self
            .recent_projects
            .iter()
            .position(|p| crate::platform::paths::canonical_identity_key(&p.path) == from_key)
        else {
            return false;
        };
        let record = &mut self.recent_projects[index];
        let was_shared = record.shared_folder_id.take().is_some();
        // A name given with Rename is the project's, not the folder's.
        let folder_name = |path: &std::path::Path| {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string())
        };
        if record.name == folder_name(&from_clean) {
            record.name = folder_name(&to_clean);
        }
        record.path = to_clean;
        record.fs_identity = None;
        let mut position = 0;
        self.recent_projects.retain(|p| {
            let keep = position == index
                || crate::platform::paths::canonical_identity_key(&p.path) != to_key;
            position += 1;
            keep
        });
        was_shared
    }
    /// `rememberRecentWorkspacePath` for a folder with its file-system
    /// identity: a remembered project whose folder is `gone` and had that
    /// identity has moved here, so it follows instead of being listed twice.
    pub fn remember_found_project(
        &mut self,
        path: &std::path::Path,
        identity: Option<String>,
        now: u64,
        gone: impl Fn(&std::path::Path) -> bool,
    ) {
        let clean = crate::platform::paths::strip_verbatim(path);
        let key = crate::platform::paths::canonical_identity_key(&clean);
        if let Some(identity) = &identity
            && let Some(from) = self
                .recent_projects
                .iter()
                .find(|p| {
                    crate::platform::paths::canonical_identity_key(&p.path) != key
                        && p.fs_identity.as_ref() == Some(identity)
                        && gone(&p.path)
                })
                .map(|p| p.path.clone())
        {
            self.relocate_project(&from, &clean);
        }
        self.remember_project(&clean, now);
        if identity.is_some() {
            self.recent_projects[0].fs_identity = identity;
        }
    }
    pub fn remember_project(&mut self, path: &std::path::Path, now: u64) {
        let clean = crate::platform::paths::strip_verbatim(path);
        let key = crate::platform::paths::canonical_identity_key(&clean);
        let name = self
            .recent_projects
            .iter()
            .find(|p| crate::platform::paths::canonical_identity_key(&p.path) == key)
            .map(|p| p.name.clone())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| {
                clean
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| clean.display().to_string())
            });
        // Sharing is the folder's, so it outlives a reopening.
        let shared_folder_id = self
            .recent_projects
            .iter()
            .find(|p| crate::platform::paths::canonical_identity_key(&p.path) == key)
            .and_then(|p| p.shared_folder_id.clone());
        let fs_identity = self
            .recent_projects
            .iter()
            .find(|p| crate::platform::paths::canonical_identity_key(&p.path) == key)
            .and_then(|p| p.fs_identity.clone());
        self.recent_projects
            .retain(|p| crate::platform::paths::canonical_identity_key(&p.path) != key);
        self.recent_projects.insert(
            0,
            RecentProject {
                path: clean,
                name,
                opened_at: now,
                shared_folder_id,
                fs_identity,
            },
        );
    }
    /// `markWorkspaceShared`: the id `path` is open to the owner's other
    /// computers under, or none once it is not.
    pub fn mark_shared(&mut self, path: &std::path::Path, folder: Option<String>) {
        let key = crate::platform::paths::canonical_identity_key(path);
        if let Some(project) = self
            .recent_projects
            .iter_mut()
            .find(|p| crate::platform::paths::canonical_identity_key(&p.path) == key)
        {
            project.shared_folder_id = folder;
        }
    }
    /// `renameRecentWorkspacePath`: the shown name only; an empty name or
    /// one with control characters is refused.
    pub fn rename_project(&mut self, path: &std::path::Path, name: &str) {
        let name = name.trim();
        if let Some(project) = self.recent_projects.iter_mut().find(|p| p.path == path)
            && supported_project_name(name)
        {
            project.name = name.chars().take(120).collect();
        }
    }
    pub fn forget_project(&mut self, path: &std::path::Path) {
        self.recent_projects.retain(|p| p.path != path);
    }
    /// A project's pins; changing them to none forgets the project's entry.
    pub fn change_pins(&mut self, project: &str, change: impl FnOnce(&mut ExplorerPins)) {
        let mut pins = self.explorer_pins.remove(project).unwrap_or_default();
        change(&mut pins);
        if !pins.files.is_empty() {
            self.explorer_pins.insert(project.to_owned(), pins);
        }
    }
    pub fn agent_visible(&self, id: &str) -> bool {
        !self.local_agents.hidden_agent_ids.iter().any(|h| h == id)
    }
}

/// `normalizeWorkspaceDisplayName`: something besides spaces, and no
/// control characters.
pub fn supported_project_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.chars().any(char::is_control)
}

fn stored_width(width: f32, minimum: f32, default: f32) -> f32 {
    if width.is_finite() {
        width.round().max(minimum)
    } else {
        default
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/settings/unit/po_client/application/settings/preference_types.rs"]
mod unit_tests;
