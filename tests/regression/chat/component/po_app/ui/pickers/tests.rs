//! `tests/component/agent/runtimes/pickers.test.ts` and the model choice of
//! `builtInAgentCompute.test.tsx`, over one session picker.
use super::*;
use crate::features::chat_session::domain::session_controls::AgentSessionControlOption;
use core::prelude::v1::test;
use gpui::{Modifiers, TestAppContext, VisualTestContext};

/// A container that shows one picker and applies its choices, as the
/// composer and the compute dock do.
struct Host {
    pickers: Entity<SessionPickers>,
    control: AgentSessionControl,
    disabled: bool,
    chosen: Vec<String>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let picker = self
            .pickers
            .update(cx, |p, cx| p.picker(&self.control, 248., self.disabled, cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_end()
            .child(picker)
    }
}

fn option(value: &str, label: &str) -> AgentSessionControlOption {
    AgentSessionControlOption {
        value: value.into(),
        label: label.into(),
        description: None,
        keywords: Some(value.into()),
        provider: None,
        efforts: Vec::new(),
        default_effort: None,
    }
}

fn setup(
    cx: &mut TestAppContext,
    control: AgentSessionControl,
    disabled: bool,
) -> (Entity<Host>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ui::form_input::bind_keys(cx);
    });
    crate::localization::set_current("en");
    let (host, cx) = cx.add_window_view(|window, cx| {
        let pickers = cx.new(|cx| SessionPickers::new(window, cx));
        cx.subscribe(&pickers, |host: &mut Host, _, event, cx| {
            let PickerEvent::Select { value, .. } = event;
            host.control.value = Some(value.clone());
            host.chosen.push(value.clone());
            cx.notify();
        })
        .detach();
        Host {
            pickers,
            control,
            disabled,
            chosen: Vec::new(),
        }
    });
    draw(cx);
    (host, cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(bounds.center(), Modifiers::default());
    draw(cx);
}

fn models(options: Vec<AgentSessionControlOption>, value: &str) -> AgentSessionControl {
    AgentSessionControl {
        id: AgentSessionControlId::Model,
        value: Some(value.into()),
        options,
    }
}

/// `updates the visible Agent and Model labels after pointer selection` (the
/// Model half); `disables model selection during a turn`.
#[gpui::test]
fn a_pointer_choice_updates_the_label_and_a_disabled_picker_stays_shut(cx: &mut TestAppContext) {
    let control = models(
        vec![
            option("claude-sonnet", "Claude Sonnet"),
            option("claude-opus", "Claude Opus"),
        ],
        "claude-sonnet",
    );
    let (host, cx) = setup(cx, control.clone(), false);
    assert!(
        cx.debug_bounds("agent-picker-Model:Claude Sonnet")
            .is_some()
    );
    click(cx, "agent-picker-Model");
    click(cx, "menu-item:Claude Opus");
    assert_eq!(host.read_with(cx, |h, _| h.chosen.clone()), ["claude-opus"]);
    assert!(cx.debug_bounds("agent-picker-Model:Claude Opus").is_some());
    assert!(
        cx.debug_bounds("menu-item:Claude Sonnet").is_none(),
        "closed"
    );

    host.update(cx, |h, cx| {
        h.disabled = true;
        cx.notify();
    });
    draw(cx);
    click(cx, "agent-picker-Model");
    assert!(cx.debug_bounds("menu-item:Claude Sonnet").is_none());
    assert_eq!(host.read_with(cx, |h, _| h.chosen.len()), 1);
}

/// `keeps a large model catalog searchable while bounding mounted picker
/// options`.
#[gpui::test]
fn a_large_catalog_is_bounded_and_searchable(cx: &mut TestAppContext) {
    let options = (0..500)
        .map(|i| option(&format!("provider/model-{i}"), &format!("Model {i}")))
        .collect();
    let (_, cx) = setup(cx, models(options, "provider/model-0"), false);
    click(cx, "agent-picker-Model");
    assert!(cx.debug_bounds("menu-item:Model 0").is_some());
    assert!(cx.debug_bounds("menu-item:Model 119").is_some());
    assert!(cx.debug_bounds("menu-item:Model 120").is_none());
    assert!(
        cx.debug_bounds("agent-picker-showing:Showing 120 of 500. Search to narrow.")
            .is_some()
    );
    cx.simulate_input("Model 499");
    draw(cx);
    assert!(cx.debug_bounds("menu-item:Model 499").is_some());
    assert!(cx.debug_bounds("menu-item:Model 0").is_none());
    assert!(
        cx.debug_bounds("agent-picker-showing:Showing 120 of 500. Search to narrow.")
            .is_none()
    );
}

fn catalog() -> AgentSessionControl {
    models(
        (0..10)
            .map(|i| option(&format!("m{i}"), &format!("Choice {i}")))
            .collect(),
        "m0",
    )
}

#[gpui::test]
fn disabling_an_open_picker_revokes_both_pointer_and_keyboard_access(cx: &mut TestAppContext) {
    let (host, cx) = setup(cx, catalog(), false);
    click(cx, "agent-picker-Model");
    cx.simulate_input("Choice 2");
    draw(cx);
    assert!(cx.debug_bounds("menu-item:Choice 2").is_some());
    host.update(cx, |h, cx| {
        h.disabled = true;
        cx.notify()
    });
    draw(cx);
    assert!(cx.debug_bounds("menu-item:Choice 2").is_none());
    cx.simulate_keystrokes("enter");
    host.update(cx, |h, cx| {
        h.disabled = false;
        cx.notify()
    });
    draw(cx);
    assert!(cx.debug_bounds("menu-item:Choice 2").is_none());
    click(cx, "agent-picker-Model");
    assert!(cx.debug_bounds("menu-item:Choice 0").is_some());
    assert!(host.read_with(cx, |h, _| h.chosen.is_empty()));
}

#[gpui::test]
fn search_without_results_consumes_enter_then_escape_resets_the_filter(cx: &mut TestAppContext) {
    let (host, cx) = setup(cx, catalog(), false);
    click(cx, "agent-picker-Model");
    cx.simulate_input("missing");
    draw(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(host.read_with(cx, |h, cx| h.chosen.is_empty()
        && h.pickers.read(cx).is_open()));
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!host.read_with(cx, |h, cx| h.pickers.read(cx).is_open()));
    click(cx, "agent-picker-Model");
    click(cx, "menu-item:Choice 1");
    assert_eq!(host.read_with(cx, |h, _| h.chosen.clone()), ["m1"]);
}

#[gpui::test]
fn clicking_outside_discards_keyboard_navigation(cx: &mut TestAppContext) {
    let (host, cx) = setup(
        cx,
        models(vec![option("a", "Alpha"), option("b", "Beta")], "a"),
        false,
    );
    click(cx, "agent-picker-Model");
    cx.simulate_keystrokes("down");
    cx.simulate_click(point(px(500.), px(20.)), Modifiers::none());
    draw(cx);
    assert!(cx.debug_bounds("menu-item:Beta").is_none());
    click(cx, "agent-picker-Model");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert_eq!(host.read_with(cx, |h, _| h.chosen.clone()), ["a"]);
}

/// The picker's keys: arrows move, Enter chooses and closes, Escape closes
/// without a choice.
#[gpui::test]
fn arrows_move_enter_chooses_and_escape_closes(cx: &mut TestAppContext) {
    let control = models(
        vec![option("gpt-5", "GPT-5"), option("gpt-5-mini", "GPT-5 mini")],
        "gpt-5",
    );
    let (host, cx) = setup(cx, control, false);
    click(cx, "agent-picker-Model");
    cx.simulate_keystrokes("down enter");
    draw(cx);
    assert_eq!(host.read_with(cx, |h, _| h.chosen.clone()), ["gpt-5-mini"]);
    assert!(cx.debug_bounds("menu-item:GPT-5").is_none(), "closed");
    click(cx, "agent-picker-Model");
    assert!(cx.debug_bounds("menu-item:GPT-5").is_some());
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("menu-item:GPT-5").is_none());
    assert_eq!(host.read_with(cx, |h, _| h.chosen.len()), 1);
}
