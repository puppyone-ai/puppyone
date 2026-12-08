//! ACP adapter internal state, capability projection, and session-update routing.
use super::*;

impl Inner {
    pub(in super::super) fn display_name(&self) -> String {
        js::str_or_empty(self.runtime_descriptor.get("displayName")).to_string()
    }

    pub(in super::super) fn runtime_id(&self) -> String {
        js::str_or_empty(self.runtime_descriptor.get("id")).to_string()
    }

    /// `this.onEvent(event)`.
    pub(in super::super) fn emit(&self, event: Value) {
        (self.on_event)(event);
    }

    /// `this.logger.warn?.(message)`.
    pub(in super::super) fn warn(&self, message: &str) {
        if let Some(logger) = self.logger.as_ref() {
            logger(message);
        }
    }

    pub(super) fn client(&self) -> Option<AcpClient> {
        self.client.borrow().clone()
    }

    pub(super) fn session(&self) -> Option<String> {
        self.session_id.borrow().clone()
    }

    pub(super) fn assert_usable(&self) -> AgentResult<()> {
        let name = self.display_name();
        if self.disposed.get() {
            return Err(AgentError::new(format!("{name} ACP adapter is closed.")));
        }
        if !js::truthy_opt(self.readiness.get("executablePath")) {
            return Err(AgentError::new(format!(
                "{name} ACP executable is unavailable."
            )));
        }
        Ok(())
    }

    pub(super) fn assert_idle(&self) -> AgentResult<()> {
        self.assert_usable()?;
        if self.active_turn.borrow().is_some() {
            return Err(AgentError::new(format!(
                "Stop the active {} turn first.",
                self.display_name()
            )));
        }
        Ok(())
    }

    pub(super) fn sync_session(&self, response: &Value) {
        let config_options: Vec<Value> = array(response.get("configOptions")).to_vec();
        *self.session_config.borrow_mut() = SessionConfig {
            models: resolve_acp_models(&config_options, response.get("models")),
            modes: resolve_acp_modes(&config_options, response.get("modes")),
            efforts: resolve_acp_efforts(&config_options),
            config_options,
        };
    }

    pub(super) fn sync_config_options(&self, value: Option<&Value>) {
        let Some(options) = value.and_then(Value::as_array) else {
            return;
        };
        let mut config = self.session_config.borrow_mut();
        config.config_options = options.clone();
        config.models = resolve_acp_models(options, None);
        config.modes = resolve_acp_modes(options, None);
        config.efforts = resolve_acp_efforts(options);
    }

    /// `#handleSessionUpdate(notification)`.
    pub(super) fn handle_session_update(&self, notification: &Value) -> AgentResult<()> {
        if notification.is_null() {
            return Ok(());
        }
        let notified = notification.get("sessionId").and_then(Value::as_str);
        if self.session_id.borrow().is_none()
            && native_session_id(notification.get("sessionId")).is_some()
        {
            *self.session_id.borrow_mut() = notified.map(str::to_string);
        }
        if notified != self.session_id.borrow().as_deref() {
            return Ok(());
        }
        let update = notification.get("update");
        if let Some(replay) = self.history_replay.borrow_mut().as_mut() {
            replay.accept(notification);
        }
        match update
            .and_then(|u| u.get("sessionUpdate"))
            .and_then(Value::as_str)
        {
            Some("available_commands_update") => {
                let commands = array(update.and_then(|u| u.get("availableCommands")))
                    .iter()
                    .take(500)
                    .map(|command| {
                        json!({
                            "name": text(command.get("name"), 160).trim_start_matches('/').to_string(),
                            "description": text(command.get("description"), 1_000),
                            "argumentHint": text(command.get("input").and_then(|i| i.get("hint")), 500),
                            "source": self.event_source,
                        })
                    })
                    .filter(|command| command["name"].as_str().is_some_and(|n| !n.is_empty()))
                    .collect();
                *self.commands.borrow_mut() = commands;
                return Ok(());
            }
            Some("config_option_update") => {
                self.sync_config_options(update.and_then(|u| u.get("configOptions")));
                return Ok(());
            }
            Some("current_mode_update") => {
                let mode = text(update.and_then(|u| u.get("currentModeId")), 160);
                self.session_config.borrow_mut().modes.current_id =
                    (!mode.is_empty()).then_some(mode);
                return Ok(());
            }
            _ => {}
        }
        let Some(active) = self.active_turn.borrow().clone() else {
            return Ok(());
        };
        if let Some(inspector) = active.completion_inspector.as_ref()
            && inspector.observe(notification).is_err()
        {
            self.warn("ACP completion inspection ignored an invalid native update.");
        }
        let events = active.normalizer.borrow_mut().normalize(notification);
        for normalized in events {
            self.emit(normalized);
        }
        Ok(())
    }

    /// `#withSession(request, operation)`.
    pub(super) fn with_session(
        &self,
        request: &Value,
        operation: impl FnOnce() -> AgentResult<Value>,
    ) -> AgentResult<Value> {
        let name = self.display_name();
        let session = self.session();
        if session.is_none()
            || request.get("sessionId").and_then(Value::as_str) != session.as_deref()
        {
            return Err(AgentError::new(format!(
                "ACP file request does not belong to the active {name} session."
            )));
        }
        if self.history_replay.borrow().is_some() {
            return Err(AgentError::new(format!(
                "ACP file requests are unavailable while {name} history is loading."
            )));
        }
        operation()
    }

    /// `#environment(mode)`.
    pub(super) fn environment(&self, mode: &str) -> Vec<(String, String)> {
        let mut environment: Map<String, Value> =
            clean_environment(self.readiness.get("environment"));
        environment.insert(
            "PUPPYONE_AGENT_BACKEND".into(),
            Value::from(self.runtime_id()),
        );
        if let Some(overlay) = self.environment_overlay.as_ref() {
            let overlay = overlay(&environment, mode, &self.workspace_root, self.managed);
            for (key, value) in clean_environment(Some(&overlay)) {
                environment.insert(key, value);
            }
        }
        environment
            .into_iter()
            .filter_map(|(key, value)| value.as_str().map(|value| (key, value.to_string())))
            .collect()
    }

    /// `#nativeReferenceProfile()`.
    pub(super) fn native_reference_profile(&self) -> AcpReferenceProfile {
        let capabilities = self
            .client()
            .and_then(|c| c.agent_capabilities())
            .unwrap_or_else(|| json!({}));
        let prompt = capabilities.get("promptCapabilities");
        AcpReferenceProfile {
            image: prompt.and_then(|p| p.get("image")) == Some(&Value::Bool(true)),
            embedded_text: self.embedded_text
                && prompt.and_then(|p| p.get("embeddedContext")) == Some(&Value::Bool(true)),
        }
    }

    /// `#capabilities()`.
    pub(super) fn capabilities(&self) -> Value {
        let client = self.client();
        let native = client
            .as_ref()
            .and_then(AcpClient::agent_capabilities)
            .unwrap_or_else(|| json!({}));
        let session_capabilities = native.get("sessionCapabilities");
        let session_capability =
            |key: &str| js::truthy_opt(session_capabilities.and_then(|c| c.get(key)));
        let can_discover_history = session_capability("list");
        let can_open_history =
            native.get("loadSession") == Some(&Value::Bool(true)) || session_capability("resume");
        let prompt = native.get("promptCapabilities");
        let accepts_images = js::truthy_opt(prompt.and_then(|p| p.get("image")));
        let accepts_embedded_text =
            self.embedded_text && js::truthy_opt(prompt.and_then(|p| p.get("embeddedContext")));
        let mcp = native.get("mcpCapabilities");
        let protocol_version = client
            .as_ref()
            .and_then(AcpClient::protocol_version)
            .unwrap_or(1);
        let agent_version = client
            .as_ref()
            .and_then(AcpClient::agent_info)
            .and_then(|info| info.get("version").filter(|v| !v.is_null()).cloned())
            .or_else(|| {
                self.readiness
                    .get("version")
                    .filter(|v| !v.is_null())
                    .cloned()
            })
            .unwrap_or(Value::Null);
        let overrides = &self.capability_overrides;
        let override_inputs = overrides.get("referenceInputs");
        let section = |base: &Value, key: &str| -> Map<String, Value> {
            let mut merged = record(base.get(key)).clone();
            for (k, v) in record(override_inputs.and_then(|o| o.get(key))) {
                merged.insert(k.clone(), v.clone());
            }
            merged
        };
        let base_inputs = &BASE_ACP_CAPABILITIES["referenceInputs"];
        let base_attachments = &base_inputs["attachments"];
        let override_attachments = override_inputs.and_then(|o| o.get("attachments"));
        let attachment = |key: &str, accepted: bool| -> Value {
            let mut merged = record(base_attachments.get(key)).clone();
            for (k, v) in record(override_attachments.and_then(|o| o.get(key))) {
                merged.insert(k.clone(), v.clone());
            }
            merged.insert("accepted".into(), Value::Bool(accepted));
            Value::Object(merged)
        };
        let mut attachments = record(Some(base_attachments)).clone();
        for (k, v) in record(override_attachments) {
            attachments.insert(k.clone(), v.clone());
        }
        attachments.insert("image".into(), attachment("image", accepts_images));
        attachments.insert("text".into(), attachment("text", true));
        let mut reference_inputs = record(Some(base_inputs)).clone();
        for (k, v) in record(override_inputs) {
            reference_inputs.insert(k.clone(), v.clone());
        }
        reference_inputs.insert(
            "workspace".into(),
            Value::Object(section(base_inputs, "workspace")),
        );
        reference_inputs.insert("attachments".into(), Value::Object(attachments));
        reference_inputs.insert(
            "limits".into(),
            Value::Object(section(base_inputs, "limits")),
        );
        let mut extensions = Map::new();
        for (namespace, entries) in record(native.get("_meta")).iter().take(16) {
            for (name, version) in record(Some(entries)).iter().take(16) {
                if let Some(version) = js::finite_number(version) {
                    extensions.insert(format!("{namespace}.{name}"), js::number(version));
                }
            }
        }
        Obj::from(&BASE_ACP_CAPABILITIES)
            .set("resume", can_open_history)
            .set("fork", session_capability("fork"))
            .set("sessionHistory", can_discover_history || can_open_history)
            .set("structuredQuestions", !self.question_methods.is_empty())
            .set(
                "mcp",
                js::truthy_opt(mcp.and_then(|m| m.get("http"))) || js::truthy_opt(mcp.and_then(|m| m.get("sse"))),
            )
            .set("attachments", accepts_images || accepts_embedded_text)
            .set(
                "revision",
                format!(
                    "{}-acp:{protocol_version}:image{}:embedded{}",
                    self.runtime_id(),
                    u8::from(accepts_images),
                    u8::from(accepts_embedded_text)
                ),
            )
            .set(
                "protocol",
                json!({
                    "name": "acp",
                    "version": protocol_version,
                    "agentVersion": agent_version,
                    "extensions": extensions,
                }),
            )
            .spread(overrides)
            .set(
                "history",
                json!({
                    "discovery": if can_discover_history { "paged" } else { "unsupported" },
                    "exactOpen": if can_open_history { "supported" } else { "unsupported" },
                    "hydration": if native.get("loadSession") == Some(&Value::Bool(true)) { "push-replay" } else { "unsupported" },
                }),
            )
            .set(
                "recovery",
                json!({
                    "strategy": if can_open_history { "snapshot-reload" } else { "unsupported" },
                    "activeExecution": "outcome-unknown",
                    "atomicHandoff": false,
                }),
            )
            .set("referenceInputs", Value::Object(reference_inputs))
            .build()
    }

    /// `#inspection()`.
    pub(super) fn inspection(&self) -> Value {
        let name = self.display_name();
        let config = self.session_config.borrow().clone();
        let models = public_models(&config, &self.runtime_id());
        let selected_auth_method = self.client().and_then(|client| {
            self.authentication_method_selector
                .as_ref()
                .and_then(|selector| selector(&client.auth_methods()))
                .map(|id| text(Some(&Value::from(id)), 160))
                .filter(|id| !id.is_empty())
        });
        let requires_auth =
            self.authentication_method_id.is_some() || selected_auth_method.is_some();
        let account_ready = if requires_auth {
            self.authenticated_method_id.borrow().is_some()
        } else {
            !models.is_empty()
        };
        let account = Obj::new()
            .set(
                "account",
                if account_ready {
                    json!({ "type": self.account_type, "email": null, "planType": null })
                } else {
                    Value::Null
                },
            )
            .set("requiresOpenaiAuth", false)
            .set("requiresRuntimeSetup", !account_ready)
            .opt(
                "setupReason",
                (!account_ready).then_some("runtime-setup-required"),
            )
            .opt(
                "error",
                (!account_ready).then(|| format!("{name} has no authenticated model available.")),
            )
            .build();
        let version = self
            .readiness
            .get("version")
            .filter(|v| !v.is_null())
            .cloned()
            .or_else(|| {
                self.client()
                    .and_then(|c| c.agent_info())
                    .and_then(|info| info.get("version").filter(|v| !v.is_null()).cloned())
            })
            .unwrap_or(Value::Null);
        let source = self
            .readiness
            .get("source")
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or_else(|| {
                Value::from(if self.managed {
                    "bundled"
                } else {
                    "user-installed"
                })
            });
        json!({
            "account": account,
            "providers": public_providers(&models),
            "models": models,
            "modes": public_modes(&config),
            "commands": *self.commands.borrow(),
            "capabilities": self.capabilities(),
            "runtime": Obj::from(&self.runtime_descriptor)
                .set("version", version)
                .set("source", source)
                .set("compatibility", "acp-v1")
                .build(),
            "warnings": [],
        })
    }

    /// `#providerSession({ title, model, effort, mode })`.
    pub(super) fn provider_session(&self, title: &str, model: &Value, effort: &Value, mode: &Value) -> Value {
        let now = clock::now_iso();
        let config = self.session_config.borrow();
        let pick = |current: &Option<String>, fallback: &Value| {
            current
                .clone()
                .map_or_else(|| fallback.clone(), Value::from)
        };
        json!({
            "providerSessionId": self.session(),
            "title": title,
            "model": pick(&config.models.current_id, model),
            "effort": pick(&config.efforts.current_id, effort),
            "mode": pick(&config.modes.current_id, mode),
            "createdAt": now,
            "updatedAt": now,
        })
    }
}

pub(super) fn clean_environment(value: Option<&Value>) -> Map<String, Value> {
    record(value)
        .iter()
        .filter(|(_, entry)| entry.is_string())
        .map(|(key, entry)| (key.clone(), entry.clone()))
        .collect()
}

pub(super) fn required_id(value: Option<&Value>, label: &str) -> AgentResult<String> {
    native_session_id(value).ok_or_else(|| AgentError::new(format!("{label} is invalid.")))
}

/// `value ?? fallback` for an optional field.
pub(super) fn present<'a>(value: Option<&'a Value>, fallback: Option<&'a Value>) -> Option<&'a Value> {
    value.filter(|v| !v.is_null()).or(fallback)
}

pub(super) fn refusal_error_message(
    completion: Option<&Value>,
    response: &Value,
    display_name: &str,
) -> String {
    for candidate in [
        completion.and_then(|c| c.get("errorMessage")),
        completion.and_then(|c| c.get("message")),
        completion.and_then(|c| c.get("diagnostic")),
        response.get("error").filter(|e| e.is_string()),
        response.get("error").and_then(|e| e.get("message")),
    ] {
        let message = text(candidate, 1_000);
        if !message.is_empty() {
            return message;
        }
    }
    format!("{display_name} refused the request.")
}
