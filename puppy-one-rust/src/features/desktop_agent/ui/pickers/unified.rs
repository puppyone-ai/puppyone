//! The open conversation's session trigger and menu: the shared
//! [`super::session_menu`] without the Agent rail (a conversation keeps its
//! Agent to the end), its models and reasoning under the Agent's name. A
//! choice leaves as [`PickerEvent::Select`].
use super::session_menu::{SessionMenu, session_trigger, trigger_summary};
use super::{PickerEvent, SessionPickers};
use crate::features::desktop_agent::domain::agent_session_controls::AgentSessionControl;
use crate::localization::t;
use crate::ui::components::PopoverMenu;
use gpui::{prelude::*, *};
use std::rc::Rc;

impl SessionPickers {
    /// The composer's `[mark] Model  Effort ⌄` trigger and the session menu
    /// it opens (below it when the composer sits high, above otherwise).
    pub fn unified_picker(
        &self,
        controls: &[AgentSessionControl],
        runtime_label: &str,
        icon_key: Option<&str>,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fallback = if runtime_label.is_empty() {
            t("agent.model.placeholder").to_owned()
        } else {
            runtime_label.to_owned()
        };
        let summary = trigger_summary(controls, &fallback);
        let open = self.open.is_some();
        let selector = SharedString::from(format!("agent-unified-picker:{}", summary.0));
        let trigger = session_trigger(
            "agent-unified-picker-trigger",
            selector,
            icon_key,
            summary,
            open,
            disabled,
            cx,
        );
        let toggle = cx.weak_entity();
        let host = cx.weak_entity();
        let controls = controls.to_vec();
        let query = self.query.clone();
        // A conversation keeps its Agent to the end: no rail, its name over
        // the models.
        let caption: Option<SharedString> =
            (!runtime_label.is_empty()).then(|| runtime_label.to_owned().into());
        PopoverMenu::new("agent-unified-popover-menu")
            // The trigger sits beside send at the composer's right edge, so
            // the menu hangs from the trigger's right edge.
            .anchor(if self.anchor_below {
                Anchor::TopRight
            } else {
                Anchor::BottomRight
            })
            .open(open)
            .on_open_change(move |opened, _, cx| {
                let _ = toggle.update(cx, |s, cx| {
                    if *opened {
                        s.open = Some(crate::features::desktop_agent::AgentSessionControlId::Model);
                        cx.notify();
                    } else {
                        s.close(cx);
                    }
                });
            })
            .trigger(trigger)
            .menu(move |menu, _, cx| {
                SessionMenu {
                    prefix: "agent-unified",
                    agents: Vec::new(),
                    current_agent: None,
                    on_agent: None,
                    models_caption: caption.clone(),
                    controls,
                    loading: false,
                    query: Some(query),
                    show_mode: true,
                    on_control: Rc::new(move |id, value, _, cx| {
                        let _ = host.update(cx, |_, cx| cx.emit(PickerEvent::Select { id, value }));
                    }),
                    disabled,
                    notice: None,
                }
                .build(menu, cx)
            })
            .into_any_element()
    }
}
