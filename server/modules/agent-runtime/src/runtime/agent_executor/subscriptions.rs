//! Live command receipts, control snapshots and event subscriptions.
use super::*;

/// Control callbacks used by [`SessionFrameDispatcher`] to acknowledge applied
/// `SessionFrame::Delta` frames and perform ONE-SHOT `ResumeSession` recovery
/// strictly when `ResyncRequired` / revision gaps / malformed frames occur.
pub trait FeedControl: Send + Sync {
    fn acknowledge_feed(&self, ack: FeedAck);
    fn resync_once(
        &self,
        root_path: &str,
        session_id: &str,
    ) -> Result<Box<SessionSnapshot>, SessionPortError>;
}

struct ActiveStreamRun {
    command_id: String,
    awaiting: Option<Delivery>,
    reported: Option<Delivery>,
    interrupt_warned: bool,
    projector: IncrementalRunProjector,
    sink: ServerRunSink,
}

struct AttachedSessionState {
    root_path: String,
    agent_session_id: String,
    instance_id: Option<String>,
    subscription_id: String,
    stream_id: String,
    revision: i64,
    projection: AgentProjection,
    control: SessionControl,
    pending: HashMap<String, ActiveStreamRun>,
}

/// Event-driven live replica applying `po-agent` `SessionFrame::Delta` patches
/// in-memory via [`AgentProjection::apply`] and projecting exact incremental
/// Channel 1 events straight into [`ServerRunSink`] with **zero `ResumeSession`
/// polling** on the normal streaming path.
#[derive(Default)]
pub struct SessionFrameDispatcher {
    subscriptions: Mutex<HashMap<String, AttachedSessionState>>,
    pub(super) bindings: Mutex<HashMap<String, BoundRun>>,
}

impl SessionFrameDispatcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an attached `po-agent` subscription from its baseline
    /// [`SessionSnapshot`] returned by `AttachSession`.
    pub fn register_subscription(
        &self,
        root_path: String,
        agent_session_id: String,
        instance_id: Option<String>,
        subscription_id: String,
        snapshot: &SessionSnapshot,
    ) -> Result<(), SessionPortError> {
        let projection = AgentProjection::project(&snapshot.display, None).map_err(|err| {
            SessionPortError::unavailable(format!(
                "Server Agent session snapshot failed projection: {err}"
            ))
        })?;
        let state = AttachedSessionState {
            root_path,
            agent_session_id,
            instance_id: snapshot.session.instance_id.clone().or(instance_id),
            subscription_id: subscription_id.clone(),
            stream_id: snapshot.cursor.stream_id.clone(),
            revision: snapshot.cursor.revision,
            projection,
            control: snapshot.control.clone(),
            pending: HashMap::new(),
        };
        self.subscriptions
            .lock()
            .unwrap()
            .insert(subscription_id, state);
        Ok(())
    }

    /// Register by command before starting the RPC. More than one accepted
    /// command can share a subscription. Only Core can assign the native ID.
    pub fn begin_run(
        &self,
        subscription_id: &str,
        run_id: String,
        command_id: String,
        sink: ServerRunSink,
    ) -> Result<(), SessionPortError> {
        let mut subs = self.subscriptions.lock().unwrap();
        let state = subs.get_mut(subscription_id).ok_or_else(|| {
            SessionPortError::unavailable("Server Agent session feed is not attached.")
        })?;
        state.pending.insert(
            run_id,
            ActiveStreamRun {
                command_id,
                reported: sink.is_queued().then_some(Delivery::Queued),
                sink,
                projector: IncrementalRunProjector::new(None),
                awaiting: None,
                interrupt_warned: false,
            },
        );
        Ok(())
    }

    pub(super) fn accept_start(&self, subscription_id: &str, run_id: &str, receipt: &Receipt) {
        let emissions = {
            let mut subs = self.subscriptions.lock().unwrap();
            let Some(state) = subs.get_mut(subscription_id) else {
                return;
            };
            let Some(active) = state.pending.get_mut(run_id) else {
                return;
            };
            // A control frame can be newer than the command's RPC response.
            if active.projector.turn_id().is_none() {
                match start_delivery(receipt, &active.command_id) {
                    Delivery::Bound(turn) => active.projector.set_turn_id(turn),
                    delivery => active.awaiting = Some(delivery),
                }
            }
            self.observe(state)
        };
        flush_steps(emissions);
    }

    /// Queued requests have a command ID, not a native turn. The actor
    /// checks queue membership again at cancellation, without interrupting
    /// whatever is currently running.
    pub(super) fn queued_target(&self, root: &Path, id: &str) -> Option<InterruptTurn> {
        let subs = self.subscriptions.lock().unwrap();
        subs.values().find_map(|state| {
            let pending = state.pending.get(id)?;
            // A queued receipt can beat its frame. The Core still checks the
            // exact command and instance before making cancellation effective.
            if Path::new(&state.root_path) != root
                || pending.projector.turn_id().is_some()
                || (pending.awaiting != Some(Delivery::Queued)
                    && !state.control.queue.iter().any(|command| command == id))
            {
                return None;
            }
            Some(InterruptTurn {
                root_path: state.root_path.clone(),
                session_id: state.agent_session_id.clone(),
                queued_command_id: Some(id.to_owned()),
                command_id: Some(format!("stop-{id}")),
                preconditions: CommandPreconditions {
                    instance_id: state.instance_id.clone(),
                    expected_session_epoch: Some(state.control.session_epoch.clone()),
                    ..Default::default()
                },
                ..Default::default()
            })
        })
    }

    /// Controls must still refer to the attached machine, session instance and
    /// native turn. Core validates the same preconditions after delivery.
    pub(super) fn control_target(
        &self,
        root: &Path,
        id: &str,
    ) -> Result<(BoundRun, CommandPreconditions), SessionPortError> {
        let binding = self
            .bindings
            .lock()
            .unwrap()
            .get(id)
            .cloned()
            .filter(|b| Path::new(&b.root_path) == root)
            .ok_or_else(|| {
                SessionPortError::conflict("This command has no confirmed running turn.")
            })?;
        let subscriptions = self.subscriptions.lock().unwrap();
        let state = subscriptions
            .get(&binding.subscription_id)
            .filter(|s| {
                s.agent_session_id == binding.agent_session_id && s.root_path == binding.root_path
            })
            .ok_or_else(|| SessionPortError::conflict("The session is no longer attached."))?;
        let control = &state.control;
        if control.terminal_outcomes.contains_key(&binding.turn_id)
            || control
                .execution
                .active_turn_id
                .as_ref()
                .is_some_and(|turn| turn != &binding.turn_id)
        {
            return Err(SessionPortError::conflict("The turn is no longer active."));
        }
        Ok((
            binding,
            CommandPreconditions {
                instance_id: state.instance_id.clone(),
                expected_session_epoch: (!control.session_epoch.is_empty())
                    .then(|| control.session_epoch.clone()),
                ..Default::default()
            },
        ))
    }

    /// Reusing the same projector preserves the text and tool cursors.
    /// A run opened through history already has a verified native ID.
    pub fn resume_after_approval(
        &self,
        subscription_id: &str,
        run_id: &str,
        turn_id: &str,
        sink: ServerRunSink,
    ) {
        let mut subs = self.subscriptions.lock().unwrap();
        let Some(state) = subs.get_mut(subscription_id) else {
            return;
        };
        state
            .pending
            .entry(run_id.to_owned())
            .or_insert_with(|| ActiveStreamRun {
                command_id: String::new(),
                sink,
                projector: IncrementalRunProjector::new(Some(turn_id.to_owned())),
                awaiting: None,
                reported: None,
                interrupt_warned: false,
            });
    }

    /// Whether the session behind `subscription_id` can take a turn as it
    /// is: it is attached here and its Agent process is running. A
    /// conversation opened from its records to be read has no process yet,
    /// and one whose process quit while idle has none any more; both need
    /// resuming first, or the engine refuses the turn.
    pub(super) fn can_take_turns(&self, subscription_id: &str) -> bool {
        self.subscriptions
            .lock()
            .unwrap()
            .get(subscription_id)
            .is_some_and(|state| state.control.connection.status != "exited")
    }

    /// Drops a subscription whose session was resumed as a new instance.
    pub(super) fn forget_subscription(&self, subscription_id: &str) {
        self.subscriptions.lock().unwrap().remove(subscription_id);
    }

    /// A rejected submission has no remaining native work to observe.
    pub fn clear_run(&self, subscription_id: &str, run_id: &str) {
        if let Some(state) = self.subscriptions.lock().unwrap().get_mut(subscription_id) {
            state.pending.remove(run_id);
        }
    }

    fn observe(&self, state: &mut AttachedSessionState) -> Vec<(ServerRunSink, IncrementalStep)> {
        let mut emissions = Vec::new();
        state.pending.retain(|id, run| {
            if run.sink.is_terminal() {
                return false;
            }
            let mut step = IncrementalStep::default();
            if run.projector.turn_id().is_none() {
                let delivery = state
                    .control
                    .command(&run.command_id)
                    .filter(|c| c.kind == "start")
                    .and_then(command_delivery)
                    .or_else(|| run.awaiting.clone());
                match delivery {
                    Some(Delivery::Bound(turn)) => {
                        run.projector.set_turn_id(turn);
                    }
                    Some(Delivery::Rejected) => {
                        step.terminal = Some(DurableRunState::Failed);
                        // The engine's own words for refusing the turn.
                        step.terminal_reason = state
                            .control
                            .command(&run.command_id)
                            .and_then(|c| c.error.clone())
                            .filter(|e| !e.trim().is_empty());
                    }
                    Some(Delivery::Cancelled) => step.terminal = Some(DurableRunState::Stopped),
                    Some(delivery) => {
                        let queued = delivery == Delivery::Queued;
                        let status = if queued {
                            DurableRunState::Queued
                        } else {
                            DurableRunState::Running
                        };
                        let code = (!queued).then(|| "outcome_unknown".to_owned());
                        if run.reported.as_ref() != Some(&delivery) {
                            step.events.push(RunEventKind::StateChanged {
                                state: status,
                                error_code: code,
                                error_message: None,
                            });
                            run.reported = Some(delivery.clone());
                        }
                        run.awaiting = Some(delivery);
                    }
                    None => return true,
                }
            }
            if let Some(turn) = run.projector.turn_id().map(str::to_owned) {
                // The receipt or the feed can win the native binding race.
                if run.awaiting.take().is_some() || run.reported == Some(Delivery::Queued) {
                    run.reported = None;
                    step.events.push(RunEventKind::StateChanged {
                        state: DurableRunState::Running,
                        error_code: None,
                        error_message: None,
                    });
                }
                let mut bindings = self.bindings.lock().unwrap();
                bindings.entry(id.clone()).or_insert_with(|| BoundRun {
                    root_path: state.root_path.clone(),
                    agent_session_id: state.agent_session_id.clone(),
                    subscription_id: state.subscription_id.clone(),
                    turn_id: turn.clone(),
                });
                drop(bindings);
                let projected = run.projector.observe(&state.projection);
                step.completed_reply_bytes = projected.completed_reply_bytes;
                step.activities = projected.activities;
                step.events.extend(projected.events);
                step.retired_approvals = projected.retired_approvals;
                // Display patches may be partial, late, or from an earlier
                // turn. Only the Core's matching terminal fact can end a run.
                step.terminal = confirmed_outcome(&state.control, &turn);
                if step.terminal == Some(DurableRunState::Failed) {
                    step.terminal_reason =
                        turn_failure_reason(&state.projection, &|id| id == Some(turn.as_str()));
                }
                let execution = &state.control.execution;
                if step.terminal.is_none()
                    && execution.interrupt_unconfirmed == Some(true)
                    && execution.active_turn_id.as_deref() == Some(&turn)
                {
                    // An approval update must not silently clear the warning.
                    let mut changed = false;
                    for event in &mut step.events {
                        if let RunEventKind::StateChanged { error_code, .. } = event {
                            *error_code = Some("interrupt_outcome_unknown".into());
                            changed = true;
                        }
                    }
                    if !changed && !run.interrupt_warned {
                        step.events.push(RunEventKind::StateChanged {
                            state: DurableRunState::Running,
                            error_code: Some("interrupt_outcome_unknown".into()),
                            error_message: None,
                        });
                    }
                    run.interrupt_warned = true;
                } else if step.terminal.is_none()
                    && state.control.execution.uncertain_turn_id.as_deref() == Some(&turn)
                    && run.reported != Some(Delivery::Unknown)
                {
                    run.reported = Some(Delivery::Unknown);
                    step.events.push(RunEventKind::StateChanged {
                        state: DurableRunState::Running,
                        error_code: Some("outcome_unknown".into()),
                        error_message: None,
                    });
                }
            }
            let keep = step.terminal.is_none();
            if !keep
                || step.activities.is_some()
                || step.completed_reply_bytes.is_some()
                || !step.events.is_empty()
                || !step.retired_approvals.is_empty()
            {
                emissions.push((run.sink.clone(), step));
            }
            keep
        });
        emissions
    }

    /// Handles one inbound `po-agent` [`SessionFrame`] in strict FIFO order.
    pub fn handle_frame(&self, frame: SessionFrame, control: &dyn FeedControl) {
        match frame {
            SessionFrame::Delta {
                subscription_id,
                stream_id,
                base_revision,
                revision,
                display_patch,
                session,
                control: next_control,
            } => {
                enum DeltaDecision {
                    Ignore,
                    Applied {
                        ack: FeedAck,
                        emission: Vec<(ServerRunSink, IncrementalStep)>,
                    },
                    NeedsResync {
                        root_path: String,
                        agent_session_id: String,
                    },
                }

                let decision = {
                    let mut subs = self.subscriptions.lock().unwrap();
                    let Some(state) = subs.get_mut(&subscription_id) else {
                        return;
                    };
                    if stream_id == state.stream_id && revision <= state.revision {
                        DeltaDecision::Ignore
                    } else if stream_id == state.stream_id
                        && base_revision == state.revision
                        && session.id == state.agent_session_id
                        && (state.instance_id.is_none()
                            || session.instance_id.is_none()
                            || session.instance_id == state.instance_id)
                        && (state.control.session_epoch.is_empty()
                            || state.control.session_epoch == next_control.session_epoch)
                    {
                        match state.projection.apply(&display_patch) {
                            Ok(next_projection) => {
                                state.projection = next_projection;
                                state.control = *next_control;
                                state.revision = revision;
                                if let Some(inst) = session.instance_id.clone() {
                                    state.instance_id = Some(inst);
                                }
                                let emission = self.observe(state);
                                let ack = FeedAck {
                                    root_path: state.root_path.clone(),
                                    session_id: state.agent_session_id.clone(),
                                    instance_id: state.instance_id.clone(),
                                    subscription_id: state.subscription_id.clone(),
                                    stream_id: state.stream_id.clone(),
                                    revision: state.revision,
                                };
                                DeltaDecision::Applied { ack, emission }
                            }
                            Err(_) => DeltaDecision::NeedsResync {
                                root_path: state.root_path.clone(),
                                agent_session_id: state.agent_session_id.clone(),
                            },
                        }
                    } else {
                        DeltaDecision::NeedsResync {
                            root_path: state.root_path.clone(),
                            agent_session_id: state.agent_session_id.clone(),
                        }
                    }
                };

                match decision {
                    DeltaDecision::Ignore => {}
                    DeltaDecision::Applied { ack, emission } => {
                        flush_steps(emission);
                        control.acknowledge_feed(ack);
                    }
                    DeltaDecision::NeedsResync {
                        root_path,
                        agent_session_id,
                    } => {
                        self.resync_once(&subscription_id, &root_path, &agent_session_id, control);
                    }
                }
            }
            SessionFrame::ResyncRequired {
                subscription_id, ..
            }
            | SessionFrame::Malformed {
                subscription_id: Some(subscription_id),
                ..
            } => {
                let target = {
                    let subs = self.subscriptions.lock().unwrap();
                    subs.get(&subscription_id)
                        .map(|s| (s.root_path.clone(), s.agent_session_id.clone()))
                };
                if let Some((root_path, agent_session_id)) = target {
                    self.resync_once(&subscription_id, &root_path, &agent_session_id, control);
                }
            }
            SessionFrame::Malformed {
                subscription_id: None,
                ..
            } => {}
        }
    }

    pub(super) fn resync_once(
        &self,
        subscription_id: &str,
        root_path: &str,
        agent_session_id: &str,
        control: &dyn FeedControl,
    ) {
        let Ok(snapshot) = control.resync_once(root_path, agent_session_id) else {
            return;
        };
        let Ok(next_projection) = AgentProjection::project(&snapshot.display, None) else {
            return;
        };
        let (ack, emission) = {
            let mut subs = self.subscriptions.lock().unwrap();
            let Some(state) = subs.get_mut(subscription_id) else {
                return;
            };
            if snapshot.session.id != state.agent_session_id
                || (state.stream_id == snapshot.cursor.stream_id
                    && snapshot.cursor.revision < state.revision)
                || (!state.control.session_epoch.is_empty()
                    && state.control.session_epoch != snapshot.control.session_epoch)
                || (state.instance_id.is_some()
                    && snapshot.session.instance_id.is_some()
                    && state.instance_id != snapshot.session.instance_id)
            {
                return;
            }
            state.control = snapshot.control.clone();
            state.stream_id = snapshot.cursor.stream_id.clone();
            state.revision = snapshot.cursor.revision;
            state.projection = next_projection;
            if let Some(inst) = snapshot.session.instance_id.clone() {
                state.instance_id = Some(inst);
            }
            let emission = self.observe(state);
            let ack = FeedAck {
                root_path: state.root_path.clone(),
                session_id: state.agent_session_id.clone(),
                instance_id: state.instance_id.clone(),
                subscription_id: state.subscription_id.clone(),
                stream_id: state.stream_id.clone(),
                revision: state.revision,
            };
            (ack, emission)
        };
        flush_steps(emission);
        control.acknowledge_feed(ack);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Delivery {
    Bound(String),
    Queued,
    Unknown,
    Cancelled,
    Rejected,
}

fn start_delivery(receipt: &Receipt, command: &str) -> Delivery {
    if receipt
        .command_id
        .as_deref()
        .is_some_and(|id| id != command)
        || receipt.rest.is_true("outcomeUnknown")
    {
        return Delivery::Unknown;
    }
    let status = receipt
        .rest
        .text("deliveryStatus")
        .or(receipt.status.as_deref());
    match status {
        Some("cancelled") => Delivery::Cancelled,
        Some("rejected") => Delivery::Rejected,
        _ if receipt.accepted == Some(false) => Delivery::Rejected,
        _ if receipt.queued == Some(true) || status == Some("queued") => Delivery::Queued,
        Some("accepted") | None => receipt
            .turn_id
            .clone()
            .filter(|t| !t.is_empty())
            .map(Delivery::Bound)
            .unwrap_or(Delivery::Unknown),
        _ => Delivery::Unknown,
    }
}

fn command_delivery(command: &ControlCommand) -> Option<Delivery> {
    match command.status.as_str() {
        "accepted" => command
            .target_turn_id
            .clone()
            .filter(|id| !id.is_empty())
            .map(Delivery::Bound),
        "queued" => Some(Delivery::Queued),
        "outcome-unknown" => Some(Delivery::Unknown),
        "cancelled" => Some(Delivery::Cancelled),
        "rejected" => Some(Delivery::Rejected),
        _ => None,
    }
}

pub(super) fn confirmed_outcome(control: &SessionControl, turn: &str) -> Option<DurableRunState> {
    match control.terminal_outcomes.get(turn)?.as_str() {
        "completed" => Some(DurableRunState::Succeeded),
        "failed" => Some(DurableRunState::Failed),
        "interrupted" => Some(DurableRunState::Stopped),
        _ => None,
    }
}

fn flush_steps(steps: Vec<(ServerRunSink, IncrementalStep)>) {
    for (sink, step) in steps {
        flush_step(&sink, step);
    }
}

fn flush_step(sink: &ServerRunSink, step: IncrementalStep) {
    if !step.retired_approvals.is_empty() {
        sink.retire_approvals(&step.retired_approvals);
    }
    for event in step.events {
        sink.emit(event);
    }
    if step.activities.is_some()
        || (step.terminal.is_none() && step.completed_reply_bytes.is_some())
    {
        sink.update_display(step.activities, step.completed_reply_bytes);
    }
    if let Some(final_state) = step.terminal {
        let err_code =
            (final_state == DurableRunState::Failed).then(|| "host_runtime_failed".into());
        sink.finish_with_reason(final_state, err_code, step.terminal_reason);
    }
}

pub(super) struct HandleFeedControl {
    pub(super) handle: AgentEngineHandle,
    pub(super) window_id: u64,
}

impl FeedControl for HandleFeedControl {
    fn acknowledge_feed(&self, ack: FeedAck) {
        let _ = runtime().block_on(
            self.handle
                .request(self.window_id, AgentRequest::AcknowledgeFeed(ack)),
        );
    }

    fn resync_once(
        &self,
        root_path: &str,
        session_id: &str,
    ) -> Result<Box<SessionSnapshot>, SessionPortError> {
        let resp = runtime()
            .block_on(self.handle.request(
                self.window_id,
                AgentRequest::ResumeSession(ResumeSession {
                    root_path: root_path.to_owned(),
                    session_id: Some(session_id.to_owned()),
                    ..ResumeSession::default()
                }),
            ))
            .map_err(engine_failure)?;
        match resp {
            AgentResponse::Snapshot(snapshot) => Ok(snapshot),
            _ => Err(SessionPortError::unavailable(
                "Server Agent runtime returned unexpected resync response.",
            )),
        }
    }
}
