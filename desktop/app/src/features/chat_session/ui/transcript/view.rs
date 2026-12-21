//! `ui/AgentTranscript.tsx` with `TranscriptRow`: the conversation's
//! virtualized rows, its follow-the-latest scroll and unread count, and the
//! disclosure state of its steps. Its container hands it every change as a
//! [`TranscriptInput`]; incremental row reconciliation lives in `sync.rs`.
//!
//! Row rendering runs through `Rc<RefCell<TranscriptModel>>` rather than calling
//! `weak.update(cx, ...)` on `TranscriptView`, so `gpui-fast`'s list layer
//! `record.dependencies` never records `TranscriptView` and stays on
//! `Decision::Composite` + `Mode::Extend` across consecutive scroll frames.
use super::super::theme::AgentTheme;
use super::super::tool_group_presentation::AgentTranscriptRow;
use super::jump_latest::JumpLatestOverlay;
use super::live_tail::live_tail;
use super::scroll_state::ScrollBridge;
use super::transcript_rows::PendingTranscriptSubmission;
use crate::agent::contract::dto::{AgentProjection, Part};
use crate::agent::contract::session_port::{AgentControllerState, AgentSubmissionStage};
use crate::features::chat_session::domain::history_presentation::agent_history_notice;
use crate::features::chat_session::domain::tool_progress::ToolProgress;
use crate::features::chat_session::domain::view_model::AgentChatViewModel;
use crate::theme::visuals;
use crate::ui::appearance::ActiveAppearance;
use crate::ui::rich_text::DocumentSelection;
use gpui::{prelude::*, *};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// Binds an element click listener to `TranscriptView` without touching
/// `Entity<TranscriptView>` during `list()` row rendering.
pub(super) fn on_transcript_click<E: 'static>(
    weak: &WeakEntity<TranscriptView>,
    f: impl Fn(&mut TranscriptView, &E, &mut Window, &mut Context<TranscriptView>) + 'static,
) -> impl Fn(&E, &mut Window, &mut App) + 'static {
    let weak = weak.clone();
    move |event, window, cx| {
        let _ = weak.update(cx, |s, cx| {
            f(s, event, window, cx);
            s.notify_list(cx);
        });
    }
}

/// Chat-app origin attribution for a single Cloud Agent Run (`turn_id`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatMessageOrigin {
    pub platform_wire: String,
    pub app_name: String,
    pub logo_asset: &'static str,
    pub logo_fills: bool,
    pub asker_label: String,
    pub chat_name: String,
}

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
    pub workspace_root: Option<std::path::PathBuf>,
    pub media_source: Option<super::super::markdown::WorkspaceMediaSource>,
    /// Per-turn chat-app origins (`run_id -> origin`) for Cloud sessions only.
    pub chat_run_origins: HashMap<String, ChatMessageOrigin>,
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
            workspace_root: None,
            media_source: None,
            chat_run_origins: HashMap::new(),
        }
    }
}

/// What the transcript asks of its container.
pub enum TranscriptEvent {
    /// `onOpenFile(path)`: a path a step or markdown reference named.
    OpenFile(String),
    /// `onOpenUrl(url)`: a web URL a markdown reference named.
    OpenUrl(String),
}
impl EventEmitter<TranscriptEvent> for TranscriptView {}

/// Non-entity row-rendering model shared between `TranscriptView` and its
/// `list()` item renderer via `Rc<RefCell<TranscriptModel>>`.
pub(super) struct TranscriptModel {
    pub(super) skin: std::sync::Arc<crate::features::ui_templates::Skin>,
    pub(super) input: TranscriptInput,
    /// At most one verb moves, even when several groups or all steps are visible.
    pub(super) progress: ToolProgress,
    pub(super) tool_owns_progress: bool,
    pub(super) selection: DocumentSelection,
    pub(super) scroll: ScrollBridge,
    pub(super) scroll_latch: crate::ui::scroll_axis::ScrollGestureLatch,
    pub(super) rows: Arc<Vec<AgentTranscriptRow>>,
    pub(super) parts: Arc<HashMap<String, Arc<Part>>>,
    pub(super) row_signatures: Vec<(String, blake3::Hash)>,
    /// The space after each row (`buildAgentTimelineLayout`).
    pub(super) gaps: Vec<f32>,
    /// Standalone shell disclosures (`rowId:partId`).
    pub(super) expanded: HashSet<String>,
    /// Long answers shown in full (`AgentMarkdownDocument`'s `expanded`).
    pub(super) full_answers: HashSet<String>,
    /// `AgentToolActivityGroup`'s single open step, per row.
    pub(super) group_selected: HashMap<String, String>,
    pub(super) open_folds: HashSet<String>,
    /// Expanded tool detail blocks showing all output lines (`rowId:partId` or `rowId:partId:nodeIndex`).
    pub(super) expanded_detail_outputs: HashSet<String>,
    /// Expanded per-turn timeline breakdown cards (`rowId`).
    pub(super) open_turn_timelines: HashSet<String>,
    /// Per-turn timeline cards toggled into Table mode (`rowId`).
    pub(super) turn_timeline_table: HashSet<String>,
    /// Left-Sidebar-grade silky disclosure transitions for timelines, folded groups, and tool steps.
    pub(super) disclosures: super::super::elements::DisclosureTracker,
    pub(super) run_summary_open: bool,
    pub(super) history_notice_open: bool,
    /// Each streaming answer's displayed text: the paragraphs its gate let through.
    pub(super) stream_text: HashMap<String, String>,
    /// Each streaming answer's [`ParagraphGate`](crate::features::chat_session::domain::stream_presentation::ParagraphGate).
    pub(super) stream_gates:
        HashMap<String, crate::features::chat_session::domain::stream_presentation::ParagraphGate>,
    /// Per-part ink fade-in timeline keyed by unified root block path so new
    /// streaming phrases bloom softly (`0 -> 1` over 220ms) across block
    /// promotions without popping.
    pub(super) reveal_states: HashMap<
        String,
        crate::features::chat_session::domain::stream_presentation::MessageRevealState,
    >,
    /// Per-part critically-damped vertical unfold state so newly released
    /// streaming paragraphs unroll smoothly instead of snapping the viewport.
    pub(super) unfold_states: HashMap<
        String,
        Rc<RefCell<crate::features::chat_session::domain::stream_presentation::ParagraphUnfold>>,
    >,
    /// Monotonic reveal clock (ms) synced with wall-clock time in production
    /// and stepped deterministically during frame ticks.
    pub(super) reveal_clock_ms: u64,
    pub(super) reveal_last_instant: Option<std::time::Instant>,
    /// Distinct unread content `part_id`s accumulated while scrolled away from
    /// the bottom (immune to repeated streaming deltas and live timer ticks).
    pub(super) unread_parts: HashSet<String>,
    pub(super) unread_epoch: u64,
    /// Latched CJK script language per assistant part ID so a streaming answer
    /// does not oscillate font fallback stacks mid-stream.
    pub(super) language_latch: HashMap<String, SharedString>,
    /// Message part currently showing transient `Copied` checkmark feedback (`(part_id, row_id)`).
    pub(super) copied_part: Option<(String, String)>,
    /// Wall-clock capture time for optimistic pending user submissions (`pending:{id}` -> epoch ms).
    pub(super) pending_times: HashMap<String, f64>,
    /// `seenPartIdsRef`: parts already shown, or there when the
    /// conversation first showed; only others enter with motion.
    pub(super) seen_parts: HashSet<String>,
    pub(super) seeded: bool,
    /// Rows fading in (`.desktop-agent-virtual-row.is-new`), by row id.
    pub(super) entering: HashMap<String, crate::ui::motion::Timeline>,
    /// `prefers-reduced-motion: reduce`: rows enter without motion.
    pub(super) reduce_motion: bool,
    /// Test-only counter of how many times `render_row` executed.
    #[cfg(test)]
    pub(super) render_row_calls: Rc<std::cell::Cell<usize>>,
}

/// Dedicated cached list host rendered inside `TranscriptView` via `.cached(fill())`.
///
/// Separating the virtualized `list()` from sibling scroll-reactive overlays
/// (`JumpLatestOverlay`, which hosts the fading `Scrollbar`, `TopFade`, and
/// "Jump to latest" pill) lets `gpui`'s `.cached(fill())` reuse prepaint/paint
/// with zero `render_row` calls during composer typing, dock updates, and the
/// entire 900ms scrollbar fade animation.
struct TranscriptListView {
    model: Rc<RefCell<TranscriptModel>>,
    list: ListState,
    selection: DocumentSelection,
    scroll: ScrollBridge,
    weak_parent: WeakEntity<TranscriptView>,
}

impl Render for TranscriptListView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let weak = self.weak_parent.clone();
        let model = self.model.clone();
        let list_state = self.list.clone();
        let list_for_scroll = self.list.clone();
        let scroll_for_bounds = self.scroll.clone();
        let list_el = list(list_state, move |index, window, cx| {
            model.borrow_mut().render_row(index, &weak, window, cx)
        })
        .size_full()
        .into_any_element();
        self.selection
            .host(
                "agent-transcript-selection",
                move || list_for_scroll.scroll_px_offset_for_scrollbar().y,
                list_el,
            )
            .on_bounds(move |bounds| {
                scroll_for_bounds.set_width(f32::from(bounds.size.width));
            })
    }
}

fn fill_style() -> StyleRefinement {
    let mut style = StyleRefinement::default();
    style.size.width = Some(relative(1.).into());
    style.size.height = Some(relative(1.).into());
    style
}

pub struct TranscriptView {
    pub(super) model: Rc<RefCell<TranscriptModel>>,
    pub(super) list: ListState,
    pub(super) focus: FocusHandle,
    pub(super) selection: DocumentSelection,
    pub(super) scroll: ScrollBridge,
    pub(super) scroll_latch: crate::ui::scroll_axis::ScrollGestureLatch,
    /// Cached list host isolated from sibling overlays and parent shell redraws.
    list_view: Entity<TranscriptListView>,
    /// Independent sibling overlay for scroll-reactive chrome (top fade,
    /// vertical scrollbar, and floating "Jump to latest" pill).
    pub(super) jump_latest: Entity<JumpLatestOverlay>,
    pub(super) stream_frames: Option<Task<()>>,
    /// 1s refresh timer active only while a live `Working for …` header row is mounted.
    progress_tick: Option<(std::time::Instant, Task<()>)>,
    pub(super) live_timeline_tick: Option<Task<()>>,
    pub(super) copied_reset: Option<Task<()>>,
    #[cfg(test)]
    pub(super) render_row_calls: Rc<std::cell::Cell<usize>>,
}

impl TranscriptView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(300.));
        list.set_follow_mode(FollowMode::Tail);
        let scroll = ScrollBridge::default();
        let scroll_latch = crate::ui::scroll_axis::ScrollGestureLatch::new();
        let weak = cx.entity().downgrade();
        let jump_latest = cx.new({
            let list = list.clone();
            let scroll = scroll.clone();
            let weak = weak.clone();
            move |_| {
                JumpLatestOverlay::new(list, scroll, move |_, cx| {
                    let _ = weak.update(cx, |s, cx| {
                        s.follow_latest();
                        s.notify_list(cx);
                        cx.notify();
                    });
                })
            }
        });
        let scroll_for_handler = scroll.clone();
        let jump_id = jump_latest.entity_id();
        // Keep wheel handling 100% free of `TranscriptView` entity writes or
        // notifications; only notify the lightweight sibling overlay entity.
        list.set_scroll_handler(move |event, _, cx| {
            if event.is_following_tail {
                scroll_for_handler.clear_unread();
            }
            cx.notify(jump_id);
        });
        let focus = cx.focus_handle();
        #[cfg(test)]
        let render_row_calls = Rc::new(std::cell::Cell::new(0));
        let list_view = cx.new({
            let list = list.clone();
            let scroll = scroll.clone();
            let scroll_latch = scroll_latch.clone();
            let focus = focus.clone();
            let weak_parent = weak.clone();
            #[cfg(test)]
            let render_row_calls = render_row_calls.clone();
            move |cx| {
                // Bind `DocumentSelection` to `TranscriptListView` so drag selection
                // repaints the cached list directly without waking parent shell chrome.
                let selection = DocumentSelection::new(cx.weak_entity(), focus, cx);
                let model = Rc::new(RefCell::new(TranscriptModel {
                    skin: crate::features::ui_templates::official(),
                    input: TranscriptInput::default(),
                    progress: ToolProgress::default(),
                    tool_owns_progress: false,
                    selection: selection.clone(),
                    scroll: scroll.clone(),
                    scroll_latch,
                    rows: Arc::new(Vec::new()),
                    parts: Arc::new(HashMap::new()),
                    row_signatures: Vec::new(),
                    gaps: Vec::new(),
                    expanded: HashSet::new(),
                    full_answers: HashSet::new(),
                    group_selected: HashMap::new(),
                    open_folds: HashSet::new(),
                    expanded_detail_outputs: HashSet::new(),
                    open_turn_timelines: HashSet::new(),
                    turn_timeline_table: HashSet::new(),
                    disclosures: super::super::elements::DisclosureTracker::default(),
                    run_summary_open: false,
                    history_notice_open: false,
                    stream_text: HashMap::new(),
                    stream_gates: HashMap::new(),
                    reveal_states: HashMap::new(),
                    unfold_states: HashMap::new(),
                    reveal_clock_ms: 0,
                    reveal_last_instant: None,
                    unread_parts: HashSet::new(),
                    unread_epoch: 0,
                    language_latch: HashMap::new(),
                    copied_part: None,
                    pending_times: HashMap::new(),
                    seen_parts: HashSet::new(),
                    seeded: false,
                    entering: HashMap::new(),
                    // Startup and activation synchronize the app's motion preference.
                    reduce_motion: cx.reduce_motion(),
                    #[cfg(test)]
                    render_row_calls,
                }));
                TranscriptListView {
                    model,
                    list,
                    selection,
                    scroll,
                    weak_parent,
                }
            }
        });
        let (model, selection) = {
            let lv = list_view.read(cx);
            (lv.model.clone(), lv.selection.clone())
        };
        let list_id = list_view.entity_id();
        cx.observe_self(move |_, cx| {
            (**cx).notify(list_id);
        })
        .detach();
        Self {
            model,
            list,
            focus,
            selection,
            scroll,
            scroll_latch,
            list_view,
            jump_latest,
            stream_frames: None,
            progress_tick: None,
            live_timeline_tick: None,
            copied_reset: None,
            #[cfg(test)]
            render_row_calls,
        }
    }

    pub(crate) fn set_skin(
        &mut self,
        skin: Arc<crate::features::ui_templates::Skin>,
        cx: &mut Context<Self>,
    ) {
        use po_ui_templates::surface::Region::*;
        let mut m = self.model.borrow_mut();
        let remeasure = m.skin.turn_layout() != skin.turn_layout()
            || m.skin.regions != skin.regions
            || m.skin.activity != skin.activity
            || m.skin.layout(Activity).metrics != skin.layout(Activity).metrics
            || m.skin.width() != skin.width()
            || m.skin.gutter() != skin.gutter()
            || [UserMessage, AssistantMessage, Activity, Markdown]
                .iter()
                .any(|&r| m.skin.root(r) != skin.root(r));
        let count = m.row_signatures.len();
        let fade = !skin.has_background(Layout) && !skin.has_background(Workbench);
        self.jump_latest.update(cx, |s, cx| {
            s.fade = fade;
            cx.notify();
        });
        m.skin = skin;
        drop(m);
        // Keep the list, scroll anchor, active selection and streaming buffers.
        if remeasure && count > 0 {
            self.selection.prepare_reflow();
            self.list.remeasure_items(0..count);
        }
        self.notify_list(cx);
        cx.notify();
    }

    /// Marks the cached `TranscriptListView` dirty so content mutations repaint it.
    pub(super) fn notify_list(&self, cx: &mut Context<Self>) {
        let list_id = self.list_view.entity_id();
        (**cx).notify(list_id);
    }

    /// The conversation changed.
    pub fn set_input(&mut self, input: TranscriptInput, cx: &mut Context<Self>) {
        let (prev_startup, prev_history) = {
            let mut m = self.model.borrow_mut();
            let prev = (
                m.input.startup_loading,
                agent_history_notice(&m.input.projection),
            );
            if m.input.projection.running_turn() != input.projection.running_turn() {
                m.run_summary_open = false;
            }
            if prev.1 != agent_history_notice(&input.projection) {
                m.history_notice_open = false;
            }
            m.input = input;
            prev
        };
        let changed = self.refresh();
        self.sync_tool_progress(cx);
        self.sync_stream_presentation(cx);
        self.sync_live_timeline_ticker(cx);
        let empty_changed = {
            let m = self.model.borrow();
            m.row_signatures.is_empty()
                && (prev_startup != m.input.startup_loading
                    || prev_history != agent_history_notice(&m.input.projection))
        };
        if changed || empty_changed {
            self.notify_list(cx);
            let jump_id = self.jump_latest.entity_id();
            (**cx).notify(jump_id);
            cx.notify();
        }
    }

    // One cancelable deadline per view. A turn change, disconnect, or
    // approval cancels the previous focus without mutating any tool record.
    fn sync_tool_progress(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let next = {
            let mut m = self.model.borrow_mut();
            let m = &mut *m;
            let p = &m.input.projection;
            let turn = p.running_turn().filter(|turn| {
                m.input.working
                    && m.input.submission_stage.is_none()
                    && p.connection_status.is_none()
                    && !p.presentation.as_ref().is_some_and(|p| p.stopping)
                    && !p
                        .approvals
                        .iter()
                        .any(|a| a.turn_id.is_empty() || a.turn_id == *turn)
                    && !p
                        .questions
                        .iter()
                        .any(|a| a.turn_id.is_empty() || a.turn_id == *turn)
            });
            let steps = m
                .rows
                .iter()
                .filter(|r| r.tool_group && r.row.turn_id.as_deref() == turn)
                .flat_map(|r| &r.part_ids)
                .filter_map(|id| m.parts.get(id).map(Arc::as_ref));
            m.progress.observe(turn, steps, now)
        };
        if self.progress_tick.as_ref().map(|(due, _)| *due) == next {
            return;
        }
        self.progress_tick = next.map(|due| {
            let timer = cx
                .background_executor()
                .timer(due.saturating_duration_since(now));
            (
                due,
                cx.spawn(async move |this, cx| {
                    timer.await;
                    let _ = this.update(cx, |s, cx| {
                        if s.progress_tick
                            .as_ref()
                            .is_some_and(|(deadline, _)| *deadline == due)
                        {
                            s.sync_tool_progress(cx);
                            s.notify_list(cx);
                        }
                    });
                }),
            )
        });
    }

    /// Keeps the live `Working for X s` header row ticking locally via single-row
    /// `splice_row` (1000ms when collapsed, 150ms when its live swimlane chart is
    /// expanded), avoiding full timeline rebuilds, full-history hashing, and
    /// unread-counter noise.
    pub(super) fn sync_live_timeline_ticker(&mut self, cx: &mut Context<Self>) {
        let has_live = self
            .model
            .borrow()
            .rows
            .iter()
            .any(|r| r.row.kind == super::turn_header::TURN_LIVE_KIND);
        if !has_live {
            self.live_timeline_tick = None;
            return;
        }
        if self.live_timeline_tick.is_some() {
            return;
        }
        self.live_timeline_tick = Some(cx.spawn(async move |this, cx| {
            loop {
                let tick_ms = this
                    .read_with(cx, |s, _| {
                        let m = s.model.borrow();
                        let expanded_live = m.rows.iter().any(|r| {
                            r.row.kind == super::turn_header::TURN_LIVE_KIND
                                && m.open_turn_timelines.contains(&r.row.id)
                        });
                        if expanded_live { 150 } else { 1_000 }
                    })
                    .unwrap_or(1_000);
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(tick_ms))
                    .await;
                let keep_going = this
                    .update(cx, |s, cx| {
                        let live_row_ids: Vec<String> = s
                            .model
                            .borrow()
                            .rows
                            .iter()
                            .filter(|r| r.row.kind == super::turn_header::TURN_LIVE_KIND)
                            .map(|r| r.row.id.clone())
                            .collect();
                        if live_row_ids.is_empty() {
                            s.live_timeline_tick = None;
                            return false;
                        }
                        for row_id in live_row_ids {
                            s.splice_row(&row_id, cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    /// Only the local send action eases an append. Loading a conversation
    /// and choosing Jump to latest still go straight to the final position.
    pub fn follow_submission(&mut self) {
        if !self.model.borrow().reduce_motion {
            self.list
                .animate_tail_append(std::time::Duration::from_millis(200));
        }
        self.follow_latest();
    }

    /// A submission follows the latest row again.
    pub fn follow_latest(&mut self) {
        self.scroll.clear_unread();
        let mut m = self.model.borrow_mut();
        m.unread_parts.clear();
        m.unread_epoch = self.scroll.unread_epoch();
        drop(m);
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
        let (row, part) = {
            let m = self.model.borrow();
            let Some(row) = m
                .rows
                .iter()
                .find(|row| row.tool_group)
                .map(|row| row.row.id.clone())
            else {
                return false;
            };
            let part = m
                .parts
                .keys()
                .find(|id| id.contains("tool-command"))
                .cloned();
            (row, part)
        };
        if let Some(part) = part {
            self.model
                .borrow_mut()
                .group_selected
                .insert(row.clone(), part);
            self.splice_row(&row, cx);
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
        if self.model.borrow().rows.is_empty() {
            cx.propagate();
            return;
        }
        self.selection.select_all(cx);
        self.notify_list(cx);
        cx.notify();
    }
}

impl Render for TranscriptView {
    /// `desktop-agent-conversation-region`.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (animating_rows, has_active_disclosures) = {
            let mut m = self.model.borrow_mut();
            let rows = m.disclosures.tick();
            (rows, m.disclosures.has_active())
        };
        for row_id in &animating_rows {
            self.splice_row(row_id, cx);
        }
        if has_active_disclosures {
            window.request_animation_frame();
        }
        let palette = cx.palette();
        let a = AgentTheme::new(&palette);
        let mut region = div()
            .key_context("AgentTranscript")
            .track_focus(&self.focus)
            .on_action(cx.listener(|s, _: &crate::ui::input::Copy, window, cx| {
                s.copy_selection(window, cx);
            }))
            .on_action(
                cx.listener(|s, _: &gpui_kit::base::input::Copy, window, cx| {
                    s.copy_selection(window, cx);
                }),
            )
            .on_action(cx.listener(|s, _: &crate::ui::input::SelectAll, _, cx| {
                s.select_all_transcript(cx);
            }))
            .on_action(
                cx.listener(|s, _: &gpui_kit::base::input::SelectAll, _, cx| {
                    s.select_all_transcript(cx);
                }),
            )
            .on_action(
                cx.listener(|s, _: &gpui_kit::base::input::Escape, window, cx| {
                    if s.selection.has_selection(cx) {
                        s.selection.clear(window, cx);
                        s.notify_list(cx);
                        cx.notify();
                    } else {
                        cx.propagate();
                    }
                }),
            )
            .relative()
            .size_full();
        let is_empty = self.model.borrow().row_signatures.is_empty();
        if is_empty {
            let weak = cx.weak_entity();
            let m = self.model.borrow();
            let tail = live_tail(&m.input);
            let has_live_tail = tail.connection.is_some() || tail.working.is_some();
            if let Some(notice) = m.render_history_notice(&m.input.projection, &a, &weak) {
                // Native history can be partial or unverified even when no
                // messages were returned. It must not depend on a first row.
                region = region.child(
                    div()
                        .w_full()
                        .px(px(m.skin.gutter()))
                        .pt(px(visuals::chat().top))
                        .child(notice),
                );
            } else if m.input.startup_loading && !has_live_tail {
                region = region.child(
                    div()
                        .debug_selector(|| "agent-startup-loading".into())
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(crate::ui::loading::LoadingMark::pane(
                            "agent-startup-loading",
                        )),
                );
            }
        } else {
            let list_animating = has_active_disclosures || !self.model.borrow().entering.is_empty();
            if list_animating {
                region = region
                    .child(self.list_view.clone())
                    .child(crate::ui::scroll_axis::scroll_gesture_capture(
                        self.scroll_latch.clone(),
                    ))
                    .child(self.jump_latest.clone());
            } else {
                region = region
                    .child(self.list_view.clone().cached(fill_style()))
                    .child(crate::ui::scroll_axis::scroll_gesture_capture(
                        self.scroll_latch.clone(),
                    ))
                    .child(self.jump_latest.clone());
            }
        }
        region.into_any_element()
    }
}
