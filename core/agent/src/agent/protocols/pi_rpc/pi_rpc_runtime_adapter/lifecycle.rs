//! Pi RPC adapter connection lifecycle, inspection, session bootstrap, history, and disposal.
use super::*;

impl PiRpcRuntimeAdapter {
    pub(super) fn create_client(&self, args: Vec<String>) -> AgentResult<Rc<dyn PiClient>> {
        let inner = &self.0;
        let Some(executable_path) = inner
            .readiness
            .get("executablePath")
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty())
        else {
            return Err(AgentError::new(format!(
                "{} executable is unavailable.",
                inner.runtime_label
            )));
        };
        let env = inner
            .readiness
            .get("environment")
            .and_then(Value::as_object)
            .map(|map| {
                map.iter()
                    .filter_map(|(key, value)| {
                        value.as_str().map(|value| (key.clone(), value.to_string()))
                    })
                    .collect()
            });
        let client = (inner.client_factory)(PiClientOptions {
            executable_path: executable_path.to_string(),
            args_prefix: inner.readiness["argsPrefix"]
                .as_array()
                .map(|args| {
                    args.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
            args,
            cwd: inner.workspace_root.clone(),
            env,
            spawner: inner.spawner.clone(),
            sensitive_values: inner.sensitive_values.clone(),
            ..Default::default()
        })?;
        inner.clients.borrow_mut().push(client.clone());
        Ok(client)
    }

    pub(super) async fn release_client(
        &self,
        client: &Rc<dyn PiClient>,
        reason: &str,
        expected: bool,
    ) -> AgentResult<()> {
        client.dispose(reason, expected);
        client.wait_for_exit().await?;
        self.0
            .clients
            .borrow_mut()
            .retain(|entry| !Rc::ptr_eq(entry, client));
        Ok(())
    }

    pub(super) fn build_inspection(
        &self,
        state: &Value,
        models_raw: &Value,
        commands: &AgentResult<Value>,
        thinking: &AgentResult<Value>,
    ) -> Value {
        let inner = &self.0;
        let mut warnings: Vec<String> = Vec::new();
        if let Err(error) = commands {
            warnings.push(error_text(error));
        }
        if let Err(error) = thinking {
            warnings.push(error_text(error));
        }
        let levels: Vec<Value> = thinking
            .as_ref()
            .ok()
            .and_then(|value| value.get("levels"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let models = normalize_pi_models(
            models_raw.get("models"),
            state,
            &levels,
            &inner.runtime_label,
        );
        let providers = normalize_pi_providers(&models, &inner.provider_source);
        let readiness = &inner.readiness;
        json!({
            "account": pi_account_state(&models, &providers, &inner.account_type, &inner.runtime_setup_message),
            "providers": providers,
            "models": models,
            "modes": [],
            "commands": normalize_pi_commands(
                commands.as_ref().ok().and_then(|value| value.get("commands")),
                &inner.provider_source,
            ),
            "capabilities": pi_capabilities_for_runtime(readiness.get("version"), &inner.capabilities, &inner.runtime_namespace),
            "runtime": Obj::from(&inner.runtime_descriptor)
                .set("version", readiness.get("version").cloned().unwrap_or(Value::Null))
                .set("source", readiness.get("source").filter(|s| !s.is_null()).cloned().unwrap_or_else(|| Value::from("user-installed")))
                .set("compatibility", readiness.get("compatibility").filter(|s| !s.is_null()).cloned().unwrap_or_else(|| Value::from("pi-rpc-v1")))
                .build(),
            "warnings": warnings.into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>(),
        })
    }

    pub(super) fn format_inspection_error(&self, client: &Rc<dyn PiClient>, error: &AgentError) -> AgentError {
        let first = non_empty(error_text(error))
            .unwrap_or_else(|| format!("{} RPC inspection failed.", self.0.runtime_label));
        let message = [first, client.diagnostics()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        AgentError::new(redact_secret_text(&message))
    }

    /// `adapter.inspect()`.
    pub async fn inspect_now(&self) -> AgentResult<Value> {
        let inner = &self.0;
        inner.assert_usable()?;
        let client = self.create_client(vec!["--no-session".into()])?;
        {
            let target = Rc::downgrade(&client);
            client.on(Rc::new(move |event| {
                let PiClientEvent::Event(message) = event else {
                    return;
                };
                // Inspection never answers a dialog.
                if message.get("type").and_then(Value::as_str) == Some("extension_ui_request")
                    && dialog_method(message.get("method").and_then(Value::as_str).unwrap_or(""))
                    && let Some(client) = target.upgrade()
                {
                    let _ = client.respond_extension_ui(json!({
                        "type": "extension_ui_response",
                        "id": js::to_js_string(message.get("id")),
                        "cancelled": true,
                    }));
                }
            }));
        }
        let request = |kind: &str| client.request(kind, json!({}), RequestOptions::default());
        let (state, models, commands, thinking) = futures_util::join!(
            request("get_state"),
            request("get_available_models"),
            request("get_commands"),
            request("get_available_thinking_levels"),
        );
        let result = (|| {
            let state = state?;
            let models = models?;
            Ok(self.build_inspection(&state, &models, &commands, &thinking))
        })()
        .map_err(|error: AgentError| self.format_inspection_error(&client, &error));
        self.release_client(
            &client,
            &format!("{} RPC inspection complete.", inner.runtime_label),
            true,
        )
        .await?;
        result
    }

    /// `adapter.bootstrapSession({ kind, threadId, model, effort })`:
    /// connects, inspects, and configures a live Pi RPC session on a single
    /// child process instead of spawning a separate `--no-session` probe first
    /// (ADR-024).
    pub(super) async fn bootstrap_session_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        inner.assert_usable()?;
        let label = inner.runtime_label.clone();
        let kind = request
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("create");
        match kind {
            "create" => {
                self.connect(Vec::new()).await?;
            }
            "resume" => {
                let Some(thread_id) = request
                    .get("threadId")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
                else {
                    return Err(agent_provider_session_unavailable_error(Some(&format!(
                        "{label} session id is unavailable."
                    ))));
                };
                let unavailable = || {
                    agent_provider_session_unavailable_error(Some(&format!(
                        "The saved {label} session is no longer available."
                    )))
                };
                self.connect(vec!["--session".into(), thread_id.into()])
                    .await
                    .map_err(|error| {
                        if error.is_code(AgentErrorCode::ProviderSessionUnavailable)
                            || SESSION_UNAVAILABLE.is_match(&error_text(&error))
                        {
                            unavailable()
                        } else {
                            error
                        }
                    })?;
                if inner.session().as_deref() != Some(thread_id) {
                    let mismatched = inner.client.borrow_mut().take();
                    if let Some(client) = mismatched {
                        *inner.session_id.borrow_mut() = None;
                        *inner.session_state.borrow_mut() = None;
                        let _ = self
                            .release_client(
                                &client,
                                &format!("{label} RPC resumed wrong session."),
                                true,
                            )
                            .await;
                    }
                    return Err(unavailable());
                }
            }
            _ => {
                return Err(
                    AgentError::new("Pi session bootstrap kind is invalid.").with_name("TypeError")
                );
            }
        }
        let client = inner
            .client()
            .ok_or_else(|| AgentError::new(format!("{label} RPC is not connected.")))?;
        let state = inner.session_state.borrow().clone().unwrap_or_default();
        let rpc = |kind: &str| client.request(kind, json!({}), RequestOptions::default());
        let (models, commands, thinking) = futures_util::join!(
            rpc("get_available_models"),
            rpc("get_commands"),
            rpc("get_available_thinking_levels"),
        );
        let models = models.map_err(|error| self.format_inspection_error(&client, &error))?;
        let inspection = self.build_inspection(&state, &models, &commands, &thinking);
        if requires_runtime_setup(&inspection["account"]) {
            return Ok(json!({ "inspection": inspection, "providerSession": Value::Null }));
        }
        let available_models = inspection["models"].as_array();
        if available_models.is_none_or(Vec::is_empty) {
            return Ok(json!({ "inspection": inspection, "providerSession": Value::Null }));
        }
        let requested_model = request
            .get("model")
            .and_then(Value::as_str)
            .filter(|m| !m.is_empty());
        let requested_effort = request
            .get("effort")
            .and_then(Value::as_str)
            .filter(|e| !e.is_empty());
        if let Some(model) = requested_model {
            let entry = available_models
                .and_then(|list| list.iter().find(|candidate| candidate["model"] == model));
            let Some(entry) = entry else {
                return Ok(json!({ "inspection": inspection, "providerSession": Value::Null }));
            };
            if let Some(effort) = requested_effort
                && !entry["variants"]
                    .as_array()
                    .is_some_and(|variants| variants.iter().any(|v| v == effort))
            {
                return Ok(json!({ "inspection": inspection, "providerSession": Value::Null }));
            }
        } else if requested_effort.is_some() {
            // Let AgentSessionRuntime resolve the default model first, then
            // validate effort and apply_selection on this already-open client.
            return Ok(json!({ "inspection": inspection, "providerSession": Value::Null }));
        }
        self.apply_selection(requested_model, requested_effort)
            .await?;
        let state = inner.session_state.borrow().clone().unwrap_or_default();
        Ok(json!({
            "inspection": inspection,
            "providerSession": provider_session(&state, &label),
        }))
    }

    pub(super) async fn connect(&self, extra_args: Vec<String>) -> AgentResult<()> {
        let inner = &self.0;
        inner.assert_usable()?;
        if inner.client().is_some() {
            return Ok(());
        }
        let client = self.create_client(extra_args)?;
        *inner.client.borrow_mut() = Some(client.clone());
        let weak = Rc::downgrade(inner);
        client.on(Rc::new(move |event| {
            let Some(inner) = weak.upgrade() else { return };
            match event {
                PiClientEvent::Event(message) => inner.handle_rpc_event(&message),
                PiClientEvent::ProtocolError(error) => {
                    *inner.last_protocol_error.borrow_mut() = Some(error_text(&error));
                }
                PiClientEvent::Exit(info) => (inner.on_exit)(info),
            }
        }));
        match client
            .request("get_state", json!({}), RequestOptions::default())
            .await
        {
            Ok(state) => inner.remember_session_state(&state),
            Err(error) => {
                let diagnostic = client.diagnostics();
                *inner.client.borrow_mut() = None;
                self.release_client(
                    &client,
                    &format!("{} RPC startup failed.", inner.runtime_label),
                    false,
                )
                .await?;
                let message = [error_text(&error), diagnostic]
                    .into_iter()
                    .filter(|part| !part.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                Err(AgentError::new(redact_secret_text(&message)))
            }
        }
    }

    pub(super) async fn apply_selection(&self, model: Option<&str>, effort: Option<&str>) -> AgentResult<()> {
        let inner = &self.0;
        let client = inner.client().ok_or_else(|| {
            AgentError::new(format!(
                "{} RPC session is not connected.",
                inner.runtime_label
            ))
        })?;
        let state = inner
            .session_state
            .borrow()
            .clone()
            .unwrap_or_else(|| json!({}));
        if let Some(model) = model.filter(|m| !m.is_empty()) {
            let (provider, model_id) = parse_model(model, &inner.runtime_label)?;
            if qualified_model(state.get("model")).as_deref() != Some(model) {
                client
                    .request(
                        "set_model",
                        json!({ "provider": provider, "modelId": model_id }),
                        RequestOptions::default(),
                    )
                    .await?;
            }
        }
        if let Some(effort) = effort.filter(|e| !e.is_empty())
            && state.get("thinkingLevel").and_then(Value::as_str) != Some(effort)
        {
            client
                .request(
                    "set_thinking_level",
                    json!({ "level": effort }),
                    RequestOptions::default(),
                )
                .await?;
        }
        let state = client
            .request("get_state", json!({}), RequestOptions::default())
            .await?;
        inner.remember_session_state(&state)
    }

    pub(super) async fn create_session_inner(&self, selection: Value) -> AgentResult<Value> {
        self.connect(Vec::new()).await?;
        self.apply_selection(selection["model"].as_str(), selection["effort"].as_str())
            .await?;
        let client = self
            .0
            .client()
            .ok_or_else(|| AgentError::new("Pi RPC is not connected."))?;
        let state = client
            .request("get_state", json!({}), RequestOptions::default())
            .await?;
        self.0.remember_session_state(&state)?;
        Ok(provider_session(&state, &self.0.runtime_label))
    }

    pub(super) async fn resume_session_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        let label = inner.runtime_label.clone();
        let Some(thread_id) = request
            .get("threadId")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
        else {
            return Err(agent_provider_session_unavailable_error(Some(&format!(
                "{label} session id is unavailable."
            ))));
        };
        let unavailable = || {
            agent_provider_session_unavailable_error(Some(&format!(
                "The saved {label} session is no longer available."
            )))
        };
        let result = async {
            self.connect(vec!["--session".into(), thread_id.into()])
                .await?;
            let client = inner
                .client()
                .ok_or_else(|| AgentError::new("Pi RPC is not connected."))?;
            let state = client
                .request("get_state", json!({}), RequestOptions::default())
                .await?;
            if state.get("sessionId").and_then(Value::as_str) != Some(thread_id) {
                return Err(agent_provider_session_unavailable_error(Some(&format!(
                    "{label} did not resume the requested native session."
                ))));
            }
            inner.remember_session_state(&state)?;
            self.apply_selection(request["model"].as_str(), request["effort"].as_str())
                .await?;
            let state = inner.session_state.borrow().clone().unwrap_or_default();
            Ok(provider_session(&state, &label))
        }
        .await;
        result.map_err(|error| {
            if error.is_code(AgentErrorCode::ProviderSessionUnavailable)
                || SESSION_UNAVAILABLE.is_match(&error_text(&error))
            {
                unavailable()
            } else {
                error
            }
        })
    }

    /// `adapter.readHistoryResult()`.
    pub async fn read_history_result(&self) -> AgentResult<Value> {
        let inner = &self.0;
        let client = inner.assert_connected()?;
        let result = client
            .request("get_messages", json!({}), RequestOptions::default())
            .await?;
        let Some(messages) = result.get("messages").and_then(Value::as_array) else {
            return Err(AgentError::new(format!(
                "{} returned an invalid history snapshot.",
                inner.runtime_label
            ))
            .with_name("TypeError"));
        };
        let session = inner.session();
        agent_history_read_result(&json!({
            "providerSessionId": session,
            "events": normalize_pi_history(messages, session.as_deref(), Some(&inner.runtime_namespace), Some(&inner.runtime_label)),
            "coverage": "complete",
        }))
    }

    /// `adapter.dispose(reason)`.
    pub async fn dispose_with(&self, reason: Option<&str>) -> AgentResult<()> {
        let inner = &self.0;
        let reason = reason
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} RPC adapter closed.", inner.runtime_label));
        inner.disposed.set(true);
        let pending: Vec<String> = inner
            .pending_approvals
            .borrow()
            .iter()
            .map(|p| p.rpc_id.clone())
            .chain(
                inner
                    .pending_questions
                    .borrow()
                    .iter()
                    .map(|p| p.rpc_id.clone()),
            )
            .collect();
        for rpc_id in pending {
            // A closing Pi RPC process cannot remain blocked on extension UI.
            inner.respond_ui(
                json!({ "type": "extension_ui_response", "id": rpc_id, "cancelled": true }),
            );
        }
        inner.pending_approvals.borrow_mut().clear();
        inner.pending_questions.borrow_mut().clear();
        inner.session_approval_scopes.borrow_mut().clear();
        *inner.client.borrow_mut() = None;
        *inner.active_state.borrow_mut() = None;
        let clients = inner.clients.borrow().clone();
        let results = futures_util::future::join_all(
            clients
                .iter()
                .map(|client| self.release_client(client, &reason, true)),
        )
        .await;
        if results.iter().any(Result::is_err) {
            return Err(AgentError::new(format!(
                "{} processes have not all exited.",
                inner.runtime_label
            )));
        }
        if !inner.dispose_notified.replace(true)
            && let Some(on_dispose) = inner.on_dispose.as_ref()
        {
            on_dispose();
        }
        Ok(())
    }
}
