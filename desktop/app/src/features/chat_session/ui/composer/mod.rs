//! `AgentComposer` with `composer/AgentPromptEditor` (atomic `@path`
//! mentions), `AgentComposerToolbar` (the session pickers, the attachment
//! menu, send/stop), `AgentVisualAttachmentList` and
//! `AgentCommandSuggestions`. The container hands it a [`ComposerInput`] and
//! hears every request as a [`ComposerEvent`]; the composer holds only the
//! editor and what it last showed of the draft.
mod attachments;
mod commands;
mod layout;
use crate::theme::visuals;
pub(crate) use layout::ComposerSlots;
mod thumbnail;
pub use thumbnail::attachment_thumbnail;
#[cfg(test)]
#[path = "../../../../../../../tests/regression/chat/component/po_app/ui/composer/tests.rs"]
mod component_tests;
mod toolbar;

use super::elements::mention_chip;
use super::pickers::SessionPickers;
use super::pickers::session_menu::{composer_frame, composer_prompt, composer_toolbar};
use super::theme::AgentTheme;
use crate::agent::contract::dto::{
    DraftReference, PromptMention, ReferenceKind, ReferenceStatus, SlashCommand,
};
use crate::agent::contract::session_port::AgentControllerState;
use crate::features::chat_session::domain::prompt_mentions::{
    agent_prompt_mention_text, is_agent_media_reference, normalize_agent_prompt_mentions,
};
use crate::features::chat_session::domain::session_controls::AgentSessionControl;
use crate::features::chat_session::domain::view_model::AgentChatViewModel;
use crate::localization::{Arg, bidi_isolate, tf};
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use crate::ui::form_input::{InputEvent, PastedFiles, TextInput};
use crate::ui::resource_drag::ResourceDrag;
use gpui::{prelude::*, *};
use gpui_kit::base::v_flex;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::{InlineToken, InputContent};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

/// What the composer shows: the draft and its references, and what the
/// conversation allows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComposerInput {
    /// A saved session or a conversation that already has history.
    pub is_reply: bool,
    pub draft: String,
    pub draft_mentions: Vec<PromptMention>,
    pub references: Vec<DraftReference>,
    /// The media references' previews (`getReferencePreviewUrl`).
    pub previews: HashMap<String, String>,
    pub placeholder: String,
    pub hide_placeholder: bool,
    pub runtime_label: String,
    /// The Agent's brand mark for the session trigger.
    pub runtime_icon_key: Option<String>,
    pub running: bool,
    pub stopping: bool,
    pub submitting: bool,
    /// `canSubmit`.
    pub submittable: bool,
    pub session_controls: Vec<AgentSessionControl>,
    pub configuration_disabled: bool,
    pub composer_disabled: bool,
    /// The runtime takes attachments or workspace entries.
    pub accepts_files: bool,
    /// Whether the composer highlights on workspace [`ResourceDrag`] hover
    /// (both local workspaces and hosted Cloud Machines).
    pub accepts_resource_drop: bool,
    /// Render every reference as an inline `@path` mention chip without a
    /// local 40px image thumbnail shelf (used by Cloud Agent conversations).
    pub inline_only_references: bool,
    /// Optional `团队可见 | 只有我` toggle shown in the leading toolbar slot for
    /// empty Team Cloud drafts (when `!accepts_files`).
    pub team_visibility: Option<bool>,
    /// Optional platform sync badge shown in the leading toolbar slot ONLY for
    /// Cloud Agent sessions linked to a chat thread (Slack / Telegram / WeCom).
    pub chat_sync: Option<crate::features::chat_session::ChatSyncState>,
    /// Renders a quiet fixed-runtime badge beside Send when `session_controls`
    /// is empty (e.g. Cloud Agent sessions), keeping toolbar density consistent.
    pub show_runtime_badge: bool,
    pub commands: Vec<SlashCommand>,
}
impl ComposerInput {
    /// The composer's part of a chat's state and view model; `preview`
    /// resolves a media reference's preview.
    pub fn of(
        state: &AgentControllerState,
        view: &AgentChatViewModel,
        preview: impl Fn(&str) -> Option<String>,
    ) -> Self {
        Self {
            is_reply: state.session_id().is_some() || view.has_committed_transcript,
            draft: state.draft.clone(),
            draft_mentions: state.draft_mentions.clone(),
            references: state.references.clone(),
            previews: state
                .references
                .iter()
                .filter(|r| is_agent_media_reference(r))
                .filter_map(|r| Some((r.id.clone(), preview(&r.id)?)))
                .collect(),
            placeholder: view.composer_placeholder.clone(),
            hide_placeholder: false,
            runtime_label: view.runtime.runtime_label.clone(),
            runtime_icon_key: view.runtime.runtime_icon_key.clone(),
            running: view.running,
            stopping: state.stopping,
            submitting: view.submission_pending,
            submittable: can_submit(state, view),
            session_controls: view.session_controls.clone(),
            configuration_disabled: view.configuration_disabled,
            composer_disabled: view.composer_disabled,
            accepts_files: view.reference_capabilities.as_ref().is_some_and(|c| {
                crate::agent::contract::reference_input::has_attachment_support(c)
                    || c.workspace.files
                    || c.workspace.directories
            }),
            accepts_resource_drop: !view.read_only,
            inline_only_references: false,
            team_visibility: None,
            chat_sync: None,
            show_runtime_badge: false,
            commands: view.commands.clone(),
        }
    }
}

/// What the composer asks of its container.
pub enum ComposerEvent {
    /// The editor's document became the draft; `removed` mentions take
    /// their references with them.
    DraftChanged {
        text: String,
        mentions: Vec<PromptMention>,
        removed: Vec<String>,
    },
    RemoveReference(String),
    /// A failed inline reference's Retry (`onRetryReference`).
    RetryReference(String),
    Submit,
    Stop,
    /// `onPaste`: images and files from the clipboard.
    Paste(PastedFiles),
    /// `+`: files from this computer.
    PickFiles,
    /// A slash command was chosen.
    Command(String),
    /// Toggled collaborative task visibility (`true` = Team visible, `false` = Only me).
    SetShared(bool),
    /// Toggled chat-thread bidirectional sync (`true` = post replies to chat, `false` = off).
    SetChatSync(bool),
}
impl EventEmitter<ComposerEvent> for ComposerView {}

/// Optional custom trailing session picker renderer for the composer toolbar.
pub type CustomSessionPicker = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

pub struct ComposerView {
    skin: std::sync::Arc<crate::features::ui_templates::Skin>,
    input: Entity<TextInput>,
    pickers: Entity<SessionPickers>,
    data: ComposerInput,
    /// The draft the editor last showed (text, mentions).
    shown_draft: (String, Vec<PromptMention>),
    /// The draft's references by id, for the mention chips.
    references: Rc<RefCell<HashMap<String, DraftReference>>>,
    /// Mentions removed by their Retry: their reference is acquired again,
    /// not released (`retryMentionRemoval`).
    retried: Vec<String>,
    /// Optional custom trailing session picker (used by Cloud conversations
    /// to switch between the hosted Agent and the computer's own CLIs).
    custom_picker: Option<CustomSessionPicker>,
}

/// `.desktop-agent-prompt-mention`: the chip a mention token renders as,
/// in its reference's state (`is-resolving`, `is-ready`, `is-error`).
fn token_renderer(
    references: Rc<RefCell<HashMap<String, DraftReference>>>,
    composer: WeakEntity<ComposerView>,
) -> crate::ui::form_input::TokenRenderer {
    Rc::new(move |token, _, cx| {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let label = token.token().label().to_string();
        let reference = references
            .borrow()
            .get(token.token().id().as_ref())
            .cloned();
        let status = reference
            .as_ref()
            .map_or(ReferenceStatus::Ready, |r| r.status);
        let selector = format!("agent-mention:{label}:{}", status_name(status));
        let chip = mention_chip(&a, label, status == ReferenceStatus::Resolving)
            .debug_selector(move || selector)
            .when(token.is_selected(), |d| {
                d.bg(theme::alpha(a.accent, visuals::tints().mention_selected))
            });
        match reference.filter(|r| r.status == ReferenceStatus::Error) {
            Some(reference) => {
                failed_mention(chip, &reference, palette.danger, &composer).into_any_element()
            }
            None => chip.into_any_element(),
        }
    })
}

fn status_name(status: ReferenceStatus) -> &'static str {
    match status {
        ReferenceStatus::Resolving => "resolving",
        ReferenceStatus::Ready => "ready",
        ReferenceStatus::Error => "error",
    }
}

/// `AgentPromptReferenceWidget` of a failed reference: the error is its
/// accessible description, never shown, and it offers Retry and Remove.
fn failed_mention(
    chip: Div,
    reference: &DraftReference,
    danger: Rgba,
    composer: &WeakEntity<ComposerView>,
) -> Stateful<Div> {
    let name = bidi_isolate(&reference.display_name);
    let action = |kind: &'static str, glyph: &'static str, label: String| {
        let id = reference.id.clone();
        let composer = composer.clone();
        div()
            .id(SharedString::from(format!("agent-mention-{kind}-{id}")))
            .debug_selector({
                let label = label.clone();
                move || format!("agent-mention-{kind}:{label}")
            })
            .role(Role::Button)
            .aria_label(label)
            .size(px(16.))
            .ml(px(visuals::spacing().micro))
            .rounded(px(visuals::corners().small))
            .flex()
            .items_center()
            .justify_center()
            .cursor(theme::clickable_cursor())
            .hover(|s| s.bg(theme::alpha(danger, 0.16)))
            .child(Icon::new(glyph).with_size(px(11.)).stroke(2.).color(danger))
            // The editor neither moves its caret nor selects the token.
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                let _ = composer.update(cx, |c, cx| c.act_on_mention(kind, &id, window, cx));
            })
            .test_support()
    };
    chip.id(SharedString::from(format!(
        "agent-mention-{}",
        reference.id
    )))
    .flex()
    .items_center()
    .border_color(danger)
    .text_color(danger)
    .role(Role::Group)
    .aria_label(agent_prompt_mention_text(reference))
    .aria_description(reference_title(reference))
    .child(action(
        "retry",
        "refresh-cw",
        tf(
            "agent.reference.retry",
            &[("name", Arg::Text(name.clone()))],
        ),
    ))
    .child(action(
        "remove",
        "x",
        tf("agent.reference.remove", &[("name", Arg::Text(name))]),
    ))
}

/// The failed mention's description: its identity, the localized error,
/// then the raw error when it says more (`referenceDecorations`).
fn reference_title(reference: &DraftReference) -> String {
    let identity = if reference.kind == ReferenceKind::WorkspaceEntry {
        reference.relative_path.clone().unwrap_or_default()
    } else {
        reference.display_name.clone()
    };
    std::iter::once(identity)
        .chain(attachments::reference_details(reference))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// `canSubmit` of `AgentComposer`.
pub fn can_submit(state: &AgentControllerState, view: &AgentChatViewModel) -> bool {
    let attachment_only = view
        .reference_capabilities
        .as_ref()
        .is_some_and(|c| c.attachment_only);
    let has_submission = !crate::text::trim(&state.draft).is_empty()
        || (!state.references.is_empty() && attachment_only);
    let references_ready = state.references.iter().all(DraftReference::is_ready);
    has_submission
        && references_ready
        && !view.read_only
        && !view.composer_disabled
        && !view.submission_pending
        && (!view.running || (view.queue_available && !state.stopping))
}

/// UTF-16 offset → byte offset in `text`.
fn byte_offset(text: &str, units: usize) -> usize {
    crate::text::head16(text, units).len()
}

pub use crate::features::chat_session::domain::seeded::mime_for;

impl ComposerView {
    fn inline_reply(&self) -> bool {
        self.data.is_reply && self.skin.default_composer()
    }

    pub(crate) fn set_skin(
        &mut self,
        skin: std::sync::Arc<crate::features::ui_templates::Skin>,
        cx: &mut Context<Self>,
    ) {
        // Change only presentation. Never replace the editor, IME state or draft on a live reload.
        let reconfigure = self.skin.composer_style() != skin.composer_style()
            || self.skin.floating_composer() != skin.floating_composer()
            || self.skin.default_composer() != skin.default_composer();
        self.skin = skin;
        if reconfigure {
            self.configure_editor(cx);
        }
        cx.notify();
    }

    fn configure_editor(&self, cx: &mut Context<Self>) {
        use super::pickers::session_menu::{PROMPT_ROWS, configure_prompt_rows};
        let style = self.skin.composer_style();
        let min_rows = if self.inline_reply() || self.skin.compact_composer() {
            1
        } else {
            PROMPT_ROWS.0
        };
        self.input.update(cx, |input, cx| {
            if let Some(font) = style.and_then(|s| s.font) {
                let size = font.clamp(10., 32.);
                let line = style
                    .and_then(|s| s.line)
                    .unwrap_or(size * 1.5)
                    .clamp(size, size * 2.);
                input.prompt_text = Some((size, line));
                input.placeholder_color = Some(|t| t.ink_tertiary());
                input.min_height = line * min_rows as f32;
                input.set_rows(min_rows, PROMPT_ROWS.1, cx);
            } else {
                configure_prompt_rows(input, min_rows, cx);
                if self.skin.floating_composer() {
                    input.placeholder_color = Some(|t| t.ink_tertiary());
                }
            }
            cx.notify();
        });
    }

    pub fn new(
        pickers: Entity<SessionPickers>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            TextInput::new(
                crate::localization::t("agent.composer.placeholder.default"),
                true,
                64_000,
                window,
                cx,
            )
        });
        // The floating card needs one step more contrast over moving text.
        input.update(cx, |input, cx| {
            super::pickers::session_menu::configure_prompt(input, cx);
            input.placeholder_color = Some(|t| t.ink_tertiary());
        });
        let references = Rc::<RefCell<HashMap<String, DraftReference>>>::default();
        let renderer = token_renderer(references.clone(), cx.weak_entity());
        input.update(cx, |input, _| input.token_renderer = Some(renderer));
        // `onPaste`: pasted images and files become references.
        cx.subscribe(&input, |s: &mut Self, _, pasted: &PastedFiles, cx| {
            if !s.data.composer_disabled {
                cx.emit(ComposerEvent::Paste(pasted.clone()));
            }
        })
        .detach();
        cx.subscribe(&input, |s, _, event: &InputEvent, cx| match event {
            InputEvent::Submit if !s.data.composer_disabled => cx.emit(ComposerEvent::Submit),
            InputEvent::Submit => {}
            InputEvent::Changed => s.changed(cx),
        })
        .detach();
        cx.observe(&pickers, |_, _, cx| cx.notify()).detach();
        Self {
            input,
            pickers,
            skin: crate::features::ui_templates::official(),
            data: ComposerInput::default(),
            shown_draft: Default::default(),
            references,
            retried: Vec::new(),
            custom_picker: None,
        }
    }
    /// Sets an optional custom session picker rendered in place of the default
    /// `SessionPickers` / fixed runtime badge in the composer toolbar.
    pub fn set_custom_picker(
        &mut self,
        picker: Option<CustomSessionPicker>,
        cx: &mut Context<Self>,
    ) {
        self.custom_picker = picker;
        cx.notify();
    }
    /// The conversation changed: the draft shows in the editor, and new
    /// path references become mentions.
    pub fn set_input(&mut self, data: ComposerInput, window: &mut Window, cx: &mut Context<Self>) {
        if data == self.data {
            return;
        }
        *self.references.borrow_mut() = data
            .references
            .iter()
            .map(|r| (r.id.clone(), r.clone()))
            .collect();
        if !self.data.session_controls.is_empty()
            && (data.configuration_disabled || data.session_controls.is_empty())
            && self.pickers.read(cx).is_open()
        {
            self.pickers.update(cx, |p, cx| p.close(cx));
        }
        let changed_layout = self.data.is_reply != data.is_reply && self.skin.default_composer();
        self.data = data;
        if changed_layout {
            self.configure_editor(cx);
        }
        let placeholder = if self.data.hide_placeholder {
            String::new()
        } else if crate::text::trim(&self.data.placeholder).is_empty() {
            crate::localization::t("agent.composer.placeholder.default").to_string()
        } else {
            self.data.placeholder.clone()
        };
        self.input
            .update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        self.sync(window, cx);
        cx.notify();
    }
    /// Whether the editor is composing (IME) text.
    pub fn composing(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.input
            .update(cx, |input, cx| input.composing(window, cx))
    }
    /// Focuses the prompt input.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.focus_handle(cx).focus(window, cx);
    }
    /// Current `(text, mentions)` shown in the prompt input.
    pub fn document(&self, cx: &App) -> (String, Vec<PromptMention>) {
        self.composer_document(cx)
    }
    /// The composer's document as `(text, mentions)`: each token is one
    /// mention, its range in UTF-16 units.
    fn composer_document(&self, cx: &App) -> (String, Vec<PromptMention>) {
        let input = self.input.read(cx);
        // Read with the tokens: right after an insertion the cached text
        // is still the previous one.
        let text = input.current_text(cx);
        let mentions = input
            .token_spans(cx)
            .into_iter()
            .filter(|(_, range)| {
                range.start <= range.end
                    && range.end <= text.len()
                    && text.is_char_boundary(range.start)
                    && text.is_char_boundary(range.end)
            })
            .map(|(id, range)| PromptMention {
                reference_id: id,
                start: crate::text::len16(&text[..range.start]),
                end: crate::text::len16(&text[..range.end]),
            })
            .collect();
        (text, mentions)
    }

    /// Whether `reference` belongs on the 40px visual image shelf rather than
    /// as an inline `@path` mention chip.
    pub(super) fn is_visual_media(&self, reference: &DraftReference) -> bool {
        !self.data.inline_only_references && is_agent_media_reference(reference)
    }

    /// `AgentPromptEditor`'s controlled sync: the controller's draft shows in
    /// the editor, and new non-media references become mentions at the caret.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = &self.data;
        let draft = (
            state.draft.clone(),
            normalize_agent_prompt_mentions(&state.draft, &state.draft_mentions, None),
        );
        if draft != self.shown_draft {
            let current = self.composer_document(cx);
            if current != draft {
                let mut content = InputContent::new(draft.0.clone());
                for mention in &draft.1 {
                    let start = byte_offset(&draft.0, mention.start);
                    let end = byte_offset(&draft.0, mention.end);
                    let id = mention.reference_id.clone();
                    let label = draft.0[start..end].to_string();
                    if let Ok(next) = content
                        .clone()
                        .with_token(start..end, InlineToken::new(id, label))
                    {
                        content = next;
                    }
                }
                self.input
                    .update(cx, |input, cx| input.set_content(content, window, cx));
            }
            self.shown_draft = draft;
        }
        // Submit clears the draft before the Host takes its staged files.
        // Don't reinsert those files into the next draft during that gap.
        if state.submitting {
            return;
        }
        // New path references become mentions (`AgentPromptEditor`).
        let existing: Vec<String> = self.input.read(cx).token_ids(cx);
        let insertions: Vec<(String, String)> = state
            .references
            .iter()
            .filter(|reference| !self.is_visual_media(reference))
            .filter(|reference| !existing.contains(&reference.id))
            .map(|reference| (reference.id.clone(), agent_prompt_mention_text(reference)))
            .collect();
        if !insertions.is_empty() {
            self.input
                .update(cx, |input, cx| input.insert_tokens(&insertions, window, cx));
            self.changed(cx);
        }
    }

    /// A failed mention's Retry or Remove: the mention leaves the editor;
    /// Retry acquires its reference again in its place, Remove releases it.
    fn act_on_mention(
        &mut self,
        kind: &str,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if kind == "retry" {
            self.retried.push(id.to_owned());
            cx.emit(ComposerEvent::RetryReference(id.to_owned()));
        }
        self.input
            .update(cx, |input, cx| input.remove_token(id, window, cx));
        self.changed(cx);
        self.input.focus_handle(cx).focus(window, cx);
    }

    /// The editor changed: a deleted mention takes its reference with it,
    /// and the document becomes the draft.
    fn changed(&mut self, cx: &mut Context<Self>) {
        let document = self.composer_document(cx);
        if document == self.shown_draft {
            return;
        }
        let previous: Vec<String> = self
            .shown_draft
            .1
            .iter()
            .map(|m| m.reference_id.clone())
            .collect();
        let next: Vec<String> = document.1.iter().map(|m| m.reference_id.clone()).collect();
        self.shown_draft = document.clone();
        let retried = std::mem::take(&mut self.retried);
        let removed = previous
            .into_iter()
            .filter(|id| !next.contains(id) && !retried.contains(id))
            .collect();
        cx.emit(ComposerEvent::DraftChanged {
            text: document.0,
            mentions: document.1,
            removed,
        });
    }

    /// Replies keep the editing actions on one line and the session picker below.
    fn render_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let view = self.data.clone();
        let t_ = cx.palette();
        let a = AgentTheme::new(&t_);
        let leading = self.render_leading(&view, &a, cx);
        let primary = self.render_primary_action(&view, &a, cx);
        let unified_control = self.render_unified_control(&view, window, cx);
        let focused = self.input.focus_handle(cx).contains_focused(window, cx);
        let visual = self.render_visual_attachments(window, cx);
        let has_visual = visual.is_some();
        let commands = self.render_commands(cx);
        let inline_reply = self.inline_reply();
        let slots = ComposerSlots {
            inks: crate::features::ui_templates::inks(&t_),
            focused,
            launcher: false,
            running: view.running && !view.submittable,
            can_send: view.submittable && !view.composer_disabled && !view.submitting,
            visual,
            editor: composer_prompt(has_visual, &self.skin)
                .when(inline_reply, |d| d.p_0())
                .when(self.skin.compact_composer(), |d| d.px_0())
                .debug_selector(|| "agent-composer-input".into())
                .child(self.input.clone())
                .into_any_element(),
            leading,
            picker: unified_control,
            primary,
        };
        let fill = self.skin.fill_composer();
        let frame = composer_frame(&a, focused)
            .debug_selector(|| "agent-composer-card".into())
            .when(
                !view.composer_disabled && self.skin.floating_composer(),
                |card| {
                    // Diffuse only the history below the card. The editor, placeholder,
                    // caret and toolbar are drawn afterwards at their original contrast.
                    let ink = if a.dark { 0.10 } else { 0.12 };
                    card.relative()
                        .block_mouse_except_scroll()
                        .bg(theme::alpha(a.composer_surface, 0.98))
                        .shadow(vec![BoxShadow {
                            color: theme::alpha(t_.shadow, if a.dark { 0.2 } else { 0.07 }).into(),
                            offset: point(px(0.), px(2.)),
                            blur_radius: px(12.),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    window.paint_text_backdrop(bounds, px(1.5), ink)
                                },
                            )
                            .absolute()
                            .inset(px(3.)),
                        )
                },
            );
        let (card, controls) = if inline_reply {
            slots.mount_reply(frame, &self.skin, a.canvas)
        } else {
            (slots.mount(frame, &self.skin), None)
        };
        let drop_border = a.accent;
        let drop_surface = theme::mix(a.accent, a.composer_surface, 0.06);
        div()
            .when(fill, |d| d.h_full().min_h_0())
            .w_full()
            .min_w_0()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .when(fill, |d| d.h_full().min_h_0())
                    .max_w(px(self.skin.composer_width()))
                    .mx_auto()
                    .children(commands.map(|c| div().mb(px(visuals::spacing().inline)).child(c)))
                    .child(
                        card.when(fill, |d| d.flex_1().min_h_0())
                            .when(view.composer_disabled, |d| d.opacity(0.72))
                            .when(
                                !view.composer_disabled && view.accepts_resource_drop,
                                |card| {
                                    card.drag_over::<ResourceDrag>(move |s, _, _, _| {
                                        s.border_color(drop_border).bg(drop_surface)
                                    })
                                },
                            )
                            .when(!view.composer_disabled && view.accepts_files, |card| {
                                card.drag_over::<ExternalPaths>(move |s, _, _, _| {
                                    s.border_color(drop_border).bg(drop_surface)
                                })
                            }),
                    )
                    .children(
                        controls.map(|row| row.when(view.composer_disabled, |d| d.opacity(0.72))),
                    )
                    .when(
                        view.chat_sync
                            .as_ref()
                            .is_some_and(|s| s.platform_wire == "slack"),
                        |d| {
                            d.child(
                                div()
                                    .debug_selector(|| "slack-private-hint".into())
                                    .mt(px(visuals::spacing().compact))
                                    .text_xs()
                                    .text_color(a.text_muted)
                                    .child(crate::localization::t("native.chatApps.privateSlack")),
                            )
                        },
                    ),
            )
            .into_any_element()
    }
}

impl Render for ComposerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_composer(window, cx)
    }
}
