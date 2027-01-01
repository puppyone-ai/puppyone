//! Dev-capture scenarios: `PUPPYONE_CAPTURE_SCENARIO` replays a `;`-separated
//! list of UI steps against a real workspace before `PUPPYONE_SCREENSHOT`
//! is taken, through the same entry points the pointer uses, so popups open
//! against their painted triggers. Absent from normal builds.
//!
//! Steps: `select:<path>`, `expand:<path>`, `collapse:<path>`, `open:<path>`,
//! `node-menu:<path>` (the row's "⋮"), `create-menu:<path>` (the row's "+"),
//! `new-menu` (list-end "New"), `context:<x>,<y>` (right click),
//! `submenu` (Custom files), `project-menu`, `location-menu`, `changes`,
//! `hidden-header` (the window without the Header, experimental),
//! `sign-in` (`CloudSignInDialog`, as the Home dock's sign-in opens it),
//! `agent`, `toggle-explorer`, `home`, `remember:<absolute path>` and
//! `forget:<absolute path>` (a recent project), `create-project:<name>`
//! (the create dialog with a fixed name), `git-diff:<path>` /
//! `git-diff-staged:<path>` (a change's diff in Changes), `git-history`,
//! `git-commit:<index>` (a History commit), `project-entry` (the Project
//! entry launcher), `import` / `import:other-apps` (the import dialog's
//! sources), `import-source:<id>` (one source's step), `explorer-drag:<x>` (drag the
//! Explorer's edge to `x` and release), `home-list` (the Homepage's List
//! layout), `home-hover:<index>` (a Homepage entry reached for) and
//! `home-actions:<index>` (its actions menu), `pin:<path>` (a file pinned
//! above the tree), `template` (a template
//! link's card, with `PUPPYONE_TEMPLATE_LAB`), `agents-fixture` /
//! `agents-fixture:<roster|thinking|done|empty|invite|invite-connecting>` (the Cloud Header with
//! fixture Agents, nobody asking to join, Claude Code thinking or just done, or nobody yet;
//! `invite`: nobody until the message
//! goes out, then Claude Code asks to join), `agents:<more|invite>` (their dialog),
//! `chats-fixture` (its chat apps: Telegram, Slack and WeCom, none added yet;
//! `chats-fixture:slack`: a Slack workspace already in, with channels to pick),
//! `agents-add[:<agent|slack|telegram|wecom>]` (the Agents dialog on where an
//! Agent can come in from, or on that place's steps), `slack-pick:<channel>`
//! (a Slack channel picked, once the channels are read), `agents-panel`
//! (the list under the Header's Agents entry), `computer-peek` (the Header
//! Computer button's live preview), `agents-copy` (the invite copied),
//! `agents-allow` (the first asking Agent let in), `agents-lapse` (the
//! message lapsed), `agents-overdue` (the Agent let in has not connected in time),
//! `agent-chat:<runtime id>` (a new chat on a detected
//! Agent), `agent-settled` (its session prepared or failed),
//! `agent-menu:<runtime id>` (the launcher's session menu open on a detected
//! Agent, which reads its models), `agent-models` (that read has landed),
//! `agent-menu-close` (that menu closed again), `agent-preview:<setup id>`
//! (that menu showing the install of an Agent one install away) and
//! `agent-install:<setup id>` (its Install pressed),
//! `agent-prompt:<text>` (the chat sends it), `agent-idle` (no turn
//! running), `agent-history` (History with discovery allowed) and
//! `agent-history-open` (its first chat opens), `chat-fixture[:long]` (the new chat
//! becomes a recorded conversation), `sidebar-fixture` (the ADE sidebar's
//! Spaces and cards), `sidebar-computers` (fixed computer rows above
//! and below a local history), `computers-panel:<step>` (the right side beside
//! them; `pictures`, `rows` and `overlay` are the looks of its page with every
//! device), `computer-screen:<index>=<png>` (a picture for one of their
//! screens), `locale:<code>` (the interface language),
//! `cloud-fixture` (its Cloud Machines),
//! `cloud-computer:<menu|ready|needs|signing|preparing|nohost|failed>` (a
//! new chat on a fixture cloud computer, its own CLI at that state),
//! `sidebar-search:<words>` (its search holds the words), `scroll-y:<by>,<x>,<y>` (a
//! wheel at a window point), `scroll-x:<by>,<x>,<y>` (a
//! horizontal wheel at a window point), `sidebar-layout:<layout>` (the ADE
//! sidebar's experimental layout, e.g. `computer_grid`), and in a file window `file-menu:<view|settings>` (a
//! title bar menu), `file-edit` (a space typed at the end of the first
//! line) and `blur` (focus leaves the document). The capture waits
//! for the homepage's project activity and an open diff. With
//! `PUPPYONE_CAPTURE_LIVE` the scenario replays in an ordinary foreground
//! window on the display link (`tools/frame-pacing.py` times its frames).
use crate::app::*;
use explorer::{MenuAt, RowTrigger};
use std::collections::VecDeque;

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Select(PathBuf),
    Expand(PathBuf),
    Collapse(PathBuf),
    Remember(PathBuf),
    Forget(PathBuf),
    CreateProject(String),
    GitDiff(String, bool),
    GitHistory,
    ProjectEntry,
    /// `import` / `import:other-apps`: the import dialog's sources, with the
    /// Other app imports experiment on for the second.
    Import(bool),
    /// `import-source:<id>`: one source's step.
    ImportSource(String),
    GitCommit(usize),
    Open(PathBuf),
    NodeMenu(PathBuf),
    CreateMenu(PathBuf),
    NewMenu,
    Context(f32, f32),
    Submenu,
    ExplorerDrag(f32),
    /// A wheel scroll of this many pixels down over the editor's middle.
    Scroll(f32),
    /// A horizontal wheel scroll of this many pixels right at a window point
    /// (`scroll-x:<by>,<x>,<y>`: a wide table's own scrolling).
    ScrollX(f32, f32, f32),
    /// A wheel scroll of this many pixels down at a window point
    /// (`scroll-y:<by>,<x>,<y>`: a list other than the editor).
    ScrollY(f32, f32, f32),
    /// A left click at a window point.
    Click(f32, f32),
    /// The Sub Theme for both colour modes.
    Pack(String),
    /// The colour mode (`dark` or `light`), switched while the window runs.
    Mode(bool),
    SidebarLayout(crate::features::settings::LeftSidebarLayout),
    /// Select an installed, validated data pack. Captures never compile source.
    WorkbenchTemplate(String),
    /// `sidebar-template:<package>/<view>`: an installed sidebar view.
    SidebarTemplate(String, String),
    /// `hidden-header`: the window without the Header (experimental).
    HiddenHeader,
    /// The pointer moved to a window point.
    Move(f32, f32),
    /// The pointer moves to (x, y) with the left button held (after
    /// `press`), as a drag does.
    Drag(f32, f32),
    /// The left button pressed / released at a window point (a drag is
    /// press, moves and release, each its own frame).
    Press(f32, f32),
    Release(f32, f32),
    Command(crate::app::Command),
    /// `wait:<ms>`: let asynchronous content (a web page) settle.
    Wait(u64),
    HomeList,
    /// `sign-in`: `CloudSignInDialog`, as the Home dock's sign-in opens it.
    SignIn,
    /// `hosts-fixture`: the owner's other computers of
    /// `#homepage-computers-visual-smoke`, this one sharing three folders.
    ComputersFixture,
    /// `updates-fixture:<preview>`: the update service in one state.
    UpdatesFixture(String),
    /// `plan-fixture:<state>`: Settings › Plan as `#cloud-plans-visual-smoke`
    /// shows it (`free`, `team`, `enterprise`, `scheduled`).
    PlanFixture(String),
    /// Offline ADE payment artboards; never performs a checkout.
    BillingFixture(String),
    /// `settings-fixture:<space>/<page>`: Settings by scope over a fixture
    /// account's three spaces (`settings_lab`).
    SettingsFixture(String),
    /// `workspace:<id>`: the switch to another space of that account, as its
    /// menu does it (with `PUPPYONE_MOTION_AT`, one point of the light).
    Workspace(String),
    /// `cloud-offline`: an available account with Cloud on, nothing behind it.
    CloudOffline,
    /// `host-share:<absolute path>`: the sharing dialog for that folder.
    SharedDirectory(PathBuf),
    HomeHover(usize),
    HomeActions(usize),
    /// `template`: a template link's card (with `PUPPYONE_TEMPLATE_LAB`).
    Template,
    /// `pin:<path>`: pin a file above the tree.
    Pin(PathBuf),
    /// `agents-fixture[:roster|empty]`: a hosted project's Agents, one
    /// asking to join; nobody asking; or nobody yet.
    AgentsFixture(String),
    /// `agents:<opener>`: the Agents dialog (`more` its roster, `invite` the invite).
    Agents(String),
    /// `chats-fixture`: the hosted project's chat apps, none added yet
    /// (`:slack`: with a Slack workspace in).
    ChatsFixture(bool),
    /// `slack-pick:<channel>`: that channel picked in Slack's list.
    SlackPick(String),
    /// `slack-fail:<taken|cancelled|expired|slack_error>`: Slack install failure state.
    SlackFail(String),
    /// `chat-card-fixture[:kyoto]`: ADE sidebar with Slack-origin Cloud session cards.
    ChatCardFixture(String),
    /// `chat-sync-fixture[:on|:off|:kyoto-approval|:kyoto-threads|:kyoto-off|:kyoto-long]`:
    /// Cloud conversation with Slack avatar badge, optional approval hint, and sync toggle.
    ChatSyncFixture(String),
    /// `agents-add[:<place>]`: the Agents dialog on the list of where an
    /// Agent can come in from, or on that place's steps.
    AgentsAdd(String),
    /// `agents-panel`: the list under the Header's Agents entry.
    AgentsPanel,
    /// `computer-peek`: the Header Computer button's live preview.
    ComputerPeek,
    /// `agents-copy`: the message copied; the invite waits for the Agent.
    AgentsCopy,
    /// `agents-allow`: the first Agent asking to join is let in.
    AgentsAllow,
    /// `agents-lapse`: the invite's message has lapsed.
    AgentsLapse,
    /// `agents-overdue`: the Agent let in has not connected in time.
    AgentsOverdue,
    FileMenu(crate::app::file_mode::FileMenu),
    FileEdit,
    Blur,
    /// `agent-chat:<runtime id>`: a new chat on a detected Agent.
    AgentChat(String),
    /// `agent-menu:<runtime id>`: the launcher's session menu open on a
    /// detected Agent.
    AgentMenu(String),
    /// `agent-models`: the active Agent's model check has landed.
    AgentModels,
    /// `agent-menu-close`: the launcher's session menu closed.
    AgentMenuClose,
    /// `agent-preview:<setup id>`: the open session menu shows the install of
    /// an Agent one install away.
    AgentPreview(String),
    /// `agent-install:<setup id>`: its Install pressed.
    AgentInstall(String),
    /// `agent-settled`: the chat's session is prepared, or failed.
    AgentSettled,
    /// `agent-prompt:<text>`: the active chat sends `text`.
    AgentPrompt(String),
    /// `agent-idle`: no chat has a running turn.
    AgentIdle,
    /// `agent-history`: the History browser, with discovery allowed.
    AgentHistory,
    /// `agent-history-open`: History opens its first chat.
    AgentHistoryOpen,
    /// `chat-fixture`: the new chat becomes a recorded conversation.
    ChatFixture,
    /// `sidebar-fixture`: the ADE sidebar's Spaces and cards, some running,
    /// waiting or unread.
    SidebarFixture,
    SidebarComputers,
    /// `locale:<code>`: the interface language.
    Locale(String),
    /// `computers-panel:<open|two-levels|all|wide|files|add|phone[-control|-screen|-restart|-lost]|index>`: the
    /// right side beside those rows, on a fixture account.
    ComputersPanel(String),
    /// `computer-screen:<index>=<png>`: what that computer's screen shows.
    ComputerScreen(String),
    PresetFixture,
    /// Compare styles with session icons visible in the same sidebar layout.
    StyleSidebar {
        combined: bool,
    },
    /// Exercise the real All Computers grid after hydrating the local fixture.
    OverviewFixture,
    /// After chat-fixture: a nested working directory and a second computer.
    LocationFixture,
    ShowContextDrawer,
    /// `cloud-fixture`: the ADE sidebar lists Cloud Machines, one in use.
    CloudFixture,
    /// A new chat on a fixture cloud computer, its own CLI at a state.
    CloudComputer(String),
    /// `sidebar-search:<words>`: the ADE sidebar's search holds the words.
    SidebarSearch(String),
}
fn parse(text: &str) -> VecDeque<Step> {
    text.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|step| {
            let (name, arg) = step.split_once(':').unwrap_or((step, ""));
            let path = || PathBuf::from(arg);
            Some(match name {
                "select" => Step::Select(path()),
                "expand" => Step::Expand(path()),
                "collapse" => Step::Collapse(path()),
                "remember" => Step::Remember(path()),
                "forget" => Step::Forget(path()),
                "create-project" => Step::CreateProject(arg.to_string()),
                "git-diff" => Step::GitDiff(arg.to_string(), false),
                "git-diff-staged" => Step::GitDiff(arg.to_string(), true),
                "git-history" => Step::GitHistory,
                "project-entry" => Step::ProjectEntry,
                "import" => Step::Import(arg == "other-apps"),
                "import-source" => Step::ImportSource(arg.to_string()),
                "git-commit" => Step::GitCommit(arg.parse().ok()?),
                "open" => Step::Open(path()),
                "node-menu" => Step::NodeMenu(path()),
                "create-menu" => Step::CreateMenu(path()),
                "new-menu" => Step::NewMenu,
                "context" => {
                    let (x, y) = arg.split_once(',')?;
                    Step::Context(x.trim().parse().ok()?, y.trim().parse().ok()?)
                }
                "submenu" => Step::Submenu,
                "explorer-drag" => Step::ExplorerDrag(arg.trim().parse().ok()?),
                "project-menu" => Step::Command(crate::app::Command::ProjectMenu),
                "location-menu" => Step::Command(crate::app::Command::LocationMenu),
                "changes" => Step::Command(crate::app::Command::Changes),
                "agent" => Step::Command(crate::app::Command::ToggleRightSidebar),
                // `view:agent` / `view:files`: the window's workspace view.
                "view" => Step::Command(crate::app::Command::SetWorkspaceView(match arg.trim() {
                    "agent" => crate::features::settings::WorkspaceView::Agent,
                    _ => crate::features::settings::WorkspaceView::Files,
                })),
                "toggle-explorer" => Step::Command(crate::app::Command::ToggleExplorer),
                "home" => Step::Command(crate::app::Command::Home),
                "wait" => Step::Wait(arg.trim().parse().ok()?),
                "scroll" => Step::Scroll(arg.trim().parse().ok()?),
                "scroll-x" | "scroll-y" => {
                    let n: Vec<f32> = arg
                        .split(',')
                        .map(|v| v.trim().parse().ok())
                        .collect::<Option<_>>()?;
                    let [by, x, y] = n[..] else { return None };
                    if name == "scroll-x" {
                        Step::ScrollX(by, x, y)
                    } else {
                        Step::ScrollY(by, x, y)
                    }
                }
                "pack" => Step::Pack(arg.trim().to_owned()),
                "mode" => Step::Mode(arg.trim() == "dark"),
                "workbench-template" => Step::WorkbenchTemplate(arg.trim().to_owned()),
                "sidebar-template" => {
                    let (package, view) = arg.trim().split_once('/')?;
                    Step::SidebarTemplate(package.to_owned(), view.to_owned())
                }
                // `sidebar-layout:<default|arc|computer_rail|computer_grid|machine_sections|two_line>`.
                "sidebar-layout" => Step::SidebarLayout(
                    serde_json::from_value(serde_json::Value::String(arg.trim().to_owned()))
                        .ok()?,
                ),
                "hidden-header" => Step::HiddenHeader,
                "click" | "move" | "drag" | "press" | "release" => {
                    let n: Vec<f32> = arg
                        .split(',')
                        .map(|v| v.trim().parse().ok())
                        .collect::<Option<_>>()?;
                    match (name, n.as_slice()) {
                        ("click", &[x, y]) => Step::Click(x, y),
                        ("move", &[x, y]) => Step::Move(x, y),
                        ("drag", &[x, y]) => Step::Drag(x, y),
                        ("press", &[x, y]) => Step::Press(x, y),
                        ("release", &[x, y]) => Step::Release(x, y),
                        _ => return None,
                    }
                }
                "home-list" => Step::HomeList,
                "sign-in" => Step::SignIn,
                "hosts-fixture" => Step::ComputersFixture,
                "plan-fixture" => Step::PlanFixture(arg.to_string()),
                "billing-fixture" => Step::BillingFixture(arg.to_string()),
                "settings-fixture" => Step::SettingsFixture(arg.to_string()),
                "workspace" => Step::Workspace(arg.trim().to_string()),
                "cloud-offline" => Step::CloudOffline,
                "updates-fixture" => Step::UpdatesFixture(arg.to_string()),
                "host-share" => Step::SharedDirectory(path()),
                "home-hover" => Step::HomeHover(arg.trim().parse().ok()?),
                "home-actions" => Step::HomeActions(arg.trim().parse().ok()?),
                "template" => Step::Template,
                "pin" => Step::Pin(path()),
                "agents-fixture" => Step::AgentsFixture(arg.to_string()),
                "agents" => Step::Agents(arg.to_string()),
                "chats-fixture" => Step::ChatsFixture(arg.trim() == "slack"),
                "slack-pick" => Step::SlackPick(arg.trim().trim_start_matches('#').to_owned()),
                "slack-fail" => Step::SlackFail(arg.trim().to_owned()),
                "chat-card-fixture" => Step::ChatCardFixture(arg.trim().to_owned()),
                "chat-sync-fixture" => Step::ChatSyncFixture(if arg.trim().is_empty() {
                    "on".into()
                } else {
                    arg.trim().to_owned()
                }),
                "agents-add" => Step::AgentsAdd(arg.to_string()),
                "agents-panel" => Step::AgentsPanel,
                "computer-peek" => Step::ComputerPeek,
                "agents-copy" => Step::AgentsCopy,
                "agents-allow" => Step::AgentsAllow,
                "agents-lapse" => Step::AgentsLapse,
                "agents-overdue" => Step::AgentsOverdue,
                "file-menu" => Step::FileMenu(match arg {
                    "settings" => crate::app::file_mode::FileMenu::Settings,
                    _ => crate::app::file_mode::FileMenu::View,
                }),
                "file-edit" => Step::FileEdit,
                "blur" => Step::Blur,
                "agent-chat" => Step::AgentChat(arg.to_string()),
                "agent-settled" => Step::AgentSettled,
                "agent-menu" => Step::AgentMenu(arg.to_string()),
                "agent-models" => Step::AgentModels,
                "agent-menu-close" => Step::AgentMenuClose,
                "agent-preview" => Step::AgentPreview(arg.to_string()),
                "agent-install" => Step::AgentInstall(arg.to_string()),
                "agent-prompt" => Step::AgentPrompt(arg.to_string()),
                "agent-idle" => Step::AgentIdle,
                "agent-history" => Step::AgentHistory,
                "agent-history-open" => Step::AgentHistoryOpen,
                "chat-fixture" => Step::ChatFixture,
                "sidebar-fixture" => Step::SidebarFixture,
                "sidebar-computers" => Step::SidebarComputers,
                "locale" => Step::Locale(arg.to_string()),
                "computers-panel" => Step::ComputersPanel(arg.to_string()),
                "computer-screen" => Step::ComputerScreen(arg.to_string()),
                "preset-fixture" => Step::PresetFixture,
                "style-grid" => Step::StyleSidebar { combined: false },
                "style-combined" => Step::StyleSidebar { combined: true },
                "overview-fixture" => Step::OverviewFixture,
                "location-fixture" => Step::LocationFixture,
                "show-context-drawer" => Step::ShowContextDrawer,
                "cloud-fixture" => Step::CloudFixture,
                "cloud-computer" => Step::CloudComputer(arg.to_string()),
                "sidebar-search" => Step::SidebarSearch(arg.to_string()),
                other => {
                    po_platform::diagnosticln!("Unknown capture step {other:?}");
                    return None;
                }
            })
        })
        .collect()
}
pub(in crate::app) struct CaptureScenario {
    steps: VecDeque<Step>,
    standalone_preset: bool,
    /// When the current `wait:` step began.
    waiting: Option<std::time::Instant>,
    /// Frames painted since the last step, so anchors and layout settle.
    frames: u32,
    /// The next step is waiting to run after this frame.
    applying: bool,
    started: std::time::Instant,
}
impl CaptureScenario {
    pub fn from_env() -> Option<Self> {
        let text = std::env::var("PUPPYONE_CAPTURE_SCENARIO").ok()?;
        let steps = parse(&text);
        // Presets supply their own sessions and chat. There is no project
        // or Git snapshot to wait for. Mixed scenarios keep the normal gate.
        let standalone_preset = steps.iter().any(|s| matches!(s, Step::PresetFixture))
            && steps.iter().all(|s| {
                // Clearing hover outside the window needs no project data.
                if matches!(s, Step::Move(x, y) if *x < 0. && *y < 0.) {
                    return true;
                }
                matches!(
                    s,
                    Step::PresetFixture
                        | Step::StyleSidebar { .. }
                        | Step::SidebarComputers
                        | Step::Locale(_)
                        | Step::ComputersPanel(_)
                        | Step::ComputerScreen(_)
                        | Step::OverviewFixture
                        | Step::ChatFixture
                        | Step::LocationFixture
                        | Step::ShowContextDrawer
                        | Step::WorkbenchTemplate(_)
                        | Step::SidebarTemplate(_, _)
                        | Step::Wait(_)
                        | Step::Command(crate::app::Command::SetWorkspaceView(
                            crate::features::settings::WorkspaceView::Agent
                        ))
                )
            });
        Some(Self {
            steps,
            standalone_preset,
            waiting: None,
            frames: 0,
            applying: false,
            started: std::time::Instant::now(),
        })
    }
}
impl Shell {
    /// Runs at most one step per painted frame; `true` once the scenario has
    /// finished and the last state has painted.
    /// After a frame: the scenario's next step; `true` once it is done.
    pub(in crate::app) fn advance_capture_scenario(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut scenario) = self.frame.capture_scenario.take() else {
            return true;
        };
        let done = self.step_capture_scenario(&mut scenario, window, cx);
        self.frame.capture_scenario = Some(scenario);
        done
    }
    fn step_capture_scenario(
        &mut self,
        scenario: &mut CaptureScenario,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let timed_out = scenario.started.elapsed() > std::time::Duration::from_secs(20);
        // The real workspace and its Git status must be in place first.
        // A file window has no Explorer rows or Git; its file must be open.
        let file = self.file_mode();
        // A file window held loading or showing it cannot open is settled.
        let file_settled = self
            .file
            .as_ref()
            .is_some_and(|f| f.read(cx).shown(cx) != crate::app::file_mode::Shown::Document)
            || file && std::env::var_os("PUPPYONE_FILE_HOLD").is_some();
        let workspace_ready = file_settled
            || self.files(cx).workspace.is_some()
                && !self.session.project.read(cx).record.fixture
                && (file || !self.explorer.session.read(cx).tree().rows.is_empty())
                && (!file || self.files(cx).opened().is_some())
                && !self.files(cx).busy()
                && !self.files(cx).folder_busy;
        let git_ready = file || self.context.source_control.read(cx).snapshot.is_some();
        if !scenario.standalone_preset && !(workspace_ready && git_ready) && !timed_out {
            return false;
        }
        scenario.frames += 1;
        if scenario.frames < 3 {
            return false;
        }
        let Some(step) = scenario.steps.front().cloned() else {
            let reading =
                self.home.read(cx).reading || self.context.source_control.read(cx).reading_detail();
            return scenario.standalone_preset || !reading || timed_out;
        };
        if let Step::Wait(ms) = step {
            let began = *scenario.waiting.get_or_insert_with(std::time::Instant::now);
            if began.elapsed() < std::time::Duration::from_millis(ms) {
                return false;
            }
            scenario.waiting = None;
            scenario.steps.pop_front();
            return false;
        }
        // A step changes state, so it runs after the frame, not while it
        // renders: what it changes then reaches every view that shows it.
        if !std::mem::replace(&mut scenario.applying, true) {
            cx.defer_in(window, move |s, window, cx| {
                let Some(mut scenario) = s.frame.capture_scenario.take() else {
                    return;
                };
                scenario.applying = false;
                if !s.apply_capture_step(&step, window, cx) && !timed_out {
                    // Wait for the state the step needs (a loaded folder, a
                    // painted row).
                } else {
                    scenario.steps.pop_front();
                    scenario.frames = 0;
                }
                s.frame.capture_scenario = Some(scenario);
                cx.notify();
            });
        }
        false
    }
    /// `false` while the step cannot run yet.
    fn apply_capture_step(
        &mut self,
        step: &Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match step {
            Step::Select(path) => {
                if !self
                    .explorer
                    .session
                    .update(cx, |e, cx| e.capture_select(path, cx))
                {
                    return false;
                }
            }
            Step::Expand(path) => {
                if !self
                    .explorer
                    .session
                    .update(cx, |e, cx| e.capture_expand(path, cx))
                {
                    return false;
                }
            }
            Step::Remember(path) => {
                let path = path.clone();
                self.prefs.store.update(cx, |p, cx| {
                    p.change(|p| p.remember_project(&path, 1_792_800_000), cx)
                });
            }
            Step::Forget(path) => {
                let path = path.clone();
                self.prefs
                    .store
                    .update(cx, |p, cx| p.change(|p| p.forget_project(&path), cx));
            }
            Step::GitDiff(path, staged) => {
                let (path, staged) = (path.clone(), *staged);
                if !self
                    .context
                    .source_control
                    .update(cx, |s, cx| s.select_path(&path, staged, cx))
                {
                    return false;
                }
            }
            Step::GitHistory => self
                .context
                .source_control
                .update(cx, |s, cx| s.open_history(cx)),
            Step::ProjectEntry => self.home.update(cx, |h, cx| h.open_project_entry(cx)),
            Step::Import(other_apps) => {
                let other_apps = *other_apps;
                self.prefs.store.update(cx, |p, _| {
                    p.state.experimental.other_app_imports = other_apps
                });
                self.home.update(cx, |h, cx| h.begin_import(window, cx));
            }
            Step::ImportSource(id) => {
                let id = id.clone();
                self.home
                    .update(cx, |h, cx| h.choose_import_source(&id, window, cx));
            }
            Step::ExplorerDrag(x) => {
                let at = |x: f32| point(px(x), px(400.));
                let (from, to) = (at(self.frame.layout.editor.x), at(*x));
                self.panes.update(cx, |p, cx| {
                    p.begin_drag(crate::app::Side::Start, from, cx);
                    p.move_drag(to, cx);
                    p.end_drag(true, cx);
                });
            }
            Step::Scroll(by) => {
                let e = self.frame.layout.editor;
                window.dispatch_event(
                    PlatformInput::ScrollWheel(ScrollWheelEvent {
                        position: point(px(e.x + e.w / 2.), px(e.y + e.h / 2.)),
                        delta: ScrollDelta::Pixels(point(px(0.), px(-*by))),
                        modifiers: Modifiers::default(),
                        touch_phase: TouchPhase::Moved,
                    }),
                    cx,
                );
            }
            Step::ScrollX(by, x, y) | Step::ScrollY(by, x, y) => {
                let delta = if matches!(step, Step::ScrollX(..)) {
                    point(px(-*by), px(0.))
                } else {
                    point(px(0.), px(-*by))
                };
                window.dispatch_event(
                    PlatformInput::ScrollWheel(ScrollWheelEvent {
                        position: point(px(*x), px(*y)),
                        delta: ScrollDelta::Pixels(delta),
                        modifiers: Modifiers::default(),
                        touch_phase: TouchPhase::Moved,
                    }),
                    cx,
                );
            }
            Step::Move(x, y) => {
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(*x), px(*y)),
                        pressed_button: None,
                        modifiers: Modifiers::default(),
                    }),
                    cx,
                );
            }
            Step::Drag(x, y) => {
                window.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position: point(px(*x), px(*y)),
                        pressed_button: Some(MouseButton::Left),
                        modifiers: Modifiers::default(),
                    }),
                    cx,
                );
            }
            Step::Press(x, y) => {
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Left,
                        position: point(px(*x), px(*y)),
                        modifiers: Modifiers::default(),
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
            }
            Step::Release(x, y) => {
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Left,
                        position: point(px(*x), px(*y)),
                        modifiers: Modifiers::default(),
                        click_count: 1,
                    }),
                    cx,
                );
            }
            Step::Click(x, y) => {
                let position = point(px(*x), px(*y));
                // A template action can read or update Shell. Dispatch outside
                // the scenario's Shell lease, as a real platform click does.
                window.defer(cx, move |window, cx| {
                    window.dispatch_event(
                        PlatformInput::MouseDown(MouseDownEvent {
                            button: MouseButton::Left,
                            position,
                            modifiers: Modifiers::default(),
                            click_count: 1,
                            first_mouse: false,
                        }),
                        cx,
                    );
                    window.dispatch_event(
                        PlatformInput::MouseUp(MouseUpEvent {
                            button: MouseButton::Left,
                            position,
                            modifiers: Modifiers::default(),
                            click_count: 1,
                        }),
                        cx,
                    );
                });
            }
            Step::GitCommit(index) => {
                let index = *index;
                if !self
                    .context
                    .source_control
                    .update(cx, |s, cx| s.select_commit(index, cx))
                {
                    return false;
                }
            }
            Step::CreateProject(name) => {
                let name = name.clone();
                self.home
                    .update(cx, |h, cx| h.capture_create_project(name, window, cx));
            }
            Step::Collapse(path) => {
                if self
                    .explorer
                    .session
                    .read(cx)
                    .tree()
                    .index_of(path)
                    .is_none()
                {
                    return false;
                }
                self.explorer
                    .session
                    .update(cx, |e, cx| e.set_expanded(path, false, cx));
            }
            Step::Open(path) => self
                .session
                .docs
                .update(cx, |d, _| d.begin(Intent::OpenFile(path.clone()))),
            Step::NodeMenu(path) => {
                let Some(index) = self.explorer.session.read(cx).tree().index_of(path) else {
                    return false;
                };
                let at = MenuAt::Row(path.clone(), RowTrigger::More);
                self.explorer
                    .view
                    .update(cx, |e, cx| e.open_node_menu(index, at, cx));
            }
            Step::CreateMenu(path) => {
                let at = MenuAt::Row(path.clone(), RowTrigger::Create);
                self.explorer
                    .view
                    .update(cx, |e, cx| e.open_create_menu(path.clone(), at, cx));
            }
            Step::NewMenu => self.explorer.view.update(cx, |e, cx| {
                e.open_create_menu(PathBuf::new(), MenuAt::NewRow, cx)
            }),
            Step::Context(x, y) => {
                let position = point(px(*x), px(*y));
                self.explorer
                    .view
                    .update(cx, |e, cx| match e.row_at(position, cx) {
                        Some(index) => e.open_node_menu(index, MenuAt::Pointer(position), cx),
                        None => e.open_create_menu(PathBuf::new(), MenuAt::Pointer(position), cx),
                    });
            }
            Step::Submenu => self
                .explorer
                .view
                .update(cx, |e, cx| e.capture_open_submenu(cx)),
            Step::Command(command) => self.command(*command, window, cx),
            Step::Wait(_) => {}
            Step::AgentChat(runtime_id) => {
                if !self
                    .agent
                    .launcher
                    .update(cx, |w, cx| w.capture_new_chat(runtime_id, window, cx))
                {
                    return false;
                }
            }
            Step::AgentMenu(runtime_id) => {
                if !self
                    .agent
                    .launcher
                    .update(cx, |l, cx| l.capture_agent_menu(runtime_id, cx))
                {
                    return false;
                }
            }
            Step::AgentMenuClose => self
                .agent
                .launcher
                .update(cx, |l, cx| l.capture_close_menu(cx)),
            Step::AgentPreview(setup_id) => {
                if !self
                    .agent
                    .launcher
                    .update(cx, |l, cx| l.capture_install_preview(setup_id, false, cx))
                {
                    return false;
                }
            }
            Step::AgentInstall(setup_id) => {
                if !self
                    .agent
                    .launcher
                    .update(cx, |l, cx| l.capture_install_preview(setup_id, true, cx))
                {
                    return false;
                }
            }
            Step::AgentModels => {
                if !self.agent.launcher.read(cx).capture_models_checked(cx) {
                    return false;
                }
            }
            Step::AgentSettled => {
                if !self.agent.launcher.read(cx).capture_agent_settled(cx) {
                    return false;
                }
            }
            Step::AgentPrompt(text) => {
                if !self.agent.launcher.read(cx).capture_agent_prompt(text, cx) {
                    return false;
                }
            }
            Step::AgentIdle => {
                if !self.agent.launcher.read(cx).capture_agent_idle(cx) {
                    return false;
                }
            }
            Step::AgentHistory => {
                if !self
                    .agent
                    .launcher
                    .update(cx, |w, cx| w.capture_history(window, cx))
                {
                    return false;
                }
            }
            Step::AgentHistoryOpen => {
                if !self
                    .agent
                    .launcher
                    .update(cx, |w, cx| w.capture_history_open(window, cx))
                {
                    return false;
                }
            }
            Step::ChatFixture => {
                if !self
                    .agent
                    .launcher
                    .update(cx, |l, cx| l.capture_chat(window, cx))
                {
                    return false;
                }
            }
            Step::LocationFixture => {
                let Some(tab) = self.agent.bench.read(cx).active_tab() else {
                    return false;
                };
                let root = crate::platform::paths::home_dir()
                    .join("code")
                    .join("puppyone");
                self.agent
                    .bench
                    .update(cx, |b, cx| b.set_tab_root(tab, root, cx));
                let catalog = serde_json::json!({"devices": [{
                    "id": "22222222-2222-4222-8222-222222222222", "name": "ThinkPad",
                    "platform": "windows", "online": true, "state": "active",
                    "folders": [{"id":"33333333-3333-4333-8333-333333333333", "name":"site",
                        "state":"active", "revision":1, "capabilities":["folder.read"]}]
                }]});
                let response = catalog.clone();
                let (broker, browser) =
                    po_client::cloud_access::account::responding_account_fixture(
                        std::sync::Arc::new(move |request| {
                            if request.path.starts_with("/hosts") {
                                Ok(response.clone())
                            } else {
                                Ok(serde_json::json!({"code": 0, "data": []}))
                            }
                        }),
                    );
                crate::features::cloud::account::install_fixture(broker, browser, cx);
                crate::features::computers::global(cx).update(cx, |h, cx| {
                    h.ensure(true, false, false, cx);
                    h.install_fixture(&catalog, "11111111-1111-4111-8111-111111111111", cx);
                    cx.notify();
                });
            }
            Step::SidebarFixture => self.agent.sessions.update(cx, |s, cx| s.lab_fixture(cx)),
            Step::SidebarComputers => {
                use po_client::application::computers::cloud::{ComputerState, ComputeStatus, Observation};
                self.prefs.store.update(cx, |p, cx| {
                    p.change(|p| p.experimental.sidebar_computers = true, cx);
                });
                self.agent.sidebar.update(cx, |s, cx| s.lab_cloud(cx));
                // Exercise every light in a single offline capture. Leave the
                // last project unprobed to show the hollow unknown indicator.
                crate::features::cloud::global_computer_agents(cx).update(cx, |store, cx| {
                    store.lab_state("lab-puppy-issues", "ready", cx);
                    store.lab_set_state(
                        "lab-5d5c",
                        ComputerState::Observed(Observation {
                            power: ComputeStatus::Asleep,
                            ..Default::default()
                        }),
                    );
                    store.lab_set_state("lab-68d5", ComputerState::Reaching);
                    store.lab_set_state("lab-44f1", ComputerState::Failed("offline".into()));
                    cx.notify();
                });
            }
            Step::Locale(code) => {
                let code = code.clone();
                self.prefs
                    .store
                    .update(cx, |p, cx| p.change(|p| p.locale = code, cx));
            }
            Step::ComputersPanel(arg) => {
                let arg = arg.clone();
                self.capture_computers_panel(&arg, window, cx);
            }
            Step::ComputerScreen(arg) => {
                let Some((index, path)) = arg.split_once('=') else {
                    return false;
                };
                let machine = index
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.agent.sidebar.read(cx).computers(cx).into_iter().nth(i))
                    .map(|c| c.machine);
                if let Some(machine) = machine
                    && let Ok(bytes) = std::fs::read(path)
                {
                    self.cloud
                        .read(cx)
                        .screen
                        .clone()
                        .update(cx, |s, cx| s.show_for_lab(machine, &bytes, cx));
                }
            }
            Step::PresetFixture => self.agent.sessions.update(cx, |s, cx| s.lab_preset(cx)),
            Step::StyleSidebar { combined } => self.prefs.store.update(cx, |p, cx| {
                // The combined sidebar has no Home grid. The icon-hiding
                // preference applies only to Default, never to a renamed copy.
                p.change(
                    |p| {
                        let e = &mut p.experimental;
                        e.left_sidebar_layout =
                            crate::features::settings::LeftSidebarLayout::ComputerGrid;
                        e.sidebar_computers = *combined;
                        e.hide_sidebar_session_icons = false;
                    },
                    cx,
                )
            }),
            Step::OverviewFixture => {
                crate::features::flags::enable_overview_fixture(cx);
                self.show_overview(window, cx);
            }
            Step::ShowContextDrawer => self.panes.update(cx, |p, cx| {
                p.set_right_open(true, cx);
            }),
            Step::CloudFixture => self.agent.sidebar.update(cx, |s, cx| s.lab_cloud(cx)),
            Step::CloudComputer(state) => {
                let state = state.clone();
                if !self
                    .agent
                    .launcher
                    .update(cx, |l, cx| l.capture_cloud_computer(&state, cx))
                {
                    return false;
                }
            }
            Step::SidebarSearch(words) => {
                let words = words.clone();
                self.agent
                    .sidebar
                    .update(cx, |s, cx| s.lab_search(&words, window, cx));
            }
            Step::ComputersFixture => {
                const THIS: &str = "11111111-1111-4111-8111-111111111111";
                let folder = |id: &str, name: &str, write: bool| {
                    let mut capabilities = vec!["folder.read"];
                    if write {
                        capabilities.push("folder.write");
                    }
                    serde_json::json!({"id": id, "name": name, "state": "active", "revision": 1,
                        "capabilities": capabilities})
                };
                let id = |n: u8| format!("{n:08x}-0000-4000-8000-{n:012x}");
                let catalog = serde_json::json!({"devices": [
                    {"id": THIS, "name": "Guantum’s MacBook Pro", "online": true, "state": "active",
                        "folders": [folder(&id(1), "ditherit", false), folder(&id(2), "puppyone Vault", true),
                            folder(&id(3), "To-Do-List", false)]},
                    {"id": "22222222-2222-4222-8222-222222222222", "name": "Studio Mac", "online": true,
                        "state": "active", "folders": [folder(&id(11), "design-system", true),
                            folder(&id(12), "launch-video", false), folder(&id(13), "photos 2026", false),
                            folder(&id(14), "puppyone-website", true), folder(&id(15), "research notes", false)]},
                    {"id": "33333333-3333-4333-8333-333333333333", "name": "Office PC", "online": false,
                        "state": "active", "folders": [folder(&id(21), "Contracts", false),
                            folder(&id(22), "Finance 2026", true)]},
                    {"id": "44444444-4444-4444-8444-444444444444", "name": "home-server", "online": true,
                        "state": "active", "folders": []},
                ]});
                crate::features::computers::global(cx).update(cx, |h, cx| {
                    h.install_fixture(&catalog, THIS, cx);
                    cx.notify();
                });
                // This computer's own folders, three of them shared.
                let base = std::path::Path::new("/tmp/po-cap/hosts-fixture");
                let local = [
                    ("ditherit", Some(id(1))),
                    ("puppyone Vault", Some(id(2))),
                    ("To-Do-List", Some(id(3))),
                    ("marketing-pitch", None),
                    ("my disk", None),
                    ("ontology demo", None),
                    ("VC pitch", None),
                ];
                self.prefs.store.update(cx, |p, cx| {
                    p.change(
                        |p| {
                            for (index, (name, folder)) in local.iter().enumerate() {
                                let path = base.join(name);
                                let _ = std::fs::create_dir_all(&path);
                                p.remember_project(&path, 100 + index as u64);
                                p.mark_shared(&path, folder.clone());
                            }
                        },
                        cx,
                    )
                });
            }
            Step::Mode(dark) => {
                let mode = if *dark {
                    crate::features::settings::ThemeMode::Dark
                } else {
                    crate::features::settings::ThemeMode::Light
                };
                self.prefs
                    .store
                    .update(cx, |p, cx| p.change(|p| p.theme_mode = mode, cx))
            }
            Step::WorkbenchTemplate(name) => self.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| p.experimental.workbench_template = Some(name.clone()),
                    cx,
                )
            }),
            Step::SidebarTemplate(package, view) => self.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| {
                        p.experimental.left_sidebar_template = Some((package.clone(), view.clone()))
                    },
                    cx,
                )
            }),
            Step::SidebarLayout(layout) => {
                let layout = *layout;
                self.prefs.store.update(cx, |p, cx| {
                    p.change(|p| p.experimental.left_sidebar_layout = layout, cx)
                })
            }
            Step::HiddenHeader => self.prefs.store.update(cx, |p, cx| {
                p.change(|p| p.experimental.hidden_header = true, cx)
            }),
            Step::Pack(id) => self.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| {
                        p.sub_theme_ids = crate::features::settings::SubThemeIds {
                            light: id.clone(),
                            dark: id.clone(),
                        }
                    },
                    cx,
                )
            }),
            Step::SignIn => self.cloud.update(cx, |c, cx| c.open_sign_in(window, cx)),
            Step::HomeList => self.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| p.homepage_project_layout = crate::features::settings::HomepageLayout::List,
                    cx,
                )
            }),
            Step::HomeHover(index) => {
                let index = *index;
                if !self.home.update(cx, |h, cx| h.capture_hover(index, cx)) {
                    return false;
                }
            }
            Step::HomeActions(index) => {
                let index = *index;
                if !self
                    .home
                    .update(cx, |h, cx| h.capture_actions(index, window, cx))
                {
                    return false;
                }
            }
            Step::Pin(path) => {
                let path = path.clone();
                self.explorer
                    .session
                    .update(cx, |e, cx| e.toggle_pin(&path, cx));
            }
            Step::UpdatesFixture(preview) => {
                crate::features::updates::install_fixture(preview, cx);
            }
            Step::CloudOffline => {
                crate::features::cloud::account::install_offline(cx);
                self.prefs.store.update(cx, |p, cx| {
                    p.state.experimental.cloud_workspace = true;
                    cx.notify();
                });
            }
            Step::BillingFixture(state) => {
                crate::features::cloud::account::install_offline(cx);
                if state == "gate" || state == "account" {
                    self.agent.sidebar.update(cx, |_, cx| cx.notify());
                } else if state == "sign-in"
                    || state.starts_with("sign-in-")
                    || state == "add"
                    || state == "sign-wait"
                {
                    self.cloud
                        .update(cx, |c, cx| c.ade_login_lab(state, window, cx));
                } else {
                    let settings = self.dialogs.read(cx).settings.clone();
                    settings.update(cx, |s, cx| s.install_billing_lab(state, cx));
                }
            }
            Step::PlanFixture(state) => {
                // An available account and Cloud with payments, nothing behind them.
                crate::features::cloud::account::install_offline(cx);
                self.prefs.store.update(cx, |p, _| {
                    p.state.experimental.cloud_workspace = true;
                    p.state.experimental.payments = true;
                });
                self.open_modal(Modal::Task(Task::Settings), cx);
                let settings = self.dialogs.read(cx).settings.clone();
                settings.update(cx, |s, cx| s.install_plan_lab(state, cx));
            }
            Step::SettingsFixture(case) => {
                let case = case.clone();
                self.lab_settings(&case, cx);
            }
            Step::Workspace(id) => {
                use crate::features::cloud;
                let id = id.clone();
                let Some(key) = cloud::current_memberships(cx)
                    .and_then(|m| m.authority())
                    .map(str::to_owned)
                else {
                    return false;
                };
                cloud::switch_organization(&key, &id, cx);
            }
            Step::SharedDirectory(path) => {
                let path = path.clone();
                self.cloud
                    .update(cx, |c, cx| c.request_device_sharing(path, window, cx));
            }
            Step::Template => self.home.update(cx, |h, cx| {
                h.open_template_link(
                    "https://www.puppyone.ai/t/0d3b7a4e-1f2a-4b5c-8d9e-0123456789ab".into(),
                    window,
                    cx,
                )
            }),
            Step::AgentsFixture(variant) => {
                let client = crate::features::cloud::lab_agents_client(variant);
                let name = self.session.project.read(cx).record.name.clone();
                self.cloud.update(cx, |c, cx| {
                    c.capture_hosted = true;
                    c.agents.update(cx, |a, cx| {
                        a.attach_client("lab-project", &name, client, cx);
                        if variant == "done" {
                            a.capture_done("claude", cx);
                        }
                    });
                });
            }
            Step::Agents(opener) => {
                use crate::features::cloud::Opener;
                if !self.cloud.read(cx).agents.read(cx).manageable {
                    return false;
                }
                let opener = match opener.as_str() {
                    "invite" => Opener::Invite,
                    _ => Opener::More,
                };
                self.cloud
                    .update(cx, |c, cx| c.press_agents(opener, window, cx));
            }
            Step::ChatsFixture(slack) => {
                let client = crate::features::cloud::lab_chats_client(*slack);
                self.cloud.update(cx, |c, cx| {
                    c.capture_hosted = true;
                    c.chats.update(cx, |chats, cx| {
                        chats.attach_client("lab-project", client, cx)
                    })
                });
            }
            Step::SlackPick(name) => {
                let chats = self.cloud.read(cx).chats.clone();
                let id = chats.read(cx).flow.as_ref().and_then(|f| {
                    f.channels
                        .as_ref()?
                        .channels
                        .iter()
                        .find(|c| &c.name == name)
                        .map(|c| c.id.clone())
                });
                let Some(id) = id else {
                    return false;
                };
                chats.update(cx, |c, cx| c.select_channel(&id, cx));
            }
            Step::SlackFail(kind) => {
                use crate::features::cloud::SlackInstallFailure;
                let reason = match kind.as_str() {
                    "taken" => SlackInstallFailure::Taken {
                        team: Some("Acme".into()),
                    },
                    "cancelled" => SlackInstallFailure::Cancelled {
                        team: Some("Acme".into()),
                    },
                    "expired" => SlackInstallFailure::Expired,
                    _ => SlackInstallFailure::SlackError,
                };
                let chats = self.cloud.read(cx).chats.clone();
                chats.update(cx, |c, cx| c.capture_slack_fail(reason, cx));
            }
            Step::ChatCardFixture(variant) => {
                use po_client::cloud_access::chat_metadata::Session as CloudSession;
                use po_client::cloud_access::chat_apps::{ChatSessions, Platform, SessionLink};
                self.command(
                    Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
                    window,
                    cx,
                );
                if variant == "kyoto" {
                    self.agent.sidebar.update(cx, |s, cx| s.lab_cloud_kyoto(cx));
                    let make_session = |id: &str, title: &str, updated_at: &str| CloudSession {
                        id: id.into(),
                        agent_id: "agent-1".into(),
                        title: Some(title.into()),
                        mode: "cloud_pi".into(),
                        visibility: Some("project".into()),
                        owner_user_id: Some("user-lin".into()),
                        owner_name: Some("小林".into()),
                        updated_at: updated_at.into(),
                    };
                    let remote_sessions = vec![
                        make_session(
                            "sess-kyoto-1",
                            "[Slack · #kyoto-trip · 阿杰]\n订嵯峨野小火车",
                            "2026-12-08T10:05:00Z",
                        ),
                        make_session(
                            "sess-kyoto-2",
                            "[Slack · #kyoto-trip · 阿杰]\n酒店换到岚山附近",
                            "2026-12-08T10:04:00Z",
                        ),
                        make_session(
                            "sess-kyoto-3",
                            "[Slack · #kyoto-trip · 小林]\n把第三天改成岚山",
                            "2026-12-08T10:03:00Z",
                        ),
                        make_session("sess-kyoto-4", "排第一天", "2026-12-08T10:02:00Z"),
                        make_session("sess-kyoto-5", "比较三家酒店", "2026-12-08T10:01:00Z"),
                    ];
                    self.agent.sessions.update(cx, |s, cx| {
                        s.lab_slack_cloud_cards(
                            "lab-kyoto-trip",
                            &remote_sessions,
                            Some("sess-kyoto-1"),
                            cx,
                        );
                    });
                    let slack_link = |idx: usize, sid: &str| SessionLink {
                        thread_id: format!("th-kyoto-{idx}"),
                        conversation_id: "conv-kyoto".into(),
                        session_id: sid.into(),
                        platform: Platform::Slack,
                        chat_name: "#kyoto-trip".into(),
                        chat_kind: "group".into(),
                        synced: true,
                        muted: false,
                        active: true,
                        can_approve_in_chat: true,
                    };
                    crate::features::cloud::global_chat_sessions(cx).update(cx, |idx, cx| {
                        idx.set_fixture_sessions(
                            "lab-kyoto-trip",
                            ChatSessions {
                                can_manage: true,
                                sessions: vec![
                                    slack_link(1, "sess-kyoto-1"),
                                    slack_link(2, "sess-kyoto-2"),
                                    slack_link(3, "sess-kyoto-3"),
                                ],
                                runs: Vec::new(),
                            },
                            cx,
                        );
                    });
                } else {
                    self.agent.sidebar.update(cx, |s, cx| s.lab_cloud(cx));
                    self.agent.sessions.update(cx, |s, cx| {
                        let card_id =
                            s.ensure_cloud_session_card("lab-puppy-issues", "sess-slack-1", cx);
                        s.rename_card(&card_id, "Update pricing from #launch", cx);
                    });
                    crate::features::cloud::global_chat_sessions(cx).update(cx, |idx, cx| {
                        idx.set_fixture_sessions(
                            "lab-puppy-issues",
                            ChatSessions {
                                can_manage: true,
                                sessions: vec![SessionLink {
                                    thread_id: "th-slack-1".into(),
                                    conversation_id: "conv-slack-1".into(),
                                    session_id: "sess-slack-1".into(),
                                    platform: Platform::Slack,
                                    chat_name: "#launch".into(),
                                    chat_kind: "group".into(),
                                    synced: true,
                                    muted: false,
                                    active: true,
                                    can_approve_in_chat: true,
                                }],
                                runs: Vec::new(),
                            },
                            cx,
                        );
                    });
                }
            }
            Step::ChatSyncFixture(variant) => {
                let variant = variant.clone();
                self.command(
                    Command::SetWorkspaceView(crate::features::settings::WorkspaceView::Agent),
                    window,
                    cx,
                );
                if !self
                    .agent
                    .launcher
                    .update(cx, |l, cx| l.capture_chat_sync(&variant, window, cx))
                {
                    return false;
                }
            }
            Step::AgentsAdd(place) => {
                use crate::app::cloud_agents_ui::AddTarget;
                use po_client::cloud_access::chat_apps::Platform;
                let cloud = self.cloud.read(cx);
                if !cloud.agents.read(cx).manageable || !cloud.chats.read(cx).available() {
                    return false;
                }
                let target = match place.as_str() {
                    "agent" => Some(AddTarget::Agent),
                    "slack" => Some(AddTarget::Chat(Platform::Slack)),
                    "telegram" => Some(AddTarget::Chat(Platform::Telegram)),
                    "wecom" => Some(AddTarget::Chat(Platform::Wecom)),
                    _ => None,
                };
                self.cloud
                    .update(cx, |c, cx| c.open_agents_add(target, window, cx));
            }
            Step::AgentsPanel => {
                let agents = self.cloud.read(cx).agents.read(cx);
                if !agents.manageable || agents.agents.is_empty() {
                    return false;
                }
                self.cloud.update(cx, |c, cx| {
                    c.agents_panel = true;
                    cx.notify()
                });
            }
            Step::ComputerPeek => {
                if !self.cloud.read(cx).screen.read(cx).entry_available(cx) {
                    return false;
                }
                self.cloud.update(cx, |c, cx| {
                    c.computer_peek = true;
                    cx.notify()
                });
            }
            Step::AgentsCopy => {
                let agents = self.cloud.read(cx).agents.clone();
                agents.update(cx, |a, cx| a.copy_invite(cx));
            }
            Step::AgentsAllow => {
                let agents = self.cloud.read(cx).agents.clone();
                let Some(id) = agents.read(cx).requests.first().map(|r| r.id.clone()) else {
                    return false;
                };
                agents.update(cx, |a, cx| a.decide(&id, true, cx));
            }
            Step::AgentsLapse => {
                let agents = self.cloud.read(cx).agents.clone();
                agents.update(cx, |a, cx| a.capture_lapse(cx));
            }
            Step::AgentsOverdue => {
                let agents = self.cloud.read(cx).agents.clone();
                if agents.read(cx).joined().is_none() {
                    return false;
                }
                agents.update(cx, |a, cx| a.capture_overdue(cx));
            }
            Step::FileMenu(menu) => {
                if let Some(file) = &self.file {
                    let menu = *menu;
                    file.update(cx, |f, cx| {
                        f.menu = Some(menu);
                        cx.notify();
                    });
                }
            }
            // Typed through the input handler at the end of the first line
            // (invisible there, and nothing scrolls).
            Step::FileEdit => {
                let Some(editor) = self.file.as_ref().and_then(|f| f.read(cx).file_editor(cx))
                else {
                    return false;
                };
                editor.update(cx, |e, cx| {
                    if e.title_controls(cx)
                        .toggles
                        .iter()
                        .any(|t| t.id == "document-editing" && !t.checked)
                    {
                        e.run_title_action(
                            crate::file_bench::workbench::pane::Action::Item("document-editing"),
                            window,
                            cx,
                        );
                    }
                    e.focus_document(window, cx);
                    e.lab_type(" ", window, cx);
                });
            }
            Step::Blur => self.frame.focus.focus(window, cx),
        }
        self.receive(window, cx);
        true
    }
}

impl Shell {
    fn capture_computers_panel(
        &mut self,
        arg: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::app::sessions::Machine;
        match arg {
            "open" => {
                // Every request waits: a capture never leaves this machine.
                let (broker, browser) = po_client::cloud_access::account::responding_account_fixture(
                    std::sync::Arc::new(|_| {
                        std::thread::sleep(std::time::Duration::from_secs(30));
                        Ok(serde_json::json!({"code": 0, "data": []}))
                    }),
                );
                crate::features::cloud::account::install_fixture(broker, browser, cx);
                use crate::platform::iphone::{State, TestPhone};
                cx.set_global(TestPhone(State::Opening, None));
                self.prefs.store.update(cx, |p, cx| {
                    p.change(
                        |p| {
                            p.experimental.sidebar_computers = true;
                            p.experimental.cloud_workspace = true;
                            p.experimental.cloud_computer_screen = true;
                            p.experimental.iphone_mirroring = true;
                        },
                        cx,
                    )
                });
                self.sync_computers(cx);
                self.command(crate::app::Command::ToggleRightSidebar, window, cx);
            }
            "two-levels" => self.prefs.store.update(cx, |p, cx| {
                p.change(
                    |p| {
                        p.experimental.computers_panel =
                            crate::features::settings::ComputersPanel::TwoLevels
                    },
                    cx,
                )
            }),
            // How that page looks, and what is on it: a phone, a computer
            // of another system, or a chat on one of the cloud computers.
            "pictures" | "rows" | "overlay" => {
                use crate::features::settings::DeviceWall;
                let wall = match arg {
                    "rows" => DeviceWall::Rows,
                    "overlay" => DeviceWall::Overlay,
                    _ => DeviceWall::Pictures,
                };
                self.prefs.store.update(cx, |p, cx| {
                    p.change(|p| p.experimental.device_wall = wall, cx)
                });
            }
            "others" => {
                let device = |n: u8, name: &str, platform: &str, online: bool| {
                    serde_json::json!({
                        "id": format!("aaaa0000-0000-4111-8111-00000000000{n}"),
                        "name": name, "platform": platform, "state": "active",
                        "online": online, "last_seen_at": "2026-12-26T09:00:00Z"
                    })
                };
                let devices = serde_json::json!({"devices": [
                    device(1, "This one", "darwin", true),
                    device(2, "ThinkPad", "windows", true),
                    device(3, "Studio Mac", "darwin", false)
                ]});
                crate::features::computers::global(cx).update(cx, |c, cx| {
                    c.install_fixture(&devices, "aaaa0000-0000-4111-8111-000000000001", cx);
                    cx.notify();
                });
            }
            step if step.starts_with("width=") => {
                let width = step["width=".len()..].parse().ok();
                self.prefs
                    .store
                    .update(cx, |p, cx| p.change(|p| p.ade_drawer_width = width, cx));
            }
            step if step.starts_with("phone=") => {
                let picture = std::fs::read(&step["phone=".len()..]).ok();
                self.sidebar
                    .update(cx, |s, cx| s.lab_phone(picture.as_deref(), cx));
            }
            step if step.starts_with("last=") => {
                // <index>|<png>: the picture kept of a computer from before.
                let Some((index, path)) = step["last=".len()..].split_once('|') else {
                    return;
                };
                let machine = index
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.agent.sidebar.read(cx).computers(cx).into_iter().nth(i))
                    .map(|c| c.machine);
                if let (Some(machine), Ok(png)) = (machine, std::fs::read(path)) {
                    let screen = self.cloud.read(cx).screen.clone();
                    screen.update(cx, |s, cx| s.lab_last(machine, &png, cx));
                }
            }
            step if step.starts_with("chat=") => {
                // <index>|<agent>|<waiting, running or nothing>|<minutes ago>|<title>
                let parts: Vec<_> = step["chat=".len()..].splitn(5, '|').collect();
                let &[index, agent, mark, minutes, title] = parts.as_slice() else {
                    return;
                };
                let machine = index
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.agent.sidebar.read(cx).computers(cx).into_iter().nth(i))
                    .map(|c| c.machine);
                if let Some(machine) = machine {
                    let minutes = minutes.parse().unwrap_or_default();
                    self.agent.sessions.update(cx, |s, cx| {
                        s.lab_computer_chat(machine, agent, mark, minutes, title, cx)
                    });
                }
            }
            "all" => self.show_all_computers(window, cx),
            "wide" => self.widen_computer(true, window, cx),
            "files" => {
                // The files of the computer whose screen is open.
                let machine = self.sidebar.read(cx).look(cx);
                if let Some(machine) = machine.as_ref().and_then(|look| look.machine()) {
                    self.sidebar
                        .update(cx, |s, cx| s.look_at_files(machine.clone(), cx));
                }
            }
            "connecting" => {
                let screen = self.cloud.read(cx).screen.clone();
                screen.update(cx, |s, cx| s.connecting_for_lab(cx));
            }
            "add" => self.add_device(window, cx),
            "phone-control" | "phone-screen" | "phone-restart" | "phone-lost" => {
                use crate::platform::iphone::{Permissions, State, TestGrants, TestPhone};
                let lost = arg == "phone-lost";
                cx.set_global(TestPhone(if lost { State::Waiting } else { State::Permission }, None));
                cx.set_global(TestGrants(Permissions { control: arg != "phone-control", screen: lost }, arg == "phone-restart"));
                self.add_iphone(window, cx);
            }
            "phone" => self.look_at_phone(window, cx),
            index => {
                let machine: Option<Machine> = index
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.agent.sidebar.read(cx).computers(cx).into_iter().nth(i))
                    .map(|c| c.machine);
                if let Some(machine) = machine {
                    self.look_at_computer(&machine, window, cx);
                }
            }
        }
    }
}

/// Captures can start on a surface (`PUPPYONE_CAPTURE_SURFACE`): Changes,
/// or the Agent panel over its visual fixture.
pub(in crate::app) fn prepare_surface(s: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if std::env::var_os("PUPPYONE_SCREENSHOT").is_some() {
        let surface = std::env::var("PUPPYONE_CAPTURE_SURFACE").unwrap_or_default();
        if surface == "changes" {
            s.panes.update(cx, |p, cx| p.set_right_open(true, cx));
        }
        if surface == "agent-panel" || surface == "agent-panel-empty" {
            s.panes.update(cx, |p, cx| p.set_right_open(true, cx));
            s.agent.launcher.update(cx, |launcher, cx| {
                launcher.visual_fixture_panel(surface == "agent-panel", window, cx)
            });
        }
        if surface == "agent-empty" || surface == "agent-transcript" {
            s.panes.update(cx, |p, cx| p.set_right_open(true, cx));
            s.agent.launcher.update(cx, |launcher, cx| {
                launcher.visual_fixture_panel(surface == "agent-transcript", window, cx)
            });
        }
    }
}
