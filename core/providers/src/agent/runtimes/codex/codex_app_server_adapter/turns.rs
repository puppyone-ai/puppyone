//! Codex app-server turn execution, steering, interruption, forking, compaction, and interactions.
use super::*;
use crate::agent::contract::session_port::permission;

impl Inner {
    fn turn_approval(&self, mode: Option<&str>) -> AgentResult<Option<Value>> {
        if self.spawner.is_some() {
            if mode.is_some_and(permission::is_permission) {
                return Err(AgentError::new("This sandbox has a fixed approval policy."));
            }
            return Ok(Some(json!("on-request")));
        }
        let policy = match mode {
            None | Some(permission::DEFAULT) if !self.approval_overridden.get() => return Ok(None),
            None | Some(permission::DEFAULT) => self.initial_approval.borrow().clone(),
            Some(permission::UNTRUSTED) => Some(json!("untrusted")),
            Some(permission::ON_REQUEST) => Some(json!("on-request")),
            Some(permission::NEVER) => Some(json!("never")),
            _ => return Err(AgentError::new("Unsupported Codex approval policy.")),
        };
        if self.initial_approval.borrow().is_none() {
            return Err(AgentError::new(
                "Codex did not report its initial approval policy.",
            ));
        }
        // Also restore on the next default turn after an ambiguous RPC outcome.
        self.approval_overridden.set(true);
        Ok(policy)
    }
}

impl CodexAppServerAdapter {
    pub(super) async fn start_turn_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        let thread_id = inner.require_thread()?;
        if inner.pending_turn_start.borrow().is_some() {
            return Err(AgentError::new("A Codex turn is already starting."));
        }
        let client_user_message_id = match request.get("clientUserMessageId") {
            None => uuid::Uuid::new_v4().to_string(),
            Some(id) => js::to_js_string(Some(id)),
        };
        let model = request.get("model").filter(|m| !m.is_null()).cloned();
        let profile = model.as_ref().and_then(|model| {
            inner
                .model_profiles
                .borrow()
                .get(&js::to_js_string(Some(model)))
                .cloned()
        });
        let effort = compatible_reasoning_effort(profile.as_ref(), request.get("effort"))?;
        let list = |key: &str| {
            request
                .get(key)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let references = list("references");
        let references = if references.is_empty() {
            [list("contextReferences"), list("attachments")].concat()
        } else {
            references
        };
        let (prompt, computer) = inner.prepare_computer(&request)?;
        let input = build_codex_turn_input(
            &prompt,
            &references,
            Some(&inner.workspace_root),
        )?;
        let approval = inner.turn_approval(request.get("mode").and_then(Value::as_str))?;
        let (resolve, mut native_start) = oneshot::channel::<String>();
        // Codex does not support a local prompt queue, so one pending start can
        // be correlated safely with the next native turn/started notification.
        let pending = Rc::new(PendingTurnStart {
            computer: RefCell::new(computer),
            resolve: RefCell::new(Some(resolve)),
            uncertain: Cell::new(false),
            client_user_message_id: client_user_message_id.clone(),
        });
        *inner.pending_turn_start.borrow_mut() = Some(pending.clone());
        let late = {
            let weak = Rc::downgrade(inner);
            let pending = pending.clone();
            Rc::new(move |result: AgentResult<Value>| {
                let Some(inner) = weak.upgrade() else { return };
                let current = inner
                    .pending_turn_start
                    .borrow()
                    .as_ref()
                    .is_some_and(|p| Rc::ptr_eq(p, &pending));
                if inner.disposed.get() || !current {
                    return;
                }
                if let Ok(value) = result
                    && js::truthy_opt(value.get("turn").and_then(|t| t.get("id")))
                {
                    let thread_id = inner.thread_id.borrow().clone();
                    inner.handle_notification(&json!({
                        "method": "turn/started",
                        "params": { "threadId": thread_id, "turn": value["turn"] },
                    }));
                }
            })
        };
        let outcome = async {
            let connection = inner.require_connection()?;
            let mut rpc = connection.request(
                "turn/start",
                Obj::new()
                    .set("threadId", thread_id.as_str())
                    .set("clientUserMessageId", client_user_message_id.as_str())
                    .set("input", input)
                    .set("cwd", inner.workspace_root.as_str())
                    .opt("approvalPolicy", approval)
                    .opt("model", model.clone().filter(js::truthy))
                    .opt("effort", effort)
                    .build(),
                RequestOptions {
                    on_late_response: Some(late),
                    ..Default::default()
                },
            );
            tokio::select! {
                biased;
                result = &mut rpc => result,
                Ok(turn_id) = &mut native_start => {
                    // A correlated native start is authoritative delivery
                    // evidence. The RPC response may still arrive later; a late
                    // timeout must not retire a live connection after the turn
                    // has already started or completed.
                    spawn_local(async move {
                        let _ = rpc.await;
                    });
                    Ok(json!({ "turn": { "id": turn_id } }))
                }
            }
        }
        .await;
        let outcome = outcome.map_err(|mut error| {
            if error.has_unknown_delivery_outcome() {
                pending.uncertain.set(true);
            }
            // The request identity remains useful even when delivery is
            // ambiguous: a native user item may still arrive and confirm that
            // exact command.
            error.client_user_message_id = Some(client_user_message_id.clone());
            error
        });
        if !pending.uncertain.get() {
            let mut current = inner.pending_turn_start.borrow_mut();
            if current.as_ref().is_some_and(|p| Rc::ptr_eq(p, &pending)) {
                *current = None;
            }
        }
        let result = outcome?;
        let turn_id = require_string(
            result.get("turn").and_then(|t| t.get("id")),
            "Codex turn/start did not return a turn id.",
        )?;
        // A receipt confirms delivery. Notifications received while awaiting
        // it already describe newer native execution state and must win.
        if !inner.terminal_turn_ids.borrow().contains(&turn_id) {
            let mut active = inner.active_turn_id.borrow_mut();
            if active.as_ref().is_none_or(|active| *active == turn_id) {
                inner.bind_computer(&turn_id, &pending);
                *active = Some(turn_id.clone());
            }
        }
        Ok(json!({ "turnId": turn_id, "clientUserMessageId": client_user_message_id }))
    }

    /// One read of the newest turn. A missing page, a different ID, a
    /// connection change or an in-progress status leaves the run unsettled.
    pub(super) async fn reconcile_native_turn(&self, turn_id: &str) -> AgentResult<()> {
        let inner = &self.0;
        let thread_id = inner.require_thread()?;
        let connection = inner.require_connection()?;
        let current = || {
            !inner.disposed.get()
                && inner.thread_id.borrow().as_deref() == Some(thread_id.as_str())
                && inner.active_turn_id.borrow().as_deref() == Some(turn_id)
                && inner
                    .require_connection()
                    .is_ok_and(|c| Rc::ptr_eq(&c, &connection))
        };
        if !current() {
            return Ok(());
        }
        let page = connection.request(
            "thread/turns/list",
            json!({"threadId": thread_id, "cursor": null, "limit": 1, "sortDirection": "desc", "itemsView": "full"}),
            RequestOptions::default(),
        ).await?;
        let turn = &page["data"][0];
        if current()
            && turn["id"].as_str() == Some(turn_id)
            && matches!(
                turn["status"].as_str(),
                Some("completed" | "interrupted" | "failed")
            )
        {
            inner.handle_notification(&json!({
                "method":"turn/completed",
                "params":{"threadId":thread_id,"turn":turn},
            }));
        }
        Ok(())
    }

    pub(super) async fn interrupt_turn_inner(&self, request: Value) -> AgentResult<Value> {
        let thread_id = self.0.require_thread()?;
        let turn_id = request.get("turnId").cloned().unwrap_or(Value::Null);
        self.0
            .require_connection()?
            .request(
                "turn/interrupt",
                Obj::new()
                    .set("threadId", thread_id)
                    .set("turnId", turn_id.clone())
                    .build(),
                RequestOptions::default(),
            )
            .await?;
        if self.0.active_turn_id.borrow().as_deref() == turn_id.as_str() {
            self.0.clear_computer();
        }
        codex_clear_pending_approvals_for_turn(&self.0, turn_id.as_str(), "turn-interrupted", true);
        codex_clear_pending_questions_for_turn(&self.0, turn_id.as_str().unwrap_or(""), true);
        Ok(Value::Null)
    }

    pub(super) async fn steer_turn_inner(&self, request: Value) -> AgentResult<Value> {
        let thread_id = self.0.require_thread()?;
        if request
            .get("references")
            .and_then(Value::as_array)
            .is_some_and(|references| !references.is_empty())
        {
            return Err(AgentError::new(
                "Codex steer does not accept reference inputs.",
            ));
        }
        let input = build_codex_turn_input(js::str_or_empty(request.get("message")), &[], None)?;
        self.0
            .require_connection()?
            .request(
                "turn/steer",
                Obj::new()
                    .set("threadId", thread_id)
                    .set(
                        "expectedTurnId",
                        request.get("turnId").cloned().unwrap_or(Value::Null),
                    )
                    .set("input", input)
                    .build(),
                RequestOptions::default(),
            )
            .await?;
        Ok(Value::Null)
    }

    pub(super) async fn fork_session_inner(&self, request: Value) -> AgentResult<Value> {
        let thread_id = self.0.require_thread()?;
        if self.0.active_turn_id.borrow().is_some() {
            return Err(AgentError::new(
                "Stop the active Codex turn before forking.",
            ));
        }
        let history = self.0.history_request()?;
        let result = request_codex_metadata_only_thread(
            &*history,
            "thread/fork",
            Obj::new()
                .set("threadId", thread_id)
                .opt(
                    "messageId",
                    request.get("messageId").filter(|m| js::truthy(m)).cloned(),
                )
                .build(),
        )
        .await?;
        let provider_session_id = require_string(
            result.get("thread").and_then(|t| t.get("id")),
            "Codex thread/fork did not return a thread id.",
        )?;
        Ok(json!({ "providerSessionId": provider_session_id }))
    }

    pub(super) async fn compact_session_inner(&self) -> AgentResult<Value> {
        let thread_id = self.0.require_thread()?;
        if self.0.active_turn_id.borrow().is_some() {
            return Err(AgentError::new(
                "Stop the active Codex turn before compacting.",
            ));
        }
        self.0
            .require_connection()?
            .request(
                "thread/compact/start",
                json!({ "threadId": thread_id }),
                RequestOptions::default(),
            )
            .await?;
        Ok(Value::Null)
    }

    /// `adapter.resolveApproval(request)`.
    pub fn resolve_approval_now(&self, request: &Value) -> AgentResult<()> {
        codex_resolve_approval(&self.0, request)
    }

    /// `adapter.resolveQuestion(request)`.
    pub fn resolve_question_now(&self, request: &Value) -> AgentResult<()> {
        codex_resolve_question(&self.0, request)
    }
}
