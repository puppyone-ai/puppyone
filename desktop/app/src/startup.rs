// The layers below the window, under the names the sources use.
use crate::{app, features};
#[cfg(feature = "dev-capture")]
use crate::{lab, platform::views::capture};
use gpui::*;
pub(crate) use po_contracts::agent;
pub(crate) use po_contracts::{clock, file_kind, formats, geometry, model, text, wake};
pub(crate) use po_file_bench::{documents, file_bench, render_service, web_host};
pub(crate) use po_platform::localization;
use crate::platform;
pub(crate) use po_ui::{assets, theme, typography, ui};
pub(crate) use po_client::application::workspace;
/// `createCliControlServer` + `createCliControlRequests`: `puppyone open`
/// over the per-user endpoint, answered by this app's windows. The first
/// answer settles a launch by the command line: whether anything opened.
fn serve_cli(outcome: async_channel::Sender<bool>, cx: &mut App) {
    use crate::platform::cli_control::{self, Incoming, Request};
    let identity = platform::build_identity::current();
    let info = cli_control::AppInfo {
        name: app::windows::application_name().into(),
        version: identity.version.clone(),
        channel: identity.channel.key().into(),
    };
    let incoming = match platform::app_link::serve_control(&platform::data_dir(), info.clone()) {
        Ok(incoming) => incoming,
        Err(error) => {
            po_platform::diagnosticln!("Unable to accept command-line requests: {error}");
            return;
        }
    };
    cx.spawn(async move |cx| {
        while let Ok(Incoming { request, reply }) = incoming.recv().await {
            let answer = cx.update(|cx| match request {
                Ok(Request::Hello) => cli_control::hello(
                    &info,
                    &app::windows::file_mode_extensions(),
                    app::windows::MAX_EDITOR_BYTES,
                ),
                Ok(Request::Open { paths, activate }) => {
                    let results = paths
                        .iter()
                        .map(|path| {
                            cli_control::result(
                                path,
                                app::windows::open_from_cli(path, activate, cx),
                            )
                        })
                        .collect();
                    cli_control::opened(&info, results)
                }
                Err(answer) => answer,
            });
            let opened = answer["results"]
                .as_array()
                .is_some_and(|r| r.iter().any(|r| r["status"] != "rejected"));
            let _ = reply.send(answer).await;
            let _ = outcome.try_send(opened);
        }
    })
    .detach();
}

pub(crate) fn run() {
    // Stamp the executable only. Repackaging a second version should not
    // invalidate po-platform and every crate that depends on it.
    platform::build_identity::install_coordinates(platform::build_identity::BuildCoordinates {
        version: option_env!("PUPPYONE_BUILD_VERSION"),
        build_id: option_env!("PUPPYONE_BUILD_ID"),
        commit: option_env!("PUPPYONE_BUILD_COMMIT"),
        built_at: option_env!("PUPPYONE_BUILD_TIME"),
        source_dirty: option_env!("PUPPYONE_BUILD_DIRTY") == Some("true"),
    });
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--inspect-native-ui")
    {
        let id = std::env::args().nth(2).unwrap_or_default();
        match features::ui_templates::inspect_native(&id) {
            Ok(source) => po_platform::outputln!("{source}"),
            Err(error) => {
                po_platform::diagnosticln!("{error}");
                std::process::exit(1);
            }
        }
        return;
    }
    #[cfg(feature = "dev-capture")]
    if std::env::args().nth(1).as_deref() == Some("--capture-trusted-ui") {
        if let Err(error) =
            features::ui_templates::capture_native(&std::env::args().nth(2).unwrap_or_default())
        {
            po_platform::diagnosticln!("Native UI capture failed: {error}");
            std::process::exit(1);
        }
        return;
    }
    // Whoever started this process (a GCD worker thread in another App,
    // a launcher that blocks signals) may have handed it a mask that hides
    // SIGCHLD and SIGTERM; clear it before any thread starts so the App, a
    // Server run from this executable and every child they start can hear
    // their children exit and be asked to stop.
    platform::process::reset_signal_mask();
    features::computers::install_server_bootstrap();
    // An Agent CLI's Hook runs this executable as its bridge: forward the
    // event and exit before any UI or single-instance work starts.
    if std::env::args().nth(1).as_deref() == Some(platform::agent_activity::hook::FLAG) {
        platform::agent_activity::hook::run();
        return;
    }
    if std::env::args().nth(1).as_deref() == Some(platform::build_identity::FLAG) {
        po_platform::outputln!("{}", features::build_info::executable_identity());
        return;
    }
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new(platform::attached_devices::iphone_mirroring::PERMISSION_PROBE))
    {
        let grants = platform::attached_devices::iphone_mirroring::permissions();
        po_platform::outputln!("screen={} control={}", grants.screen, grants.control);
        return;
    }
    // Run in the signed dev app via Launch Services, before forwarding to
    // another instance. A valid signature alone does not prove a TCC grant.
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--puppyone-mirror-access"))
        && platform::build_identity::current().channel == platform::build_identity::Channel::Dev
    {
        let granted = platform::attached_devices::iphone_mirroring::has_screen_access();
        po_platform::outputln!("screen_capture_access={granted} pid={}", std::process::id());
        return;
    }
    // PuppyOne Server: no windows, its own state and lock. It owns this
    // computer's only Agent engine (every window reaches it over the local
    // Server socket, and its turns outlive the App), and answers other
    // computers from the same engine where this build shares folders.
    if std::env::args().any(|a| po_server_runtime::process::is_server_argument(&a)) {
        let data_dir = platform::paths::server_data_dir();
        let version = platform::build_identity::current().version.clone();
        std::process::exit(features::computers::run_server(&data_dir, &version));
    }
    let developer = features::ui_templates::developer_mode();
    let isolated = developer
        || std::env::var_os("PUPPYONE_LAB").is_some()
        || std::env::var_os("PUPPYONE_SCREENSHOT").is_some();
    if !isolated {
        platform::app_icon::reexec_in_development_bundle(app::windows::application_name());
    }
    // `requestSingleInstanceLock`: a later launch hands its command line to
    // the running app and exits (captures and the lab run on their own).
    let instance = {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        let cwd = std::env::current_dir().unwrap_or_default();
        if isolated {
            None
        } else {
            platform::app_link::acquire_single_instance(&platform::data_dir(), &args, &cwd)
        }
    };
    if matches!(
        instance,
        Some(platform::app_link::SingleInstance::Forwarded)
    ) {
        return;
    }
    if !isolated {
        platform::cli_install::on_launch();
    }
    platform::text_rendering::match_product_font_smoothing();
    let application = gpui_kit::application().with_assets(assets::Assets);
    // Dock click with no window: the last active project (`activate`).
    application.on_reopen(|cx| {
        if app::windows::count(cx) == 0 {
            let last = app::windows::last_active_project(cx);
            let _ = app::windows::open(last, cx);
        }
    });
    // Finder "Open With", `open -a` and second launches deliver folders here
    // (`requestSingleInstanceLock` + `desktop-launch-intent`).
    let (open_tx, open_rx) = async_channel::unbounded::<Vec<String>>();
    application.on_open_urls(move |urls| {
        let _ = open_tx.try_send(urls);
    });
    application.run(move |cx: &mut App| {
        if developer && std::env::var_os("PUPPYONE_NATIVE_READY").is_some() {
            let (commands, parent) = async_channel::bounded(4);
            std::thread::spawn(move || {
                use std::io::Read;
                let mut input = std::io::stdin().lock();
                let mut byte = [0];
                while input.read_exact(&mut byte).is_ok() {
                    if byte[0] == b'+' && commands.send_blocking(()).is_err() {
                        break;
                    }
                }
            });
            cx.spawn(async move |cx| {
                while parent.recv().await.is_ok() {
                    cx.update(features::ui_templates::promote_appearance);
                }
                cx.update(app::windows::quit_all);
            })
            .detach();
        }
        // The font files `assets/typography/fonts.json` bundles, if any.
        theme::register_fonts(cx);
        // Before any input: tells swallowed function keys from delivered ones.
        cx.set_reduce_motion(platform::accessibility::reduce_motion());
        ui::ime::init(cx);
        ui::input::bind_keys(cx);
        ui::form_input::bind_keys(cx);
        app::bind_keys(cx);
        // Hooked terminal Agents' file activity, for every window.
        features::agent_presence::init(cx);
        features::ui_templates::global(cx);
        file_bench::actions::bind_keys(cx);
        file_bench::engines::view::bind_keys(cx);
        file_bench::viewers::csv::bind_keys(cx);
        file_bench::viewers::pdf::bind_keys(cx);
        file_bench::host::bind_keys(cx);
        features::chat_session::bind_keys(cx);
        cx.set_menus(app::app_menus());
        let dimension = |key, default| {
            std::env::var(key)
                .ok()
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(default)
        };
        let bounds = Bounds::centered(
            None,
            size(
                px(dimension("PUPPYONE_WIDTH", app::windows::WINDOW_SIZE.0)),
                px(dimension("PUPPYONE_HEIGHT", app::windows::WINDOW_SIZE.1)),
            ),
            cx,
        );
        #[cfg(feature = "dev-capture")]
        if let Ok(case) = std::env::var("PUPPYONE_LAB") {
            // The lab must never interrupt the person at the keyboard: no
            // Dock icon or menu bar, no activation, no key window, and
            // the window waits behind every other one. `screencapture -l`
            // reads the window's own backing store, so it still captures.
            capture::run_in_background();
            let window = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        titlebar: None,
                        focus: false,
                        window_background: WindowBackgroundAppearance::Opaque,
                        ..Default::default()
                    },
                    |window, cx| {
                        let view = cx.new(|cx| lab::Lab::new(&case, window, cx));
                        cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
                    },
                )
                .expect("open lab window");
            let _ = window.update(cx, |_, window, cx| {
                capture::send_to_back(window);
                capture::pump_frames(window, cx);
            });
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            return;
        }
        // Dev captures of the shell run like the lab: an accessory window
        // behind every other one that never takes the keyboard. A live
        // capture (`PUPPYONE_CAPTURE_LIVE`, for frame timing) replays its
        // scenario in an ordinary foreground window on the display link.
        #[cfg(feature = "dev-capture")]
        let background = std::env::var_os("PUPPYONE_SCREENSHOT").is_some()
            && std::env::var_os("PUPPYONE_CAPTURE_LIVE").is_none();
        #[cfg(not(feature = "dev-capture"))]
        let background = false;
        #[cfg(feature = "dev-capture")]
        if background {
            capture::run_in_background();
        }
        // A launch by `puppyone open` waits for its request instead of
        // restoring the last project, and quits when it opens nothing.
        let launched_by_cli =
            std::env::args_os().any(|arg| arg == platform::cli_control::LAUNCH_ARGUMENT);
        features::cloud::account::install(!background, cx);
        features::model_connections::install(features::cloud::account::broker(cx), cx);
        if !background {
            platform::app_icon::set_development_dock_icon(
                app::windows::application_name(),
                platform::build_identity::current().packaged,
            );
            // Do not spawn a persistent Server during transient CLI handshakes
            // (`--puppyone-cli-launch`): if a window actually opens a chat,
            // `connect_server_window` starts the Server on demand.
            if !launched_by_cli && !developer {
                features::computers::start_server(cx);
            }
        }
        let login_launch = crate::platform::conventions::SUPPORTS_BACKGROUND_TRAY
            && !cfg!(test) && !isolated && !background && !launched_by_cli
            && app::background::install(cx)
            && std::env::args_os().skip(1).any(|arg| arg == crate::platform::conventions::BACKGROUND_ARGUMENT);
        // The regular GUI launch has now loaded its shared preferences.
        if !isolated && !background && app::windows::phone_enabled(cx) {
            platform::iphone::preflight(cx);
        }
        // Captures paint a development build's analytics state without files.
        #[cfg(feature = "dev-capture")]
        if background {
            features::telemetry::install_fixture(
                Some(features::telemetry::fixture(
                    platform::telemetry::Level::Basic,
                    false,
                    false,
                )),
                cx,
            );
        } else {
            features::telemetry::init(cx);
        }
        #[cfg(not(feature = "dev-capture"))]
        features::telemetry::init(cx);
        // `createUpdateService`: a restart to update quits the ordinary way.
        if !developer {
            features::updates::init(app::windows::quit_all, cx);
        }
        // `appPreviewRuntime.closeAll()`: running App Previews stop with the
        // app; the quit waits for their process groups, bounded.
        cx.on_app_quit(|_| {
            let (done, stopped) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                platform::app_preview::runtime::runtime().close_all();
                let _ = done.send(());
            });
            let _ = stopped.recv_timeout(std::time::Duration::from_secs(4));
            async {}
        })
        .detach();
        // A packaged app answers its channel's return links.
        let identity = platform::build_identity::current();
        if identity.packaged && !developer {
            platform::app_link::register_scheme(platform::templates::link::scheme(
                identity.channel,
            ));
        }
        // What the launch itself was asked to open (a file or folder from
        // Finder) arrives before launching finishes and replaces the window
        // the launch would otherwise open (`openPendingPaths`).
        let pending: Vec<String> = std::iter::from_fn(|| open_rx.try_recv().ok())
            .flatten()
            .collect();
        let mut launched = !pending.is_empty() && app::windows::open_launch_urls(pending, cx);
        launched |= login_launch;
        // A file named on the command line opens in a file window of its
        // own instead, as `pendingOpenPaths` does (folders stay the first
        // window's, `findLaunchTargetArg`).
        if !background
            && let Some(file) = app::windows::parse_launch_args(
                std::env::args_os().skip(1),
                &std::env::current_dir().unwrap_or_default(),
            )
            .target
            .filter(|path| path.is_file())
        {
            launched |= app::windows::open_path(file, cx);
        }
        cx.spawn(async move |cx| {
            while let Ok(urls) = open_rx.recv().await {
                cx.update(|cx| app::windows::open_launch_urls(urls, cx));
            }
        })
        .detach();
        let (cli_outcome_tx, cli_outcome) = async_channel::bounded::<bool>(1);
        if let Some(platform::app_link::SingleInstance::Primary(launches)) = instance {
            cx.spawn(async move |cx| {
                while let Ok((args, cwd)) = launches.recv().await {
                    cx.update(|cx| app::windows::second_instance(args, cwd, cx));
                }
            })
            .detach();
            serve_cli(cli_outcome_tx, cx);
        }
        // One foreground serves every window: beat for the stall watcher.
        platform::watchdog::start();
        platform::watchdog::install_crash_hook();
        cx.spawn(async move |cx| {
            loop {
                platform::watchdog::beat();
                cx.background_executor()
                    .timer(platform::watchdog::BEAT)
                    .await;
            }
        })
        .detach();
        if launched_by_cli && !launched {
            launched = true;
            cx.spawn(async move |cx| {
                let wait = cx
                    .background_executor()
                    .timer(platform::cli_control::LAUNCH_WAIT);
                let outcome =
                    futures_util::future::select(Box::pin(cli_outcome.recv()), wait).await;
                cx.update(|cx| match outcome {
                    futures_util::future::Either::Left((Ok(true), _)) => {}
                    futures_util::future::Either::Left((Ok(false), _))
                        if app::windows::count(cx) == 0 =>
                    {
                        cx.quit()
                    }
                    _ if app::windows::count(cx) == 0 => {
                        let _ = app::windows::open(app::windows::last_active_project(cx), cx);
                    }
                    _ => {}
                });
            })
            .detach();
        }
        #[cfg(feature = "dev-capture")]
        let creative_capture =
            background && std::env::var_os("PUPPYONE_CAPTURE_CREATIVE").is_some();
        #[cfg(not(feature = "dev-capture"))]
        let creative_capture = false;
        #[cfg(feature = "dev-capture")]
        if creative_capture {
            if let Ok(code) = std::env::var("PUPPYONE_CAPTURE_LOCALE") {
                crate::localization::set_current(crate::localization::resolve_preference(
                    &code,
                    &[],
                ));
            }
            crate::ui::appearance::Appearance::default()
                .with_dark(std::env::var("PUPPYONE_THEME").as_deref() != Ok("light"))
                .apply(None, cx);
            let prefs = cx.new(|_| features::settings::PreferencesStore::memory());
            let bounds =
                gpui::Bounds::centered(None, gpui::size(gpui::px(460.), gpui::px(780.)), cx);
            let mut options = app::windows::window_options(bounds, false);
            options.focus = false;
            features::ui_templates::open_creative(prefs, false, options, cx);
        }
        if !launched && !creative_capture {
            let bounds = if background {
                bounds
            } else {
                features::ui_templates::creative_preview_bounds(cx).unwrap_or(bounds)
            };
            let mut options = app::windows::window_options(bounds, !background);
            if background {
                options.focus = false;
            }
            let (window, _shell_view) = open_shell_window(options, cx, |window, cx| {
                cx.new(|cx| app::Shell::new(window, cx))
            })
            .expect("open GPUI window");
            #[cfg(feature = "dev-capture")]
            if background {
                let _ = window.update(cx, |_, window, cx| {
                    capture::send_to_back(window);
                    capture::pump_frames(window, cx);
                });
            }
            #[cfg(not(feature = "dev-capture"))]
            let _ = window;
            if developer {
                let _ = window.update(cx, |_, window, _| {
                    window.on_next_frame(|_, cx| {
                        if let Some(path) = std::env::var_os("PUPPYONE_NATIVE_READY") {
                            let path = std::path::PathBuf::from(path);
                            let pending = path.with_extension("pending");
                            let bytes = features::ui_templates::creative_frame(cx);
                            if std::fs::write(&pending, bytes).is_ok() {
                                let _ = std::fs::rename(pending, path);
                            }
                        }
                    });
                    window.refresh();
                });
            }
        }
        // GPUI's macOS Undo/Redo menu items dispatch GPUI actions. Native
        // input consumes these first; an unhandled action reaches the
        // active window's editor model. Every menu-bar action follows
        // the key window, not the first one opened.
        fn to_active(command: app::Command, cx: &mut App) {
            if app::windows::route_creative(command, cx.active_window(), cx) {
                return;
            }
            if let Some((handle, shell)) = app::windows::active(cx) {
                let _ = handle.update(cx, |_, w, cx| {
                    shell.update(cx, |s, cx| s.command(command, w, cx))
                });
            } else if command == app::Command::NewWindow {
                let _ = app::windows::open(None, cx);
            } else if command == app::Command::QuitApp {
                cx.quit();
            }
        }
        cx.on_action(|_: &ui::input::Undo, cx| to_active(app::Command::Undo, cx));
        cx.on_action(|_: &ui::input::Redo, cx| to_active(app::Command::Redo, cx));
        app::on_global_shell_actions(cx, to_active);
        cx.set_dock_menu(app::dock_menu());
        app::on_app_actions(cx);
        cx.on_action(|_: &features::ui_templates::QuitAfterAppearance, cx| {
            app::windows::quit_all(cx)
        });
        // The tray and its shared server connection outlive project windows.
        // Captures and the template developer still exit on their last close.
        cx.on_window_closed(move |cx, _| {
            if cx.windows().is_empty()
                && (background || developer || app::windows::last_close_quits(cx))
            {
                if developer && app::windows::quitting(cx) {
                    features::ui_templates::finished_quitting();
                }
                if !app::windows::finish_phone_restart(cx) {
                    cx.quit();
                }
            }
        })
        .detach();
        if !background && !login_launch {
            cx.activate(true);
        }
    });
}

// The shell window keeps Kit's Root (plugins, focus facilities, its opaque
// background under the shell's own surfaces).
fn open_shell_window<V: Render>(
    options: WindowOptions,
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> anyhow::Result<(AnyWindowHandle, Entity<V>)> {
    let mut built = None;
    let window = cx.open_window(options, |window, cx| {
        let view = build(window, cx);
        built = Some(view.clone());
        cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
    })?;
    Ok((window.into(), built.expect("shell constructed")))
}
