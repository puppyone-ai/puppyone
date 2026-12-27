//! Desktop-only v3.1 scene. The canvas, SVG and type share the original
//! 1180 × 760 coordinate system. No file, network or navigation authority.
use super::Shell;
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
        "preview": preview, "reduced": reduced, "chinese": chinese,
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
    Finish { draft: Option<Draft> },
    Ready,
    Failed,
    Status,
    Settings,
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
}

fn status(cx: &mut App) -> serde_json::Value {
    let inventory = local_agents::installation_store(cx).read(cx).inventory();
    let book = local_agents::agent_model_book(cx);
    let agents: Vec<_> = inventory
        .installations
        .iter()
        .filter(|a| !a.bundled())
        .map(|a| {
            let runtime = local_agents::agent_chat_runtime_id(a);
            use local_agents::AgentAccess;
            let state = match book.read(cx).access(&runtime) {
                Some(AgentAccess::Ready) => "ready",
                Some(AgentAccess::NeedsSignIn) => "signin",
                Some(AgentAccess::Unavailable) => "unavailable",
                None => "installed",
            };
            (a.id, state)
        })
        .collect();
    let peer = computers::current(cx).and_then(|c| {
        c.others()
            .find(|d| c.reachable(d, cx))
            .map(|d| c.device_label(d))
    });
    serde_json::json!({"signed":account::has_account(cx),"peer":peer,"agents":agents})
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
        let super::Intro::Playing { board, preview } = &self.intro else {
            return;
        };
        if board.entity_id() != id || body.len() > 4096 {
            return;
        }
        let Ok(msg) = serde_json::from_str::<Message>(body) else {
            return;
        };
        let preview = *preview;
        match msg {
            Message::Finish { draft } => {
                self.finish_intro(w, cx);
                if !preview
                    && let Some(d) = draft
                    && account::has_account(cx)
                {
                    self.open_new_cloud_machine(w, cx);
                    self.agent.new_machine.update(cx, |m, cx| {
                        m.prefill_intro(&d.shape, &d.color, &d.name, &d.emails, w, cx)
                    });
                }
            }
            Message::Ready => {
                if cfg!(debug_assertions) && preview {
                    eprintln!("ADE onboarding v3.1 preview ready");
                }
            }
            Message::Failed => {
                eprintln!("ADE onboarding renderer unavailable");
                self.intro = super::Intro::Done;
                cx.notify();
            }
            Message::Restart if cfg!(debug_assertions) => self.intro.play(preview, w, cx),
            _ if preview => (),
            Message::Status => {
                let data = status(cx);
                board
                    .read(cx)
                    .evaluate(&format!("window.applyStatus({data})"));
            }
            Message::Settings => {
                self.open_settings(crate::features::settings::Page::LocalAgents, w, cx)
            }
            Message::SignIn => {
                account::sign_in_or_reopen(cx);
            }
            Message::SignUp => {
                account::sign_up(cx);
            }
            Message::Copy => cx.write_to_clipboard(ClipboardItem::new_string(
                "https://www.puppyone.ai/download".into(),
            )),
            Message::Restart => (),
        }
    }
}

#[cfg(test)]
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/ade_intro.rs"]
mod unit_tests;
