//! One non-modal editor per application. No workspace Shell, tab or recent-project entry.
use super::Sample;
use super::{
    super::{self as templates, AuthorStatus, TemplateStore},
    current,
    draft::{Draft, Swatches},
    wear,
};
use crate::{
    features::{
        agent_bench::AgentBenchItem,
        chat_session::{UnifiedChatEvent, UnifiedChatItem},
        desktop_agent::AgentChats,
        settings::PreferencesStore,
    },
    localization::t as tr,
    ui::{
        appearance::ActiveAppearance,
        form_input::{InputEvent, TextInput},
    },
};
use gpui::{prelude::*, *};
use std::time::Duration;

struct OpenWindow(AnyWindowHandle);
impl Global for OpenWindow {}

pub(crate) fn open(
    prefs: Entity<PreferencesStore>,
    fresh: bool,
    options: WindowOptions,
    cx: &mut App,
) {
    if templates::developer_mode() {
        return;
    }
    if let Some(h) = cx.try_global::<OpenWindow>().map(|w| w.0)
        && h.update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let result = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| {
            let mut s = Creative::new(prefs, window, cx);
            s.load(fresh, window, cx);
            s
        });
        cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
    });
    match result {
        Ok(window) => cx.set_global(OpenWindow(window.into())),
        Err(e) => eprintln!("Could not open Creative Mode: {e}"),
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Panel {
    Board,
    Colour(usize),
    Save,
    Restore,
}

pub(super) struct Creative {
    pub prefs: Entity<PreferencesStore>,
    pub templates: Entity<TemplateStore>,
    pub draft: Option<Draft>,
    chats: AgentChats,
    pub chat: Option<UnifiedChatItem>,
    pub dark: bool,
    pub panel: Panel,
    pub input: Entity<TextInput>,
    pub error: Option<String>,
    pub changes: [bool; 6],
    pub shapes_changed: bool,
    pub fonts_changed: bool,
    pub owns_preview: bool,
    pub initial: String,
    revision: u64,
    _watch: Option<Task<()>>,
}
impl Creative {
    pub(super) fn new(
        prefs: Entity<PreferencesStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let templates = templates::global(cx);
        let initial = current(&prefs.read(cx).state).to_owned();
        let input = cx.new(|cx| {
            let mut f = TextInput::new("", false, 48, window, cx);
            f.appearance = false;
            f
        });
        cx.subscribe_in(&input, window, |s: &mut Self, _, ev, window, cx| {
            if matches!(ev, InputEvent::Submit) {
                s.accept(window, cx);
            }
        })
        .detach();
        cx.observe(&templates, |s: &mut Self, _, cx| {
            if s.pull_sample(cx) {
                s.project(cx)
            } else {
                cx.notify()
            }
        })
        .detach();
        cx.on_release(|s: &mut Self, cx| {
            s._watch.take();
            if let Some(item) = s.chat.take() {
                drop(item.commit_close());
            }
            s.chats.shutdown();
            s.templates.update(cx, |store, cx| {
                store.preview_colors("", None, cx);
                if s.owns_preview
                    && store.author.as_deref() == s.draft.as_ref().map(|d| d.id.as_str())
                {
                    store.select_author(None, cx);
                }
            });
        })
        .detach();
        Self {
            prefs,
            templates,
            draft: None,
            chat: None,
            chats: AgentChats::new(window.window_handle().window_id().as_u64()),
            dark: cx.is_dark(),
            panel: Panel::Board,
            input,
            error: None,
            changes: [false; 6],
            shapes_changed: false,
            fonts_changed: false,
            owns_preview: false,
            initial,
            revision: 0,
            _watch: None,
        }
    }

    pub(super) fn load(&mut self, fresh: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let id = self.initial.clone();
        let root = templates::appearance_dir();
        let task = cx.background_spawn(async move { Draft::open(&root, &id, fresh) });
        self._watch = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let Ok(Some(folder)) = this.update_in(cx, |s, window, cx| {
                let d = match result {
                    Ok(d) => d,
                    Err(e) => {
                        s.error = Some(e);
                        cx.notify();
                        return None;
                    }
                };
                let folder = d.folder();
                s.draft = Some(d);
                #[cfg(feature = "dev-capture")]
                if let (Some(path), Ok(panel)) = (
                    std::env::var_os("PUPPYONE_SCREENSHOT"),
                    std::env::var("PUPPYONE_CAPTURE_CREATIVE"),
                ) {
                    crate::capture::send_to_back(window);
                    crate::capture::pump_frames(window, cx);
                    let item = UnifiedChatItem::visual_fixture(panel == "chat", window, cx);
                    item.conversation()
                        .update(cx, |chat, cx| chat.present_creative(window, cx));
                    s.chat = Some(item);
                    let state = match panel.as_str() {
                        "color" => Panel::Colour(3),
                        "save" => Panel::Save,
                        "restore" => Panel::Restore,
                        _ => Panel::Board,
                    };
                    s.show(state, window, cx);
                    let _ = crate::capture::schedule(window, cx, path.into(), &panel);
                } else {
                    s.start_chat(window, cx);
                }
                #[cfg(not(feature = "dev-capture"))]
                s.start_chat(window, cx);
                s.project(cx);
                Some(folder)
            }) else {
                return;
            };
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(750))
                    .await;
                let Ok(revision) = this.read_with(cx, |s, _| s.revision) else {
                    break;
                };
                let dir = folder.clone();
                let files = cx
                    .background_spawn(async move { Draft::inspect(&dir) })
                    .await;
                if this
                    .update_in(cx, |s, _, cx| {
                        if revision != s.revision {
                            return;
                        }
                        let Some(d) = s.draft.as_mut() else { return };
                        match files {
                            Ok(next) => {
                                let prior = d.swatches().unwrap_or_default();
                                let (shapes, fonts) = d.changed_areas(&next);
                                if d.record_change(next) {
                                    let now = d.swatches().unwrap_or_default();
                                    let row = s.dark as usize;
                                    s.changes =
                                        std::array::from_fn(|i| prior.0[row][i] != now.0[row][i]);
                                    s.shapes_changed = shapes;
                                    s.fonts_changed = fonts;
                                    s.error = None;
                                    s.project(cx);
                                }
                            }
                            Err(e) if s.error.as_ref() != Some(&e) => {
                                s.error = Some(e);
                                cx.notify();
                            }
                            _ => {}
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    pub(super) fn start_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.draft.as_ref() else { return };
        let root = d.folder();
        let p = self.prefs.read(cx).state.clone();
        self.chats.set_roots(vec![root.clone()]);
        self.chats.set_preferences(
            p.local_agents.hidden_agent_ids.clone(),
            p.agent_routing.clone(),
            p.experimental.payments,
            cx,
        );
        let runtime = d
            .runtime
            .as_deref()
            .or(p.agent_routing.selected_runtime_id.as_deref());
        self.error = None;
        let item = match self
            .chats
            .creative_chat(&root, runtime, d.session.clone(), window, cx)
        {
            Ok(item) => item,
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                return;
            }
        };
        let chat = item.conversation();
        cx.subscribe(chat, |s, chat, event: &UnifiedChatEvent, cx| {
            if let UnifiedChatEvent::Presentation = event {
                let (runtime, _, session, _) = chat.read(cx).retained_info();
                if let (Some(d), Some(r), Some(sid)) = (&mut s.draft, runtime, session)
                    && (d.runtime.as_ref() != Some(&r) || d.session.as_ref() != Some(&sid))
                    && let Err(e) = d.remember(r, Some(sid))
                {
                    s.error = Some(e);
                    cx.notify();
                }
            }
        })
        .detach();
        chat.update(cx, |c, cx| {
            c.present_creative(window, cx);
            c.focus_composer(window, cx)
        });
        self.chat = Some(item);
        cx.notify();
    }

    fn pull_sample(&mut self, cx: &App) -> bool {
        let Some(d) = self.draft.as_mut() else {
            return false;
        };
        let store = self.templates.read(cx);
        if !self.owns_preview || store.author.as_ref() != Some(&d.id) {
            return false;
        }
        let Some((signature, sample)) = store.studio.sample.as_ref() else {
            return false;
        };
        if d.verified == Some(*signature) || d.signature() != *signature {
            return false;
        }
        let prior = d
            .sample
            .take()
            .unwrap_or_else(|| Sample::read(&store.catalog.bundles[&d.base]));
        self.fonts_changed = prior.face != sample.face;
        self.shapes_changed = prior.radius != sample.radius;
        let row = self.dark as usize;
        self.changes = std::array::from_fn(|i| prior.colors.0[row][i] != sample.colors.0[row][i]);
        d.sample = Some(sample.clone());
        d.verified = Some(*signature);
        true
    }

    pub(super) fn project(&mut self, cx: &mut Context<Self>) {
        self.pull_sample(cx);
        self.revision += 1;
        if let Some(d) = &self.draft {
            match d.swatches() {
                Ok(colors) => {
                    self.templates.update(cx, |s, cx| {
                        s.preview_colors(&d.base, Some(colors.over(d.sample.as_ref())), cx)
                    });
                }
                Err(e) => self.error = Some(e),
            }
        }
        cx.notify();
    }

    pub(super) fn edit(
        &mut self,
        f: impl FnOnce(&mut Draft) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(d) = &mut self.draft {
            let before = d.swatches().unwrap_or_default();
            if let Err(e) = f(d) {
                self.error = Some(e);
                cx.notify();
                return;
            }
            let after = d.swatches().unwrap_or_default();
            let row = self.dark as usize;
            self.changes = std::array::from_fn(|i| before.0[row][i] != after.0[row][i]);
            self.panel = Panel::Board;
            self.error = None;
            self.project(cx);
        }
    }
    pub(super) fn show(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.draft else { return };
        self.panel = panel;
        let value = match panel {
            Panel::Save if !d.name.is_empty() => d.name.clone(),
            Panel::Save => d
                .suggested()
                .map(str::to_owned)
                .unwrap_or_else(|| tr("creative.suggested").to_string()),
            Panel::Colour(i) => format!("#{:06X}", self.colors(cx)[i] >> 8),
            _ => {
                cx.notify();
                return;
            }
        };
        self.input.update(cx, |field, cx| field.set_text(value, cx));
        window.focus(&self.input.focus_handle(cx), cx);
        cx.notify();
    }
    pub(super) fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.input.read(cx).current_text(cx);
        match self.panel {
            Panel::Save => {
                let Some(d) = &mut self.draft else { return };
                match d.save(&value) {
                    Ok(item) => {
                        let id = item.id.clone();
                        if self.owns_preview && item.native && d.verified.is_some() {
                            let t = self.templates.read(cx);
                            if t.author.as_ref() == Some(&id)
                                && t.author_status().0 == AuthorStatus::Live
                                && t.studio.sample.as_ref().map(|(sig, _)| *sig) == d.verified
                            {
                                t.finish_creative();
                                self.owns_preview = false;
                            }
                        }
                        self.templates.update(cx, |s, cx| {
                            s.keep_creative(item);
                            s.preview_colors("", None, cx);
                        });
                        wear(&id, &self.prefs, cx);
                        window.remove_window();
                    }
                    Err(err) => {
                        self.error = Some(err);
                        cx.notify()
                    }
                }
            }
            Panel::Colour(index) => {
                let hex = value.trim().trim_start_matches('#');
                if !matches!(hex.len(), 6 | 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                    self.error = Some(format!("{} · #RRGGBB", tr("creative.hex")));
                    cx.notify();
                    return;
                }
                if let Ok(c) = u32::from_str_radix(hex, 16) {
                    let value = if hex.len() == 6 { c << 8 | 255 } else { c };
                    let dark = self.dark;
                    self.edit(|draft| draft.paint(dark, index, Some(value)), cx);
                }
            }
            Panel::Restore => self.edit(Draft::reset, cx),
            Panel::Board => {}
        }
    }
    pub(super) fn open_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.draft else { return };
        let id = d.id.clone();
        let (status, _, running) = self.templates.read(cx).author_status();
        if status == AuthorStatus::Missing {
            self.templates.update(cx, |s, cx| s.install_tools(cx));
            return;
        }
        if running {
            self.templates.update(cx, |s, cx| s.stop_preview(cx));
            self.owns_preview = false;
            cx.notify();
            return;
        }
        let message = format!("{}\n\n{}", tr("creative.trust"), d.folder().display());
        let reply = window.prompt(
            PromptLevel::Warning,
            tr("creative.preview"),
            Some(&message),
            &[tr("creative.cancel"), tr("creative.preview")],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if reply.await == Ok(1) {
                let _ = this.update(cx, |s, cx| {
                    if s.draft.as_ref().is_none_or(|d| d.id != id) {
                        return;
                    }
                    s.owns_preview = true;
                    s.templates.update(cx, |t, cx| {
                        t.select_author(Some(id), cx);
                        t.start_preview(cx);
                    });
                    cx.notify();
                });
            }
        })
        .detach();
    }
    pub(super) fn sample(&self, cx: &App) -> Sample {
        let Some(d) = self.draft.as_ref() else {
            return Sample::default();
        };
        d.sample
            .clone()
            .or_else(|| {
                self.templates
                    .read(cx)
                    .catalog
                    .bundles
                    .get(&d.base)
                    .map(Sample::read)
            })
            .unwrap_or_default()
    }
    pub(super) fn colors(&self, _cx: &App) -> [u32; 6] {
        let Some(d) = self.draft.as_ref() else {
            return [0; 6];
        };
        let store = self.templates.read(_cx);
        let base = store
            .catalog
            .bundles
            .get(&d.base)
            .and_then(|b| b.family.as_ref())
            .map(|f| f.id.as_str())
            .unwrap_or(crate::theme::DEFAULT_PACK);
        let t = crate::theme::pack_theme(base, self.dark).with_agent_stage(true);
        let fallback = [
            t.canvas,
            t.sidebar,
            t.text,
            t.accent,
            t.user_bubble,
            t.success,
        ]
        .map(u32::from);
        let colors = d
            .swatches()
            .unwrap_or_else(|_| Swatches::default())
            .over(d.sample.as_ref());
        std::array::from_fn(|i| colors.0[self.dark as usize][i].unwrap_or(fallback[i]))
    }
}
