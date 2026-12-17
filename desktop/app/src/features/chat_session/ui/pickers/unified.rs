//! The open conversation's session trigger and menu: the shared
//! [`super::session_menu`]. Model and reasoning choices leave as
//! [`PickerEvent::Select`]. An optional Agent rail belongs to the host.
use super::session_menu::{SessionMenu, session_trigger, trigger_summary};
use super::{PickerEvent, SessionPickers};
use crate::features::chat_session::domain::session_controls::AgentSessionControl;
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
        skin: std::sync::Arc<crate::features::ui_templates::Skin>,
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
        let rail = self.rail.clone();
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
                        s.open = Some(crate::features::chat_session::AgentSessionControlId::Model);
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
                    agents: rail.agents,
                    current_agent: rail.current,
                    on_agent: rail.choose,
                    controls,
                    loading: false,
                    on_control: Rc::new(move |id, value, _, cx| {
                        let _ = host.update(cx, |_, cx| cx.emit(PickerEvent::Select { id, value }));
                    }),
                    disabled,
                    notice: None,
                    installable: Vec::new(),
                    footnote: None,
                }
                .build_with_rows(
                    menu,
                    skin.layout(po_ui_templates::surface::Region::SessionMenu),
                    skin.regions.model_row,
                    cx,
                )
            })
            .into_any_element()
    }
}
