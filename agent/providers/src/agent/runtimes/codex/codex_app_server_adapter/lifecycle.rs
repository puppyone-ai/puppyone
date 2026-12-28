//! Codex app-server connection lifecycle, inspection, session bootstrap, history, and disposal.
use super::*;
use crate::agent::contract::session_port::permission;

impl CodexAppServerAdapter {
    // A running provider cannot adopt a new chat's process environment.
    fn has_computer_context(&self) -> bool {
        self.0
            .environment
            .as_ref()
            .and_then(|env| env.get(crate::platform::process::COMPUTER_CONTEXT_ENV))
            .is_some()
    }

    fn bind_thread(&self, id: String, result: &Value) {
        *self.0.thread_id.borrow_mut() = Some(id);
        *self.0.initial_approval.borrow_mut() = result
            .get("approvalPolicy")
            .filter(|p| p.is_string() || p.is_object())
            .cloned();
        self.0.approval_overridden.set(false);
    }

    /// `adapter.connect()`.
    pub async fn connect(&self) -> AgentResult<()> {
        self.connect_with(true).await
    }

    pub(super) async fn connect_with(&self, allow_standby: bool) -> AgentResult<()> {
        let inner = &self.0;
        if inner.connection.borrow().is_some() {
            return Ok(());
        }
        let claimed = if allow_standby && !self.has_computer_context() {
            inner
                .standby
                .as_ref()
                .and_then(|pool| pool.claim(&inner.executable_path, &inner.workspace_root))
        } else {
            None
        };
        let (connection, already_initialized) = match claimed {
            Some(connection) => (connection, true),
            None => {
                let env = inner
                    .environment
                    .as_ref()
                    .and_then(Value::as_object)
                    .map(|map| {
                        map.iter()
                            .filter_map(|(key, value)| {
                                value.as_str().map(|value| (key.clone(), value.to_string()))
                            })
                            .collect()
                    });
                let connection = (inner.connection_factory)(ConnectionOptions {
                    executable_path: PathBuf::from(&inner.executable_path),
                    args: vec!["app-server".into(), "--listen".into(), "stdio://".into()],
                    cwd: PathBuf::from(&inner.workspace_root),
                    env,
                    spawner: inner.spawner.clone(),
                    ..Default::default()
                })?;
                (connection, false)
            }
        };
        *inner.connection.borrow_mut() = Some(connection.clone());
        let weak = Rc::downgrade(inner);
        let listener_id = connection.on(Rc::new(move |event| {
            let Some(inner) = weak.upgrade() else { return };
            match event {
                ConnectionEvent::Notification(message) => inner.handle_notification(&message),
                ConnectionEvent::Request(message) => codex_handle_server_request(&inner, &message),
                ConnectionEvent::ProtocolError(error) => {
                    *inner.last_connection_error.borrow_mut() =
                        Some(redact_secret_text(&error.message));
                }
                ConnectionEvent::Exit(info) => {
                    codex_clear_pending_approvals(&inner, "cancel", false);
                    (inner.on_exit)(info);
                }
            }
        }));
        inner.listener_id.set(Some(listener_id));
        if already_initialized {
            return Ok(());
        }
        let initialized = connection
            .request(
                "initialize",
                json!({
                    "clientInfo": {
                        "name": "puppyone_desktop",
                        "title": "PuppyOne Desktop",
                        "version": inner.app_version,
                    },
                    "capabilities": { "experimentalApi": false, "requestAttestation": false },
                }),
                RequestOptions::default(),
            )
            .await
            .and_then(|_| connection.notify("initialized", None));
        if let Err(error) = initialized {
            let diagnostic = connection.diagnostics();
            connection.dispose("JSONL-RPC connection closed.", true);
            let message = [error.message, diagnostic]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            return Err(AgentError::new(redact_secret_text(&message)));
        }
        Ok(())
    }

    pub(super) async fn inspect_on_connected(&self) -> AgentResult<Value> {
        enum ModelFetch {
            Live(AgentResult<Value>),
            CachedFallback(Vec<Value>),
        }

        let inner = &self.0;
        let connection = inner.require_connection()?;
        let cached_models = inner.standby.as_ref().and_then(|pool| pool.cached_models());
        let fast_timeout_ms = inner.fast_model_list_timeout_ms;
        let account_fut = connection.request(
            "account/read",
            json!({ "refreshToken": false }),
            RequestOptions::default(),
        );
        let model_fut = connection.request(
            "model/list",
            json!({ "includeHidden": false, "limit": 100 }),
            RequestOptions::default(),
        );
        let standby_for_bg = inner.standby.clone();
        let weak_inner = Rc::downgrade(inner);
        let model_stage = async move {
            if let Some(cached) = cached_models
                && fast_timeout_ms > 0
            {
                let mut rpc = model_fut;
                tokio::select! {
                    biased;
                    result = &mut rpc => ModelFetch::Live(result),
                    _ = tokio::time::sleep(std::time::Duration::from_millis(fast_timeout_ms)) => {
                        spawn_local(async move {
                            if let Ok(value) = rpc.await {
                                let fresh = normalize_models(&value);
                                if !fresh.is_empty() {
                                    if let Some(standby) = standby_for_bg {
                                        standby.store_models(&fresh);
                                    }
                                    if let Some(inner) = weak_inner.upgrade() {
                                        *inner.model_profiles.borrow_mut() = fresh
                                            .iter()
                                            .map(|model| (js::to_js_string(model.get("model")), model.clone()))
                                            .collect();
                                    }
                                }
                            }
                        });
                        ModelFetch::CachedFallback(cached)
                    }
                }
            } else {
                ModelFetch::Live(model_fut.await)
            }
        };
        let (account_result, model_fetch) =
            futures_util::future::join(account_fut, model_stage).await;
        let reason = |error: &AgentError| {
            if error.message.is_empty() {
                "Error".to_string()
            } else {
                error.message.clone()
            }
        };
        let (models, model_error): (Vec<Value>, Option<AgentError>) = match model_fetch {
            ModelFetch::Live(Ok(value)) => {
                let normalized = normalize_models(&value);
                if let Some(standby) = inner.standby.as_ref()
                    && !normalized.is_empty()
                {
                    standby.store_models(&normalized);
                }
                (normalized, None)
            }
            ModelFetch::Live(Err(error)) => (Vec::new(), Some(error)),
            ModelFetch::CachedFallback(cached) => {
                if connection.closed() {
                    (
                        Vec::new(),
                        Some(AgentError::new("The Codex app-server connection closed.")),
                    )
                } else {
                    (cached, None)
                }
            }
        };
        if let (Err(account_error), Some(model_error)) = (&account_result, &model_error) {
            let message = [&account_error.message, &model_error.message]
                .into_iter()
                .find(|m| !m.is_empty())
                .cloned()
                .unwrap_or_else(|| "Codex account and model inspection failed.".into());
            return Err(AgentError::new(redact_secret_text(&message)));
        }
        let account = match &account_result {
            Ok(value) => normalize_account(value),
            Err(error) => json!({
                "account": null,
                "requiresOpenaiAuth": false,
                "error": redact_secret_text(&reason(error)),
            }),
        };
        *inner.model_profiles.borrow_mut() = models
            .iter()
            .map(|model| (js::to_js_string(model.get("model")), model.clone()))
            .collect();
        let mut warnings: Vec<Value> = Vec::new();
        if account_result.is_err() {
            warnings.push(account["error"].clone());
        }
        if let Some(error) = &model_error {
            warnings.push(Value::from(redact_secret_text(&reason(error))));
        }
        warnings.retain(js::truthy);
        let descriptor = &*CODEX_RUNTIME_DESCRIPTOR;
        Ok(json!({
            "account": account,
            "models": models,
            "modes": if inner.spawner.is_some() { json!([]) } else { json!([
                { "id": permission::DEFAULT, "displayName": "Default", "isDefault": true },
                { "id": permission::UNTRUSTED, "displayName": "Ask for untrusted commands" },
                { "id": permission::ON_REQUEST, "displayName": "Ask on request" },
                { "id": permission::NEVER, "displayName": "Never ask" },
            ]) },
            "commands": [],
            "capabilities": *CODEX_CAPABILITIES,
            "runtime": {
                "id": descriptor["id"],
                "displayName": descriptor["displayName"],
                "description": "Codex's native app-server runtime.",
                "kind": "native-cli",
                "iconKey": descriptor["iconKey"],
                "version": null,
                "source": "external",
                "compatibility": "versioned-app-server",
            },
            "warnings": warnings,
        }))
    }

    pub(super) async fn inspect_inner(&self) -> AgentResult<Value> {
        self.connect_with(true).await?;
        let inspection = self.inspect_on_connected().await?;
        if self.0.thread_id.borrow().is_none()
            && self.0.standby.is_some()
            && !self.has_computer_context()
            && !requires_runtime_setup(&inspection["account"])
        {
            self.0.park_on_dispose.set(true);
        }
        Ok(inspection)
    }

    pub(super) async fn bootstrap_session_inner(&self, request: Value) -> AgentResult<Value> {
        self.0.park_on_dispose.set(false);
        self.connect_with(true).await?;
        let inspection = self.inspect_on_connected().await?;
        if requires_runtime_setup(&inspection["account"]) {
            return Ok(json!({ "inspection": inspection, "providerSession": Value::Null }));
        }
        let models = inspection["models"].as_array();
        if models.is_none_or(Vec::is_empty) {
            return Ok(json!({ "inspection": inspection, "providerSession": Value::Null }));
        }
        let requested_model = request
            .get("model")
            .and_then(Value::as_str)
            .filter(|m| !m.is_empty());
        if let Some(model) = requested_model
            && !models.is_some_and(|list| list.iter().any(|entry| entry["model"] == model))
        {
            return Ok(json!({ "inspection": inspection, "providerSession": Value::Null }));
        }
        let kind = request
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("create");
        let provider_session = match kind {
            "create" => {
                let mut selection = request.clone();
                js::delete(&mut selection, "kind");
                js::delete(&mut selection, "threadId");
                self.create_session_inner(selection).await?
            }
            "resume" => {
                let mut resume_request = request.clone();
                js::delete(&mut resume_request, "kind");
                self.resume_session_inner(resume_request).await?
            }
            _ => {
                return Err(AgentError::new("Codex session bootstrap kind is invalid.")
                    .with_name("TypeError"));
            }
        };
        Ok(json!({
            "inspection": inspection,
            "providerSession": provider_session,
        }))
    }

    /// `adapter.discoverSessions({ cursor, limit, signal })`.
    pub async fn discover_sessions(
        &self,
        cursor: Option<String>,
        limit: Option<Value>,
        signal: Option<CancelSignal>,
    ) -> AgentResult<Value> {
        self.0.park_on_dispose.set(false);
        if let Some(signal) = signal.as_ref() {
            signal.check()?;
        }
        self.connect_with(false).await?;
        let request = self.0.history_request()?;
        discover_codex_history(
            &*request,
            &self.0.workspace_root,
            cursor.as_deref(),
            limit.as_ref(),
            signal.as_ref(),
        )
        .await
    }

    fn thread_options(&self) -> Obj {
        let base = Obj::new().set("cwd", self.0.workspace_root.as_str());
        if self.0.spawner.is_none() {
            // Keep the local provider's own sandbox and approval policy.
            return base;
        }
        let inner_sandbox = if self.0.outer_seatbelt() {
            // macOS Seatbelt forbids nested `sandbox-exec`; the entire codex
            // app-server tree is already confined by `exec::FolderSandbox` (S5d).
            "danger-full-access"
        } else {
            "workspace-write"
        };
        base.set("approvalPolicy", "on-request").set("sandbox", inner_sandbox)
    }

    pub(super) async fn create_session_inner(&self, selection: Value) -> AgentResult<Value> {
        self.0.park_on_dispose.set(false);
        self.connect_with(true).await?;
        let model = selection.get("model").filter(|m| js::truthy(m)).cloned();
        let effort = selection.get("effort").cloned().unwrap_or(Value::Null);
        self.0.session_lifecycle_type.set(Some("session.started"));
        let result = self
            .0
            .require_connection()?
            .request(
                "thread/start",
                self.thread_options()
                    .set("ephemeral", false)
                    .set("threadSource", "puppyone-desktop")
                    .opt("model", model)
                    .build(),
                RequestOptions::default(),
            )
            .await;
        self.0.session_lifecycle_type.set(None);
        let result = result?;
        let thread_id = require_string(
            result.get("thread").and_then(|t| t.get("id")),
            "Codex thread/start did not return a thread id.",
        )?;
        self.bind_thread(thread_id, &result);
        Ok(js::with(
            &normalize_provider_session(&result),
            "effort",
            effort,
        ))
    }

    pub(super) async fn resume_session_inner(&self, request: Value) -> AgentResult<Value> {
        self.0.park_on_dispose.set(false);
        self.connect_with(true).await?;
        let model = request.get("model").filter(|m| js::truthy(m)).cloned();
        let effort = request.get("effort").cloned().unwrap_or(Value::Null);
        self.0.session_lifecycle_type.set(Some("session.resumed"));
        let result = async {
            let history = self.0.history_request()?;
            request_codex_metadata_only_thread(
                &*history,
                "thread/resume",
                self.thread_options()
                    .opt("threadId", request.get("threadId").cloned())
                    .opt("model", model)
                    .build(),
            )
            .await
        }
        .await;
        self.0.session_lifecycle_type.set(None);
        let result = result.map_err(|error| {
            if NO_ROLLOUT.is_match(&error.message) {
                agent_provider_session_unavailable_error(Some(
                    "The saved Codex thread is no longer available.",
                ))
            } else {
                error
            }
        })?;
        let thread_id = require_string(
            result.get("thread").and_then(|t| t.get("id")),
            "Codex thread/resume did not return a thread id.",
        )?;
        self.bind_thread(thread_id, &result);
        Ok(js::with(
            &normalize_provider_session(&result),
            "effort",
            effort,
        ))
    }

    /// `adapter.readHistory()`.
    #[cfg(test)]
    pub async fn read_history(&self) -> AgentResult<Vec<Value>> {
        let result = self.read_history_result().await?;
        Ok(result["events"].as_array().cloned().unwrap_or_default())
    }

    /// `adapter.readHistoryResult()`.
    pub async fn read_history_result(&self) -> AgentResult<Value> {
        let thread_id = self.0.require_thread()?;
        let request = self.0.history_request()?;
        let thread = read_codex_history(&*request, &thread_id).await?;
        let coverage = thread
            .get("coverage")
            .filter(|c| !c.is_null())
            .cloned()
            .unwrap_or_else(|| Value::from("unknown"));
        let reason = if coverage == "partial" {
            Value::from("read-limit")
        } else {
            Value::Null
        };
        agent_history_read_result(&json!({
            "providerSessionId": thread_id,
            "events": normalize_historical_thread(&thread),
            "coverage": coverage,
            "reason": reason,
        }))
    }

    /// `adapter.dispose(reason)`.
    pub async fn dispose_with(&self, reason: &str) -> AgentResult<()> {
        let inner = &self.0;
        let connection = inner.connection();
        if inner.disposed.replace(true) {
            if let Some(connection) = connection {
                connection.wait_for_exit().await?;
            }
            return Ok(());
        }
        codex_clear_pending_approvals(inner, "cancel", true);
        codex_clear_pending_questions(inner, true);
        if inner.park_on_dispose.replace(false)
            && inner.thread_id.borrow().is_none()
            && let Some(standby) = inner.standby.as_ref()
            && let Some(connection) = connection.as_ref()
            && !connection.closed()
        {
            if let Some(id) = inner.listener_id.take() {
                connection.off(id);
            }
            *inner.connection.borrow_mut() = None;
            if standby.park(
                &inner.executable_path,
                &inner.workspace_root,
                connection.clone(),
            ) {
                return Ok(());
            }
            connection.wait_for_exit().await?;
            return Ok(());
        }
        if let Some(connection) = connection {
            connection.dispose(reason, true);
            connection.wait_for_exit().await?;
        }
        Ok(())
    }
}
