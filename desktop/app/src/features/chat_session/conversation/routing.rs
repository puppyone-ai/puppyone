//! The person's routing: their preferred Agent and route (model, effort,
//! mode) applied to a new session of a machine that reports its Agent state,
//! and what they pick in the session's pickers remembered as the next
//! preference. On any other machine a pick only sets the session's
//! controls.
use super::{UnifiedChatConversation, UnifiedChatEvent};
use crate::agent::contract::dto::Model;
use crate::features::chat_session::{AgentSessionControlId, pending_preferences};
use crate::features::settings::{AgentRoutePatch, AgentRoutePreference};
use gpui::Context;

impl UnifiedChatConversation {
    /// The person picked `value` for the session control `id`.
    pub(in crate::features::chat_session) fn select_session_control(
        &mut self,
        id: AgentSessionControlId,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let requires_new = id == AgentSessionControlId::Model
            && self
                .agent_state()
                .is_some_and(|s| s.requires_new_model_connection_session(Some(&value)));
        if requires_new {
            self.setup.pending_connection_model = Some(value);
            self.refresh_views();
            cx.notify();
            return;
        }
        if !self.reports_agent_state() {
            let ctrl = &self.session;
            match id {
                AgentSessionControlId::Model => ctrl.set_controls(Some(value), None, None),
                AgentSessionControlId::Effort => ctrl.set_controls(None, Some(value), None),
                AgentSessionControlId::Mode => ctrl.set_controls(None, None, Some(value)),
            }
            cx.notify();
            return;
        }
        self.select_routed_control(id, value, cx);
    }

    /// Applies the person's preferred route to a session not started yet,
    /// and remembers the route the session settled on.
    pub(in crate::features::chat_session) fn apply_routing_preferences(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if !self.setup.command_target {
            return;
        }
        let Some(state) = self.agent_state() else {
            return;
        };
        let routing = self.setup.routing.clone();
        let runtime = self.runtime_view(&state);
        let pending = pending_preferences(&state, &runtime.runtime_models, &routing);
        let preferred_runtime = routing.preferred_runtime_id.clone();
        if state.initialized {
            match state.selected_runtime_id.as_deref() {
                Some(selected) if Some(selected) != preferred_runtime.as_deref() => {
                    cx.emit(UnifiedChatEvent::PreferredRuntime(Some(
                        selected.to_string(),
                    )));
                }
                None if preferred_runtime.is_some() => {
                    let registered = state.inspection.as_ref().is_some_and(|i| {
                        i.runtime_entries().iter().any(|entry| {
                            preferred_runtime.as_deref() == Some(entry.descriptor.id.as_str())
                        })
                    });
                    if state.inspection.is_some() && !registered {
                        cx.emit(UnifiedChatEvent::PreferredRuntime(None));
                    }
                }
                _ => {}
            }
        }
        // A route that landed may be asked for again later.
        let sent = &mut self.setup.sent_route;
        if sent.0.is_some() && sent.0 == state.selected_model {
            sent.0 = None;
        }
        if sent.1.is_some() && sent.1 == state.selected_effort {
            sent.1 = None;
        }
        if sent.2.is_some() && sent.2 == state.selected_mode {
            sent.2 = None;
        }
        let sent = sent.clone();
        if pending.model
            && let Some(model) = pending.preferred_model_id.clone()
            && sent.0.as_ref() != Some(&model)
        {
            self.session.set_controls(Some(model.clone()), None, None);
            self.setup.sent_route.0 = Some(model);
        }
        if pending.mode
            && let Some(mode) = routing.preferred_route.mode.clone()
            && sent.2.as_ref() != Some(&mode)
        {
            self.session.set_controls(None, None, Some(mode.clone()));
            self.setup.sent_route.2 = Some(mode);
        }
        if pending.effort
            && let Some(effort) = pending.preferred_effort.clone()
            && sent.1.as_ref() != Some(&effort)
        {
            self.session.set_controls(None, Some(effort.clone()), None);
            self.setup.sent_route.1 = Some(effort);
        }
        // Creative drafts remember explicit choices, not defaults observed
        // while a different Agent's models or saved session are loading.
        if !self.creative
            && state.initialized
            && state.selected_runtime_id.is_some()
            && state.selected_runtime_id == preferred_runtime
            && pending.ready()
        {
            let current = &routing.preferred_route;
            let next = AgentRoutePreference {
                provider_id: state.selected_provider_id.clone(),
                model_id: state.selected_model.clone(),
                effort: state.selected_effort.clone(),
                mode: state.selected_mode.clone(),
                variant: current.variant.clone(),
            };
            if current != &next {
                cx.emit(UnifiedChatEvent::PreferredRoute(AgentRoutePatch {
                    provider_id: Some(next.provider_id),
                    model_id: Some(next.model_id),
                    effort: Some(next.effort),
                    mode: Some(next.mode),
                    variant: None,
                }));
            }
        }
    }

    fn select_routed_control(
        &mut self,
        id: AgentSessionControlId,
        value: String,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = self.agent_state() else {
            return;
        };
        let preferred = self.setup.routing.preferred_route.clone();
        let route = match id {
            AgentSessionControlId::Model => {
                self.session.set_controls(Some(value.clone()), None, None);
                self.setup.sent_route.0 = Some(value.clone());
                let runtime = self.runtime_view(&state);
                let selected = runtime.runtime_models.iter().find(|m| m.model == value);
                let variants = |model: Option<&Model>| -> Vec<String> {
                    model.and_then(|m| m.variants.clone()).unwrap_or_default()
                };
                let offered = variants(selected);
                let effort = if state.selected_model.as_deref() == Some(value.as_str())
                    && state
                        .selected_effort
                        .as_ref()
                        .is_some_and(|e| offered.contains(e))
                {
                    state.selected_effort.clone()
                } else {
                    selected
                        .and_then(|m| m.default_variant.clone())
                        .or_else(|| offered.first().cloned())
                };
                AgentRoutePreference {
                    provider_id: selected.and_then(|m| m.provider_id.clone()),
                    model_id: Some(value),
                    variant: None,
                    effort,
                    ..preferred
                }
            }
            AgentSessionControlId::Effort => {
                self.session.set_controls(None, Some(value.clone()), None);
                self.setup.sent_route.1 = Some(value.clone());
                AgentRoutePreference {
                    provider_id: state.selected_provider_id.clone(),
                    model_id: state.selected_model.clone(),
                    variant: None,
                    effort: Some(value),
                    ..preferred
                }
            }
            AgentSessionControlId::Mode => {
                self.session.set_controls(None, None, Some(value.clone()));
                self.setup.sent_route.2 = Some(value.clone());
                AgentRoutePreference {
                    provider_id: state.selected_provider_id.clone(),
                    model_id: state.selected_model.clone(),
                    effort: state.selected_effort.clone(),
                    mode: Some(value),
                    ..preferred
                }
            }
        };
        // A controller wake can beat the enclosing window's preference
        // subscription. Never reapply the old model over the person's pick.
        self.setup.routing.preferred_route = route.clone();
        cx.emit(UnifiedChatEvent::PreferredRoute(
            AgentRoutePatch::replacing(&route),
        ));
    }
}
