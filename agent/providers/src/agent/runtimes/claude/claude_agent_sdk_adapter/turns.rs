//! Claude Agent SDK adapter turn execution, interruption, and persistent query stream loop.
use super::*;

impl ClaudeAgentSdkAdapter {
    pub(super) async fn start_turn_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        inner.assert_usable()?;
        if inner.active_turn_id.borrow().is_some() {
            return Err(AgentError::new("A Claude Code turn is already running."));
        }
        let sdk = inner.load_sdk()?;
        let project_instructions = (inner.project_instruction_loader)(&inner.workspace_root)?;
        let list = |key: &str| {
            request
                .get(key)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        };
        let all = list("references");
        let references = if all.is_empty() {
            [list("contextReferences"), list("attachments")].concat()
        } else {
            all
        };
        let content = build_claude_user_message_content(
            &js::string_or_empty(request.get("prompt")),
            &references,
            &inner.workspace_root,
        )?;
        let turn_id = format!("claude:{}", uuid::Uuid::new_v4());
        let controller = Canceller::new();
        let state = Rc::new(RefCell::new(ClaudeEventState::new(
            Some(&turn_id),
            inner.resuming.get(),
        )));
        let model = text_field(&request, "model");
        let profile = model
            .as_ref()
            .and_then(|model| inner.model_profiles.borrow().get(model).cloned());
        let effort = compatible_claude_effort(
            profile.as_ref(),
            request.get("effort").and_then(Value::as_str),
        )?;
        let mode = match request.get("mode") {
            None => Some("agent".to_string()),
            Some(mode) => mode.as_str().map(str::to_string),
        };
        self.ensure_persistent_query(
            &*sdk,
            &controller,
            model,
            effort,
            mode,
            project_instructions,
        )
        .await?;
        let session = inner.session_id.borrow().clone().unwrap_or_default();
        let Some(channel) = inner.message_channel.borrow().clone() else {
            return Err(AgentError::new(
                "Claude Code query closed before the prompt could be sent.",
            ));
        };
        let user_message = create_claude_user_message(&content, &session)?;
        *inner.active_turn_id.borrow_mut() = Some(turn_id.clone());
        *inner.active_state.borrow_mut() = Some(state);
        inner.interrupt_requested.set(false);
        channel.set_session_id(&session);
        if let Err(error) = channel.enqueue(user_message) {
            inner.clear_active();
            return Err(error);
        }
        Ok(json!({ "turnId": turn_id }))
    }

    pub(super) async fn interrupt_turn_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        let turn_id = request.get("turnId").and_then(Value::as_str);
        if inner
            .active_turn_id
            .borrow()
            .as_deref()
            .is_none_or(|active| Some(active) != turn_id)
        {
            return Err(AgentError::new(
                "That Claude Code turn is no longer running.",
            ));
        }
        inner.interrupt_requested.set(true);
        let query = inner.active_query.borrow().clone();
        if let Some(query) = query {
            // Keep the long-lived query connected. `interrupt()` stops only
            // the active native turn; AgentService force-terminates the
            // process if it never confirms the interruption.
            let _ = tokio::time::timeout(Duration::from_millis(1_000), query.interrupt()).await;
        }
        Ok(Value::Null)
    }

    /// `#consumePersistent(query, channel)`.
    pub(super) async fn consume_persistent(
        self,
        query: Rc<dyn ClaudeQuery>,
        channel: ClaudeMessageChannel,
    ) {
        let inner = &self.0;
        let mut exit_reported = false;
        loop {
            let message = match query.next().await {
                None => break,
                Some(Ok(message)) => message,
                Some(Err(error)) => {
                    exit_reported |= self.report_stream_failure(&query, &error);
                    break;
                }
            };
            if inner.disposed.get() || !inner.is_active_query(&query) {
                // `return` from `for await` closes the native query.
                query.close();
                break;
            }
            if let Some(id) = message
                .get("session_id")
                .and_then(Value::as_str)
                .filter(|id| !id.is_empty())
            {
                let current = inner.session_id.borrow().clone();
                if current.as_deref().is_some_and(|current| current != id) {
                    let error = AgentError::new(
                        "Claude Code returned a different native session identity.",
                    );
                    exit_reported |= self.report_stream_failure(&query, &error);
                    query.close();
                    break;
                }
                *inner.session_id.borrow_mut() = Some(id.to_string());
                // Only mark the session as resumable once an actual turn has
                // begun producing native messages; an idle pre-warm `system/init`
                // arrives before Turn 1 is persisted to disk.
                if inner.active_state.borrow().is_some()
                    && message.get("type").and_then(Value::as_str) != Some("system")
                {
                    inner.resuming.set(true);
                }
            }
            channel.set_session_id(&inner.session_id.borrow().clone().unwrap_or_default());
            let Some(state) = inner.active_state.borrow().clone() else {
                continue;
            };
            let normalized = normalize_claude_message(&message, &mut state.borrow_mut());
            let interrupted = inner.interrupt_requested.get();
            for event in normalized {
                let output = if interrupted
                    && matches!(
                        event["type"].as_str(),
                        Some("turn.completed" | "turn.failed")
                    ) {
                    let payload = js::with(&event["payload"], "status", "interrupted");
                    js::with(
                        &js::with(&event, "type", "turn.interrupted"),
                        "payload",
                        payload,
                    )
                } else {
                    event
                };
                (inner.on_event)(output);
            }
            let still_active = inner
                .active_state
                .borrow()
                .as_ref()
                .is_some_and(|active| Rc::ptr_eq(active, &state));
            if state.borrow().terminal && still_active {
                inner.resuming.set(true);
                drop(inner.persistence_reporter.confirm());
                channel.on_turn_complete();
                inner.clear_active();
            }
        }
        if inner.is_active_query(&query) {
            let state = inner.active_state.borrow().clone();
            if !inner.disposed.get()
                && state.is_some_and(|state| !state.borrow().terminal)
                && !exit_reported
            {
                (inner.on_exit)(json!({
                    "expected": false,
                    "error": "Claude Code stream ended without a native result.",
                }));
            }
            claude_resolve_pending(
                &inner.pending,
                "Claude Code query closed before the request was resolved.",
            );
            channel.close();
            *inner.active_query.borrow_mut() = None;
            *inner.active_controller.borrow_mut() = None;
            *inner.message_channel.borrow_mut() = None;
            *inner.query_configuration_key.borrow_mut() = None;
            *inner.query_consumer.borrow_mut() = None;
            inner.clear_active();
        }
    }

    /// The consumer's `catch`: a stream failure is a lost observation, not a
    /// native terminal result.
    pub(super) fn report_stream_failure(
        &self,
        query: &Rc<dyn ClaudeQuery>,
        error: &AgentError,
    ) -> bool {
        let inner = &self.0;
        let state = inner.active_state.borrow().clone();
        let Some(state) = state else {
            return false;
        };
        if inner.disposed.get() || !inner.is_active_query(query) || state.borrow().terminal {
            return false;
        }
        let turn_id = state.borrow().turn_id.clone();
        (inner.on_event)(json!({
            "type": "provider.error",
            "providerSessionId": inner.session_id.borrow().clone(),
            "turnId": turn_id,
            "itemId": null,
            "payload": { "message": redact_secret_text(&error.message), "recoverable": true },
        }));
        (inner.on_exit)(json!({
            "expected": false,
            "error": "Claude Code stream ended without a native result.",
        }));
        true
    }

    /// `#ensurePersistentQuery({ … })`.
    /// Returns `Ok(Some(initialized))` when a new persistent query was started,
    /// or `Ok(None)` when an existing query was reused in-place.
    pub(super) async fn ensure_persistent_query(
        &self,
        sdk: &dyn ClaudeSdk,
        controller: &Canceller,
        model: Option<String>,
        effort: Option<String>,
        mode: Option<String>,
        project_instructions: Option<Value>,
    ) -> AgentResult<Option<Value>> {
        let inner = &self.0;
        let permission_mode = match mode.as_deref() {
            Some("agent") | None => "default",
            Some("plan") => "plan",
            Some(crate::agent::contract::session_port::permission::ACCEPT_EDITS) => "acceptEdits",
            _ => return Err(AgentError::new("Unsupported Claude Code permission mode.")),
        };
        // Model and permission mode are updated dynamically via `set_model` /
        // `set_permission_mode`; only spawn-time options (`effort` and
        // `project_instructions`) require restarting the persistent query.
        let configuration_key = js::stringify(
            &Obj::new()
                .set("effort", effort.clone())
                .set(
                    "instructions",
                    project_instruction_identity(project_instructions.as_ref()),
                )
                .build(),
        );
        let active = inner.active_query.borrow().clone();
        if let Some(active) = active
            && inner.query_configuration_key.borrow().as_deref() == Some(configuration_key.as_str())
        {
            active.set_model(model.filter(|m| !m.is_empty())).await?;
            active.set_permission_mode(permission_mode.into()).await?;
            return Ok(None);
        }
        self.close_persistent_query(Some("Claude Code query configuration changed."))
            .await?;
        let channel = ClaudeMessageChannel::new({
            let logger = inner.logger.clone();
            Rc::new(move |message: &str| {
                if let Some(logger) = logger.as_ref() {
                    logger(message);
                }
            })
        });
        let session = inner.session_id.borrow().clone();
        channel.set_session_id(session.as_deref().unwrap_or(""));
        let resuming = inner.resuming.get();
        let query = sdk.query(
            Rc::new(channel.clone()),
            self.query_options(
                controller,
                QuerySelection {
                    model,
                    effort,
                    permission_mode,
                    resume: if resuming { session.clone() } else { None },
                    session_id: if resuming { None } else { session },
                    project_instructions,
                },
            ),
        )?;
        *inner.active_controller.borrow_mut() = Some(controller.clone());
        *inner.active_query.borrow_mut() = Some(query.clone());
        *inner.message_channel.borrow_mut() = Some(channel.clone());
        *inner.query_configuration_key.borrow_mut() = Some(configuration_key);
        let consumer = shared(self.clone().consume_persistent(query.clone(), channel));
        *inner.query_consumer.borrow_mut() = Some(consumer.clone());
        spawn_local(consumer);
        let initialized = with_timeout(
            query.initialization_result(),
            INSPECTION_TIMEOUT_MS,
            "Claude Code startup timed out.",
        )
        .await
        .and_then(|value| {
            if !inner.is_active_query(&query) || inner.disposed.get() {
                Err(AgentError::new(
                    "Claude Code query closed during initialization.",
                ))
            } else {
                Ok(value)
            }
        });
        let initialized = match initialized {
            Ok(value) => value,
            Err(error) => {
                self.close_persistent_query(Some("Claude Code startup failed."))
                    .await?;
                return Err(error);
            }
        };
        Ok(Some(initialized))
    }

    /// `#closePersistentQuery(reason)`.
    pub(super) async fn close_persistent_query(&self, reason: Option<&str>) -> AgentResult<()> {
        let inner = &self.0;
        let query = inner.active_query.borrow_mut().take();
        let controller = inner.active_controller.borrow_mut().take();
        *inner.query_configuration_key.borrow_mut() = None;
        let channel = inner.message_channel.borrow_mut().take();
        if let Some(channel) = channel {
            channel.close();
        }
        if let Some(controller) = controller.as_ref() {
            controller
                .cancel(AgentError::new("This operation was aborted").with_name("AbortError"));
        }
        if let Some(query) = query {
            query.close();
        }
        let consumer = inner.query_consumer.borrow().clone();
        if let Some(consumer) = consumer {
            let _ = tokio::time::timeout(Duration::from_millis(1_000), consumer).await;
        }
        *inner.query_consumer.borrow_mut() = None;
        if let Some(controller) = controller {
            inner.spawn.wait_for_exit(Some(controller.signal())).await?;
        }
        if let Some(reason) = reason
            && !inner.pending.is_empty()
        {
            claude_resolve_pending(&inner.pending, reason);
        }
        Ok(())
    }
}
