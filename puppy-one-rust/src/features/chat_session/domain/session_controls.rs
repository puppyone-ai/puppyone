//! `domain/agent-session-controls.ts`: a runtime's negotiated capability
//! surface projected into Renderer controls. Runtime identity never
//! participates: a new Harness gets the same controls as soon as its
//! adapter reports the corresponding normalized capabilities.
use crate::agent::contract::dto::{Capability, RuntimeInspection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentSessionControlId {
    Model,
    Effort,
    Mode,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct AgentSessionControlOption {
    pub value: String,
    pub label: String,
    pub description: Option<String>,
    pub keywords: Option<String>,
    /// The provider serving a model (who it is billed to), named only when
    /// the Agent's models come from more than one: the same model through
    /// two providers is two choices.
    pub provider: Option<String>,
    /// A model option's reasoning efforts (its `variants`); empty otherwise.
    pub efforts: Vec<String>,
    /// The model's default reasoning effort, when it supports reasoning.
    pub default_effort: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentSessionControl {
    pub id: AgentSessionControlId,
    pub value: Option<String>,
    pub options: Vec<AgentSessionControlOption>,
}

/// `AgentSessionControlSelection`.
#[derive(Clone, Copy, Debug, Default)]
pub struct AgentSessionControlSelection<'a> {
    pub selected_model: Option<&'a str>,
    pub selected_effort: Option<&'a str>,
    pub selected_mode: Option<&'a str>,
    /// The provider a conversation under way stays on: only its models are
    /// offered.
    pub locked_provider: Option<&'a str>,
}

fn non_empty(value: &str) -> Option<String> {
    (!value.is_empty()).then(|| value.to_string())
}

/// `deriveAgentSessionControls(inspection, selection)`.
pub fn derive_agent_session_controls(
    inspection: Option<&RuntimeInspection>,
    selection: AgentSessionControlSelection,
) -> Vec<AgentSessionControl> {
    let Some(inspection) = inspection.filter(|i| i.capabilities.is_some()) else {
        return Vec::new();
    };
    let models = &inspection.models;
    let mut controls = Vec::new();
    if inspection.capability(Capability::ModelSelection) && !models.is_empty() {
        // Agent → provider → model: an Agent whose models come from several
        // providers lists them provider by provider, in the order they come.
        let mut providers: Vec<&str> = Vec::new();
        for id in models.iter().filter_map(|m| m.provider_id.as_deref()) {
            if !providers.contains(&id) {
                providers.push(id);
            }
        }
        let grouped = providers.len() > 1;
        let locked = selection.locked_provider.filter(|p| providers.contains(p));
        let rank = |model: &crate::agent::contract::dto::Model| {
            model
                .provider_id
                .as_deref()
                .and_then(|id| providers.iter().position(|p| *p == id))
                .unwrap_or(providers.len())
        };
        let mut ordered: Vec<_> = models
            .iter()
            .filter(|m| locked.is_none_or(|p| m.provider_id.as_deref() == Some(p)))
            .collect();
        if grouped {
            ordered.sort_by_key(|m| rank(m));
        }
        controls.push(AgentSessionControl {
            id: AgentSessionControlId::Model,
            value: selection.selected_model.map(str::to_string),
            options: ordered
                .into_iter()
                .map(|model| {
                    let provider = grouped
                        .then(|| provider_name(inspection, model.provider_id.as_deref()))
                        .flatten();
                    AgentSessionControlOption {
                        value: model.model.clone(),
                        label: model.display_name.clone(),
                        description: non_empty(&model.description),
                        keywords: Some(format!(
                            "{} {} {} {}",
                            model.id,
                            model.model,
                            model.variants.as_deref().unwrap_or_default().join(" "),
                            provider.as_deref().unwrap_or_default(),
                        )),
                        provider,
                        default_effort: model
                            .default_variant
                            .clone()
                            .filter(|v| {
                                model
                                    .variants
                                    .as_deref()
                                    .unwrap_or(&[])
                                    .iter()
                                    .any(|o| o == v)
                            })
                            .or_else(|| model.variants.as_deref().and_then(|v| v.first().cloned())),
                        efforts: model.variants.clone().unwrap_or_default(),
                    }
                })
                .collect(),
        });
    }
    let selected_model = models
        .iter()
        .find(|model| selection.selected_model == Some(model.model.as_str()));
    if let Some(variants) = selected_model
        .and_then(|model| model.variants.as_ref())
        .filter(|v| !v.is_empty())
    {
        controls.push(AgentSessionControl {
            id: AgentSessionControlId::Effort,
            value: selection.selected_effort.map(str::to_string),
            options: variants
                .iter()
                .map(|effort| AgentSessionControlOption {
                    value: effort.clone(),
                    label: effort.clone(),
                    ..Default::default()
                })
                .collect(),
        });
    }
    if inspection.capability(Capability::ModeSelection)
        && let Some(modes) = inspection.modes.as_ref().filter(|m| !m.is_empty())
    {
        controls.push(AgentSessionControl {
            id: AgentSessionControlId::Mode,
            value: selection.selected_mode.map(str::to_string),
            options: modes
                .iter()
                .map(|mode| AgentSessionControlOption {
                    value: mode.id.clone(),
                    label: mode.display_name.clone(),
                    description: non_empty(&mode.description),
                    keywords: Some(format!("{} {}", mode.id, mode.display_name)),
                    provider: None,
                    efforts: Vec::new(),
                    default_effort: None,
                })
                .collect(),
        });
    }
    controls
}

/// A provider's name as its Agent reports it, else its id made readable
/// (`google-antigravity` → `Google Antigravity`).
fn provider_name(inspection: &RuntimeInspection, id: Option<&str>) -> Option<String> {
    let id = id.filter(|id| !id.is_empty())?;
    let reported = inspection
        .providers
        .as_deref()
        .unwrap_or_default()
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.display_name.trim())
        .filter(|name| !name.is_empty() && *name != id);
    Some(reported.map(str::to_owned).unwrap_or_else(|| {
        id.split(['-', '_'])
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut c = w.chars();
                c.next()
                    .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join(" ")
    }))
}

/// `resolveQuestion(resolution)`'s resolution payload shared between the
/// interactive question dock and session controllers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestionResolution {
    pub answers: Option<Vec<Vec<String>>>,
    pub rejected: Option<bool>,
}
