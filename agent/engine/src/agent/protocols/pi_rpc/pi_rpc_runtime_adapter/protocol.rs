//! Pi RPC internal event/UI routing and native model/capability normalization.
use super::*;

impl Inner {
    pub(super) fn emit(&self, event: Value) {
        (self.on_event)(event);
    }

    pub(super) fn client(&self) -> Option<Rc<dyn PiClient>> {
        self.client.borrow().clone()
    }

    pub(super) fn session(&self) -> Option<String> {
        self.session_id.borrow().clone()
    }

    pub(super) fn assert_usable(&self) -> AgentResult<()> {
        if self.disposed.get() {
            return Err(AgentError::new(format!(
                "{} RPC adapter is closed.",
                self.runtime_label
            )));
        }
        Ok(())
    }

    pub(super) fn assert_connected(&self) -> AgentResult<Rc<dyn PiClient>> {
        self.assert_usable()?;
        match self.client() {
            Some(client) if !client.closed() && self.session().is_some() => Ok(client),
            _ => Err(AgentError::new(format!(
                "{} RPC session is not connected.",
                self.runtime_label
            ))),
        }
    }

    pub(super) fn active(&self) -> Option<ActiveState> {
        self.active_state.borrow().clone()
    }

    pub(super) fn is_active(&self, state: &ActiveState) -> bool {
        self.active()
            .is_some_and(|active| Rc::ptr_eq(&active, state))
    }

    pub(super) fn active_turn_id(&self) -> Option<String> {
        self.active()
            .and_then(|state| state.borrow().turn_id.clone())
    }

    pub(super) fn remember_session_state(&self, state: &Value) -> AgentResult<()> {
        let Some(id) = state
            .get("sessionId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            return Err(AgentError::new(format!(
                "{} RPC did not return a native session id.",
                self.runtime_label
            )));
        };
        *self.session_state.borrow_mut() = Some(state.clone());
        *self.session_id.borrow_mut() = Some(id.to_string());
        Ok(())
    }

    pub(super) fn respond_ui(&self, message: Value) {
        if let Some(client) = self.client() {
            let _ = client.respond_extension_ui(message);
        }
    }

    /// `#acceptTurn(state, model, effort)`.
    pub(super) fn accept_turn(&self, state: &ActiveState, model: Value, effort: Value) {
        if self.disposed.get() || state.borrow().start_accepted || !self.is_active(state) {
            return;
        }
        let (turn_id, client_user_message_id) = {
            let mut state = state.borrow_mut();
            state.start_accepted = true;
            (state.turn_id.clone(), state.client_user_message_id.clone())
        };
        self.emit(json!({
            "type": "turn.started",
            "providerSessionId": self.session(),
            "turnId": turn_id,
            "payload": {
                "status": "running",
                "model": model,
                "effort": effort,
                "clientUserMessageId": client_user_message_id,
            },
        }));
    }

    /// `#handleRpcEvent(message)`.
    pub(super) fn handle_rpc_event(&self, message: &Value) {
        let kind = message.get("type").and_then(Value::as_str);
        if kind == Some("extension_ui_request") {
            self.handle_extension_ui(message);
            return;
        }
        let active = self.active();
        if active.is_none() && is_turn_scoped_pi_event(kind) {
            return;
        }
        let state = active.unwrap_or_else(|| {
            Rc::new(RefCell::new(PiEventState::new(
                None,
                self.session().as_deref(),
                &self.runtime_namespace,
                &self.runtime_label,
            )))
        });
        // A single prompt owns this stream; a native agent_start confirms
        // acceptance even when its command receipt is delayed. Preflight UI
        // alone does not.
        if kind == Some("agent_start") && self.is_active(&state) {
            self.accept_turn(&state, Value::Null, Value::Null);
        }
        let normalized = normalize_pi_rpc_event(message, &mut state.borrow_mut());
        let terminal = normalized.iter().any(|event| {
            matches!(
                event["type"].as_str(),
                Some("turn.completed" | "turn.failed" | "turn.interrupted")
            )
        });
        for event in normalized {
            self.emit(event);
        }
        if terminal {
            drop(self.persistence_reporter.confirm());
            if self.is_active(&state) {
                *self.active_state.borrow_mut() = None;
            }
        }
    }

    /// `#handleExtensionUi(message)`.
    pub(super) fn handle_extension_ui(&self, message: &Value) {
        if let Some(approval) = self
            .approval_request_parser
            .as_ref()
            .and_then(|parse| parse(message))
        {
            self.handle_approval_request(message, &approval);
            return;
        }
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        if !dialog_method(method) {
            self.handle_extension_notice(message);
            return;
        }
        let rpc_id = js::to_js_string(message.get("id"));
        let Some(turn_id) = self.active_turn_id() else {
            self.respond_ui(
                json!({ "type": "extension_ui_response", "id": rpc_id, "cancelled": true }),
            );
            return;
        };
        let request_id = format!("{}:question:{}", self.runtime_namespace, uuid());
        let item_id = format!(
            "{}:extension-ui:{}",
            self.runtime_namespace,
            safe_id(message.get("id")).unwrap_or_else(uuid)
        );
        let question = pi_question(message, &self.runtime_label);
        self.pending_questions.borrow_mut().push(PendingQuestion {
            request_id: request_id.clone(),
            rpc_id,
            method: method.to_string(),
            turn_id: turn_id.clone(),
            item_id: item_id.clone(),
        });
        self.emit(json!({
            "type": "question.requested",
            "providerSessionId": self.session(),
            "turnId": turn_id,
            "itemId": item_id,
            "payload": { "requestId": request_id, "questions": [question] },
        }));
    }

    pub(super) fn handle_approval_request(&self, message: &Value, approval: &Value) {
        let rpc_id = js::to_js_string(message.get("id"));
        let Some(turn_id) = self.active_turn_id() else {
            self.respond_ui(
                json!({ "type": "extension_ui_response", "id": rpc_id, "cancelled": true }),
            );
            return;
        };
        let scope_key = approval
            .get("scopeKey")
            .and_then(Value::as_str)
            .map(str::to_string);
        if let Some(scope) = scope_key.as_ref()
            && self.session_approval_scopes.borrow().contains(scope)
        {
            self.respond_ui(
                json!({ "type": "extension_ui_response", "id": rpc_id, "confirmed": true }),
            );
            return;
        }
        let request_id = format!("{}:approval:{}", self.runtime_namespace, uuid());
        let item_id = safe_id(approval.get("itemId")).unwrap_or_else(|| {
            format!(
                "{}:extension-ui:{}",
                self.runtime_namespace,
                safe_id(message.get("id")).unwrap_or_else(uuid)
            )
        });
        let available_decisions: Vec<&'static str> =
            if approval.get("allowSession") == Some(&Value::Bool(false)) {
                vec!["accept", "decline", "cancel"]
            } else {
                vec!["accept", "acceptForSession", "decline", "cancel"]
            };
        self.pending_approvals.borrow_mut().push(PendingApproval {
            request_id: request_id.clone(),
            rpc_id,
            turn_id: turn_id.clone(),
            scope_key,
            available_decisions: available_decisions.clone(),
        });
        let text = |key: &str, limit: usize| non_empty(bounded(approval.get(key), limit));
        let kind = approval
            .get("kind")
            .and_then(Value::as_str)
            .filter(|kind| matches!(*kind, "command" | "file-change"))
            .unwrap_or("tool");
        let payload = json!({
            "requestId": request_id,
            "title": text("title", 300).unwrap_or_else(|| "Approval required".into()),
            "description": text("description", 2_000),
            "reason": text("reason", 2_000),
            "kind": kind,
            "toolName": text("toolName", 160),
            "command": text("command", 8_192),
            "arguments": approval.get("arguments").filter(|a| a.is_object()).cloned().unwrap_or_else(|| json!({})),
            "availableDecisions": available_decisions,
        });
        self.emit(json!({
            "type": "approval.requested",
            "providerSessionId": self.session(),
            "turnId": turn_id,
            "itemId": item_id,
            "payload": bound_renderer_value(&redact_secrets(&payload)),
        }));
    }

    pub(super) fn handle_extension_notice(&self, message: &Value) {
        let method = message.get("method").and_then(Value::as_str);
        if method == Some("setTitle")
            && let Some(title) = message.get("title").and_then(Value::as_str)
        {
            self.emit(json!({
                "type": "session.updated",
                "providerSessionId": self.session(),
                "payload": { "title": text::head16(title, 200) },
            }));
            return;
        }
        if method == Some("notify") {
            let fallback = format!("{} extension notification", self.runtime_label);
            let raw = message
                .get("message")
                .filter(|m| js::truthy(m))
                .map(|m| js::to_js_string(Some(m)))
                .unwrap_or_else(|| fallback.clone());
            let text = text::head16(raw.trim(), 4_000).to_string();
            let text = if text.is_empty() { fallback } else { text };
            let severity = message
                .get("notifyType")
                .and_then(Value::as_str)
                .filter(|severity| matches!(*severity, "warning" | "error"))
                .unwrap_or("info");
            self.emit(json!({
                "type": "provider.notification",
                "providerSessionId": self.session(),
                "turnId": self.active_turn_id(),
                "itemId": format!("{}:extension:{}", self.runtime_namespace, safe_id(message.get("id")).unwrap_or_else(uuid)),
                "payload": {
                    "message": redact_secret_text(&text),
                    "source": format!("{} extension", self.runtime_label),
                    "severity": severity,
                },
            }));
        }
    }
}

pub(super) fn dialog_method(value: &str) -> bool {
    matches!(value, "select" | "confirm" | "input" | "editor")
}

pub(super) fn is_turn_scoped_pi_event(value: Option<&str>) -> bool {
    matches!(
        value,
        Some(
            "agent_start"
                | "agent_end"
                | "agent_settled"
                | "turn_start"
                | "turn_end"
                | "message_start"
                | "message_update"
                | "message_end"
                | "tool_execution_start"
                | "tool_execution_update"
                | "tool_execution_end"
                | "auto_retry_start"
                | "auto_retry_end"
        )
    )
}

pub(super) fn pi_question(message: &Value, runtime_label: &str) -> Value {
    let title_or_message = message
        .get("title")
        .filter(|t| js::truthy(t))
        .or_else(|| message.get("message"));
    let question = non_empty(bounded(title_or_message, 4_000))
        .unwrap_or_else(|| format!("{runtime_label} needs additional input."));
    let header = || {
        non_empty(bounded(message.get("title"), 80))
            .unwrap_or_else(|| format!("{runtime_label} extension"))
    };
    match message.get("method").and_then(Value::as_str) {
        Some("select") => {
            let options: Vec<Value> = message
                .get("options")
                .and_then(Value::as_array)
                .map(|options| {
                    options
                        .iter()
                        .take(20)
                        .map(|option| json!({ "label": bounded(Some(option), 120), "description": "" }))
                        .filter(|option| option["label"].as_str().is_some_and(|l| !l.is_empty()))
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "header": format!("{runtime_label} extension"),
                "question": question,
                "multiple": false,
                "custom": false,
                "options": options,
            })
        }
        Some("confirm") => json!({
            "header": header(),
            "question": non_empty(bounded(message.get("message"), 4_000)).unwrap_or(question),
            "multiple": false,
            "custom": false,
            "options": [{ "label": "Yes", "description": "" }, { "label": "No", "description": "" }],
        }),
        _ => json!({
            "header": header(),
            "question": question,
            "multiple": false,
            "custom": true,
            "options": [],
        }),
    }
}

pub(super) fn humanize(value: &str) -> String {
    bounded_str(value, 160)
        .split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn qualified_model(value: Option<&Value>) -> Option<String> {
    let value = value?;
    let provider = bounded(value.get("provider"), 160);
    let model = bounded(value.get("id"), 300);
    (!provider.is_empty() && !model.is_empty()).then(|| format!("{provider}/{model}"))
}

pub(super) fn is_reasoning_level(value: &str) -> bool {
    matches!(
        value,
        "off" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
    )
}

pub(super) fn reasoning_levels(model: &Value, current_levels: &[Value]) -> Vec<String> {
    let mut advertised: Vec<String> = Vec::new();
    for level in current_levels
        .iter()
        .filter_map(Value::as_str)
        .filter(|l| is_reasoning_level(l))
    {
        if !advertised.iter().any(|existing| existing == level) {
            advertised.push(level.to_string());
        }
    }
    if !advertised.is_empty() {
        return advertised;
    }
    let mut levels: Vec<String> = PI_REASONING_LEVELS.iter().map(|l| l.to_string()).collect();
    let map = model.get("thinkingLevelMap").and_then(Value::as_object);
    if map.is_some_and(|m| m.contains_key("xhigh")) {
        levels.push("xhigh".into());
    }
    if map.is_some_and(|m| m.contains_key("max")) {
        levels.push("max".into());
    }
    levels
}

/// `normalizePiModels(value, state, currentLevels, runtimeLabel)`.
pub fn normalize_pi_models(
    value: Option<&Value>,
    state: &Value,
    current_levels: &[Value],
    runtime_label: &str,
) -> Vec<Value> {
    let current = qualified_model(state.get("model"));
    value
        .and_then(Value::as_array)
        .map(|models| models.iter().take(100).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|model| {
            let provider_id = bounded(model.get("provider"), 160);
            let model_id = bounded(model.get("id"), 300);
            if provider_id.is_empty() || model_id.is_empty() {
                return None;
            }
            let qualified = format!("{provider_id}/{model_id}");
            let is_current = Some(&qualified) == current.as_ref();
            let variants = if model.get("reasoning") == Some(&Value::Bool(true)) {
                reasoning_levels(model, if is_current { current_levels } else { &[] })
            } else {
                Vec::new()
            };
            let current_effort = is_current.then(|| bounded(state.get("thinkingLevel"), 40));
            let default_variant = match current_effort {
                Some(effort) if variants.contains(&effort) => Some(effort),
                _ if variants.iter().any(|v| v == "medium") => Some("medium".to_string()),
                _ => variants.first().cloned(),
            };
            let context = js::to_number(model.get("contextWindow"));
            let description = if context > 0.0 {
                format!("{provider_id} · {}K context", (context / 1_000.0).round() as i64)
            } else {
                format!("{provider_id} · {runtime_label} model")
            };
            Some(json!({
                "id": qualified,
                "model": qualified,
                "modelId": model_id,
                "providerId": provider_id,
                "displayName": non_empty(bounded(model.get("name"), 300)).unwrap_or_else(|| model_id.clone()),
                "description": description,
                "isDefault": is_current,
                "variants": variants,
                "defaultVariant": default_variant,
            }))
        })
        .collect()
}

pub(super) fn normalize_pi_providers(models: &[Value], source: &str) -> Vec<Value> {
    let mut groups: Vec<(String, Vec<&Value>)> = Vec::new();
    for model in models {
        let id = model["providerId"].as_str().unwrap_or("").to_string();
        match groups.iter_mut().find(|(group, _)| *group == id) {
            Some((_, entries)) => entries.push(model),
            None => groups.push((id, vec![model])),
        }
    }
    groups
        .into_iter()
        .map(|(id, entries)| {
            let default_model = entries
                .iter()
                .find(|model| model["isDefault"] == true)
                .or(entries.first())
                .map(|model| model["model"].clone())
                .unwrap_or(Value::Null);
            json!({
                "id": id,
                "displayName": humanize(&id),
                "source": source,
                "defaultModel": default_model,
                "modelCount": entries.len(),
            })
        })
        .collect()
}

pub(super) fn normalize_pi_commands(value: Option<&Value>, source: &str) -> Vec<Value> {
    value
        .and_then(Value::as_array)
        .map(|commands| {
            commands
                .iter()
                .take(500)
                .map(|command| {
                    json!({
                        "name": bounded(command.get("name"), 160),
                        "description": bounded(command.get("description"), 1_000),
                        "source": non_empty(bounded(command.get("source"), 80)).unwrap_or_else(|| source.to_string()),
                    })
                })
                .filter(|command| command["name"].as_str().is_some_and(|n| !n.is_empty()))
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn pi_account_state(
    models: &[Value],
    providers: &[Value],
    account_type: &str,
    setup_message: &str,
) -> Value {
    if models.is_empty() {
        return json!({
            "account": null,
            "requiresOpenaiAuth": false,
            "requiresRuntimeSetup": true,
            "setupReason": "runtime-setup-required",
            "error": setup_message,
        });
    }
    let plan = providers
        .iter()
        .filter_map(|provider| provider["displayName"].as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let plan = text::head16(&plan, 300).to_string();
    json!({
        "account": {
            "type": account_type,
            "email": null,
            "planType": if plan.is_empty() { Value::Null } else { Value::from(plan) },
        },
        "requiresOpenaiAuth": false,
        "requiresRuntimeSetup": false,
    })
}

pub(super) fn pi_capabilities_for_runtime(
    version: Option<&Value>,
    capabilities: &Value,
    namespace: &str,
) -> Value {
    let agent_version = non_empty(bounded(version, 80));
    let revision = format!(
        "{}:{namespace}:{}",
        js::to_js_string(capabilities.get("revision")),
        agent_version.as_deref().unwrap_or("unknown")
    );
    Obj::from(capabilities)
        .set("revision", revision)
        .set(
            "protocol",
            js::with(
                capabilities.get("protocol").unwrap_or(&json!({})),
                "agentVersion",
                agent_version,
            ),
        )
        .build()
}

pub(super) fn provider_session(state: &Value, runtime_label: &str) -> Value {
    json!({
        "providerSessionId": state["sessionId"],
        "title": non_empty(bounded(state.get("sessionName"), 200)).unwrap_or_else(|| format!("{runtime_label} session")),
        "model": qualified_model(state.get("model")),
        "effort": non_empty(bounded(state.get("thinkingLevel"), 40)),
        "updatedAt": clock::now_iso(),
    })
}

pub(super) fn parse_model(value: &str, runtime_label: &str) -> AgentResult<(String, String)> {
    let input = bounded_str(value, 512);
    match input.find('/') {
        Some(separator) if separator > 0 && separator < input.len() - 1 => Ok((
            input[..separator].to_string(),
            input[separator + 1..].to_string(),
        )),
        _ => Err(AgentError::new(format!(
            "{runtime_label} model selection is invalid."
        ))),
    }
}
