//! One non-modal editor per application. No workspace Shell, tab or recent-project entry.
use super::Sample;
use super::{
    super::{self as templates, AuthorStatus, TemplateStore},
    current,
    draft::Draft,
    wear,
};
use crate::{
    features::{
        agent_bench::AgentBenchItem,
        chat_session::UnifiedChatItem,
        desktop_agent::AgentChats,
        local_agents::installation_store,
        settings::{PreferencesStore, observe_slice},
    },
    localization::t as tr,
    ui::{
        appearance::ActiveAppearance,
        form_input::{InputEvent, TextInput},
    },
};
use gpui::{prelude::*, *};
use std::time::Duration;

// Use the same work area in the editor and in a freshly built preview.
// Never resize an existing project window or overlap the chat on wide displays.
pub(crate) fn split_bounds(cx: &App) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
    let area = cx.primary_display()?.visible_bounds();
    let gap = px(10.);
    let height = area.size.height - gap * 2.;
    let width = (area.size.width * 0.32).clamp(px(380.), px(460.));
    let left = area.size.width - width - gap * 3.;
    if left < px(crate::theme::pane::WINDOW_MIN_WIDTH) || height < px(505.) {
        return None;
    }
    let origin = area.origin + point(gap, gap);
    Some((
        Bounds::new(origin, size(left, height)),
        Bounds::new(origin + point(left + gap, px(0.)), size(width, height)),
    ))
}

struct OpenWindow(AnyWindowHandle);
impl Global for OpenWindow {}
pub(crate) fn creative_window(cx: &App) -> Option<AnyWindowHandle> {
    cx.try_global::<OpenWindow>()
        .map(|w| w.0)
        .filter(|h| cx.windows().contains(h))
}

pub(crate) fn open(
    prefs: Entity<PreferencesStore>,
    fresh: bool,
    options: WindowOptions,
    cx: &mut App,
) {
    if templates::developer_mode() {
        super::handoff::request(if fresh { ":new" } else { ":edit" });
        return;
    }
    if let Some(h) = creative_window(cx)
        && h.update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let origin = cx.active_window();
    templates::global(cx).update(cx, |s, _| {
        s.creative.runtime.editing(origin);
    });
    let result = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| {
            let mut s = Creative::new(prefs, window, cx);
            s.enter(fresh, window, cx);
            s
        });
        cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
    });
    if let Err(e) = result {
        eprintln!("Could not open Creative Mode: {e}")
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
    pub(super) setup: Option<super::setup::Setup>,
    pub(super) chats: AgentChats,
    pub(super) installations: Vec<crate::agent::contract::local_installation::Installation>,
    pub chat: Option<UnifiedChatItem>,
    pub dark: bool,
    pub panel: Panel,
    pub input: Entity<TextInput>,
    pub error: Option<String>,
    pub changes: [bool; 6],
    pub(super) styles: super::styles::Styles,
    preview_requested: bool,
    pub owns_preview: bool,
    pub initial: String,
    revision: u64,
    pub(super) _watch: Option<Task<()>>,
}
impl Creative {
    pub(super) fn new(
        prefs: Entity<PreferencesStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.set_global(OpenWindow(window.window_handle()));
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
        let discovery = installation_store(cx);
        cx.observe(&discovery, |s: &mut Self, store, cx| {
            s.installations = store.read(cx).inventory().installations;
            s.refresh_agent_rail(false, cx);
        })
        .detach();
        observe_slice(
            &prefs,
            |store| store.state.local_agents.hidden_agent_ids.clone(),
            |s: &mut Self, _, cx| s.refresh_agent_rail(false, cx),
            cx,
        )
        .detach();
        let owner = cx.entity_id();
        cx.on_release(move |s: &mut Self, cx| {
            s._watch.take();
            s.styles.close();
            if let Some(item) = s.chat.take() {
                drop(item.commit_close());
            }
            s.chats.shutdown();
            s.templates.update(cx, |store, cx| {
                store.clear_preview(owner, cx);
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
            setup: None,
            chat: None,
            chats: AgentChats::new(window.window_handle().window_id().as_u64()),
            installations: discovery.read(cx).inventory().installations,
            dark: cx.is_dark(),
            panel: Panel::Board,
            input,
            error: None,
            changes: [false; 6],
            styles: Default::default(),
            preview_requested: false,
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
            let Ok(Some(())) = this.update_in(cx, |s, window, cx| {
                let d = match result {
                    Ok(d) => d,
                    Err(e) => {
                        s.error = Some(e);
                        cx.notify();
                        return None;
                    }
                };
                s.draft = Some(d);
                #[cfg(feature = "dev-capture")]
                if let (Some(path), Ok(panel)) = (
                    std::env::var_os("PUPPYONE_SCREENSHOT"),
                    std::env::var("PUPPYONE_CAPTURE_CREATIVE"),
                ) {
                    crate::platform::views::capture::send_to_back(window);
                    crate::platform::views::capture::pump_frames(window, cx);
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
                    s.styles.expanded = panel == "color" || panel == "palette";
                    s.show(state, window, cx);
                    let _ =
                        crate::platform::views::capture::schedule(window, cx, path.into(), &panel);
                } else {
                    s.start_chat(window, cx);
                }
                #[cfg(not(feature = "dev-capture"))]
                s.start_chat(window, cx);
                s.project(cx);
                Some(())
            }) else {
                return;
            };
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(750))
                    .await;
                let Ok(Some((revision, dir))) = this.update_in(cx, |s, window, cx| {
                    s.follow_selection(window, cx);
                    Some((s.revision, s.draft.as_ref()?.folder()))
                }) else {
                    break;
                };
                let files = cx
                    .background_spawn(async move { Draft::inspect(&dir) })
                    .await;
                if this
                    .update_in(cx, |s, window, cx| {
                        if revision != s.revision {
                            return;
                        }
                        let Some(d) = s.draft.as_mut() else { return };
                        match files {
                            Ok(next) => {
                                let prior = d.swatches().unwrap_or_default();
                                if d.record_change(next) {
                                    let now = d.swatches().unwrap_or_default();
                                    let row = s.dark as usize;
                                    s.changes =
                                        std::array::from_fn(|i| prior.0[row][i] != now.0[row][i]);
                                    s.error = None;
                                    s.project(cx);
                                    s.offer_preview(window, cx);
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
                    let owner = cx.entity_id();
                    self.templates.update(cx, |s, cx| {
                        s.preview_colors(
                            owner,
                            &self.initial,
                            d,
                            colors.over(d.sample.as_ref()),
                            cx,
                        )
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
                self.pull_sample(cx);
                let Some(d) = &mut self.draft else { return };
                let verified = d.verified;
                let owns = self.owns_preview;
                let templates = self.templates.clone();
                let result = d.publish(&value, |item, signature| {
                    let t = templates.read(cx);
                    let error = || tr("creative.waitPreview").to_string();
                    if !owns
                        || verified != Some(signature)
                        || t.author.as_ref() != Some(&item.id)
                        || t.author_status().0 != AuthorStatus::Live
                        || t.studio.sample.as_ref().map(|(sig, _)| *sig) != Some(signature)
                    {
                        return Err(error());
                    }
                    let live = t.studio.window.as_ref().ok_or_else(error)?;
                    templates::studio::Release::new(&item.id, &item.generation)?
                        .approve(live, signature)
                });
                match result {
                    Ok(item) => {
                        let owner = cx.entity_id();
                        let active = self.templates.update(cx, |s, cx| {
                            let active = if item.native {
                                s.studio.window.take()
                            } else {
                                None
                            };
                            s.keep_creative(item.clone());
                            s.clear_preview(owner, cx);
                            s.register_themes();
                            cx.notify();
                            active
                        });
                        self.owns_preview = false;
                        if let Some(active) = active {
                            super::activation::activate(item, active, &self.prefs, cx);
                        } else {
                            wear(&item.id, &self.prefs, cx);
                        }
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
    pub(super) fn end_preview(&mut self, cx: &mut Context<Self>) {
        if self.owns_preview
            && self.templates.read(cx).author.as_ref() == self.draft.as_ref().map(|d| &d.id)
        {
            self.templates.update(cx, |t, cx| t.select_author(None, cx));
        }
        self.owns_preview = false;
        self.preview_requested = false;
    }

    // Prompt once on the first native edit, never run user code on selection.
    // A refusal or a stopped session stays quiet until an explicit retry.
    pub(super) fn offer_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.preview_requested
            && self.draft.as_ref().is_some_and(Draft::native)
            && !self.templates.read(cx).author_status().2
            && self.panel == Panel::Board
            && self.error.is_none()
            && self.templates.read(cx).author_status().0 != AuthorStatus::Missing
        {
            self.open_preview(window, cx);
        }
    }

    pub(super) fn open_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = &self.draft else { return };
        let id = d.id.clone();
        self.preview_requested = true;
        let (status, _, running) = self.templates.read(cx).author_status();
        if status == AuthorStatus::Missing {
            self.templates.update(cx, |s, cx| s.install_tools(cx));
            return;
        }
        if running {
            if self.owns_preview && self.templates.read(cx).author.as_ref() == Some(&id) {
                self.templates.update(cx, |s, cx| s.stop_preview(cx));
                self.owns_preview = false;
            }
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
                    if !s.preview_requested
                        || s.draft.as_ref().is_none_or(|d| d.id != id)
                        || s.templates.read(cx).author_status().2
                    {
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
    pub(super) fn colors(&self, cx: &App) -> [u32; 6] {
        let Some(d) = &self.draft else { return [0; 6] };
        d.swatches()
            .unwrap_or_default()
            .over(Some(&self.sample(cx)))
            .0[self.dark as usize]
            .map(Option::unwrap_or_default)
    }
}
