//! Claude Agent SDK adapter inspection, session bootstrap, history, forking, and disposal.
use super::*;

impl ClaudeAgentSdkAdapter {
    /// `adapter.canUseTool` as the SDK receives it.
    pub(super) fn can_use_tool(&self) -> CanUseTool {
        let weak = Rc::downgrade(&self.0);
        Rc::new(
            move |tool_name: String, input: Value, options: PermissionOptions| match weak.upgrade()
            {
                Some(inner) => claude_request_permission(&*inner, tool_name, input, options),
                None => Box::pin(async {
                    Ok(json!({
                        "behavior": "deny",
                        "message": "No active Claude Code session owns this request.",
                    }))
                }),
            },
        )
    }

    /// `#queryOptions({ … })`.
    pub(super) fn query_options(
        &self,
        controller: &Canceller,
        selection: QuerySelection,
    ) -> QueryOptions {
        let inner = &self.0;
        let append =
            format_authorized_project_instructions(selection.project_instructions.as_ref());
        let environment = Obj::new()
            .spread(&inner.readiness["environment"])
            .set(
                "CLAUDE_CONFIG_DIR",
                inner.history_root.to_string_lossy().into_owned(),
            )
            .set(
                "CLAUDE_AGENT_SDK_CLIENT_APP",
                format!("puppyone-desktop/{}", inner.app_version),
            )
            .set("PUPPYONE_AGENT_BACKEND", "claude")
            .build();
        let logger = inner.logger.clone();
        let non_empty = |value: Option<String>| value.filter(|v| !v.is_empty());
        let resume = non_empty(selection.resume);
        QueryOptions {
            abort_controller: Some(controller.clone()),
            cwd: Some(inner.workspace_root.clone()),
            env: Some(clean_environment(&environment)),
            path_to_claude_code_executable: text_field(&inner.readiness, "executablePath"),
            model: non_empty(selection.model),
            effort: non_empty(selection.effort),
            session_id: if resume.is_some() {
                None
            } else {
                non_empty(selection.session_id)
            },
            resume,
            permission_mode: Some(
                if selection.mode.as_deref() == Some("plan") {
                    "plan"
                } else {
                    "default"
                }
                .into(),
            ),
            can_use_tool: Some(self.can_use_tool()),
            spawn_claude_code_process: Some(inner.spawn.clone()),
            stderr: Some(Rc::new(move |data: &str| {
                let diagnostic = redact_secret_text(data);
                let diagnostic = text::trim(&diagnostic);
                let start = text::len16(diagnostic).saturating_sub(4_000);
                let diagnostic = text::tail16(diagnostic, start);
                if !diagnostic.is_empty()
                    && let Some(logger) = logger.as_ref()
                {
                    logger(&format!("Claude Code runtime: {diagnostic}"));
                }
            })),
            include_partial_messages: true,
            setting_sources: Some(vec!["user".into()]),
            system_prompt: Some(SystemPrompt::Preset {
                preset: "claude_code".into(),
                append,
            }),
        }
    }

    pub(super) fn build_inspection(&self, initialized: &Value) -> Value {
        let inner = &self.0;
        let models = normalize_models(initialized.get("models"));
        *inner.model_profiles.borrow_mut() = models
            .iter()
            .map(|model| (js::string_or_empty(model.get("model")), model.clone()))
            .collect();
        let environment = clean_environment(&inner.readiness["environment"]);
        let account = normalize_account(initialized.get("account"), &models, &environment);
        let runtime = Obj::from(&CLAUDE_RUNTIME_DESCRIPTOR)
            .set(
                "version",
                inner
                    .readiness
                    .get("version")
                    .cloned()
                    .unwrap_or(Value::Null),
            )
            .set(
                "source",
                inner
                    .readiness
                    .get("source")
                    .filter(|v| !v.is_null())
                    .cloned()
                    .unwrap_or_else(|| Value::from("user-installed")),
            )
            .set(
                "compatibility",
                inner
                    .readiness
                    .get("compatibility")
                    .filter(|v| !v.is_null())
                    .cloned()
                    .unwrap_or_else(|| Value::from("native-sdk")),
            )
            .build();
        json!({
            "account": account,
            "providers": normalize_providers(&models),
            "models": models,
            "modes": [
                { "id": "agent", "displayName": "Agent", "description": "Claude Code's standard permission flow.", "isDefault": true },
                { "id": "plan", "displayName": "Plan", "description": "Read-only planning with Claude Code's native plan mode.", "isDefault": false },
            ],
            "commands": normalize_commands(initialized.get("commands")),
            "capabilities": claude_capabilities_for_runtime(inner.readiness.get("version")),
            "runtime": runtime,
            "warnings": [],
        })
    }

    /// `adapter.inspect()`.
    pub async fn inspect_now(&self) -> AgentResult<Value> {
        let inner = &self.0;
        let sdk = inner.load_sdk()?;
        let controller = Canceller::new();
        let query = sdk.query(
            Rc::new(IdleInput(controller.signal())),
            self.query_options(
                &controller,
                QuerySelection {
                    model: None,
                    effort: None,
                    mode: Some("agent".into()),
                    resume: None,
                    session_id: None,
                    project_instructions: None,
                },
            ),
        )?;
        let result = async {
            let initialized = with_timeout(
                query.initialization_result(),
                INSPECTION_TIMEOUT_MS,
                "Claude Code inspection timed out.",
            )
            .await?;
            Ok(self.build_inspection(&initialized))
        }
        .await;
        controller.cancel(AgentError::new("This operation was aborted").with_name("AbortError"));
        query.close();
        inner.spawn.wait_for_exit(Some(controller.signal())).await?;
        result
    }

    /// `adapter.bootstrapSession({ kind, threadId, model, effort, mode })`:
    /// starts the session's persistent Claude Code query once, derives
    /// inspection from its `initialization_result()`, and keeps that warm
    /// query live for the first turn (ADR-024).
    pub(super) async fn bootstrap_session_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        inner.assert_idle()?;
        let sdk = inner.load_sdk()?;
        let kind = request
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("create");
        let (session_id, title, created_at, updated_at, resuming) = match kind {
            "create" => {
                let id = uuid::Uuid::new_v4().to_string();
                let now = clock::now_iso();
                (
                    id,
                    Value::from("New Claude Code session"),
                    now.clone(),
                    now,
                    false,
                )
            }
            "resume" => {
                let thread_id = js::string_or_empty(request.get("threadId"));
                let info = sdk
                    .get_session_info(&thread_id, Some(&inner.workspace_root))
                    .await?;
                let Some((info, id)) = info.and_then(|info| {
                    let id = text_field(&info, "sessionId")?;
                    Some((info, id))
                }) else {
                    return Err(agent_provider_session_unavailable_error(Some(
                        "The saved Claude Code session is no longer available.",
                    )));
                };
                let title = ["customTitle", "summary"]
                    .iter()
                    .find_map(|key| info.get(*key).filter(|v| js::truthy(v)).cloned())
                    .unwrap_or_else(|| Value::from("Claude Code session"));
                (
                    id,
                    title,
                    normalize_date(info.get("createdAt")),
                    normalize_date(info.get("lastModified")),
                    true,
                )
            }
            _ => {
                return Err(
                    AgentError::new("Claude Code session bootstrap kind is invalid.")
                        .with_name("TypeError"),
                );
            }
        };
        let reason = if resuming {
            "Resuming a Claude Code session."
        } else {
            "Starting a new Claude Code session."
        };
        self.close_persistent_query(Some(reason)).await?;
        *inner.session_id.borrow_mut() = Some(session_id.clone());
        inner.resuming.set(resuming);
        let project_instructions = (inner.project_instruction_loader)(&inner.workspace_root)?;
        let controller = Canceller::new();
        let requested_model = text_field(&request, "model");
        let requested_effort = text_field(&request, "effort");
        let mode = match request.get("mode") {
            None => Some("agent".to_string()),
            Some(mode) => mode.as_str().map(str::to_string),
        };
        let initialized = self
            .ensure_persistent_query(
                &*sdk,
                &controller,
                requested_model.clone(),
                requested_effort.clone(),
                mode.clone(),
                project_instructions.clone(),
            )
            .await?
            .unwrap_or_else(|| json!({}));
        let inspection = self.build_inspection(&initialized);
        if requires_runtime_setup(&inspection["account"])
            || inspection["models"].as_array().is_none_or(Vec::is_empty)
        {
            self.close_persistent_query(Some("Claude Code setup required."))
                .await?;
            return Ok(json!({ "inspection": inspection, "providerSession": Value::Null }));
        }
        if requested_effort.is_none() {
            // When bootstrapped with no explicit effort override, the live query
            // runs at the CLI's default effort; align its configuration key with
            // the resolved model's defaultVariant so the first turn reuses this
            // warm query unless the user explicitly picks a non-default effort.
            let default_effort = inspection["models"]
                .as_array()
                .and_then(|models| {
                    requested_model
                        .as_deref()
                        .and_then(|wanted| models.iter().find(|entry| entry["model"] == wanted))
                        .or_else(|| {
                            models
                                .iter()
                                .find(|entry| js::truthy_opt(entry.get("isDefault")))
                        })
                        .or_else(|| models.first())
                })
                .and_then(|entry| entry.get("defaultVariant"))
                .and_then(Value::as_str)
                .map(str::to_string);
            if default_effort.is_some() {
                *inner.query_configuration_key.borrow_mut() = Some(js::stringify(
                    &Obj::new()
                        .set("effort", default_effort)
                        .set(
                            "instructions",
                            project_instruction_identity(project_instructions.as_ref()),
                        )
                        .build(),
                ));
            }
        }
        let offered_model = requested_model
            .as_deref()
            .filter(|model| {
                inspection["models"]
                    .as_array()
                    .is_some_and(|models| models.iter().any(|entry| entry["model"] == *model))
            })
            .map(Value::from)
            .unwrap_or(Value::Null);
        let offered_effort = if offered_model.is_null() {
            Value::Null
        } else {
            Self::selection(&request, "effort", Value::Null)
        };
        Ok(json!({
            "inspection": inspection,
            "providerSession": {
                "providerSessionId": session_id,
                "title": title,
                "model": offered_model,
                "effort": offered_effort,
                "mode": Self::selection(&request, "mode", Value::from("agent")),
                "createdAt": created_at,
                "updatedAt": updated_at,
            },
        }))
    }

    /// `adapter.discoverSessions({ cursor, limit, signal })`.
    pub async fn discover_sessions(
        &self,
        cursor: Option<&str>,
        limit: Option<&Value>,
        signal: Option<&CancelSignal>,
    ) -> AgentResult<Value> {
        self.0.assert_usable()?;
        if let Some(signal) = signal {
            signal.check()?;
        }
        let sdk = self.0.load_sdk()?;
        discover_claude_history(&*sdk, &self.0.workspace_root, cursor, limit, signal).await
    }

    pub(super) fn selection(request: &Value, key: &str, fallback: Value) -> Value {
        request.get(key).cloned().unwrap_or(fallback)
    }

    pub(super) async fn create_session_inner(&self, selection: Value) -> AgentResult<Value> {
        let inner = &self.0;
        inner.assert_idle()?;
        self.close_persistent_query(Some("Starting a new Claude Code session."))
            .await?;
        let id = uuid::Uuid::new_v4().to_string();
        *inner.session_id.borrow_mut() = Some(id.clone());
        inner.resuming.set(false);
        let now = clock::now_iso();
        Ok(json!({
            "providerSessionId": id,
            "title": "New Claude Code session",
            "model": Self::selection(&selection, "model", Value::Null),
            "effort": Self::selection(&selection, "effort", Value::Null),
            "mode": Self::selection(&selection, "mode", Value::from("agent")),
            "createdAt": now,
            "updatedAt": now,
        }))
    }

    pub(super) async fn resume_session_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        inner.assert_idle()?;
        self.close_persistent_query(Some("Resuming a Claude Code session."))
            .await?;
        let sdk = inner.load_sdk()?;
        let thread_id = js::string_or_empty(request.get("threadId"));
        let info = sdk
            .get_session_info(&thread_id, Some(&inner.workspace_root))
            .await?;
        let Some((info, session_id)) = info.and_then(|info| {
            let id = text_field(&info, "sessionId")?;
            Some((info, id))
        }) else {
            return Err(agent_provider_session_unavailable_error(Some(
                "The saved Claude Code session is no longer available.",
            )));
        };
        *inner.session_id.borrow_mut() = Some(session_id.clone());
        inner.resuming.set(true);
        let title = ["customTitle", "summary"]
            .iter()
            .find_map(|key| info.get(*key).filter(|v| js::truthy(v)).cloned())
            .unwrap_or_else(|| Value::from("Claude Code session"));
        Ok(json!({
            "providerSessionId": session_id,
            "title": title,
            "model": Self::selection(&request, "model", Value::Null),
            "effort": Self::selection(&request, "effort", Value::Null),
            "mode": Self::selection(&request, "mode", Value::from("agent")),
            "createdAt": normalize_date(info.get("createdAt")),
            "updatedAt": normalize_date(info.get("lastModified")),
        }))
    }

    /// `adapter.readHistoryResult()`.
    pub async fn read_history_result(&self) -> AgentResult<Value> {
        let sdk = self.0.load_sdk()?;
        let session = self.session_id();
        read_claude_history(&*sdk, &self.0.workspace_root, session.as_deref()).await
    }

    pub(super) async fn fork_session_inner(&self, request: Value) -> AgentResult<Value> {
        let inner = &self.0;
        let Some(session_id) = self.session_id() else {
            return Err(AgentError::new("No Claude Code session is active."));
        };
        let sdk = inner.load_sdk()?;
        let forked = sdk
            .fork_session(
                &session_id,
                ForkSessionOptions {
                    dir: Some(inner.workspace_root.clone()),
                    up_to_message_id: text_field(&request, "messageId"),
                    title: None,
                },
            )
            .await?;
        self.close_persistent_query(Some("Forking the Claude Code session."))
            .await?;
        Ok(json!({ "providerSessionId": forked.get("sessionId").cloned().unwrap_or(Value::Null) }))
    }

    /// `adapter.dispose(reason)`.
    pub async fn dispose_with(&self, reason: Option<&str>) -> AgentResult<()> {
        let inner = &self.0;
        if inner.disposed.replace(true) {
            return Ok(());
        }
        let reason = reason.unwrap_or("Claude Code adapter closed.");
        inner.interrupt_requested.set(true);
        claude_resolve_pending(&inner.pending, reason);
        self.close_persistent_query(Some(reason)).await?;
        inner.clear_active();
        Ok(())
    }
}
