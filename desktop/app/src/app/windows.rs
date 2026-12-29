//! Window ownership (`electron/main.mjs` `createWindow`, `windowStateById`,
//! `createOrRevealWindow`). Each project window hosts one `Shell`; process-wide
//! owners (preferences, accounts) are shared, per-window state is not.
//!
//! - File/Dock → New Window opens a window on the Homepage.
//! - A project opens in the window it was chosen from, even when another
//!   window shows it too (`workspace-window-index.mjs`: the app "never
//!   chooses a user's destination window").
//! - A folder from Finder or a second launch opens in a new window; a
//!   Markdown, CSV or HTML file in a file window of its own (the window
//!   already showing it comes forward). At launch such a request replaces
//!   the window the launch would otherwise open.
//! - Menu-bar actions (and Undo/Redo) reach the active window's shell.
//! - Quit asks every window to close through its own close barrier. On
//!   macOS closing the last window leaves the app running; the Dock opens
//!   the last active project (`readLastActiveWorkspaceComposition`), as
//!   does a launch without arguments.
use super::{Shell, WindowFrame};
use crate::features::settings::PreferencesStore;
use crate::theme;
use gpui::*;
use std::path::PathBuf;

#[derive(Default)]
struct Registry {
    windows: Vec<(AnyWindowHandle, WeakEntity<Shell>)>,
    /// Quit is closing every window: individual closes do not end the app
    /// early or change what the next launch restores.
    quitting: bool,
    phone_restart: Option<u64>,
}
impl Global for Registry {}

/// The process-wide preference owner every window shares.
struct SharedPreferences(Entity<PreferencesStore>);
impl Global for SharedPreferences {}

/// What the next shell opens with (the window being constructed).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launch {
    pub workspace: Option<PathBuf>,
    /// A file window's file (`initialFilePath`).
    pub file: Option<PathBuf>,
    /// The project's document to open first (`initialOpenPath`), relative
    /// to the project.
    pub open: Option<PathBuf>,
    /// The process arguments apply to the first window only.
    pub from_args: bool,
}
/// What a window opens on, resolved from its [`Launch`] and (for the first
/// window) the process arguments and the capture environment.
pub(super) struct LaunchPlan {
    /// A file window's file, and whether a capture holds it loading.
    pub file: Option<(PathBuf, bool)>,
    /// The folder to open.
    pub workspace: Option<PathBuf>,
    /// The document to open first, once the project is in: the arguments'
    /// (when they were read), else the launch's.
    pub open_first: Option<Option<PathBuf>>,
    /// No project: open the last active one once preferences load
    /// (`readLastActiveWorkspaceComposition`).
    pub restore_last: bool,
}
impl Launch {
    pub(super) fn plan(&self, fixture: bool) -> LaunchPlan {
        let mut workspace = if cfg!(test) || !self.from_args {
            self.workspace.clone()
        } else {
            std::env::var_os("PUPPYONE_WORKSPACE").map(PathBuf::from)
        };
        let mut open_first = None;
        // `findLaunchTargetArg`: the first window opens the folder the
        // command line names (a named file has its own window, from main).
        if !cfg!(test) && self.from_args {
            let cwd = std::env::current_dir().unwrap_or_default();
            let parsed = parse_launch_args(std::env::args_os().skip(1), &cwd);
            open_first = Some(parsed.open);
            if let Some(path) = parsed.target.filter(|p| p.is_dir()) {
                workspace = Some(path);
            }
        }
        // Dev captures open a file window with `PUPPYONE_FILE_MODE` (a path
        // that is not there opens on the unavailable state), and may hold
        // it loading (`PUPPYONE_FILE_HOLD`).
        #[cfg(feature = "dev-capture")]
        let file = self.file.clone().or_else(|| {
            std::env::var_os("PUPPYONE_FILE_MODE")
                .filter(|_| self.from_args)
                .map(PathBuf::from)
                .map(|p| crate::platform::paths::canonical_user_path_or_self(&p))
        });
        #[cfg(not(feature = "dev-capture"))]
        let file = self.file.clone();
        let hold =
            cfg!(feature = "dev-capture") && std::env::var_os("PUPPYONE_FILE_HOLD").is_some();
        if workspace.is_some() && self.open.is_some() {
            open_first = Some(self.open.clone());
        }
        let restore_last =
            file.is_none() && workspace.is_none() && self.from_args && !fixture && !cfg!(test);
        LaunchPlan {
            file: file.map(|file| (file, hold)),
            workspace,
            open_first,
            restore_last,
        }
    }
}
struct PendingLaunch(Option<Launch>);
impl Global for PendingLaunch {}

pub(super) fn take_launch(cx: &mut App) -> Launch {
    let first = !cx.has_global::<Registry>()
        || cx.global::<Registry>().windows.is_empty() && !cx.global::<Registry>().quitting;
    match cx.try_global::<PendingLaunch>().and_then(|p| p.0.clone()) {
        Some(launch) => {
            cx.set_global(PendingLaunch(None));
            launch
        }
        None => Launch {
            workspace: None,
            file: None,
            open: None,
            from_args: first,
        },
    }
}
/// The preferences every window shares, once a window created them.
pub(super) fn preferences(cx: &App) -> Option<Entity<PreferencesStore>> {
    cx.try_global::<SharedPreferences>().map(|p| p.0.clone())
}
pub(super) fn shared_preferences(fixture: bool, cx: &mut App) -> Entity<PreferencesStore> {
    if fixture {
        return cx.new(|_| PreferencesStore::memory());
    }
    if let Some(shared) = cx.try_global::<SharedPreferences>() {
        return shared.0.clone();
    }
    let store = cx.new(PreferencesStore::new);
    crate::features::ui_templates::restore_appearance(&store, cx);
    cx.set_global(SharedPreferences(store.clone()));
    if crate::features::ui_templates::developer_style_id().is_none() {
        crate::features::computers::LocalServerConnection::watch_attached_devices(&store, cx);
    }
    store
}

/// Each window follows the computer directory and guards its own selection.
/// Publishing attached devices belongs to the shared store above.
pub(super) fn observe_computers(window: &mut Window, cx: &mut Context<Shell>) {
    let directory = crate::features::computers::global(cx);
    cx.observe_in(&directory, window, |s, _, window, cx| {
        s.guard_device_binding(window, cx);
        s.restore_device(window, cx);
        s.sync_computer_tools(cx);
    })
    .detach();
    let feed = crate::features::computers::server_status_feed(cx);
    cx.observe_in(&feed, window, |s, _, window, cx| {
        s.guard_device_binding(window, cx);
    })
    .detach();
}

pub(super) fn register(window: &Window, cx: &mut Context<Shell>) {
    let handle = window.window_handle();
    let shell = cx.weak_entity();
    if !cx.has_global::<Registry>() {
        cx.set_global(Registry::default());
        super::dialogs::question::install();
    }
    let registry = cx.global_mut::<Registry>();
    registry
        .windows
        .retain(|(h, s)| *h != handle && s.upgrade().is_some());
    registry.windows.push((handle, shell));
    if crate::platform::iphone::take_resume(phone_scope, cx) {
        cx.defer_in(window, |s, window, cx| {
            if !s.is_agent_view(cx) || s.modal(cx) || !s.sidebar.read(cx).supports_local_phone(cx) {
                return;
            }
            s.enter_computer(&super::sessions::Machine::Local, window, cx);
            if !s.agent.overview.open() && !s.modal(cx) {
                s.resume_iphone_setup(window, cx);
            }
        });
    }
}
pub(super) fn unregister(handle: AnyWindowHandle, cx: &mut App) {
    if cx.has_global::<Registry>() {
        cx.global_mut::<Registry>()
            .windows
            .retain(|(h, _)| *h != handle);
        super::background::tasks_changed(cx);
    }
}
fn live(cx: &App) -> Vec<(AnyWindowHandle, Entity<Shell>)> {
    cx.try_global::<Registry>()
        .map(|r| {
            r.windows
                .iter()
                .filter_map(|(h, s)| s.upgrade().map(|s| (*h, s)))
                .collect()
        })
        .unwrap_or_default()
}
/// The shell of `handle`'s window.
pub(super) fn shell_of(handle: AnyWindowHandle, cx: &App) -> Option<Entity<Shell>> {
    live(cx)
        .into_iter()
        .find_map(|(h, shell)| (h == handle).then_some(shell))
}
/// Handle editor commands without sending them to a background project.
pub(crate) fn route_creative(
    command: super::Command,
    active: Option<AnyWindowHandle>,
    cx: &mut App,
) -> bool {
    // A floating editor is not a project shell. In particular, never
    // let Cmd-W, Save or Undo fall through to an inactive project.
    if let Some(editor) = crate::features::ui_templates::creative_window(cx)
        && active == Some(editor)
        && !matches!(
            command,
            super::Command::QuitApp
                | super::Command::Settings
                | super::Command::NewWindow
                | super::Command::About
                | super::Command::CheckForUpdates
        )
    {
        let _ = editor.update(cx, |_, window, _| match command {
            super::Command::CloseEditorOrWindow => window.remove_window(),
            super::Command::Minimize => window.minimize_window(),
            super::Command::Zoom => window.zoom_window(),
            super::Command::ToggleFullScreen => window.toggle_fullscreen(),
            _ => {}
        });
        return true;
    }
    false
}
/// The shell of the key window, else the most recently registered one.
pub fn active(cx: &App) -> Option<(AnyWindowHandle, Entity<Shell>)> {
    let windows = live(cx);
    let key = cx.active_window();
    windows
        .iter()
        .find(|(h, _)| Some(*h) == key)
        .or_else(|| windows.last())
        .cloned()
}
/// A restart goes through every window's ordinary quit barrier, not only
/// the one whose update notice was opened.
pub(super) fn has_running_sessions(cx: &App) -> bool {
    live(cx)
        .iter()
        .any(|(_, shell)| shell.read(cx).agent.bench.read(cx).has_running(cx))
}

pub fn count(cx: &App) -> usize {
    live(cx).len()
}
pub fn quitting(cx: &App) -> bool {
    cx.try_global::<Registry>().is_some_and(|r| r.quitting)
}
/// A native tray owns the desktop lifetime only while the user opts in.
/// Without an installed tray keep the platform's existing close behavior.
fn last_close_policy(quitting: bool, background: Option<bool>, default_quit: bool) -> bool {
    quitting || background.map_or(default_quit, |enabled| !enabled)
}
pub fn last_close_quits(cx: &App) -> bool {
    let background = super::background::enabled(cx);
    last_close_policy(
        quitting(cx),
        background,
        crate::platform::conventions::Conventions::current().last_window_close_quits,
    )
}
/// Quit: every window closes through its own barrier; the last close quits.
pub fn quit_all(cx: &mut App) {
    if let Some(editor) = crate::features::ui_templates::creative_window(cx) {
        let _ = editor.update(cx, |_, window, _| window.remove_window());
    }
    if !cx.has_global::<Registry>() {
        cx.quit();
        return;
    }
    cx.global_mut::<Registry>().quitting = true;
    let windows = live(cx);
    if windows.is_empty() {
        cx.quit();
        return;
    }
    cx.defer(move |cx| {
        for (handle, shell) in windows {
            let _ = handle.update(cx, |_, window, cx| {
                // A minimized task window must present its quit confirmation.
                if shell.read(cx).agent.bench.read(cx).has_running(cx) {
                    window.activate_window();
                    cx.activate(true);
                }
                shell.update(cx, |s, cx| s.command(super::Command::Quit, window, cx))
            });
        }
    });
}
/// A close or quit was refused (a document could not be saved): the app
/// keeps running with the remaining windows.
pub fn cancel_quit(cx: &mut App) {
    super::background::cancel_quit(cx);
    if cx.has_global::<Registry>() {
        let registry = cx.global_mut::<Registry>();
        registry.quitting = false;
        registry.phone_restart = None;
    }
    // `handleQuitCancelled`: a restart to update did not happen.
    if let Some(updates) = crate::features::updates::global(cx) {
        updates.update(cx, |u, cx| u.quit_cancelled(cx));
    }
}

// Keep the regular unsaved-document and running-task close barriers.
pub(crate) fn phone_enabled(cx: &App) -> bool {
    preferences(cx).is_some_and(|p| crate::features::flags::iphone_mirroring_enabled(&p, cx))
}

fn phone_scope(cx: &App) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    super::cloud_authority::account_key(cx).hash(&mut hasher);
    hasher.finish()
}

pub(super) fn restart_for_phone(cx: &mut App) {
    if !quitting(cx) && cx.has_global::<Registry>() {
        let scope = phone_scope(cx);
        cx.global_mut::<Registry>().phone_restart = Some(scope);
        quit_all(cx);
    }
}

pub fn finish_phone_restart(cx: &mut App) -> bool {
    if quitting(cx)
        && let Some(scope) = cx.global_mut::<Registry>().phone_restart.take()
        && phone_enabled(cx)
    {
        crate::platform::iphone::resume_after_restart(scope);
        cx.restart();
        return true;
    }
    false
}

/// The running channel's application name (`application-identity.mjs`),
/// disambiguated across local development worktrees and isolated data dirs.
pub fn application_name() -> &'static str {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(crate::platform::application_identity::current_application_name)
}
/// `createWindow`: a project window is 1180 × 760, centred.
pub const WINDOW_SIZE: (f32, f32) = (1180., 760.);
impl WindowFrame {
    pub(super) fn new(focus: FocusHandle) -> Self {
        Self {
            title_row_height: theme::HEADER,
            focus,
            captured: false,
            layout: super::Layout::new(1280., 800., theme::pane::DEFAULT_EXPLORER_WIDTH, 0., 0.),
            #[cfg(feature = "dev-capture")]
            capture_scenario: if cfg!(test) {
                None
            } else {
                super::dev::capture_scenario::CaptureScenario::from_env()
            },
            #[cfg(test)]
            frames: 0,
        }
    }

    /// Capture and count frames for every surface, including the startup scene.
    pub(super) fn begin_render(&mut self, window: &mut Window, cx: &mut Context<Shell>) {
        crate::platform::watchdog::activity("shell.render");
        #[cfg(test)]
        {
            self.frames += 1;
        }
        if !self.captured && std::env::var_os("PUPPYONE_SCREENSHOT").is_some() {
            cx.defer_in(window, |s, w, cx| s.capture_tick(w, cx));
        }
    }

    pub(super) fn align_window_buttons(&mut self, window: &Window, ade_title_row: bool) {
        let title_row_height = if ade_title_row {
            theme::visuals::components().pane_header.height
        } else {
            theme::HEADER
        };
        if self.title_row_height != title_row_height {
            self.title_row_height = title_row_height;
            if let Some(position) = traffic_light_position(title_row_height) {
                window.set_traffic_light_position(position);
            }
        }
    }
}

/// Keep the native 14-point buttons centred in the current window title row.
fn traffic_light_position(height: f32) -> Option<Point<Pixels>> {
    (crate::platform::conventions::Conventions::current().window_controls_side
        == crate::platform::conventions::WindowControlsSide::Leading)
        .then(|| point(px(12.), px((height - 14.) / 2.)))
}

/// The window options shared by launch and New Window.
pub fn window_options(bounds: Bounds<Pixels>, focus: bool) -> WindowOptions {
    let conventions = crate::platform::conventions::Conventions::current();
    let traffic_light_position = traffic_light_position(theme::HEADER);
    let window_decorations = conventions
        .uses_client_window_decorations
        .then_some(WindowDecorations::Client);
    WindowOptions {
        focus,
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: Some(TitlebarOptions {
            title: Some(application_name().into()),
            appears_transparent: true,
            traffic_light_position,
        }),
        window_decorations,
        // The window draws its own title bar, so it owns dragging it: AppKit
        // would otherwise move the window from anywhere in the top 40px,
        // under a pane's grip and buttons too. The window moves only from
        // the title bar's empty space and names, which ask for the move
        // themselves (`start_window_move`), as on Windows and Linux.
        app_owns_titlebar_drag: true,
        window_background: WindowBackgroundAppearance::Opaque,
        window_min_size: Some(size(
            px(crate::theme::pane::WINDOW_MIN_WIDTH),
            px(crate::theme::pane::WINDOW_MIN_HEIGHT),
        )),
        ..Default::default()
    }
}
/// Opens a shell window; `workspace` opens that project, `None` the Homepage.
pub fn open(workspace: Option<PathBuf>, cx: &mut App) -> anyhow::Result<AnyWindowHandle> {
    open_with(
        Launch {
            workspace,
            file: None,
            open: None,
            from_args: false,
        },
        cx,
    )
}
/// A new window on a project just created, its first document open
/// (`openWorkspaceInNewWindow(path, { initialOpenPath })`).
pub fn open_created(
    workspace: PathBuf,
    open: Option<PathBuf>,
    cx: &mut App,
) -> anyhow::Result<AnyWindowHandle> {
    open_with(
        Launch {
            workspace: Some(workspace),
            file: None,
            open,
            from_args: false,
        },
        cx,
    )
}
/// `openPathFromSystem` for a file: the window already showing it comes
/// forward, otherwise a file window opens.
pub fn open_file(path: PathBuf, cx: &mut App) -> anyhow::Result<AnyWindowHandle> {
    if let Some((handle, _)) = live(cx).into_iter().find(|(_, shell)| {
        shell
            .read(cx)
            .file
            .as_ref()
            .is_some_and(|f| f.read(cx).target.path == path)
    }) {
        let _ = handle.update(cx, |_, w, _| w.activate_window());
        return Ok(handle);
    }
    open_with(
        Launch {
            workspace: None,
            file: Some(path),
            open: None,
            from_args: false,
        },
        cx,
    )
}
fn open_with(launch: Launch, cx: &mut App) -> anyhow::Result<AnyWindowHandle> {
    open_window(launch, true, cx)
}
/// A new window; `activate` brings the app to the front (a background
/// request from the command line leaves focus where it was).
fn open_window(launch: Launch, activate: bool, cx: &mut App) -> anyhow::Result<AnyWindowHandle> {
    let (w, h) = if launch.file.is_some() {
        super::file_mode::FILE_WINDOW_SIZE
    } else {
        WINDOW_SIZE
    };
    cx.set_global(PendingLaunch(Some(launch)));
    // `center: true`: every new window is centred.
    let bounds = Bounds::centered(None, size(px(w), px(h)), cx);
    let handle = cx.open_window(window_options(bounds, activate), |window, cx| {
        let view = cx.new(|cx| Shell::new(window, cx));
        cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
    })?;
    if activate {
        cx.activate(true);
    }
    Ok(handle.into())
}

/// What a file window opens, as the command line is told (`hello`).
pub use super::file_mode::{MAX_EDITOR_BYTES, file_mode_extensions};

/// `openPathFromSystem` for `puppyone open` (`createSystemOpenRoute` with
/// `enforceSizeLimit`): a folder opens its project window and a file its
/// own window; either already open comes forward instead. A refusal names
/// its protocol code.
pub fn open_from_cli(
    requested: &str,
    activate: bool,
    cx: &mut App,
) -> Result<crate::platform::cli_control::Opened, (&'static str, String)> {
    use crate::platform::cli_control::Opened;
    let path = std::path::Path::new(requested);
    let real =
        crate::platform::paths::canonical_user_path(path).map_err(|error| match error.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => {
                ("PATH_NOT_FOUND", format!("{requested} does not exist."))
            }
            _ => (
                "OPEN_FAILED",
                format!("{requested} cannot be read: {error}"),
            ),
        })?;
    let metadata = std::fs::metadata(&real).map_err(|error| {
        (
            "OPEN_FAILED",
            format!("{requested} cannot be read: {error}"),
        )
    })?;
    let show = |handle: AnyWindowHandle, cx: &mut App| {
        if activate {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
            cx.activate(true);
        }
    };
    let failed = |_| ("OPEN_FAILED", format!("{requested} could not be opened."));
    if metadata.is_dir() {
        if let Some(handle) = window_for_folder(&real, cx) {
            show(handle, cx);
            return Ok(Opened {
                folder: true,
                focused: true,
            });
        }
        open_window(
            Launch {
                workspace: Some(real),
                file: None,
                open: None,
                from_args: false,
            },
            activate,
            cx,
        )
        .map_err(failed)?;
        return Ok(Opened {
            folder: true,
            focused: false,
        });
    }
    if !metadata.is_file() {
        return Err((
            "NOT_A_FILE_OR_FOLDER",
            format!("{requested} is not a file or folder."),
        ));
    }
    if !super::file_mode::is_file_mode_file(&real) {
        return Err((
            "UNSUPPORTED_TYPE",
            format!("{requested} is not a Markdown, CSV or HTML file."),
        ));
    }
    let existing = live(cx).into_iter().find(|(_, shell)| {
        shell
            .read(cx)
            .file
            .as_ref()
            .is_some_and(|f| f.read(cx).target.path == real)
    });
    if let Some((handle, _)) = existing {
        show(handle, cx);
        return Ok(Opened {
            folder: false,
            focused: true,
        });
    }
    // A window that can only say the file is too large is no use to a
    // caller that can be told.
    let max = super::file_mode::MAX_EDITOR_BYTES;
    if metadata.len() > max {
        return Err((
            "FILE_TOO_LARGE",
            format!("{requested} is larger than {max} bytes."),
        ));
    }
    open_window(
        Launch {
            workspace: None,
            file: Some(real),
            open: None,
            from_args: false,
        },
        activate,
        cx,
    )
    .map_err(failed)?;
    Ok(Opened {
        folder: false,
        focused: false,
    })
}
/// The last active project recorded in `store`, when it still exists.
pub(super) fn last_active_project_in(
    store: &Entity<PreferencesStore>,
    cx: &App,
) -> Option<PathBuf> {
    store
        .read(cx)
        .state
        .recent_projects
        .first()
        .map(|p| p.path.clone())
        .filter(|p| p.is_dir())
}
/// The last active project, when it still exists.
pub fn last_active_project(cx: &App) -> Option<PathBuf> {
    let shared = cx.try_global::<SharedPreferences>()?;
    last_active_project_in(&shared.0, cx)
}

/// `queueTemplateIntent`: the app's own template link
/// (`puppyone://templates/import?id=…`) shows its card in the window in
/// front, or a new one. Anything else is not a template link.
fn open_template_link(url: &str, cx: &mut App) -> bool {
    use crate::platform::{build_identity, templates::link};
    let channel = build_identity::current().channel;
    if !url.starts_with(&format!("{}://templates/", link::scheme(channel))) {
        return false;
    }
    let origin = link::store_origin();
    let Ok(template) = link::parse(url, &origin, channel) else {
        // Invalid external intents are ignored.
        return true;
    };
    let share = link::share_link(&template, &origin);
    let target = active(cx).or_else(|| {
        let handle = open(None, cx).ok()?;
        live(cx).into_iter().find(|(h, _)| *h == handle)
    });
    if let Some((handle, shell)) = target {
        let _ = handle.update(cx, |_, window, cx| {
            window.activate_window();
            shell.update(cx, |s, cx| {
                s.home
                    .update(cx, |h, cx| h.open_template_link(share, window, cx))
            });
        });
    }
    true
}
/// The app's own link to a Cloud project
/// (`<scheme>://cloud/projects/{id}?session={id}`, from a chat app's "Open
/// in PuppyOne"): the window already showing that project comes forward, or
/// the project opens as the Homepage opens it (in the window in front when
/// that is on the Homepage, else a new one); then the hosted Agent
/// conversation the link names opens in its right sidebar. Anything
/// malformed is ignored. `true` when the link is ours.
fn open_project_link(url: &str, cx: &mut App) -> bool {
    use crate::platform::{build_identity, templates::link};
    use po_client::cloud_access::open_link;
    let scheme = link::scheme(build_identity::current().channel);
    if !open_link::is_project_link(url, scheme) {
        return false;
    }
    let Some(target) = open_link::parse(url, scheme) else {
        return true;
    };
    let open_in = |handle: AnyWindowHandle, shell: Entity<Shell>, cx: &mut App| {
        let (project, session) = (target.project.clone(), target.session.clone());
        let _ = handle.update(cx, |_, window, cx| {
            window.activate_window();
            shell.update(cx, |s, cx| s.open_cloud_link(project, session, window, cx));
        });
        cx.activate(true);
    };
    if let Some((handle, shell)) = live(cx)
        .into_iter()
        .find(|(_, shell)| shell.read(cx).shows_cloud_project(&target.project, cx))
    {
        open_in(handle, shell, cx);
        return true;
    }
    let front = active(cx).filter(|(_, shell)| {
        let s = shell.read(cx);
        s.on_home(cx) || s.is_agent_view(cx)
    });
    let Some((handle, shell)) = front.or_else(|| {
        let handle = open(None, cx).ok()?;
        live(cx).into_iter().find(|(h, _)| *h == handle)
    }) else {
        return true;
    };
    open_in(handle, shell, cx);
    true
}
/// `isDesktopReturnUrl`: the channel's own `<scheme>://open` brings the app
/// forward. A cold launch makes its first window anyway, so the link adds
/// nothing then.
fn is_return_link(url: &str) -> bool {
    use crate::platform::{build_identity, templates::link};
    url == format!("{}://open", link::scheme(build_identity::current().channel))
}
/// Paths the platform asked us to open (`openPathFromSystem`): a folder in
/// a new window; a Markdown, CSV or HTML file in its own file window. Other
/// files cannot be opened on their own. `true` when a window now shows one.
pub fn open_launch_urls(urls: Vec<String>, cx: &mut App) -> bool {
    let mut shown = false;
    for url in urls {
        if open_template_link(&url, cx) {
            shown = true;
            continue;
        }
        if open_project_link(&url, cx) {
            shown = true;
            continue;
        }
        if is_return_link(&url) {
            if !live(cx).is_empty() {
                reveal_or_create(cx);
            }
            continue;
        }
        let Some(path) = url::Url::parse(&url)
            .ok()
            .filter(|u| u.scheme() == "file")
            .and_then(|u| u.to_file_path().ok())
            .and_then(|p| crate::platform::paths::canonical_user_path(&p).ok())
        else {
            continue;
        };
        shown |= open_path(path, cx);
    }
    shown
}

/// `findProjectWindowForFolder`: the project window that shows `folder`,
/// or is still opening or restoring it.
fn window_for_folder(folder: &std::path::Path, cx: &App) -> Option<AnyWindowHandle> {
    live(cx).into_iter().find_map(|(handle, shell)| {
        let shell = shell.read(cx);
        (shell.file.is_none()
            && [shell.workspace_root(cx), shell.opening_folder(cx)]
                .iter()
                .any(|root| root.as_deref() == Some(folder)))
        .then_some(handle)
    })
}

/// `openPathFromSystem`: `true` when a window now shows `path`. A folder a
/// project window already shows, or is still opening, comes forward there.
pub fn open_path(path: PathBuf, cx: &mut App) -> bool {
    if path.is_dir() {
        let real = crate::platform::paths::canonical_user_path_or_self(&path);
        if let Some(handle) = window_for_folder(&real, cx) {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
            cx.activate(true);
            return true;
        }
        open(Some(real), cx).is_ok()
    } else if super::file_mode::is_file_mode_file(&path) {
        open_file(path, cx).is_ok()
    } else {
        po_platform::diagnosticln!(
            "This file type cannot be opened on its own: {}",
            path.display()
        );
        false
    }
}

/// What a command line names (`findLaunchTargetArg`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LaunchArgs {
    /// The last folder or file named; anything that is not a path is
    /// ignored, as are other flags.
    pub target: Option<PathBuf>,
    /// `--file <relative>`: the project's document to open first.
    pub open: Option<PathBuf>,
}
/// Parse arguments (without the program) resolved against `cwd`; a
/// `file://` URI names its path. `--workspace <folder>` and `--file
/// <relative>` are the native build's own developer flags.
pub fn parse_launch_args(
    args: impl IntoIterator<Item = std::ffi::OsString>,
    cwd: &std::path::Path,
) -> LaunchArgs {
    let resolve = |arg: &std::ffi::OsStr| {
        let text = arg.to_string_lossy();
        let path = match url::Url::parse(&text).ok().filter(|u| u.scheme() == "file") {
            Some(url) => url.to_file_path().ok()?,
            None => PathBuf::from(arg),
        };
        let path = crate::platform::paths::canonical_user_path(&cwd.join(path)).ok()?;
        (path.is_dir() || path.is_file()).then_some(path)
    };
    let mut parsed = LaunchArgs::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--workspace" {
            if let Some(path) = args.next().as_deref().and_then(resolve) {
                parsed.target = Some(path);
            }
        } else if arg == "--file" {
            parsed.open = args.next().map(PathBuf::from);
        } else if !arg.to_string_lossy().starts_with('-')
            && let Some(path) = resolve(&arg)
        {
            parsed.target = Some(path);
        }
    }
    parsed
}

/// `handleSecondInstanceLaunch`: a later launch's command line. A template
/// link shows its card; a file opens in its file window, a folder in a new
/// window; otherwise (or when that fails) a window comes forward.
pub fn second_instance(args: Vec<std::ffi::OsString>, cwd: PathBuf, cx: &mut App) {
    if args.len() == 1 && args[0] == crate::platform::conventions::BACKGROUND_ARGUMENT {
        return;
    }
    if args.iter().any(|arg| {
        let arg = arg.to_string_lossy();
        open_template_link(&arg, cx) || open_project_link(&arg, cx)
    }) {
        return;
    }
    let parsed = parse_launch_args(args, &cwd);
    if parsed.target.is_some_and(|path| open_path(path, cx)) {
        return;
    }
    reveal_or_create(cx);
}

pub(super) fn workspace_command(command: super::Command, cx: &mut App) {
    let workspace = active(cx).filter(|(_, s)| !s.read(cx).file_mode()).or_else(|| {
        live(cx).into_iter().rev().find(|(_, s)| !s.read(cx).file_mode())
    });
    let Some((handle, shell)) = workspace.or_else(|| {
        let handle = open(last_active_project(cx), cx).ok()?;
        live(cx).into_iter().find(|(h, _)| *h == handle)
    }) else { return };
    let _ = handle.update(cx, |_, window, cx| {
        window.activate_window();
        shell.update(cx, |s, cx| s.command(command, window, cx));
    });
    cx.activate(true);
}

/// `createOrRevealWindow`: the window last in front comes forward, or a new
/// one opens.
pub(super) fn reveal_or_create(cx: &mut App) {
    let front = active(cx).or_else(|| live(cx).into_iter().next());
    match front {
        Some((handle, _)) => {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
            cx.activate(true);
        }
        None => {
            let _ = open(last_active_project(cx), cx);
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/workbench/integration/po_app/app/windows.rs"]
mod integration_tests;
