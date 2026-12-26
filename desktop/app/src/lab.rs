//! Dev-capture pixel lab: a borderless window that renders one product surface
//! with fixture data, captures it and quits. `PUPPYONE_LAB=<scenario>-<mode>`
//! selects a scenario below. Compare at the same viewport and DPR.
//!
//! - `<workbench scenario>-<mode>`: the right sidebar (`tools/workbench-scenarios.json`).
//! - `gallery[-dialog]-<mode>`: the component library (`ui::gallery`).
//! - `settings-<section>-<mode>`: `SettingsDialog` on one page over the task
//!   backdrop (`tools/settings-scenarios.json`).
//! - `cloud-<scenario>-<mode>`: Cloud surfaces over `fixtures/cloud-history.json`
//!   (`tools/cloud-scenarios.json`).
//! - `editor-<scenario>-<mode>`: one editor pane over a `fixtures/editor`
//!   document (`tools/editor-scenarios.json`).
//! - `shell-<scenario>-<mode>`: the feedback dialog, a Header introduction
//!   below a fixed entry, or a real shell on the empty Homepage of a packaged Stable build that still owes the analytics
//!   notice (`tools/shell-scenarios.json`).
use crate::features::agent_bench::AgentBench;
use crate::features::settings::{Page, PreferencesStore, SettingsWorkspaceSurface, WorkspaceView};
use crate::theme;
use gpui::{prelude::*, *};
use std::path::PathBuf;

enum Surface {
    /// `agent-presence`: the four file-presence pills.
    Presence,
    Assets(Entity<crate::ui::asset_gallery::AssetGallery>),
    CloudHistory(Entity<crate::features::source_control::CloudHistory>),
    Editor(Entity<crate::file_bench::host::DocumentEditor>),
    Gallery(Entity<crate::ui::gallery::Gallery>),
    AgentBench(Entity<AgentBench>),
    Settings(Entity<SettingsWorkspaceSurface>),
    Feedback(Entity<crate::features::feedback::Feedback>),
    Coachmark(crate::app::coachmarks::Coachmark),
    Shell(Entity<crate::app::Shell>),
}

pub struct Lab {
    surface: Surface,
    /// Neutral focus: the reference blurs `document.activeElement` before
    /// capturing, so no control may hold keyboard focus here either.
    focus: FocusHandle,
    dark: bool,
    captured: bool,
    frames: u32,
}

static CLOCK: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
/// The fixture's fixed time (seconds) in the pixel lab, so relative times and
/// day groups match the reference's clock.
pub fn clock() -> Option<i64> {
    CLOCK.get().copied()
}
pub(crate) fn account_fixture() -> crate::features::cloud::PlanSnapshot {
    use crate::features::cloud;
    use serde_json::json;
    cloud::PlanSnapshot {
        organization: Some("o1".into()),
        can_manage_billing: Some(true),
        catalog: Some(serde_json::from_value(json!({
            "schema_version":"1.0","runtime":{"unit_seconds":60},
            "plans":[{"id":"enterprise_v2","name":"Team","price_per_seat_cents":4000,"currency":"USD"}]
        })).unwrap()),
        summary: Some(
            serde_json::from_value(json!({
                "org_id":"o1", "plan_id":"enterprise_v2", "seat_quantity":3, "status":"active",
                "current_period_end":"2027-01-01T12:00:00Z"
            }))
            .unwrap(),
        ),
        usage: Some(
            serde_json::from_value(json!({
                "runtime":{"org_id":"o1","allowance":{"consumed_units":14760,"granted_units":18000,
                    "reserved_units":0,"resets_at":"2027-01-01T12:00:00Z","unit_seconds":60}}
            }))
            .unwrap(),
        ),
        ..Default::default()
    }
}

/// Display a billing fixture in the real composer or account popover.
pub(crate) fn billing_frame(case: &str) -> bool {
    let step = format!("billing-fixture:{case}");
    std::env::var("PUPPYONE_CAPTURE_SCENARIO")
        .is_ok_and(|steps| steps.split(';').any(|action| action == step))
}

/// True in the pixel lab: finite attention animations render at rest, as
/// they do in the reference images.
pub fn settled() -> bool {
    std::env::var_os("PUPPYONE_LAB").is_some()
}

/// Product `SettingsSection` id → native page.
fn settings_page(section: &str) -> Option<Page> {
    Some(match section {
        "account" => Page::Account,
        "seats" => Page::Plan,
        "general" => Page::General,
        "appearance" => Page::Appearance,
        "typography" => Page::Typography,
        "new-menu" => Page::CreateNew,
        "other-app-imports" => Page::OtherAppImports,
        "privacy" => Page::Privacy,
        "other-computers" => Page::OtherComputers,
        "experimental" => Page::Experimental,
        "local-agents" | "agent-hooks" | "agent-activation" => Page::LocalAgents,
        "model-connections" => Page::ModelConnections,
        "local-project" => Page::Project,
        "cloud" => Page::CloudHosting,
        "git" | "git-remotes" => Page::Git,
        "files" => Page::Files,
        _ => return None,
    })
}

impl Lab {
    pub fn new(case: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let dark = !case.ends_with("-light");
        let scenario = case
            .trim_end_matches("-light")
            .trim_end_matches("-dark")
            .to_owned();
        crate::ui::appearance::Appearance::default()
            .with_dark(dark)
            .apply(Some(window), cx);
        cx.set_reduce_motion(std::env::var("PUPPYONE_REDUCE_MOTION").as_deref() == Ok("1"));
        // References render with the account available and signed out.
        crate::features::cloud::account::install_offline(cx);
        let gallery = scenario.strip_prefix("gallery");
        let editor_file = scenario.strip_prefix("editor-").and_then(|case| {
            Some(match case {
                "code" => (
                    "sample.ts",
                    include_str!("../../../fixtures/editor/sample.ts"),
                ),
                "json" => (
                    "sample.json",
                    include_str!("../../../fixtures/editor/sample.json"),
                ),
                "md" | "md-menu" | "md-source" | "md-find" => (
                    "sample.md",
                    include_str!("../../../fixtures/editor/sample.md"),
                ),
                "csv" | "csv-menu" => (
                    "sample.csv",
                    include_str!("../../../fixtures/editor/sample.csv"),
                ),
                "html-edit" => (
                    "sample.html",
                    include_str!("../../../fixtures/editor/sample.html"),
                ),
                _ => return None,
            })
        });
        // Resource viewers read the fixture file itself.
        let editor_resource = scenario.strip_prefix("editor-").and_then(|case| {
            Some(match case {
                "image" => "sample.png",
                "image-broken" => "broken.png",
                "binary" => "archive.bin",
                _ => return None,
            })
        });
        let surface = if scenario == "agent-presence" {
            // The pills breathe forever; the reference pauses them at rest.
            cx.set_reduce_motion(true);
            Surface::Presence
        } else if let Some(name) = editor_resource {
            let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/editor");
            let workspace = crate::workspace::Workspace::open(&folder).expect("fixture workspace");
            let path = workspace
                .resource(std::path::Path::new(name))
                .expect("fixture resource");
            // The preview's lease lives as long as the lab.
            std::mem::forget(workspace);
            let editor = cx.new(|cx| {
                let mut editor = crate::file_bench::host::DocumentEditor::new(cx);
                editor.workbench = true;
                editor.gate(false, dark, window, cx);
                editor.receive(
                    &crate::documents::ServerMessage::OpenResource {
                        id: format!("reference:{name}"),
                        name: name.to_owned(),
                        path,
                    },
                    window,
                    cx,
                );
                editor
            });
            cx.observe(&editor, |_, _, cx| cx.notify()).detach();
            Surface::Editor(editor)
        } else if let Some((name, text)) = editor_file {
            // Match the single active pane in the reference images
            // over the same in-memory fixture document.
            let editor = cx.new(|cx| {
                let mut editor = crate::file_bench::host::DocumentEditor::new(cx);
                editor.workbench = true;
                editor.gate(false, dark, window, cx);
                editor.receive(
                    &crate::documents::ServerMessage::Open {
                        id: format!("reference:{name}"),
                        name: name.to_owned(),
                        text: text.to_owned(),
                        revision: 1,
                        external: false,
                    },
                    window,
                    cx,
                );
                // The HTML viewer's Edit mode (a real WebView; check it
                // with a window screenshot, not PUPPYONE_SCREENSHOT).
                if scenario == "editor-html-edit" {
                    editor.lab_pane_segment("edit", window, cx);
                }
                // Pane chrome states for the editor scenarios.
                match scenario.as_str() {
                    "editor-md-source" => editor.lab_pane_segment("source", window, cx),
                    "editor-md-menu" | "editor-csv-menu" => editor.lab_state("menu", window, cx),
                    "editor-md-find" => editor.lab_state("find", window, cx),
                    _ => {}
                }
                editor
            });
            cx.observe(&editor, |_, _, cx| cx.notify()).detach();
            Surface::Editor(editor)
        } else if let Some(cloud) = scenario.strip_prefix("cloud-") {
            // `tools/cloud-scenarios.json` over `fixtures/cloud-history.json`.
            let data: serde_json::Value =
                serde_json::from_str(include_str!("../../../fixtures/cloud-history.json"))
                    .expect("Cloud fixture");
            let _ = CLOCK.set(data["now"].as_i64().unwrap_or_default() / 1000);
            let history = cx.new(|cx| {
                let mut history = crate::features::source_control::CloudHistory::new(cx);
                history.lab_fixture(cloud, &data, cx);
                history
            });
            cx.observe(&history, |_, _, cx| cx.notify()).detach();
            Surface::CloudHistory(history)
        } else if let Some(shell) = scenario.strip_prefix("shell-") {
            use crate::{features::telemetry, platform::telemetry::Level};
            telemetry::install_fixture(Some(telemetry::fixture(Level::Basic, true, true)), cx);
            if shell.starts_with("feedback") {
                let feedback = cx.new(|cx| {
                    let mut feedback = crate::features::feedback::Feedback::new(window, cx);
                    feedback.lab_state(shell, cx);
                    feedback
                });
                cx.observe(&feedback, |_, _, cx| cx.notify()).detach();
                Surface::Feedback(feedback)
            } else if let Some(feature) = shell.strip_prefix("coachmark-") {
                use crate::app::coachmarks::Coachmark;
                Surface::Coachmark(if feature == "changes" {
                    Coachmark::Changes
                } else {
                    Coachmark::Agent
                })
            } else {
                let shell_view = cx.new(|cx| {
                    let mut view = crate::app::Shell::new(window, cx);
                    if shell.starts_with("home-") || shell.starts_with("cloud-screen-") {
                        view.command(
                            crate::app::Command::SetWorkspaceView(
                                crate::features::settings::WorkspaceView::Files,
                            ),
                            window,
                            cx,
                        );
                    }
                    view.lab_home(shell.starts_with("home-empty"), cx);
                    if shell.starts_with("home-projects") {
                        view.lab_home_projects(shell, window, cx);
                    }
                    if shell.starts_with("cloud-screen") {
                        view.lab_machine_screen(shell, cx);
                    }
                    view
                });
                cx.observe(&shell_view, |_, _, cx| cx.notify()).detach();
                Surface::Shell(shell_view)
            }
        } else if scenario == "assets" {
            Surface::Assets(cx.new(|_| crate::ui::asset_gallery::AssetGallery))
        } else if let Some(rest) = gallery {
            let dialog = rest == "-dialog";
            Surface::Gallery(cx.new(|_| crate::ui::gallery::Gallery::new(dialog)))
        } else {
            match scenario.strip_prefix("settings-").and_then(settings_page) {
                Some(page) => {
                    // A fresh development build's analytics state.
                    {
                        use crate::{features::telemetry, platform::telemetry::Level};
                        let state = telemetry::fixture(Level::Basic, false, true);
                        telemetry::install_fixture(Some(state), cx);
                    }
                    // Use the real IDE directory for the Experimental capture;
                    // don't bypass the product's page visibility checks.
                    let preferences = cx.new(|_| {
                        let mut store = PreferencesStore::memory();
                        if page == Page::Experimental {
                            store.state.workspace_view = WorkspaceView::Files;
                        }
                        store.state.experimental.cloud_workspace = scenario == "settings-seats";
                        store
                    });
                    let settings = cx.new(|cx| {
                        let mut settings = SettingsWorkspaceSurface::new(preferences, window, cx);
                        settings.lab_fixture(
                            PathBuf::from("/reference/project"),
                            page,
                            scenario == "settings-git-remotes",
                            cx,
                        );
                        settings.lab_agents(&scenario, window, cx);
                        settings
                    });
                    cx.observe(&settings, |_, _, cx| cx.notify()).detach();
                    Surface::Settings(settings)
                }
                None => {
                    let (workbench, launcher) = crate::app::agent_bench::compose(window, cx);
                    launcher.update(cx, |l, cx| l.lab_fixture(&scenario, window, cx));
                    cx.observe(&workbench, |_, _, cx| cx.notify()).detach();
                    Surface::AgentBench(workbench)
                }
            }
        };
        Self {
            surface,
            focus: cx.focus_handle(),
            dark,
            captured: false,
            frames: 0,
        }
    }
}

impl Render for Lab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Native web content shows after a drawn frame, as in the shell.
        crate::web_host::frame_drawn(window);
        // Let lists measure and images decode before the OS capture.
        self.frames += 1;
        if self.frames == 1 {
            self.focus.focus(window, cx);
        }
        let assets_ready = !matches!(self.surface, Surface::Assets(_))
            || crate::ui::asset_gallery::AssetGallery::ready(window, cx);
        // A shell case that waits on its project captures once it settled.
        let assets_ready = assets_ready
            && match &self.surface {
                Surface::Shell(shell) => std::env::var("PUPPYONE_LAB")
                    .ok()
                    .and_then(|lab| lab.strip_prefix("shell-").map(str::to_owned))
                    .filter(|case| case.starts_with("cloud-screen"))
                    .is_none_or(|case| shell.read(cx).lab_machine_screen_ready(&case, cx)),
                _ => true,
            };
        // Wait for palettes and typeset drawings instead of capturing a
        // transient fallback while the local render page is starting up.
        let assets_ready = assets_ready
            && crate::features::ui_templates::settled(cx)
            && !crate::render_service::drawings_pending(window);
        if self.frames < 3 || !assets_ready {
            window.request_animation_frame();
        } else if !self.captured
            && let Some(path) = std::env::var_os("PUPPYONE_SCREENSHOT")
        {
            self.captured = true;
            let size = window.viewport_size();
            let geometry = serde_json::json!({
                "framework": "GPUI",
                "viewport": [f32::from(size.width), f32::from(size.height)],
                "pixelsPerPoint": window.scale_factor(),
                "assetsReady": assets_ready,
            });
            if let Err(error) = crate::platform::views::capture::schedule(
                window,
                cx,
                PathBuf::from(path),
                &geometry,
            ) {
                po_platform::diagnosticln!("Lab capture failed: {error:#}");
            }
        }
        let t = theme::Theme::new(self.dark);
        let root = div()
            .track_focus(&self.focus)
            .size_full()
            .font_family(crate::theme::sans())
            .font_weight(FontWeight::NORMAL)
            .text_size(px(theme::font_size(theme::FONT)))
            .text_color(t.text)
            .relative();
        let root = match &self.surface {
            // `tools/reference-workbench-entry.tsx` (`agent-presence`): the
            // pills in 288×40 boxes on the panel, 16px from the edge; editor
            // pills sit 8px down and 38px from their pane's end.
            Surface::Presence => {
                use crate::ui::components::{FilePresence, PresenceVariant};
                let at = |y: f32, pill: FilePresence| {
                    let editor = y < 90.;
                    div()
                        .absolute()
                        .left(px(16.))
                        .top(px(y))
                        .w(px(288.))
                        .h(px(40.))
                        .flex()
                        .items_start()
                        .child(if editor {
                            div().absolute().top(px(8.)).right(px(38.)).child(pill)
                        } else {
                            div().flex().child(pill)
                        })
                };
                root.bg(t.panel)
                    .child(at(
                        16.,
                        FilePresence::new("p1", PresenceVariant::Editor, "Claude Code")
                            .reading(true),
                    ))
                    .child(at(
                        56.,
                        FilePresence::new("p2", PresenceVariant::Editor, "Codex")
                            .active(false)
                            .more(2),
                    ))
                    .child(at(
                        96.,
                        FilePresence::new("p3", PresenceVariant::Explorer, "Cursor Agent CLI")
                            .reading(true),
                    ))
                    .child(at(
                        136.,
                        FilePresence::new("p4", PresenceVariant::Explorer, "Pi Agent").more(1),
                    ))
            }
            Surface::Gallery(gallery) => root.child(gallery.clone()),
            Surface::Assets(gallery) => root.child(gallery.clone()),
            Surface::AgentBench(workbench) => root.bg(t.auxiliary()).child(workbench.clone()),
            Surface::CloudHistory(history) => root.bg(t.auxiliary()).child(history.clone()),
            Surface::Editor(editor) => root.bg(t.canvas).child(editor.clone()),
            // The dialog brings its own backdrop over the page body.
            Surface::Feedback(feedback) => root.bg(t.canvas).child(feedback.clone()),
            // The entry's box is fixed (`tools/reference-shell-entry.tsx`).
            Surface::Coachmark(id) => root.bg(t.canvas).child(crate::app::coachmarks::overlay(
                *id,
                Bounds::new(point(px(1236.), px(6.)), size(px(28.), px(28.))),
                f32::from(window.viewport_size().width),
                t,
                |_, _, _| {},
                |_, _, _| {},
                |_, _, _| {},
            )),
            Surface::Shell(shell) => root.child(shell.clone()),
            Surface::Settings(settings) => {
                // The product page body is `--po-canvas`; the task backdrop
                // and the dialog sit over it exactly as in the shell.
                let size = window.viewport_size();
                root.bg(t.canvas)
                    .child(div().absolute().inset_0().bg(crate::app::task_backdrop(t)))
                    .child(crate::app::settings_dialog(
                        settings.clone(),
                        f32::from(size.width),
                        f32::from(size.height),
                        t,
                    ))
            }
        };
        // The OS cursor may rest over the window; captures show no hover.
        root.child(div().id("lab-hover-shield").absolute().inset_0().occlude())
    }
}
