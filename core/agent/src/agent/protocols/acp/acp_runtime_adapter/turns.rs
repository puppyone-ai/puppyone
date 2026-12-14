//! ACP adapter turn execution, prompt streaming, interruption, and interactions.
use super::*;

impl AcpRuntimeAdapter {
    pub(super) async fn start_turn_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        let name = inner.display_name();
        inner.assert_usable()?;
        if inner.client().is_none() || inner.session().is_none() {
            return Err(AgentError::new(format!(
                "{name} ACP session is not connected."
            )));
        }
        if inner.active_turn.borrow().is_some() {
            return Err(AgentError::new(format!(
                "A {name} turn is already running."
            )));
        }
        let null = Value::Null;
        let field = |key: &str| request.get(key).filter(|v| !v.is_null()).unwrap_or(&null);
        self.apply_selection(field("model"), field("effort"), field("mode"))
            .await?;
        let turn_id = format!("{}:{}", inner.runtime_id(), uuid::Uuid::new_v4());
        let instructions = (inner.project_instruction_loader)(&inner.workspace_root)?;
        let profile = inner.native_reference_profile();
        let list = |key: &str| array(request.get(key)).to_vec();
        let all_references = list("references");
        let references = if all_references.is_empty() {
            [list("contextReferences"), list("attachments")].concat()
        } else {
            all_references.clone()
        };
        let blocks = build_acp_prompt_blocks(
            js::str_or_empty(request.get("prompt")),
            format_authorized_project_instructions(instructions.as_ref()).as_deref(),
            &materialize_acp_references(&references, profile)?,
            &inner.workspace_root,
            profile,
        )?;
        let runtime_version = inner
            .client()
            .and_then(|c| c.agent_info())
            .and_then(|info| {
                info.get("version")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .or_else(|| {
                inner
                    .readiness
                    .get("version")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            });
        let completion_inspector = inner
            .completion_inspector_factory
            .as_ref()
            .and_then(|factory| factory(&turn_id, runtime_version));
        let active = Rc::new(ActiveTurn {
            turn_id: turn_id.clone(),
            normalizer: RefCell::new(AcpEventNormalizer::new(Some(&turn_id))),
            completion_inspector,
            interrupted: Cell::new(false),
            references: all_references,
        });
        *inner.active_turn.borrow_mut() = Some(active.clone());
        self.run_prompt(active, blocks);
        Ok(json!({ "turnId": turn_id }))
    }

    pub(super) async fn interrupt_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        let active = inner.active_turn.borrow().clone();
        let session_id = inner.session();
        let Some((active, session_id)) = active
            .filter(|active| {
                request.get("turnId").and_then(Value::as_str) == Some(active.turn_id.as_str())
            })
            .zip(session_id)
        else {
            return Err(AgentError::new(format!(
                "That {} turn is no longer running.",
                inner.display_name()
            )));
        };
        active.interrupted.set(true);
        if let Some(client) = inner.client() {
            client.cancel(json!({ "sessionId": session_id }));
        }
        Ok(Value::Null)
    }

    /// `#runPrompt(active, blocks)`.
    pub(super) fn run_prompt(&self, active: Rc<ActiveTurn>, blocks: Vec<Value>) {
        let inner = self.0.clone();
        let client = inner.client();
        let session_id = inner.session();
        spawn_local(async move {
            let result = match client {
                Some(client) => {
                    client
                        .prompt(json!({ "sessionId": session_id, "prompt": blocks }))
                        .await
                }
                None => Err(AgentError::new("ACP client is closed.")),
            };
            let current = || {
                inner
                    .active_turn
                    .borrow()
                    .as_ref()
                    .is_some_and(|turn| Rc::ptr_eq(turn, &active))
            };
            if current() && !inner.disposed.get() {
                let session = inner.session();
                let interrupted = active.interrupted.get();
                match result {
                    Ok(response) => {
                        let completions = active
                            .normalizer
                            .borrow()
                            .complete_assistant(session.as_deref());
                        for completion in completions {
                            inner.emit(completion);
                        }
                        drop(inner.persistence_reporter.confirm());
                        if let Some(usage) = normalize_acp_prompt_usage(response.get("usage")) {
                            inner.emit(event(
                                "usage.updated",
                                session.as_deref(),
                                Some(&active.turn_id),
                                None,
                                usage,
                            ));
                        }
                        let completion = if interrupted {
                            None
                        } else {
                            active.completion_inspector.as_ref().and_then(|inspector| {
                                match inspector.complete(&json!({ "response": response })) {
                                    Ok(completion) => completion.filter(Value::is_object),
                                    Err(_) => {
                                        inner.warn("ACP completion inspection could not classify the completed turn.");
                                        None
                                    }
                                }
                            })
                        };
                        let stop_reason = text(response.get("stopReason"), 160);
                        if !interrupted && stop_reason == "refusal" {
                            let message = refusal_error_message(
                                completion.as_ref(),
                                &response,
                                &inner.display_name(),
                            );
                            let redacted = redact_secret_text(&message);
                            let code = completion
                                .as_ref()
                                .and_then(|c| c.get("failureCode"))
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                                .unwrap_or("ACP_PROMPT_REFUSED");
                            let diagnostic = completion
                                .as_ref()
                                .and_then(|c| c.get("diagnostic"))
                                .and_then(Value::as_str)
                                .map(redact_secret_text)
                                .filter(|d| !d.is_empty() && d != &redacted);
                            let error_payload = Obj::new()
                                .set("code", code)
                                .set("message", redacted.as_str())
                                .set("recoverable", true)
                                .opt("diagnostic", diagnostic)
                                .build();
                            inner.emit(event(
                                "provider.error",
                                session.as_deref(),
                                Some(&active.turn_id),
                                None,
                                error_payload,
                            ));
                            inner.emit(event(
                                "turn.failed",
                                session.as_deref(),
                                Some(&active.turn_id),
                                None,
                                json!({ "status": "failed", "message": redacted }),
                            ));
                        } else if !interrupted && stop_reason == "cancelled" {
                            inner.emit(event(
                                "turn.interrupted",
                                session.as_deref(),
                                Some(&active.turn_id),
                                None,
                                json!({ "status": "interrupted" }),
                            ));
                        } else {
                            let payload = Obj::new()
                                .set(
                                    "status",
                                    if interrupted {
                                        "interrupted"
                                    } else {
                                        "completed"
                                    },
                                )
                                .set(
                                    "stopReason",
                                    if stop_reason.is_empty() {
                                        Value::Null
                                    } else {
                                        Value::from(stop_reason)
                                    },
                                )
                                .spread(&completion.unwrap_or(Value::Null))
                                .build();
                            let kind = if interrupted {
                                "turn.interrupted"
                            } else {
                                "turn.completed"
                            };
                            inner.emit(event(
                                kind,
                                session.as_deref(),
                                Some(&active.turn_id),
                                None,
                                payload,
                            ));
                        }
                    }
                    Err(error) if error.has_unknown_delivery_outcome() => {
                        (inner.on_exit)(json!({
                            "expected": false,
                            "error": redact_secret_text(&error.message),
                        }));
                    }
                    Err(error) => {
                        if !interrupted {
                            inner.emit(event(
                                "provider.error",
                                session.as_deref(),
                                Some(&active.turn_id),
                                None,
                                json!({ "message": redact_secret_text(&error.message), "recoverable": true }),
                            ));
                        }
                        let (kind, status) = if interrupted {
                            ("turn.interrupted", "interrupted")
                        } else {
                            ("turn.failed", "failed")
                        };
                        inner.emit(event(
                            kind,
                            session.as_deref(),
                            Some(&active.turn_id),
                            None,
                            json!({ "status": status }),
                        ));
                    }
                }
            }
            if current() {
                acp_resolve_pending(
                    &inner,
                    &format!(
                        "{} turn ended before a client request was resolved.",
                        inner.display_name()
                    ),
                );
                *inner.active_turn.borrow_mut() = None;
            }
        });
    }

    /// `adapter.resolveApproval(request)`.
    pub fn resolve_approval_now(&self, request: &Value) -> AgentResult<()> {
        acp_resolve_approval(&self.0, request)
    }

    /// `adapter.resolveQuestion(request)`.
    pub fn resolve_question_now(&self, request: &Value) -> AgentResult<()> {
        acp_resolve_question(&self.0, request)
    }
}
