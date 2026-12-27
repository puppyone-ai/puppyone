//! One capability-driven picker for the launch card and the reply footer.
//! Native mode names are opaque. Only standard permission IDs have product copy.
use super::*;
use crate::agent::contract::session_port::permission;
use crate::ui::components::{IconButton, PopoverMenu};
use gpui_kit::base::Disableable as _;

pub(crate) fn mode_control(controls: &[AgentSessionControl]) -> Option<&AgentSessionControl> {
    controls.iter().find(|c| {
        c.id == AgentSessionControlId::Mode
            && c.options.len() > 1
            && c.options.iter().all(|o| !o.value.trim().is_empty())
            && c.options.iter().any(|o| o.value != c.options[0].value)
    })
}

fn label(option: &AgentSessionControlOption, standard: bool) -> &str {
    match option.value.as_str() {
        permission::DEFAULT | "agent" if standard => t("agent.permissions.default"),
        permission::UNTRUSTED => t("agent.permissions.untrusted"),
        permission::ON_REQUEST => t("agent.permissions.request"),
        permission::NEVER => t("agent.permissions.never"),
        permission::ACCEPT_EDITS => t("agent.permissions.edits"),
        "plan" => t("agent.permissions.plan"),
        _ if option.label.is_empty() => &option.value,
        _ => &option.label,
    }
}

pub(crate) fn permission_picker(
    id: impl Into<ElementId>,
    selector: &'static str,
    control: &AgentSessionControl,
    reply: bool,
    disabled: bool,
    choose: impl Fn(String, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let standard = control
        .options
        .iter()
        .any(|o| permission::is_permission(&o.value));
    let selected = control.value.as_deref();
    let current = control
        .options
        .iter()
        .find(|o| Some(o.value.as_str()) == selected);
    let title = t("agent.permissions.title");
    let name = current
        .map(|option| label(option, standard))
        .unwrap_or(title);
    let hint = current.map_or_else(|| title.to_owned(), |_| format!("{title}: {name}"));
    let warning = matches!(selected, Some(permission::ACCEPT_EDITS | permission::NEVER));
    let icon = if warning {
        "shield-alert"
    } else {
        "shield-check"
    };
    let palette = cx.palette();
    let normal = if reply {
        palette.ink_tertiary()
    } else {
        palette.ink_secondary()
    };
    let ink = if warning { palette.warning } else { normal };
    let popover = PopoverMenu::new(id).anchor(if reply {
        Anchor::BottomLeft
    } else {
        Anchor::TopLeft
    });
    let popover = if reply {
        let trigger = trigger_button(selector, selector.into(), hint, normal, false, disabled, cx)
            .h(px(REPLY_PICKER_HEIGHT))
            .gap(px(visuals::spacing().tight))
            .text_size(px(theme::ty().left.meta))
            .child(Icon::new(icon).with_size(px(14.)).color(ink))
            .child(div().min_w_0().truncate().child(name.to_owned()))
            .child(Icon::new("chevron-down").with_size(px(12.)).color(ink));
        if disabled {
            return trigger.into_any_element();
        }
        popover.trigger(trigger)
    } else {
        let trigger = IconButton::new(selector, Icon::new(icon).with_size(px(16.)).stroke(1.75))
            .debug_selector(move || selector.into())
            .label(hint.clone())
            .tooltip(hint)
            .with_size(px(COMPOSER_ACTION))
            .size(px(COMPOSER_ACTION))
            .rounded(px(metric::CONTROL_RADIUS))
            .color(ink)
            .disabled(disabled);
        if disabled {
            return trigger.into_any_element();
        }
        popover.trigger(trigger)
    };
    let control = control.clone();
    let choose = Rc::new(choose);
    popover
        .menu(move |mut menu, window, cx| {
            let width = (window.viewport_size().width - px(24.)).min(px(290.));
            menu = menu.w(width).keyboard_navigation();
            for (index, option) in control.options.iter().enumerate() {
                let selected = control.value.as_ref() == Some(&option.value);
                let value = option.value.clone();
                let choose = choose.clone();
                let mut item = MenuItem::new(label(option, standard).to_owned())
                    .selector(format!("{selector}-{index}"))
                    .radio(selected)
                    .on_click(move |_, cx| choose(value.clone(), cx));
                if selected {
                    item = item.trailing(check(cx));
                }
                let detail = match option.value.as_str() {
                    permission::NEVER => Some(t("agent.permissions.neverHint")),
                    permission::ACCEPT_EDITS => Some(t("agent.permissions.editsHint")),
                    _ => None,
                };
                if let Some(detail) = detail {
                    item = item.detail_below(detail);
                }
                menu = menu.item(item);
            }
            menu
        })
        .into_any_element()
}
