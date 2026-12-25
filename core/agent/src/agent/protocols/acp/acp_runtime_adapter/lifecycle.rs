//! ACP adapter connection lifecycle, inspection, session bootstrap, and disposal.
use super::*;
use crate::agent::protocols::acp::acp_client::BACKGROUND_AUTHENTICATE_TIMEOUT_MS;
use crate::agent::transports::jsonl_rpc_connection::rpc_error_code;

impl AcpRuntimeAdapter {
    // A prewarmed process cannot adopt a chat-specific environment.
    fn has_computer_context(&self) -> bool {
        self.0.readiness["environment"]
            .get(crate::platform::process::COMPUTER_CONTEXT_ENV)
            .is_some()
    }

    /// Returns `true` only when metadata inspection launches the exact same
    /// process arguments and environment as a real session (for instance
    /// OpenCode uses `OPENCODE_DB=":memory:"` for metadata and therefore must
    /// never park an inspection connection for live session handover).
    pub(super) fn can_park_metadata_as_session(&self) -> bool {
        let inner = &self.0;
        let metadata_args = (inner.process_args)("metadata", &inner.workspace_root, inner.managed);
        let session_args = (inner.process_args)("session", &inner.workspace_root, inner.managed);
        !self.has_computer_context()
            && metadata_args == session_args
            && inner.environment("metadata") == inner.environment("session")
    }

    /// `adapter.inspect()`.
    pub async fn inspect_now(&self) -> AgentResult<Value> {
        let inner = &self.0;
        inner.assert_usable()?;
        self.connect("metadata").await?;
        let result = async {
            let client = inner
                .client()
                .ok_or_else(|| AgentError::new("ACP client is closed."))?;
            let response = client
                .new_session(json!({ "cwd": inner.workspace_root, "mcpServers": [] }))
                .await
                .map_err(|error| match rpc_error_code(&error) {
                    // ACP's `auth_required`: a signed-out Agent refuses sessions.
                    Some(AUTH_REQUIRED_RPC_CODE) => sign_in_required(&inner.display_name()),
                    _ => error,
                })?;
            let current = inner.session().map(Value::from);
            let id = required_id(
                present(response.get("sessionId"), current.as_ref()),
                &format!("{} ACP session id", inner.display_name()),
            )?;
            *inner.session_id.borrow_mut() = Some(id);
            inner.sync_session(&response);
            // ACP publishes optional commands/config updates as notifications
            // after newSession. A short bounded settle window captures them
            // without turning provider discovery into a full runtime boot.
            tokio::time::sleep(Duration::from_millis(METADATA_SETTLE_MS)).await;
            Ok(inner.inspection())
        }
        .await;
        let parked_connection = inner.connection.borrow().clone();
        let parked_client = inner.client.borrow().clone();
        let parked_session_id = inner.session();
        if let Ok(inspection) = &result
            && !inner.disposed.get()
            && self.can_park_metadata_as_session()
            && !requires_runtime_setup(&inspection["account"])
            && let Some(standby) = inner.standby.as_ref()
            && let Some(connection) = parked_connection
            && !connection.closed()
            && let Some(client) = parked_client
            && let Some(session_id) = parked_session_id
        {
            let executable_path = js::str_or_empty(inner.readiness.get("executablePath"));
            if !executable_path.is_empty() {
                if let Some(id) = inner.exit_listener_id.take() {
                    connection.off(id);
                }
                let handshake = client.handshake_state();
                client.dispose();
                *inner.client.borrow_mut() = None;
                *inner.connection.borrow_mut() = None;
                *inner.connection_mode.borrow_mut() = None;
                let authenticated_method_id = inner.authenticated_method_id.borrow_mut().take();
                let precreated = PrecreatedAcpSession {
                    session_id,
                    session_config: inner.session_config.borrow().clone(),
                    commands: inner.commands.borrow().clone(),
                };
                *inner.session_id.borrow_mut() = None;
                let entry = AcpStandbyEntry {
                    connection: connection.clone(),
                    handshake,
                    authenticated_method_id,
                    precreated_session: Some(precreated),
                };
                if standby.park(
                    &inner.runtime_id(),
                    executable_path,
                    &inner.workspace_root,
                    entry,
                ) {
                    return result;
                }
                connection.wait_for_exit().await?;
                return result;
            }
        }
        self.disconnect(
            &format!(
                "{} ACP metadata inspection completed.",
                inner.display_name()
            ),
            true,
        )
        .await?;
        result
    }

    /// `adapter.bootstrapSession({ kind, threadId, model, effort, mode })`:
    /// protocol, authentication and the requested native session on one
    /// connection. Claims an exclusively parked standby ACP connection when
    /// available (ADR-024).
    pub async fn bootstrap(&self, request: &Value) -> AgentResult<Value> {
        let inner = &self.0;
        let name = inner.display_name();
        inner.assert_idle()?;
        let kind = request
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("create");
        let null = Value::Null;
        let field = |key: &str| request.get(key).filter(|v| !v.is_null()).unwrap_or(&null);
        let (model, effort, mode, thread_id) = (
            field("model"),
            field("effort"),
            field("mode"),
            field("threadId"),
        );
        let mut adopted_precreated = false;
        if inner.connection.borrow().is_none()
            && !self.has_computer_context()
            && let Some(standby) = inner.standby.as_ref()
        {
            let executable_path = js::str_or_empty(inner.readiness.get("executablePath"));
            if !executable_path.is_empty()
                && let Some(entry) =
                    standby.claim(&inner.runtime_id(), executable_path, &inner.workspace_root)
            {
                self.attach_connection(entry.connection, "session", Some(entry.handshake));
                *inner.authenticated_method_id.borrow_mut() = entry.authenticated_method_id;
                if kind == "create"
                    && let Some(pre) = entry.precreated_session
                {
                    *inner.session_id.borrow_mut() = Some(pre.session_id);
                    *inner.session_config.borrow_mut() = pre.session_config;
                    *inner.commands.borrow_mut() = pre.commands;
                    adopted_precreated = true;
                }
            }
        }
        if !adopted_precreated {
            self.connect("session").await?;
            let client = inner
                .client()
                .ok_or_else(|| AgentError::new("ACP client is closed."))?;
            match kind {
                "resume" => {
                    *inner.history_replay.borrow_mut() = Some(AcpHistoryReplay::new());
                    let mut response: Option<Value> = None;
                    let outcome = async {
                        let session_id =
                            required_id(Some(thread_id), &format!("{name} ACP session id"))?;
                        let native = client.agent_capabilities().unwrap_or_else(|| json!({}));
                        let parameters = json!({ "cwd": inner.workspace_root, "mcpServers": [], "sessionId": session_id });
                        let loaded = if native.get("loadSession") == Some(&Value::Bool(true)) {
                            client.load_session(parameters).await
                        } else if !js::nullish(
                            native.get("sessionCapabilities").and_then(|c| c.get("resume")),
                        ) {
                            client.resume_session(parameters).await
                        } else {
                            Err(AgentError::coded(
                                "AGENT_SESSION_RESUME_UNSUPPORTED",
                                format!("{name} does not support session load or resume."),
                            ))
                        };
                        let loaded = loaded.map_err(|error| {
                            if is_unavailable_acp_session_error(&error) {
                                agent_provider_session_unavailable_error(Some(&format!(
                                    "The saved {name} session is no longer available."
                                )))
                            } else {
                                error
                            }
                        })?;
                        response = Some(loaded.clone());
                        let id = required_id(
                            present(loaded.get("sessionId"), Some(thread_id)),
                            &format!("{name} ACP session id"),
                        )?;
                        *inner.session_id.borrow_mut() = Some(id);
                        inner.sync_session(&loaded);
                        tokio::time::sleep(Duration::from_millis(METADATA_SETTLE_MS)).await;
                        Ok::<(), AgentError>(())
                    }
                    .await;
                    let replay = inner.history_replay.borrow_mut().take();
                    let provider = response
                        .as_ref()
                        .and_then(|r| native_session_id(r.get("sessionId")))
                        .or_else(|| native_session_id(Some(thread_id)));
                    let (events, truncated) = match replay {
                        Some(mut replay) => {
                            let events = replay.events(provider.as_deref());
                            (events, replay.truncated)
                        }
                        None => (Vec::new(), false),
                    };
                    *inner.historical_events.borrow_mut() = events;
                    *inner.history_coverage.borrow_mut() =
                        Some(if truncated { "partial" } else { "unknown" }.into());
                    outcome?;
                }
                "create" => {
                    let response = client
                        .new_session(json!({ "cwd": inner.workspace_root, "mcpServers": [] }))
                        .await?;
                    let id =
                        required_id(response.get("sessionId"), &format!("{name} ACP session id"))?;
                    *inner.session_id.borrow_mut() = Some(id);
                    inner.sync_session(&response);
                    tokio::time::sleep(Duration::from_millis(METADATA_SETTLE_MS)).await;
                }
                _ => {
                    return Err(AgentError::new("ACP session bootstrap kind is invalid.")
                        .with_name("TypeError"));
                }
            }
        }
        let inspection = inner.inspection();
        self.apply_selection(model, effort, mode).await?;
        let title = if kind == "resume" {
            inner.resumed_title.clone()
        } else {
            inner.created_title.clone()
        };
        Ok(json!({
            "inspection": inspection,
            "providerSession": inner.provider_session(&title, model, effort, mode),
        }))
    }

    /// `adapter.dispose(reason)`.
    pub async fn dispose_with(&self, reason: Option<&str>) -> AgentResult<()> {
        let inner = &self.0;
        if inner.disposed.get() {
            let closing = std::mem::take(&mut *inner.closing_connections.borrow_mut());
            for connection in closing {
                connection.wait_for_exit().await?;
            }
            return Ok(());
        }
        inner.disposed.set(true);
        let reason = reason
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} ACP adapter closed.", inner.display_name()));
        acp_resolve_pending(inner, &reason);
        self.disconnect(&reason, true).await?;
        if let Some(on_dispose) = inner.on_dispose.as_ref() {
            on_dispose();
        }
        Ok(())
    }

    pub(super) fn attach_connection(
        &self,
        connection: Rc<dyn RpcConnection>,
        mode: &str,
        restored_handshake: Option<AcpHandshakeState>,
    ) -> AcpClient {
        let inner = &self.0;
        inner.exit_expected.set(false);
        *inner.connection.borrow_mut() = Some(connection.clone());
        *inner.connection_mode.borrow_mut() = Some(mode.to_string());
        {
            let weak = Rc::downgrade(inner);
            let owned = Rc::downgrade(&connection);
            let fired = Cell::new(false);
            let id = connection.on(Rc::new(move |event| {
                let ConnectionEvent::Exit(info) = event else {
                    return;
                };
                if fired.replace(true) {
                    return;
                }
                let Some(inner) = weak.upgrade() else { return };
                let current =
                    inner.connection.borrow().as_ref().is_some_and(|c| {
                        owned.upgrade().is_some_and(|owned| Rc::ptr_eq(c, &owned))
                    });
                if !current {
                    return;
                }
                inner.exit_listener_id.set(None);
                *inner.connection.borrow_mut() = None;
                *inner.client.borrow_mut() = None;
                *inner.connection_mode.borrow_mut() = None;
                if !inner.exit_expected.get() && !inner.disposed.get() {
                    let name = inner.display_name();
                    acp_resolve_pending(&inner, &format!("{name} ACP process exited."));
                    let error = info
                        .get("error")
                        .filter(|e| js::truthy(e))
                        .map(|e| js::to_js_string(Some(e)))
                        .unwrap_or_else(|| format!("{name} ACP process exited unexpectedly."));
                    let diagnostics = info
                        .get("diagnostics")
                        .filter(|d| js::truthy(d))
                        .map(|d| js::to_js_string(Some(d)))
                        .unwrap_or_default();
                    (inner.on_exit)(json!({
                        "code": info.get("code").cloned().unwrap_or(Value::Null),
                        "signal": info.get("signal").cloned().unwrap_or(Value::Null),
                        "error": redact_secret_text(&error),
                        "diagnostics": redact_secret_text(&diagnostics),
                        "expected": false,
                    }));
                }
            }));
            inner.exit_listener_id.set(Some(id));
        }
        let file_system = {
            let weak = Rc::downgrade(inner);
            Rc::new(AcpWorkspaceFileSystem::new(
                &inner.workspace_root,
                Some(Rc::new(move || {
                    weak.upgrade()
                        .and_then(|inner| {
                            inner
                                .active_turn
                                .borrow()
                                .as_ref()
                                .map(|turn| turn.references.clone())
                        })
                        .unwrap_or_default()
                })),
            ))
        };
        let delegate = {
            let file_handler = |write: bool| {
                let weak = Rc::downgrade(inner);
                let file_system = file_system.clone();
                Rc::new(
                    move |request: Value| -> LocalBoxFuture<'static, AgentResult<Value>> {
                        let result = match weak.upgrade() {
                            Some(inner) => inner.with_session(&request, || {
                                if write {
                                    file_system.write_text_file(&request)
                                } else {
                                    file_system.read_text_file(&request)
                                }
                            }),
                            None => Err(AgentError::new("ACP adapter is closed.")),
                        };
                        Box::pin(async move { result })
                    },
                )
                    as Rc<dyn Fn(Value) -> LocalBoxFuture<'static, AgentResult<Value>>>
            };
            let permission = Rc::downgrade(inner);
            let updates = Rc::downgrade(inner);
            let questions = Rc::downgrade(inner);
            let extensions = Rc::downgrade(inner);
            AcpDelegate {
                read_text_file: Some(file_handler(false)),
                write_text_file: Some(file_handler(true)),
                request_permission: Some(Rc::new(move |request: Value| {
                    match permission.upgrade() {
                        Some(inner) => acp_request_permission(&inner, &request),
                        None => {
                            Box::pin(async { Ok(json!({ "outcome": { "outcome": "cancelled" } })) })
                        }
                    }
                })),
                on_session_update: Some(Rc::new(move |notification: Value| {
                    match updates.upgrade() {
                        Some(inner) => inner.handle_session_update(&notification),
                        None => Ok(()),
                    }
                })),
                handle_notification: None,
                can_handle_request: Some(Rc::new(move |method: &str| {
                    questions
                        .upgrade()
                        .is_some_and(|inner| inner.question_methods.contains(method))
                })),
                handle_request: Some(Rc::new(
                    move |method: String, request: Value| match extensions
                        .upgrade()
                        .and_then(|inner| acp_handle_extension_request(&inner, &method, &request))
                    {
                        Some(response) => response,
                        None => Box::pin(async { Ok(Value::Null) }),
                    },
                )),
            }
        };
        let client_info = Some(
            json!({ "name": "puppyone-desktop", "title": "PuppyOne Desktop", "version": inner.app_version }),
        );
        let client = match restored_handshake {
            Some(state) => AcpClient::from_initialized(
                connection,
                client_info,
                delegate,
                Default::default(),
                state,
            ),
            None => AcpClient::new(connection, client_info, delegate, Default::default()),
        };
        *inner.client.borrow_mut() = Some(client.clone());
        client
    }

    /// `#connect(mode)`.
    pub(super) async fn connect(&self, mode: &str) -> AgentResult<()> {
        let inner = &self.0;
        let name = inner.display_name();
        let open = inner
            .connection
            .borrow()
            .as_ref()
            .is_some_and(|c| !c.closed());
        if open && inner.connection_mode.borrow().as_deref() == Some(mode) {
            return Ok(());
        }
        if inner.connection.borrow().is_some() {
            self.disconnect(&format!("{name} ACP connection mode changed."), true)
                .await?;
        }
        let environment = inner.environment(mode);
        let connection = (inner.connection_factory)(ConnectionOptions {
            executable_path: PathBuf::from(js::str_or_empty(inner.readiness.get("executablePath"))),
            args: (inner.process_args)(mode, &inner.workspace_root, inner.managed),
            cwd: PathBuf::from(&inner.workspace_root),
            env: Some(environment),
            max_leading_non_json_lines: inner.max_leading_non_json_lines,
            ..Default::default()
        })?;
        let client = self.attach_connection(connection, mode, None);
        client.initialize(None, None).await?;
        let selected = inner
            .authentication_method_selector
            .as_ref()
            .and_then(|selector| selector(&client.auth_methods()))
            .map(|id| text(Some(&Value::from(id)), 160))
            .filter(|id| !id.is_empty());
        if let Some(method_id) = inner.authentication_method_id.clone().or(selected) {
            let advertised = client
                .auth_methods()
                .iter()
                .any(|method| method.get("id").and_then(Value::as_str) == Some(method_id.as_str()));
            if !advertised {
                return Err(AgentError::new(format!(
                    "{name} did not advertise the required authentication method."
                )));
            }
            let already = match inner.is_already_authenticated.as_ref() {
                Some(check) => Some(check(client.clone(), method_id.clone()).await?),
                None => None,
            };
            if already != Some(true) {
                if background_connection(mode) {
                    // Nobody is waiting on this connection, so it must never
                    // start a sign-in: an Agent whose stored login is unusable
                    // opens a browser from `authenticate` (Cursor does).
                    if already == Some(false) {
                        return Err(sign_in_required(&name));
                    }
                    client
                        .authenticate_within(
                            json!({ "methodId": method_id }),
                            BACKGROUND_AUTHENTICATE_TIMEOUT_MS,
                        )
                        .await
                        .map_err(|error| background_sign_in_error(&name, error))?;
                } else {
                    client
                        .authenticate(json!({ "methodId": method_id }))
                        .await?;
                }
            }
            *inner.authenticated_method_id.borrow_mut() = Some(method_id);
        }
        Ok(())
    }

    /// `#disconnect(reason, { expected })`.
    pub(super) async fn disconnect(&self, reason: &str, expected: bool) -> AgentResult<()> {
        let inner = &self.0;
        inner.exit_expected.set(expected);
        let client = inner.client.borrow_mut().take();
        let connection = inner.connection.borrow_mut().take();
        let exit_listener = inner.exit_listener_id.take();
        *inner.connection_mode.borrow_mut() = None;
        *inner.authenticated_method_id.borrow_mut() = None;
        if let Some(client) = client {
            client.dispose();
        }
        let Some(connection) = connection else {
            return Ok(());
        };
        if let Some(id) = exit_listener {
            connection.off(id);
        }
        inner
            .closing_connections
            .borrow_mut()
            .push(connection.clone());
        connection.dispose(reason, expected);
        connection.wait_for_exit().await?;
        inner
            .closing_connections
            .borrow_mut()
            .retain(|closing| !Rc::ptr_eq(closing, &connection));
        Ok(())
    }

    /// `#applySelection({ model, effort, mode })`.
    pub(super) async fn apply_selection(
        &self,
        model: &Value,
        effort: &Value,
        mode: &Value,
    ) -> AgentResult<()> {
        let inner = &self.0;
        let (Some(client), Some(session_id)) = (inner.client(), inner.session()) else {
            return Ok(());
        };
        let name = inner.display_name();
        let requested_model = text(Some(model), 512);
        let (current_model, model_available, model_config) = {
            let config = inner.session_config.borrow();
            (
                config.models.current_id.clone(),
                config
                    .models
                    .available
                    .iter()
                    .any(|entry| entry.id == requested_model),
                config.models.config_id.clone(),
            )
        };
        if !requested_model.is_empty() && Some(&requested_model) != current_model.as_ref() {
            if !model_available {
                return Err(AgentError::new(format!(
                    "The selected {name} model is no longer available."
                )));
            }
            match model_config {
                Some(config_id) => {
                    let response = client
                        .set_config_option(json!({
                            "configId": config_id,
                            "sessionId": session_id,
                            "type": "select",
                            "value": requested_model,
                        }))
                        .await?;
                    inner.sync_config_options(response.get("configOptions"));
                }
                None => {
                    client
                        .set_model(json!({ "sessionId": session_id, "modelId": requested_model }))
                        .await?;
                    inner.session_config.borrow_mut().models.current_id = Some(requested_model);
                }
            }
        }
        let efforts = inner.session_config.borrow().efforts.clone();
        let requested_effort = resolve_requested_acp_effort(Some(effort), &efforts);
        if js::truthy(effort) && requested_effort.is_none() {
            return Err(AgentError::new(format!(
                "The selected {name} reasoning effort is no longer available."
            )));
        }
        if let Some(requested_effort) =
            requested_effort.filter(|e| Some(e) != efforts.current_id.as_ref())
        {
            let Some(config_id) = efforts.config_id.clone() else {
                return Err(AgentError::new(format!(
                    "This {name} ACP runtime does not support changing reasoning effort."
                )));
            };
            let response = client
                .set_config_option(json!({
                    "configId": config_id,
                    "sessionId": session_id,
                    "type": "select",
                    "value": requested_effort,
                }))
                .await?;
            inner.sync_config_options(response.get("configOptions"));
        }
        let modes = inner.session_config.borrow().modes.clone();
        if let Some(requested_mode) = resolve_requested_acp_mode(Some(mode), &modes)
            .filter(|m| Some(m) != modes.current_id.as_ref())
        {
            match modes.config_id.clone() {
                Some(config_id) => {
                    let response = client
                        .set_config_option(json!({
                            "configId": config_id,
                            "sessionId": session_id,
                            "type": "select",
                            "value": requested_mode,
                        }))
                        .await?;
                    inner.sync_config_options(response.get("configOptions"));
                }
                None => {
                    client
                        .set_mode(json!({ "sessionId": session_id, "modeId": requested_mode }))
                        .await?;
                    inner.session_config.borrow_mut().modes.current_id = Some(requested_mode);
                }
            }
        }
        Ok(())
    }
}

/// ACP's `auth_required` JSON-RPC error code.
const AUTH_REQUIRED_RPC_CODE: i64 = -32000;

/// Connections nobody waits on: the model check behind the session menu and
/// History. They report a missing sign-in instead of starting one.
fn background_connection(mode: &str) -> bool {
    matches!(mode, "metadata" | "history")
}

/// The Agent needs the person to sign in before it can be used.
pub(super) fn sign_in_required(name: &str) -> AgentError {
    AgentError::coded(
        "AUTHENTICATION_REQUIRED",
        format!("{name} needs you to sign in again."),
    )
}

/// A background `authenticate` that failed or ran past its bound: the stored
/// sign-in is not usable without the person.
fn background_sign_in_error(name: &str, error: AgentError) -> AgentError {
    let mut required = sign_in_required(name);
    required.retryable = Some(false);
    let detail = redact_secret_text(&error.message);
    if !detail.is_empty() {
        required.message = format!("{} ({detail})", required.message);
    }
    required
}
