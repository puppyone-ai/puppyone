//! Desktop-only v3.1 scene. The canvas, SVG and type share the original
//! 1180 × 760 coordinate system. No file, network or navigation authority.
use super::Shell;
use crate::platform::local_agent_setup::{self as setup, activation::Status as InstallStatus};
use crate::{
    features::{cloud::account, computers, local_agents},
    file_bench::viewers::web::{WebFallbackAction, WebFrame},
    platform::webview::{Content, Entry, Ipc},
    ui::appearance::ActiveAppearance,
};
use gpui::*;
use serde::Deserialize;

const DOCUMENT: &str = concat!(
    r#"<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><style>"#,
    include_str!("scene/style.css"),
    r#"</style></head><body class="@theme@"><div id="stage"><div id="fit"><div class="win" id="main"></div></div></div>
    <script>const CONFIG=@config@;
    const post=(action,extra={})=>window.ipc.postMessage(JSON.stringify({action,...extra}));
    function unavailable(){post('failed')}
    addEventListener('error', unavailable, {once:true});
    addEventListener('unhandledrejection', unavailable, {once:true});
    </script><script>"#,
    include_str!("scene/assets.js"),
    "\n",
    include_str!("scene/marks.js"),
    "\n",
    include_str!("scene/text.js"),
    "\n",
    include_str!("scene/kit.js"),
    "\n",
    include_str!("scene/net.js"),
    "\n",
    include_str!("scene/film.js"),
    "\n",
    include_str!("scene/desktop.js"),
    "</script></body></html>"
);

fn content(ipc: Ipc, dark: bool, preview: bool, chinese: bool, reduced: bool) -> Content {
    let config = serde_json::json!({
        "replay": preview, "reduced": reduced, "chinese": chinese,
        "mac": cfg!(target_os="macos"),
        "inset": if cfg!(target_os="macos") { 0. } else { crate::theme::HEADER },
    });
    let html = DOCUMENT
        .replace("@theme@", if dark { "dark" } else { "light" })
        .replace("@config@", &config.to_string());
    Content {
        root: None,
        source: None,
        entry: Entry::Html(html),
        max_bytes: 1024 * 1024,
        assets: vec![],
        ipc: Some(ipc),
        policy: Some(
            "default-src 'none'; img-src data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; base-uri 'none'; form-action 'none'",
        ),
        frames: None,
        disk_assets: None,
        locked: true,
    }
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum Message {
    Finish,
    Create { draft: Draft },
    Ready,
    Failed,
    Status,
    Install { id: String },
    Agent { id: String },
    Refresh,
    Discover,
    PrepareCloud,
    SignIn,
    SignUp,
    Copy,
    Restart,
}

#[derive(Deserialize)]
struct Draft {
    shape: String,
    color: String,
    name: String,
    emails: Vec<String>,
    workspace: Option<String>,
}

// Only IDs with a bundled mark may cross this bridge. Never accept a URL,
// executable, command line or filesystem path from the document.
const PRODUCTS: &[&str] = &[
    "claude",
    "codex",
    "antigravity",
    "cursor",
    "opencode",
    "github-copilot",
    "pi",
    "hermes",
];

fn login_error(cx: &App) -> Option<&'static str> {
    let snapshot = account::snapshot(cx);
    let error = account::unavailable(cx).or_else(|| snapshot.as_ref()?.error)?;
    Some(account::error_message(error, snapshot.map(|s| s.status)))
}

fn status(cx: &mut App) -> serde_json::Value {
    use local_agents::AgentAccess;
    let store = local_agents::installation_store(cx);
    let discovery = store.read(cx);
    let inventory = discovery.inventory();
    let (scanning, scan_failed) = (discovery.scanning, discovery.failed);
    let book = local_agents::agent_model_book(cx);
    let activation = local_agents::activation_store(cx);
    let operations = &activation.read(cx).snapshot.operations;
    let mut agents = vec![];
    for &id in PRODUCTS {
        let route = setup::route(id).filter(|r| r.chat && r.platforms.contains(&setup::platform()));
        let found = inventory.installations.iter().find(|a| a.id == id);
        let op = operations.iter().find(|o| o.setup_id == id);
        let mut error = None;
        let state = if let Some(a) = found {
            let runtime = local_agents::agent_chat_runtime_id(a);
            let book = book.read(cx);
            if book.is_checking(&runtime) {
                "checking"
            } else {
                match book.access(&runtime) {
                    Some(AgentAccess::Ready) => "ready",
                    Some(AgentAccess::NeedsSignIn) if local_agents::sign_in_args(id).is_some() => {
                        "signin"
                    }
                    Some(AgentAccess::NeedsSignIn) => "manual",
                    Some(AgentAccess::Unavailable) => "unavailable",
                    None => "installed",
                }
            }
        } else if let Some(op) = op.filter(|o| o.status != InstallStatus::Cancelled) {
            match op.status {
                InstallStatus::SetupRequired => "manualInstall",
                InstallStatus::Ready => "rescan",
                InstallStatus::Failed | InstallStatus::Interrupted => {
                    error = op.error.map(|e| {
                        crate::localization::t(&format!("settings.activation.error.{}", e.key()))
                    });
                    "failed"
                }
                _ => "installing",
            }
        } else if route.is_some() {
            "missing"
        } else {
            continue;
        };
        agents.push(serde_json::json!({"id":id,"state":state,"error":error,
            "guided":route.is_some_and(|r|r.recipe(setup::platform(),setup::arch()).is_none())}));
    }
    let peer = computers::current(cx).and_then(|c| {
        c.others()
            .find(|d| c.reachable(d, cx))
            .map(|d| c.device_label(d))
    });
    let snapshot = account::snapshot(cx);
    let workspace = crate::features::cloud::creation_organization(cx)
        .map(|org| serde_json::json!({"id":org.id,"name":org.name}));
    serde_json::json!({"signed":account::has_account(cx),"peer":peer,"agents":agents,
        "scanning":scanning, "scanFailed":scan_failed,
        "signing":account::signing_in(cx), "reopen":snapshot.is_some_and(|s|s.can_reopen),
        "authError":login_error(cx), "workspace":workspace})
}

fn reply(frame: &Entity<WebFrame>, event: &str, message: Option<&str>, cx: &App) {
    let data = serde_json::json!({"event":event,"message":message});
    frame
        .read(cx)
        .evaluate(&format!("window.introReply({data})"));
}

pub(super) fn create(
    preview: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Entity<WebFrame> {
    let (tx, rx) = async_channel::bounded(32);
    let dark = cx.palette().dark;
    let zh = crate::localization::current_id().code().starts_with("zh");
    let page = content(Ipc(tx), dark, preview, zh, cx.reduce_motion());
    let mut frame = WebFrame::new(Some(page), dark);
    frame.set_pinned(true);
    let shell = cx.weak_entity();
    frame.set_fallback_actions(vec![WebFallbackAction::custom(
        "intro-continue",
        "ade.onboarding.getStarted",
        move |w, cx| {
            let _ = shell.update(cx, |s, cx| s.finish_intro(w, cx));
        },
    )]);
    let frame = cx.new(|_| frame);
    let id = frame.entity_id();
    // Never let a delayed callback from an earlier replay finish a new scene.
    cx.spawn_in(window, async move |this, cx| {
        while let Ok(body) = rx.recv().await {
            if this
                .update_in(cx, |s, w, cx| s.intro_message(id, &body, w, cx))
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
    frame
}

impl Shell {
    pub(in crate::app) fn intro_message(
        &mut self,
        id: EntityId,
        body: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let super::Intro::Playing {
            board,
            preview,
            login,
        } = &self.intro
        else {
            return;
        };
        if board.entity_id() != id || body.len() > 4096 {
            return;
        }
        let Ok(msg) = serde_json::from_str::<Message>(body) else {
            return;
        };
        if login.is_some() {
            return;
        }
        let board = board.clone();
        let preview = *preview;
        match msg {
            Message::Finish => self.finish_intro(w, cx),
            Message::Create { draft: d } => {
                use crate::features::{cloud, flags};
                if !account::has_account(cx) {
                    return reply(
                        &board,
                        "error",
                        Some(crate::localization::t("cloud.auth.signInRequired")),
                        cx,
                    );
                }
                if !flags::cloud_setup_visible(cx) || !flags::cloud_enabled(&self.prefs.store, cx) {
                    return reply(
                        &board,
                        "error",
                        Some(crate::localization::t(
                            "onboarding.error.cloudCreationUnavailable",
                        )),
                        cx,
                    );
                }
                if d.workspace.as_deref()
                    != cloud::creation_organization(cx).map(|org| org.id.as_str())
                {
                    return reply(&board, "workspaceChanged", None, cx);
                }
                if d.emails.len() > 3 || d.name.trim().is_empty() || d.name.chars().count() > 24 {
                    return reply(&board, "invalidDraft", None, cx);
                }
                if !d.emails.is_empty() && d.workspace.is_none() {
                    return reply(
                        &board,
                        "error",
                        Some(crate::localization::t("ade.newMachine.noSpaceAvailable")),
                        cx,
                    );
                }
                self.finish_intro(w, cx);
                self.open_new_cloud_machine(w, cx);
                self.agent.new_machine.update(cx, |m, cx| {
                    m.prefill_intro(
                        &d.shape,
                        &d.color,
                        &d.name,
                        &d.emails,
                        d.workspace.as_deref(),
                        w,
                        cx,
                    )
                });
            }
            Message::Ready => {
                if cfg!(debug_assertions) {
                    eprintln!(
                        "ADE onboarding v3.1 ready (replay={preview}, account broker={})",
                        account::broker(cx).is_some()
                    );
                }
            }
            Message::Failed => {
                eprintln!("ADE onboarding renderer unavailable");
                self.intro = super::Intro::Done;
                cx.notify();
            }
            Message::Restart if cfg!(debug_assertions) => self.intro.play(preview, w, cx),
            Message::Status => {
                let data = status(cx);
                board
                    .read(cx)
                    .evaluate(&format!("window.applyStatus({data})"));
            }
            Message::Refresh => {
                local_agents::installation_store(cx).update(cx, |s, cx| s.refresh(cx));
                reply(&board, "requested", None, cx);
            }
            Message::PrepareCloud => {
                use crate::features::{cloud, flags};
                if account::has_account(cx)
                    && flags::cloud_setup_visible(cx)
                    && flags::cloud_enabled(&self.prefs.store, cx)
                {
                    cloud::global_machines(cx).update(cx, |m, cx| m.ensure(true, true, false, cx));
                }
            }
            Message::Discover => computers::discover(&self.prefs.store, true, cx),
            Message::Install { id } => self.intro_install(&id, board, w, cx),
            Message::Agent { id } => {
                if !PRODUCTS.contains(&id.as_str()) {
                    return;
                }
                let inventory = local_agents::installation_store(cx).read(cx).inventory();
                let Some(agent) = inventory.installations.iter().find(|a| a.id == id) else {
                    return reply(&board, "missing", None, cx);
                };
                let runtime = local_agents::agent_chat_runtime_id(agent);
                if local_agents::agent_model_book(cx)
                    .read(cx)
                    .needs_sign_in(&runtime)
                    && let Some(args) = local_agents::sign_in_args(agent.id)
                {
                    let term = cx.new(|cx| {
                        crate::features::terminal::TerminalView::new(
                            crate::platform::paths::home_dir(),
                            agent.id,
                            args,
                            w,
                            cx,
                        )
                    });
                    term.read(cx).focus_handle(cx).focus(w, cx);
                    if let super::Intro::Playing { login, .. } = &mut self.intro {
                        *login = Some((runtime, term));
                    }
                    cx.notify();
                } else {
                    self.agent
                        .launcher
                        .update(cx, |l, cx| l.check_intro_runtime(runtime, cx));
                    reply(&board, "checking", None, cx);
                }
            }
            Message::SignIn | Message::SignUp => {
                let accepted = account::unavailable(cx).is_none()
                    && if matches!(msg, Message::SignUp) {
                        account::sign_up(cx)
                    } else {
                        account::sign_in_or_reopen(cx)
                    };
                if accepted || account::has_account(cx) {
                    reply(&board, "requested", None, cx);
                } else {
                    reply(&board, "refused", login_error(cx), cx);
                }
            }
            Message::Copy => {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    "https://www.puppyone.ai/download".into(),
                ));
                reply(&board, "copied", None, cx);
            }
            Message::Restart => (),
        }
    }

    pub(in crate::app) fn close_intro_login(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let super::Intro::Playing { login, .. } = &mut self.intro
            && let Some((runtime, _)) = login.take()
        {
            self.frame.focus.focus(w, cx);
            self.agent
                .launcher
                .update(cx, |l, cx| l.check_intro_runtime(runtime, cx));
            cx.notify();
        }
    }

    fn intro_install(
        &mut self,
        id: &str,
        board: Entity<WebFrame>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !PRODUCTS.contains(&id) {
            return;
        }
        let Some(route) =
            setup::route(id).filter(|r| r.chat && r.platforms.contains(&setup::platform()))
        else {
            return reply(&board, "missing", None, cx);
        };
        let store = local_agents::activation_store(cx);
        if let Some(o) = store
            .read(cx)
            .snapshot
            .operations
            .iter()
            .find(|o| o.setup_id == id && o.status.active())
        {
            if o.status == InstallStatus::SetupRequired {
                local_agents::recheck_install(o.operation_id.clone(), cx);
            }
            return reply(&board, "checking", None, cx);
        }
        if route.recipe(setup::platform(), setup::arch()).is_none() {
            cx.open_url(route.guide_url);
            return reply(&board, "guide", None, cx);
        }
        let task = local_agents::start_install(
            crate::features::agent_presence::owner(w),
            route.id.into(),
            setup::Surface::Chat,
            cx,
        );
        let weak = board.downgrade();
        cx.spawn(async move |_, cx| {
            let result = task.await;
            let _ = cx.update(|cx| {
                if let Some(board) = weak.upgrade() {
                    match result {
                        Ok(()) => reply(&board, "installing", None, cx),
                        Err(e) => reply(
                            &board,
                            "error",
                            Some(crate::localization::t(&format!(
                                "settings.activation.error.{}",
                                e.key()
                            ))),
                            cx,
                        ),
                    }
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/ade_intro.rs"]
mod unit_tests;
