//! `runtimes/claude/claude-native-values.mjs`: bounded projections of the
//! Agent SDK's native catalog values.
use crate::agent::domain::agent_error::{AgentError, AgentResult};
use crate::agent::contract::js::{self, Obj};
use crate::agent::tooling::discovery::command_environment::EnvMap;
use crate::clock;
use crate::text;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

static SAFE_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9:._-]{1,256}$").expect("pattern"));
static SEPARATORS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[_-]+").expect("pattern"));
static WORD_START: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?-u:\b\w)").expect("pattern"));

const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// `bounded(value, limit)`.
pub fn bounded(value: Option<&Value>, limit: usize) -> String {
    value
        .and_then(Value::as_str)
        .map(|text| text::head16(text::trim(text), limit).to_string())
        .unwrap_or_default()
}

/// `safeId(value)`.
pub fn safe_id(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|id| SAFE_ID.is_match(id))
        .map(str::to_string)
}

/// `asArray(value)`.
pub fn as_array(value: Option<&Value>) -> &[Value] {
    value.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn non_empty(value: String) -> Option<String> {
    (!value.is_empty()).then_some(value)
}

/// `normalizeModels(value)`.
pub fn normalize_models(value: Option<&Value>) -> Vec<Value> {
    as_array(value)
        .iter()
        .take(100)
        .enumerate()
        .map(|(index, model)| {
            let variants: Vec<String> = as_array(model.get("supportedEffortLevels"))
                .iter()
                .filter_map(Value::as_str)
                .filter(|effort| EFFORTS.contains(effort))
                .map(str::to_string)
                .collect();
            let default_variant = if variants.iter().any(|v| v == "high") {
                Some("high".to_string())
            } else {
                variants.first().cloned()
            };
            let id = bounded(model.get("value"), 512);
            let provider = model_provider(&id);
            json!({
                "id": id,
                "model": id,
                "providerId": provider.id,
                "displayName": non_empty(bounded(model.get("displayName"), 300))
                    .filter(|name| *name != id)
                    .unwrap_or_else(|| provider.model_name(&bounded(model.get("value"), 300))),
                "description": bounded(model.get("description"), 2_000),
                "isDefault": index == 0,
                "variants": variants,
                "defaultVariant": default_variant,
            })
        })
        .filter(|model| model["id"].as_str().is_some_and(|id| !id.is_empty()))
        .collect()
}

/// Who serves a Claude Code model. Claude Code lists Anthropic's models
/// and whatever its settings add (`modelPicker.options`); a relay names the
/// models it serves from elsewhere with that source's prefix
/// (`AGY-Claude-Opus-5.5` is Antigravity's Claude Opus). The same model
/// from another provider is another choice, never one of Anthropic's.
struct ModelProvider {
    id: String,
    display_name: String,
    prefix: Option<usize>,
}

impl ModelProvider {
    /// The model's name without its provider's prefix, words spaced.
    fn model_name(&self, id: &str) -> String {
        match self.prefix {
            Some(len) => id[len..].replace(['-', '_'], " "),
            None => id.to_string(),
        }
    }
}

/// Prefixes relays give the models they serve, and the provider behind each.
const RELAY_PREFIXES: &[(&str, &str, &str)] = &[("AGY", "antigravity", "Antigravity")];

fn model_provider(id: &str) -> ModelProvider {
    let head = id.split_once('-').map(|(head, _)| head).unwrap_or_default();
    if (2..=6).contains(&head.len()) && head.chars().all(|c| c.is_ascii_uppercase()) {
        let (id, display_name) = RELAY_PREFIXES
            .iter()
            .find(|(prefix, ..)| *prefix == head)
            .map_or_else(
                || (head.to_ascii_lowercase(), head.to_string()),
                |(_, id, name)| ((*id).to_string(), (*name).to_string()),
            );
        return ModelProvider {
            id,
            display_name,
            prefix: Some(head.len() + 1),
        };
    }
    ModelProvider {
        id: "anthropic".into(),
        display_name: "Anthropic".into(),
        prefix: None,
    }
}

/// The providers behind `models` (normalized), in the order they first
/// come.
pub fn normalize_providers(models: &[Value]) -> Vec<Value> {
    let mut providers: Vec<Value> = Vec::new();
    for model in models {
        let id = model["providerId"].as_str().unwrap_or_default();
        match providers.iter_mut().find(|p| p["id"] == id) {
            Some(provider) => {
                provider["modelCount"] = json!(provider["modelCount"].as_u64().unwrap_or(0) + 1);
            }
            None => providers.push(json!({
                "id": id,
                "displayName": model_provider(model["model"].as_str().unwrap_or_default()).display_name,
                "defaultModel": model["model"],
                "modelCount": 1,
            })),
        }
    }
    providers
}

/// `compatibleClaudeEffort(model, requested)`.
pub fn compatible_claude_effort(
    model: Option<&Value>,
    requested: Option<&str>,
) -> AgentResult<Option<String>> {
    let Some(requested) = requested.filter(|r| !r.is_empty()) else {
        return Ok(model
            .and_then(|m| m.get("defaultVariant"))
            .and_then(Value::as_str)
            .map(str::to_string));
    };
    let supported = model
        .and_then(|m| m.get("variants"))
        .and_then(Value::as_array)
        .is_some_and(|variants| variants.iter().any(|v| v.as_str() == Some(requested)));
    if supported {
        return Ok(Some(requested.to_string()));
    }
    Err(AgentError::new(
        "The selected Claude Code reasoning effort is no longer available for this model.",
    ))
}

/// `normalizeCommands(value)`.
pub fn normalize_commands(value: Option<&Value>) -> Vec<Value> {
    as_array(value)
        .iter()
        .take(500)
        .map(|command| {
            json!({
                "name": bounded(command.get("name"), 160),
                "description": bounded(command.get("description"), 1_000),
                "argumentHint": bounded(command.get("argumentHint"), 500),
                "source": "claude-code",
            })
        })
        .filter(|command| command["name"].as_str().is_some_and(|n| !n.is_empty()))
        .collect()
}

/// `normalizeAccount(value, models, environment)`: Claude subscription
/// OAuth is never product credentials.
pub fn normalize_account(value: Option<&Value>, models: &[Value], environment: &EnvMap) -> Value {
    let empty = Value::Null;
    let account = value.filter(|v| v.is_object()).unwrap_or(&empty);
    let field = |key: &str| js::truthy_opt(account.get(key));
    // Claude Code owns credential selection and billing. Its SDK reports the
    // effective credential source without exposing the credential here.
    let has_native_credential = ["tokenSource", "apiKeySource"].iter().any(|key| {
        let source = bounded(account.get(*key), 160).to_lowercase();
        !source.is_empty() && source != "none"
    });
    let has_api_key = environment
        .get("ANTHROPIC_API_KEY")
        .is_some_and(|key| !key.is_empty());
    let supported_cloud = field("apiProvider")
        && account.get("apiProvider").and_then(Value::as_str) != Some("firstParty");
    let authenticated = has_native_credential || has_api_key || supported_cloud;
    let mut result = Obj::new()
        .set(
            "account",
            if authenticated {
                json!({
                    "type": non_empty(bounded(account.get("apiProvider"), 80))
                        .unwrap_or_else(|| "claude-code".into()),
                    "email": non_empty(bounded(account.get("email"), 300)),
                    "planType": non_empty(bounded(account.get("subscriptionType"), 160)),
                })
            } else {
                Value::Null
            },
        )
        .set("requiresOpenaiAuth", false)
        .set("requiresRuntimeSetup", !authenticated);
    if !authenticated {
        let error = if !models.is_empty() {
            "Sign in to Claude Code or configure an Anthropic API key or a supported cloud provider, then refresh."
        } else {
            "Claude Code authentication and model access are unavailable."
        };
        result = result
            .set("setupReason", "runtime-setup-required")
            .set("error", error);
    }
    result.build()
}

/// `cleanEnvironment(value)`: string entries only.
pub fn clean_environment(value: &Value) -> EnvMap {
    value
        .as_object()
        .map(|map| {
            map.iter()
                .filter_map(|(key, entry)| entry.as_str().map(|v| (key.clone(), v.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

/// `humanize(value)`.
pub fn humanize(value: &str) -> String {
    let normalized = SEPARATORS
        .replace_all(&bounded(Some(&Value::from(value)), 160), " ")
        .into_owned();
    if normalized.is_empty() {
        return "tool".into();
    }
    WORD_START
        .replace_all(&normalized, |captures: &regex::Captures| {
            captures[0].to_uppercase()
        })
        .into_owned()
}

/// `normalizeDate(value)`: an ISO timestamp, now when invalid.
pub fn normalize_date(value: Option<&Value>) -> String {
    let milliseconds = match value {
        Some(Value::Number(number)) => number.as_f64().filter(|n| n.is_finite()).map(|n| n as i64),
        Some(Value::String(text)) if !text.is_empty() => clock::date_parse(text),
        _ => Some(clock::now_ms()),
    };
    milliseconds.map_or_else(clock::now_iso, clock::iso_string)
}
