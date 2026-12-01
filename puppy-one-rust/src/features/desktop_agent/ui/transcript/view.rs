//! `ui/AgentTranscript.tsx` with `TranscriptRow`: the conversation's
//! virtualized rows, its follow-the-latest scroll and unread count, and the
//! disclosure state of its steps. Its container hands it every change as a
//! [`TranscriptInput`]; incremental row reconciliation lives in `sync.rs`.
use super::super::agent_chat_view_model::AgentChatViewModel;
use super::super::agent_history_presentation::agent_history_notice;
use super::super::agent_theme::AgentTheme;
use super::super::agent_tool_group_presentation::AgentTranscriptRow;
use super::fade::transcript_top_fade;
use super::live_tail::live_tail;
use super::transcript_rows::PendingTranscriptSubmission;
use crate::agent::contract::dto::{AgentProjection, Part};
use crate::features::desktop_agent::application::agent_controller_state::{
    AgentControllerState, AgentSubmissionStage,
};
use crate::localization::{Arg, t, tf};
use crate::theme;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::components::Icon;
use crate::ui::rich_text::DocumentSelection;
use gpui::{prelude::*, *};
use gpui_kit::component::Sizable as _;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// `--agent-content-max`, transcript padding and the outer gutter (`INSET`,
/// the chat's [`super::super::CHAT_GUTTER`], which the composer's dock
/// shares, + `CONTENT_INSET` puts every row's text & icons on one left line).
/// Together `CONTENT_MAX + 2 * CONTENT_INSET` matches [`super::super::CHAT_COLUMN_MAX`].
pub(super) const CONTENT_INSET: f32 = 10.;
pub(super) const CONTENT_MAX: f32 = super::super::CHAT_COLUMN_MAX - 2. * CONTENT_INSET;
pub(super) const PAD_TOP: f32 = 24.;
pub(super) const PAD_BOTTOM: f32 = 24.;
pub(super) const INSET: f32 = super::super::CHAT_GUTTER;

/// What the transcript shows of its conversation: the projection, the
/// submission still on its way, and what the live tail says.
#[derive(Clone, Default)]
pub struct TranscriptInput {
    pub projection: AgentProjection,
    pub pending: Option<PendingTranscriptSubmission>,
    pub submission_stage: Option<AgentSubmissionStage>,
    pub runtime_label: String,
    pub working: bool,
    pub startup_loading: bool,
}

impl TranscriptInput {
    /// The transcript's part of a chat's state and view model.
    pub fn of(state: &AgentControllerState, view: &AgentChatViewModel) -> Self {
        let pending = (state
            .pending_prompt
            .as_deref()
            .is_some_and(|p| !p.is_empty())
            || !view.pending_references.is_empty())
        .then(|| PendingTranscriptSubmission {
            id: view
                .pending_submission_id
                .clone()
                .unwrap_or_else(|| "pending-submission".into()),
            prompt: state.pending_prompt.clone().unwrap_or_default(),
            references: view.pending_references.clone(),
            prompt_mentions: view.pending_prompt_mentions.clone(),
        });
        Self {
            projection: state.projection.clone(),
            pending,
            submission_stage: view.submission_stage,
            runtime_label: view.runtime.runtime_label.clone(),
            working: view.working,
            startup_loading: view.startup_loading,
        }
    }
}

/// What the transcript asks of its container.
pub enum TranscriptEvent {
    /// `onOpenFile(path)`: a path a step named.
    OpenFile(String),
}
impl EventEmitter<TranscriptEvent> for TranscriptView {}

pub struct TranscriptView {
    pub(super) input: TranscriptInput,
    pub(super) list: ListState,
    pub(super) focus: FocusHandle,
    pub(super) selection: DocumentSelection,
    pub(super) rows: Vec<AgentTranscriptRow>,
    pub(super) parts: HashMap<String, Arc<Part>>,
    pub(super) row_signatures: Vec<(String, blake3::Hash)>,
    /// The space after each row (`buildAgentTimelineLayout`).
    pub(super) gaps: Vec<f32>,
    /// What arrived while the view did not follow the latest row (the
    /// list's tail mode: any scroll toward the start releases it, reaching
    /// the bottom or Jump to latest takes it up again).
    pub(super) unread: usize,
    pub(super) width: f32,
    /// Standalone shell disclosures (`rowId:partId`).
    pub(super) expanded: HashSet<String>,
    /// Long answers shown in full (`AgentMarkdownDocument`'s `expanded`).
    pub(super) full_answers: HashSet<String>,
    /// `AgentToolActivityGroup`'s single open step, per row.
    pub(super) group_selected: HashMap<String, String>,
    pub(super) open_folds: HashSet<String>,
    pub(super) run_summary_open: bool,
    pub(super) history_notice_open: bool,
    /// `useAgentStreamPresentation`: each streaming answer's displayed text,
    /// and the frame driver that catches it up.
    pub(super) stream_text: HashMap<String, String>,
    pub(super) stream_frames: Option<Task<()>>,
    /// Latched CJK script language per assistant part ID so a streaming answer
    /// does not oscillate font fallback stacks mid-stream.
    pub(super) language_latch: HashMap<String, SharedString>,
    /// `seenPartIdsRef`: parts already shown, or there when the
    /// conversation first showed; only others enter with motion.
    pub(super) seen_parts: HashSet<String>,
    pub(super) seeded: bool,
    /// Rows fading in (`.desktop-agent-virtual-row.is-new`), by row id.
    pub(super) entering: HashMap<String, crate::ui::motion::Timeline>,
    /// `prefers-reduced-motion: reduce`: rows enter without motion.
    pub(super) reduce_motion: bool,
}

impl TranscriptView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(300.));
        list.set_follow_mode(FollowMode::Tail);
        let weak = cx.entity().downgrade();
        list.set_scroll_handler(move |event, _, cx| {
            let _ = weak.update(cx, |s, cx| {
                if event.is_following_tail {
                    s.unread = 0;
                }
                cx.notify();
            });
        });
        let focus = cx.focus_handle();
        let selection = DocumentSelection::new(cx.weak_entity(), focus.clone(), cx);
        Self {
            input: TranscriptInput::default(),
            list,
            focus,
            selection,
            rows: Vec::new(),
            parts: HashMap::new(),
            row_signatures: Vec::new(),
            gaps: Vec::new(),
            unread: 0,
            width: 0.,
            expanded: HashSet::new(),
            full_answers: HashSet::new(),
            group_selected: HashMap::new(),
            open_folds: HashSet::new(),
            run_summary_open: false,
            history_notice_open: false,
            stream_text: HashMap::new(),
            stream_frames: None,
            language_latch: HashMap::new(),
            seen_parts: HashSet::new(),
            seeded: false,
            entering: HashMap::new(),
            reduce_motion: crate::platform::accessibility::reduce_motion(),
        }
    }

    /// The conversation changed.
    pub fn set_input(&mut self, input: TranscriptInput, cx: &mut Context<Self>) {
        let prev_startup = self.input.startup_loading;
        let prev_history = agent_history_notice(&self.input.projection);
        self.input = input;
        let changed = self.refresh();
        self.sync_stream_presentation(cx);
        let empty_changed = self.row_signatures.is_empty()
            && (prev_startup != self.input.startup_loading
                || prev_history != agent_history_notice(&self.input.projection));
        if changed || empty_changed {
            cx.notify();
        }
    }

    /// A submission follows the latest row again.
    pub fn follow_latest(&mut self) {
        self.unread = 0;
        self.list.set_follow_mode(FollowMode::Tail);
    }

    /// Whether the view follows the latest row.
    pub(super) fn following(&self) -> bool {
        self.list.is_following_tail()
    }

    /// Dev captures: the first tool group opens its command step; `false`
    /// until the conversation shows one.
    #[cfg(feature = "dev-capture")]
    pub fn lab_expand_command(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(row) = self
            .rows
            .iter()
            .find(|row| row.tool_group)
            .map(|row| row.row.id.clone())
        else {
            return false;
        };
        if let Some(part) = self
            .parts
            .keys()
            .find(|id| id.contains("tool-command"))
            .cloned()
        {
            self.group_selected.insert(row.clone(), part);
            self.splice_row(&row);
            cx.notify();
        }
        true
    }

    fn copy_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.selection.selected_text(cx);
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            return;
        }
        let fallback = gpui_kit::base::TextSelection::selected_text(window, cx);
        if !fallback.trim().is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(fallback));
        } else {
            cx.propagate();
        }
    }

    fn select_all_transcript(&mut self, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            cx.propagate();
            return;
        }
        self.selection.select_all(cx);
        cx.notify();
    }
}

impl Render for TranscriptView {
    /// `desktop-agent-conversation-region`.
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let tail = live_tail(&self.input);
        let has_live_tail = tail.connection.is_some() || tail.working.is_some();
        let mut region = div()
            .key_context("AgentTranscript")
            .track_focus(&self.focus)
            .on_action(cx.listener(|s, _: &crate::ui::input::Copy, window, cx| {
                s.copy_selection(window, cx);
            }))
            .on_action(cx.listener(|s, _: &gpui_kit::base::input::Copy, window, cx| {
                s.copy_selection(window, cx);
            }))
            .on_action(cx.listener(|s, _: &crate::ui::input::SelectAll, _, cx| {
                s.select_all_transcript(cx);
            }))
            .on_action(cx.listener(|s, _: &gpui_kit::base::input::SelectAll, _, cx| {
                s.select_all_transcript(cx);
            }))
            .on_action(cx.listener(|s, _: &gpui_kit::base::input::Escape, window, cx| {
                if s.selection.has_selection(cx) {
                    s.selection.clear(window, cx);
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }))
            .relative()
            .size_full();
        if self.row_signatures.is_empty() {
            if let Some(notice) = self.render_history_notice(&self.input.projection, &a, cx) {
                // Native history can be partial or unverified even when no
                // messages were returned. It must not depend on a first row.
                region = region.child(div().w_full().px(px(INSET)).pt(px(PAD_TOP)).child(notice));
            } else if self.input.startup_loading && !has_live_tail {
                region = region.child(
                    div()
                        .debug_selector(|| "agent-startup-loading".into())
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(super::super::elements::dots(
                            "agent-startup-loading",
                            a.loader,
                        )),
                );
            }
        } else {
            let weak = cx.weak_entity();
            let entity = cx.entity();
            let list_state = self.list.clone();
            let selection = self.selection.clone();
            region = region
                .child(
                    crate::ui::layout::with_bounds("agent-transcript-list", move |bounds, _, cx| {
                        // Sync current-frame width BEFORE `list::prepaint` measures items:
                        // GPUI's `list` automatically invalidates cached row heights on width
                        // changes and calls `render_row` in the same frame, so Markdown tables
                        // and wrapped rows never lag by a frame or need a post-prepaint reset.
                        let width = f32::from(bounds.size.width);
                        entity.update(cx, |s, _| s.width = width);
                        let raw_scroll_y = list_state.scroll_px_offset_for_scrollbar().y;
                        let list_el = list(list_state, move |index, window, cx| {
                            weak.update(cx, |s, cx| s.render_row(index, window, cx))
                                .unwrap_or_else(|_| div().into_any_element())
                        })
                        .size_full()
                        .into_any_element();
                        selection
                            .host("agent-transcript-selection", raw_scroll_y, list_el)
                            .into_any_element()
                    })
                    .size_full(),
                )
                .child(transcript_top_fade(&self.list, a.canvas))
                .child(crate::ui::scrollbar::vertical(
                    "agent-transcript-scrollbar",
                    &self.list,
                ));
            if !self.following() && !self.rows.is_empty() {
                let label: SharedString = if self.unread > 0 {
                    tf(
                        "agent.transcript.jumpLatestUnread",
                        &[("count", Arg::Number(self.unread as i64))],
                    )
                    .into()
                } else {
                    t("agent.transcript.jumpLatest").into()
                };
                region = region.child(
                    div()
                        .id("agent-jump-latest")
                        .debug_selector(|| "agent-jump-latest".into())
                        .absolute()
                        .bottom(px(12.))
                        .right(px(16.))
                        .size(px(28.))
                        .rounded_full()
                        .border_1()
                        .border_color(a.border_subtle)
                        .bg(palette.menu_bg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(theme::clickable_cursor())
                        .tooltip(crate::ui::components::tooltip(label))
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.follow_latest();
                            cx.notify();
                        }))
                        .child(
                            Icon::new("arrow-down")
                                .with_size(px(15.))
                                .color(a.text_muted),
                        ),
                );
            }
        }
        region.into_any_element()
    }
}
