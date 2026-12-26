//! Pi RPC adapter turn execution, steering, interruption, compaction, and interactions.
use super::*;

impl PiRpcRuntimeAdapter {
    pub(super) async fn start_turn_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        let client = inner.assert_connected()?;
        if inner.active().is_some() {
            return Err(AgentError::new(format!(
                "A {} turn is already running.",
                inner.runtime_label
            )));
        }
        let model = request
            .get("model")
            .filter(|m| !m.is_null())
            .cloned()
            .unwrap_or(Value::Null);
        let effort = request
            .get("effort")
            .filter(|e| !e.is_null())
            .cloned()
            .unwrap_or(Value::Null);
        if let Err(error) = self.apply_selection(model.as_str(), effort.as_str()).await {
            // A preflight request may be uncertain, but this prompt was never sent.
            return Err(AgentError::new(error_text(&error)));
        }
        let list = |key: &str| {
            request
                .get(key)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let all_references = list("references");
        let references = if all_references.is_empty() {
            [list("contextReferences"), list("attachments")].concat()
        } else {
            all_references
        };
        let instructions = match inner.project_instruction_loader.as_ref() {
            Some(loader) => loader(&inner.workspace_root)?,
            None => None,
        };
        let instruction_text = instructions
            .as_ref()
            .and_then(|instructions| (inner.project_instruction_formatter)(instructions))
            .filter(|text| !text.is_empty());
        let prompt = js::str_or_empty(request.get("prompt"));
        let effective_prompt = match instruction_text {
            Some(text) => format!("{text}\n\n{prompt}"),
            None => prompt.to_string(),
        };
        let input = build_pi_turn_input(
            &effective_prompt,
            &references,
            Some(&inner.workspace_root),
            Some(&inner.runtime_label),
        )?;
        let turn_id = uuid();
        let mut event_state = PiEventState::new(
            Some(&turn_id),
            inner.session().as_deref(),
            &inner.runtime_namespace,
            &inner.runtime_label,
        );
        event_state.client_user_message_id = Some(match request.get("clientUserMessageId") {
            None => uuid(),
            Some(id) => js::to_js_string(Some(id)),
        });
        let state: ActiveState = Rc::new(RefCell::new(event_state));
        *inner.active_state.borrow_mut() = Some(state.clone());
        let late = {
            let weak = Rc::downgrade(inner);
            let (state, model, effort) = (state.clone(), model.clone(), effort.clone());
            Rc::new(move |result: AgentResult<Value>| {
                if result.is_ok()
                    && let Some(inner) = weak.upgrade()
                {
                    inner.accept_turn(&state, model.clone(), effort.clone());
                }
            })
        };
        let payload = Obj::new()
            .set("message", input.message.as_str())
            .opt(
                "images",
                (!input.images.is_empty()).then(|| input.images.clone()),
            )
            .build();
        match client
            .request(
                "prompt",
                payload,
                RequestOptions {
                    on_late_response: Some(late),
                    ..Default::default()
                },
            )
            .await
        {
            Ok(_) => {
                inner.accept_turn(&state, model, effort);
                Ok(json!({ "turnId": turn_id }))
            }
            Err(error) if error.has_unknown_delivery_outcome() => {
                if state.borrow().start_accepted {
                    Ok(json!({ "turnId": turn_id }))
                } else {
                    Err(error)
                }
            }
            Err(error) => {
                if inner.is_active(&state) {
                    *inner.active_state.borrow_mut() = None;
                }
                inner.emit(json!({
                    "type": "turn.failed",
                    "providerSessionId": inner.session(),
                    "turnId": turn_id,
                    "payload": { "status": "failed", "message": error_text(&error) },
                }));
                Err(error)
            }
        }
    }

    pub(super) fn require_active_turn(&self, turn_id: Option<&str>) -> AgentResult<ActiveState> {
        let inner = &self.0;
        inner
            .active()
            .filter(|state| state.borrow().turn_id.as_deref() == turn_id)
            .ok_or_else(|| {
                AgentError::new(format!(
                    "That {} turn is no longer running.",
                    inner.runtime_label
                ))
            })
    }

    pub(super) async fn steer_turn_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        let client = inner.assert_connected()?;
        self.require_active_turn(request.get("turnId").and_then(Value::as_str))?;
        let references = request
            .get("references")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let input = build_pi_turn_input(
            js::str_or_empty(request.get("message")),
            &references,
            Some(&inner.workspace_root),
            Some(&inner.runtime_label),
        )?;
        client
            .request(
                "steer",
                Obj::new()
                    .set("message", input.message.as_str())
                    .opt("images", (!input.images.is_empty()).then_some(input.images))
                    .build(),
                RequestOptions::default(),
            )
            .await?;
        Ok(Value::Null)
    }

    pub(super) async fn interrupt_turn_inner(&self, request: Value) -> AgentResult<Value> {
        let client = self.0.assert_connected()?;
        let state = self.require_active_turn(request.get("turnId").and_then(Value::as_str))?;
        state.borrow_mut().interrupt_requested = true;
        client
            .request("abort", json!({}), RequestOptions::default())
            .await?;
        Ok(Value::Null)
    }

    pub(super) async fn compact_session_inner(&self) -> AgentResult<Value> {
        let inner = &self.0;
        let client = inner.assert_connected()?;
        if inner.active().is_some() {
            return Err(AgentError::new(format!(
                "Stop the active {} turn before compacting the session.",
                inner.runtime_label
            )));
        }
        client
            .request(
                "compact",
                json!({}),
                RequestOptions {
                    timeout_ms: Some(120_000),
                    ..Default::default()
                },
            )
            .await?;
        Ok(Value::Null)
    }

    /// `adapter.resolveQuestion({ requestId, answers, rejected })`.
    pub fn resolve_question_now(&self, request: &Value) -> AgentResult<()> {
        let inner = &self.0;
        let request_id = js::str_or_empty(request.get("requestId"));
        let index = inner
            .pending_questions
            .borrow()
            .iter()
            .position(|p| p.request_id == request_id);
        let Some(index) = index else {
            return Err(AgentError::new(format!(
                "This {} extension question is stale or already resolved.",
                inner.runtime_label
            )));
        };
        let pending = inner.pending_questions.borrow_mut().remove(index);
        let first = request
            .get("answers")
            .and_then(|a| a.get(0))
            .and_then(Value::as_array)
            .and_then(|answers| answers.first())
            .filter(|answer| js::truthy(answer))
            .map(|answer| js::to_js_string(Some(answer)));
        let rejected = js::truthy_opt(request.get("rejected"));
        let client = inner
            .client()
            .ok_or_else(|| AgentError::new("Pi RPC is not connected."))?;
        let response = match first {
            Some(first) if !rejected => {
                if pending.method == "confirm" {
                    json!({ "type": "extension_ui_response", "id": pending.rpc_id, "confirmed": CONFIRMED.is_match(&first) })
                } else {
                    json!({ "type": "extension_ui_response", "id": pending.rpc_id, "value": first })
                }
            }
            _ => {
                json!({ "type": "extension_ui_response", "id": pending.rpc_id, "cancelled": true })
            }
        };
        client.respond_extension_ui(response)?;
        inner.emit(json!({
            "type": "question.resolved",
            "providerSessionId": inner.session(),
            "turnId": pending.turn_id,
            "itemId": pending.item_id,
            "payload": { "requestId": request_id, "resolution": if rejected { "rejected" } else { "answered" } },
        }));
        Ok(())
    }

    /// `adapter.resolveApproval({ requestId, decision, turnId })`.
    pub fn resolve_approval_now(&self, request: &Value) -> AgentResult<()> {
        let inner = &self.0;
        let request_id = js::str_or_empty(request.get("requestId"));
        let turn_id = request.get("turnId").and_then(Value::as_str);
        let index = inner
            .pending_approvals
            .borrow()
            .iter()
            .position(|p| p.request_id == request_id && Some(p.turn_id.as_str()) == turn_id);
        let Some(index) = index.filter(|_| inner.active_turn_id().as_deref() == turn_id) else {
            return Err(AgentError::new(format!(
                "Approval correlation did not match the active {} turn.",
                inner.runtime_label
            )));
        };
        let decision = js::str_or_empty(request.get("decision"));
        if !inner.pending_approvals.borrow()[index]
            .available_decisions
            .contains(&decision)
        {
            return Err(AgentError::new(format!(
                "{} did not offer that approval decision.",
                inner.runtime_label
            )));
        }
        let pending = inner.pending_approvals.borrow_mut().remove(index);
        let accepted = matches!(decision, "accept" | "acceptForSession");
        if decision == "acceptForSession"
            && let Some(scope) = pending.scope_key
        {
            inner.session_approval_scopes.borrow_mut().insert(scope);
        }
        let client = inner
            .client()
            .ok_or_else(|| AgentError::new("Pi RPC is not connected."))?;
        client.respond_extension_ui(json!({
            "type": "extension_ui_response",
            "id": pending.rpc_id,
            "confirmed": accepted,
        }))
    }
}
