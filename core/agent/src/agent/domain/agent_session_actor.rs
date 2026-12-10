//! `domain/agent-session-actor.mjs`: the single mutable owner of one
//! session's product control state and ledger. Transactions are synchronous
//! and contain no native I/O; effects run in application coordinators after
//! admission, and their receipts re-enter here.
use super::agent_event_checkpoint::fold_agent_event_checkpoint;
use super::agent_session_control::{
    MAX_TERMINAL_TURNS, create_agent_session_control, reduce_agent_session_control, reduce_control,
};
use super::transcript::display_control::project_agent_display_control;
use super::transcript::display_projection::ProjectionOptions;
use super::transcript::display_window::bound_agent_display;
use super::transcript::message_identity::associate_agent_user_message;
use super::transcript::transcript_reducer::{
    apply_agent_event, apply_agent_events, create_agent_projection, project_agent_user_submission,
};
use crate::agent::contract::display_schema::assert_display;
use crate::agent::contract::display_state::create_agent_display_patch;
use crate::agent::contract::display_types::AgentDisplay;
use crate::agent::contract::dto::{
    AgentEvent, AgentProjection, SessionControl, SessionCursor, TurnOutcome,
};
use crate::agent::contract::js::{self, Obj};
use crate::agent::contract::schema::assert_agent_session_control;
use crate::agent::contract::types::AgentEventView;
use crate::agent::domain::agent_events::{
    EnvelopeInput, count_text_bytes, create_agent_event_envelope,
};
use crate::clock;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;

pub const MAX_REPLAY_EVENTS: usize = 1_000;
pub const MAX_REPLAY_BYTES: usize = 2 * 1024 * 1024;

/// A transaction the actor refused; its state is unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActorError(pub String);

impl std::fmt::Display for ActorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ActorError {}

fn err(error: impl std::fmt::Display) -> ActorError {
    ActorError(error.to_string())
}

/// One committed revision, as every subscriber sees it.
#[derive(Clone, Debug)]
pub struct Commit {
    pub stream_id: String,
    pub base_revision: i64,
    pub revision: i64,
    pub control: Value,
    pub sequence: i64,
    pub emitted_at: Option<String>,
    pub display_patch: Value,
}

impl Commit {
    /// Decodes this commit's control state into the typed [`SessionControl`] DTO.
    pub fn typed_control(&self) -> SessionControl {
        serde_json::from_value(self.control.clone()).unwrap_or_default()
    }
}

/// The result of a control input.
#[derive(Clone, Debug)]
pub struct ControlResult {
    pub changed: bool,
    pub commit: Option<Commit>,
}

/// An adapter event admitted into the ledger.
#[derive(Clone, Debug)]
pub struct EventInput {
    pub session_id: String,
    pub runtime_id: String,
    pub provider_session_id: Option<String>,
    /// `{ type, turnId?, itemId?, payload?, emittedAt?, providerSessionId? }`.
    pub event: Value,
}

/// `actor.snapshot()`.
#[derive(Clone, Debug)]
pub struct ActorSnapshot {
    pub cursor: Value,
    pub control: Value,
    pub display: AgentDisplay,
    pub timeline: Value,
}

impl ActorSnapshot {
    pub fn typed_cursor(&self) -> SessionCursor {
        serde_json::from_value(self.cursor.clone()).unwrap_or_default()
    }
    pub fn typed_control(&self) -> SessionControl {
        serde_json::from_value(self.control.clone()).unwrap_or_default()
    }
    pub fn typed_projection(&self) -> AgentProjection {
        AgentProjection::project(&self.display, None).unwrap_or_default()
    }
}

pub struct AgentSessionActor {
    control: Value,
    display: AgentDisplay,
    clock: Box<dyn Fn() -> i64>,
    events: VecDeque<AgentEvent>,
    sequence: i64,
    replay_bytes: usize,
    checkpoint_by_turn: HashMap<String, Vec<AgentEvent>>,
    terminal_outcome_by_turn: VecDeque<(String, TurnOutcome)>,
}

/// `new AgentSessionActor({ events, sequence, terminalState, clock })`.
#[derive(Default)]
pub struct ActorOptions {
    pub events: Vec<Value>,
    pub sequence: i64,
    pub terminal_state: Option<String>,
    pub clock: Option<Box<dyn Fn() -> i64>>,
}

fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl AgentSessionActor {
    pub fn new(options: ActorOptions) -> Result<Self, ActorError> {
        let clock = options.clock.unwrap_or_else(|| Box::new(clock::now_ms));
        let raw_events = options.events;
        let events: VecDeque<AgentEvent> = raw_events
            .iter()
            .map(AgentEvent::from_value)
            .collect::<Result<VecDeque<_>, _>>()
            .map_err(err)?;
        let sequence = events
            .iter()
            .map(AgentEvent::sequence)
            .fold(options.sequence.max(0), i64::max);
        let replay_bytes = raw_events.iter().map(count_text_bytes).sum();
        let mut control = create_agent_session_control(
            &uuid(),
            &uuid(),
            options.terminal_state.as_deref().unwrap_or("idle"),
            0,
        );
        let mut actor = Self {
            control: Value::Null,
            display: AgentDisplay::default(),
            clock,
            events,
            sequence,
            replay_bytes,
            checkpoint_by_turn: HashMap::new(),
            terminal_outcome_by_turn: VecDeque::new(),
        };
        for (typed, raw) in actor.events.clone().iter().zip(raw_events.iter()) {
            actor.remember_terminal_outcome(typed);
            control = reduce_control(&control, &json!({ "type": "event.accepted", "event": raw }))
                .map_err(err)?;
        }
        if !actor.events.is_empty() {
            control = reduce_control(
                &control,
                &json!({ "type": "recovery.unconfirmed", "reason": "native-state-unconfirmed-after-main-restart" }),
            )
            .map_err(err)?;
        }
        let mut projection = apply_agent_events(
            &create_agent_projection(),
            &raw_events,
            ProjectionOptions::default(),
        );
        // A new display starts at the persisted ledger position. Native history
        // will supply its content; old event numbers are not missing messages.
        projection.set("lastSequence", sequence);
        let display = bound_agent_display(
            project_agent_display_control(&projection, &control),
            &control,
        );
        assert_display(&display).map_err(err)?;
        assert_agent_session_control(&control, "Agent session control").map_err(err)?;
        actor.control = control;
        actor.display = display;
        actor.enforce_replay_limits();
        Ok(actor)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn display(&self) -> &AgentDisplay {
        &self.display
    }
    pub fn control(&self) -> &Value {
        &self.control
    }
    /// Typed view of this actor's current [`SessionControl`] state.
    pub fn typed_control(&self) -> SessionControl {
        serde_json::from_value(self.control.clone()).unwrap_or_default()
    }
    /// Typed cursor `(streamId, revision)` of this actor.
    pub fn typed_cursor(&self) -> SessionCursor {
        let control = self.typed_control();
        SessionCursor {
            stream_id: control.stream_id,
            revision: control.revision,
        }
    }
    /// Typed projection view of the current display state.
    pub fn typed_projection(&self) -> AgentProjection {
        AgentProjection::project(&self.display, None).unwrap_or_default()
    }
    pub fn sequence(&self) -> i64 {
        self.sequence
    }
    pub fn events(&self) -> Vec<Value> {
        self.events.iter().map(AgentEvent::to_value).collect()
    }
    /// Committed replay events stored natively as typed [`AgentEvent`] envelopes.
    pub fn typed_events(&self) -> Vec<AgentEvent> {
        self.events.iter().cloned().collect()
    }
    /// Typed terminal outcome for `turn_id`.
    pub fn terminal_outcome_typed(&self, turn_id: &str) -> Option<TurnOutcome> {
        self.terminal_outcome_by_turn
            .iter()
            .rev()
            .find(|(id, _)| id == turn_id)
            .map(|(_, outcome)| *outcome)
    }
    /// `actor.terminalOutcome(turnId)`.
    pub fn terminal_outcome(&self, turn_id: &str) -> Option<&str> {
        self.terminal_outcome_typed(turn_id)
            .map(TurnOutcome::as_str)
    }

    /// `actor.dispatch(input)` without notifying subscribers (see
    /// [`SessionActor`]).
    pub fn dispatch(&mut self, input: Value) -> Result<ControlResult, ActorError> {
        self.apply_control(input)
    }

    /// `actor.appendEvent(input)` without notifying subscribers: the
    /// committed envelope and its commit.
    pub fn append_event(&mut self, input: EventInput) -> Result<(Value, Commit), ActorError> {
        self.apply_event(input)
    }

    /// Discards stale replayed turn events so a fresher native history
    /// snapshot can replace them cleanly without duplicating turns, while
    /// preserving non-turn lifecycle/diagnostic events and monotonic stream
    /// sequence/revision numbers.
    pub fn reset_turns_for_hydration(&mut self) -> Result<Commit, ActorError> {
        let previous = self.typed_control();
        let stream_id = previous.stream_id;
        let session_epoch = previous.session_epoch;
        let prev_revision = previous.revision;
        let preserved: Vec<AgentEvent> = self
            .events
            .iter()
            .filter(|event| event.turn_id().is_none())
            .cloned()
            .collect();
        let preserved_raw: Vec<Value> = preserved.iter().map(AgentEvent::to_value).collect();
        let mut control =
            create_agent_session_control(&stream_id, &session_epoch, "idle", prev_revision);
        for event in &preserved_raw {
            control = reduce_control(
                &control,
                &json!({ "type": "event.accepted", "event": event }),
            )
            .map_err(err)?;
        }
        let mut projection = apply_agent_events(
            &create_agent_projection(),
            &preserved_raw,
            ProjectionOptions::default(),
        );
        projection.set("lastSequence", self.sequence);
        let display = bound_agent_display(
            project_agent_display_control(&projection, &control),
            &control,
        );
        assert_display(&display).map_err(err)?;
        assert_agent_session_control(&control, "Agent session control").map_err(err)?;
        let display_patch = create_agent_display_patch(&self.display, &display);
        self.display = display;
        self.control = control.clone();
        self.events = preserved.into_iter().collect();
        self.replay_bytes = preserved_raw.iter().map(count_text_bytes).sum();
        self.checkpoint_by_turn.clear();
        self.terminal_outcome_by_turn.clear();
        Ok(Commit {
            stream_id,
            base_revision: prev_revision,
            revision: control["revision"].as_i64().unwrap_or(prev_revision),
            control,
            sequence: self.sequence,
            emitted_at: None,
            display_patch,
        })
    }

    fn apply_control(&mut self, mut input: Value) -> Result<ControlResult, ActorError> {
        let input_type = js::str_or_empty(input.get("type")).to_string();
        if input_type == "command.received"
            && input["command"]["kind"] == "start"
            && !js::truthy_opt(input["command"].get("userMessageId"))
        {
            input["command"]["userMessageId"] = Value::from(uuid());
        }
        if input_type == "submission.prepared" && js::nullish(input.get("startedAtMs")) {
            input["startedAtMs"] = Value::from((self.clock)());
        }
        let previous = self.control.clone();
        let Some(next) = reduce_agent_session_control(&previous, &input).map_err(err)? else {
            return Ok(ControlResult {
                changed: false,
                commit: None,
            });
        };
        assert_agent_session_control(&next, "Agent session control").map_err(err)?;
        // Admission is a product display fact, not a fabricated native history event.
        let admitted = if input_type == "command.received" && input["command"]["kind"] == "start" {
            let command_id = &input["command"]["commandId"];
            let command = next["commands"]
                .as_array()
                .and_then(|commands| commands.iter().find(|c| &c["commandId"] == command_id));
            project_agent_user_submission(&self.display, command)
        } else if input_type == "history.loaded" {
            let coverage = input.get("coverage").cloned().unwrap_or(Value::Null);
            let reason = if coverage == "complete" {
                Value::Null
            } else {
                input
                    .get("reason")
                    .filter(|r| !r.is_null())
                    .cloned()
                    .unwrap_or(Value::from("unverified"))
            };
            let mut display = self.display.clone();
            display.set("history", json!({ "coverage": coverage, "reason": reason }));
            display
        } else {
            self.display.clone()
        };
        let display = bound_agent_display(project_agent_display_control(&admitted, &next), &next);
        assert_display(&display).map_err(err)?;
        let display_patch = create_agent_display_patch(&self.display, &display);
        self.display = display;
        self.control = next.clone();
        let commit = Commit {
            stream_id: js::str_or_empty(next.get("streamId")).to_string(),
            base_revision: previous["revision"].as_i64().unwrap_or(0),
            revision: next["revision"].as_i64().unwrap_or(0),
            control: next.clone(),
            sequence: self.sequence,
            emitted_at: None,
            display_patch,
        };
        Ok(ControlResult {
            changed: true,
            commit: Some(commit),
        })
    }

    fn apply_event(&mut self, input: EventInput) -> Result<(Value, Commit), ActorError> {
        let event = associate_agent_user_message(&input.event, &self.control);
        // Validate the dynamic adapter boundary before converting to the typed
        // envelope. An invalid identity must not silently become an absent one:
        // the journal needs this rejection to publish its recoverable diagnostic.
        for key in ["emittedAt", "providerSessionId", "turnId", "itemId"] {
            if event
                .get(key)
                .is_some_and(|value| !value.is_null() && !value.is_string())
            {
                return Err(ActorError(format!(
                    "Invalid normalized AgentEvent: {}",
                    event.event_type()
                )));
            }
        }
        let string = |key: &str| event.get(key).and_then(Value::as_str).map(str::to_string);
        let envelope = create_agent_event_envelope(EnvelopeInput {
            sequence: self.sequence + 1,
            emitted_at: Some(
                string("emittedAt").unwrap_or_else(|| clock::iso_string((self.clock)())),
            ),
            session_id: input.session_id,
            runtime_id: input.runtime_id,
            provider_session_id: string("providerSessionId").or(input.provider_session_id),
            turn_id: string("turnId"),
            item_id: string("itemId"),
            event_type: event.event_type().to_string(),
            payload: event.get("payload").cloned().unwrap_or_else(|| json!({})),
        })
        .map_err(err)?;
        let typed_envelope = AgentEvent::from_value(&envelope).map_err(err)?;
        let previous = self.control.clone();
        let next = reduce_control(
            &previous,
            &json!({ "type": "event.accepted", "event": envelope }),
        )
        .map_err(err)?;
        assert_agent_session_control(&next, "Agent session control").map_err(err)?;
        let applied = apply_agent_event(&self.display, &envelope, ProjectionOptions::default());
        let display = bound_agent_display(project_agent_display_control(&applied, &next), &next);
        assert_display(&display).map_err(err)?;
        let display_patch = create_agent_display_patch(&self.display, &display);
        self.display = display;
        self.remember_terminal_outcome(&typed_envelope);
        self.sequence = typed_envelope.sequence();
        self.replay_bytes += count_text_bytes(&envelope);
        self.events.push_back(typed_envelope.clone());
        self.control = next.clone();
        self.enforce_replay_limits();
        let commit = Commit {
            stream_id: js::str_or_empty(next.get("streamId")).to_string(),
            base_revision: previous["revision"].as_i64().unwrap_or(0),
            revision: next["revision"].as_i64().unwrap_or(0),
            control: next,
            sequence: typed_envelope.sequence(),
            emitted_at: (!typed_envelope.emitted_at.is_empty())
                .then(|| typed_envelope.emitted_at.clone()),
            display_patch,
        };
        Ok((envelope, commit))
    }

    /// `actor.snapshot()`.
    pub fn snapshot(&self) -> ActorSnapshot {
        let events = self.events();
        let retained: HashSet<i64> = self.events.iter().map(AgentEvent::sequence).collect();
        let materialized_prefix = self
            .checkpoint_by_turn
            .values()
            .flat_map(|events| events.iter().map(AgentEvent::to_value));
        let blockers = ["approvals", "questions"].iter().flat_map(|key| {
            self.control["interaction"][*key]
                .as_array()
                .cloned()
                .unwrap_or_default()
        });
        let mut checkpoint_events: Vec<Value> = Vec::new();
        let mut seen = HashSet::new();
        for entry in materialized_prefix.chain(blockers) {
            let event = match entry.get("event").filter(|e| js::truthy(e)) {
                Some(event) if !retained.contains(&event.sequence()) => event.clone(),
                Some(_) => continue,
                None if js::truthy_opt(entry.get("type")) => entry,
                None => continue,
            };
            if seen.insert(event.sequence()) {
                checkpoint_events.push(event);
            }
        }
        checkpoint_events.sort_by_key(|e| e.sequence());
        let first_available = self
            .events
            .front()
            .map_or(self.sequence + 1, AgentEvent::sequence);
        let partial = self.events.front().is_some_and(|e| e.sequence() > 1);
        ActorSnapshot {
            cursor: json!({ "streamId": self.control["streamId"], "revision": self.control["revision"] }),
            control: self.control.clone(),
            display: self.display.clone(),
            timeline: Obj::new()
                .set("events", events)
                .set("checkpointEvents", checkpoint_events)
                .set("partial", partial)
                .set("firstAvailableSequence", first_available)
                .set("lastSequence", self.sequence)
                .build(),
        }
    }

    fn remember_terminal_outcome(&mut self, event: &AgentEvent) {
        let Some(turn_id) = event.turn_id().filter(|t| !t.is_empty()) else {
            return;
        };
        let Some(outcome) = event.turn_outcome() else {
            return;
        };
        self.terminal_outcome_by_turn
            .retain(|(existing, _)| existing != turn_id);
        self.terminal_outcome_by_turn
            .push_back((turn_id.to_string(), outcome));
        while self.terminal_outcome_by_turn.len() > MAX_TERMINAL_TURNS {
            self.terminal_outcome_by_turn.pop_front();
        }
    }

    fn discard_expired_checkpoints(&mut self) {
        let mut retained: HashSet<String> = self
            .events
            .iter()
            .filter_map(|e| e.turn_id().filter(|t| !t.is_empty()).map(str::to_string))
            .collect();
        if let Some(active) = self
            .typed_control()
            .execution
            .active_turn_id
            .filter(|t| !t.is_empty())
        {
            retained.insert(active);
        }
        self.checkpoint_by_turn
            .retain(|turn, _| retained.contains(turn));
    }

    fn enforce_replay_limits(&mut self) {
        while self.events.len() > MAX_REPLAY_EVENTS
            || (self.replay_bytes > MAX_REPLAY_BYTES && self.events.len() > 1)
        {
            let Some(removed) = self.events.pop_front() else {
                break;
            };
            let removed_raw = removed.to_value();
            self.replay_bytes = self
                .replay_bytes
                .saturating_sub(count_text_bytes(&removed_raw));
            if let Some(turn) = removed.turn_id().filter(|t| !t.is_empty()) {
                let previous: Vec<Value> = self
                    .checkpoint_by_turn
                    .get(turn)
                    .map(|list| list.iter().map(AgentEvent::to_value).collect())
                    .unwrap_or_default();
                let folded: Vec<AgentEvent> = fold_agent_event_checkpoint(&previous, &removed_raw)
                    .iter()
                    .filter_map(|e| AgentEvent::from_value(e).ok())
                    .collect();
                self.checkpoint_by_turn.insert(turn.to_string(), folded);
            }
        }
        self.discard_expired_checkpoints();
    }
}

type Listener = Rc<dyn Fn(&Commit)>;

/// The shared actor a session's coordinators hold (`session.actor`):
/// mailbox transactions commit synchronously, then every subscriber sees
/// each commit in revision order. A subscriber may dispatch again; its
/// commit is published after the one being delivered.
#[derive(Clone)]
pub struct SessionActor(Rc<ActorCell>);

struct ActorCell {
    state: RefCell<AgentSessionActor>,
    listeners: RefCell<Vec<(u64, Listener)>>,
    next_listener: Cell<u64>,
    notifications: RefCell<VecDeque<Commit>>,
    publishing: Cell<bool>,
}

impl SessionActor {
    pub fn new(options: ActorOptions) -> Result<Self, ActorError> {
        Ok(Self(Rc::new(ActorCell {
            state: RefCell::new(AgentSessionActor::new(options)?),
            listeners: RefCell::new(Vec::new()),
            next_listener: Cell::new(0),
            notifications: RefCell::new(VecDeque::new()),
            publishing: Cell::new(false),
        })))
    }

    /// Reads the actor's state.
    pub fn read<R>(&self, read: impl FnOnce(&AgentSessionActor) -> R) -> R {
        read(&self.0.state.borrow())
    }

    /// `actor.control`.
    pub fn control(&self) -> Value {
        self.read(|actor| actor.control().clone())
    }

    /// Typed [`SessionControl`] snapshot of this actor.
    pub fn typed_control(&self) -> SessionControl {
        self.read(AgentSessionActor::typed_control)
    }

    /// Typed [`SessionCursor`] of this actor.
    pub fn typed_cursor(&self) -> SessionCursor {
        self.read(AgentSessionActor::typed_cursor)
    }

    /// Typed [`AgentProjection`] of this actor's current display.
    pub fn typed_projection(&self) -> AgentProjection {
        self.read(AgentSessionActor::typed_projection)
    }

    /// `actor.display`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn display(&self) -> AgentDisplay {
        self.read(|actor| actor.display().clone())
    }

    /// `actor.sequence`.
    pub fn sequence(&self) -> i64 {
        self.read(AgentSessionActor::sequence)
    }

    /// `actor.events()`.
    pub fn events(&self) -> Vec<Value> {
        self.read(AgentSessionActor::events)
    }

    /// Typed canonical replay events owned by this actor.
    pub fn typed_events(&self) -> Vec<AgentEvent> {
        self.read(AgentSessionActor::typed_events)
    }

    /// `actor.snapshot()`.
    pub fn snapshot(&self) -> ActorSnapshot {
        self.read(AgentSessionActor::snapshot)
    }

    /// `actor.dispatch(input)`.
    pub fn dispatch(&self, input: Value) -> Result<ControlResult, ActorError> {
        let result = self.0.state.borrow_mut().dispatch(input)?;
        if let Some(commit) = &result.commit {
            self.notify(commit.clone());
        }
        Ok(result)
    }

    /// `actor.appendEvent(input)`.
    pub fn append_event(&self, input: EventInput) -> Result<Value, ActorError> {
        let (envelope, commit) = self.0.state.borrow_mut().append_event(input)?;
        self.notify(commit);
        Ok(envelope)
    }

    /// Resets stale replayed turns before applying an authoritative native
    /// history snapshot.
    pub fn reset_turns_for_hydration(&self) -> Result<(), ActorError> {
        let commit = self.0.state.borrow_mut().reset_turns_for_hydration()?;
        self.notify(commit);
        Ok(())
    }

    /// `actor.subscribe(listener)`: the id [`Self::unsubscribe`] takes.
    pub fn subscribe(&self, listener: impl Fn(&Commit) + 'static) -> u64 {
        let id = self.0.next_listener.get() + 1;
        self.0.next_listener.set(id);
        self.0.listeners.borrow_mut().push((id, Rc::new(listener)));
        id
    }

    pub fn unsubscribe(&self, id: u64) {
        self.0
            .listeners
            .borrow_mut()
            .retain(|(listener, _)| *listener != id);
    }

    fn notify(&self, commit: Commit) {
        self.0.notifications.borrow_mut().push_back(commit);
        if self.0.publishing.replace(true) {
            return;
        }
        loop {
            let Some(committed) = self.0.notifications.borrow_mut().pop_front() else {
                break;
            };
            let listeners: Vec<Listener> = self
                .0
                .listeners
                .borrow()
                .iter()
                .map(|(_, l)| l.clone())
                .collect();
            for listener in listeners {
                // One subscriber cannot stop later revisions.
                let _ =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| listener(&committed)));
            }
        }
        self.0.publishing.set(false);
    }
}
