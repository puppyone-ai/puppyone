use super::*;
use crate::agent::contract::dto::{QuestionChoice, QuestionPrompt};

#[path = "answer_editing.rs"]
mod answer_editing;

fn prompt(multiple: bool) -> QuestionPrompt {
    QuestionPrompt {
        question: "Pick".into(),
        multiple,
        custom: multiple,
        options: ["A", "B"]
            .into_iter()
            .map(|label| QuestionChoice {
                label: label.into(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

fn show_question(
    view: &Entity<DocksView>,
    cx: &mut VisualTestContext,
    id: &str,
    field: QuestionPrompt,
    busy: bool,
) {
    let question = Question {
        request_id: id.into(),
        questions: vec![field],
        ..Default::default()
    };
    view.update(cx, |v, cx| {
        v.set_input(
            DocksInput {
                question: Some(question),
                questions: 1,
                question_resolving: busy,
                ..Default::default()
            },
            cx,
        )
    });
    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let rect = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(rect.center(), Modifiers::default());
    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));
}

fn listen(
    view: &Entity<DocksView>,
    cx: &mut VisualTestContext,
) -> Rc<RefCell<Vec<QuestionResolution>>> {
    let answers: Rc<RefCell<Vec<QuestionResolution>>> = Rc::default();
    let log = answers.clone();
    view.update(cx, |_, cx| {
        cx.subscribe(&cx.entity(), move |view, _, event: &DockEvent, _| {
            if let DockEvent::Answer { seen, resolution } = event {
                let current = view.data.question.as_ref().expect("visible question");
                assert!(!current.request_id.is_empty());
                assert!(seen.matches_question(current));
                log.borrow_mut().push(resolution.clone());
            }
        })
        .detach()
    });
    answers
}

#[gpui::test]
fn one_choice_replaces_the_previous_one_and_a_new_request_needs_its_own_answer(
    cx: &mut TestAppContext,
) {
    let (view, _, cx) = setup(cx);
    let answers = listen(&view, cx);
    show_question(&view, cx, "one", prompt(false), false);
    click(cx, "agent-question:continue");
    assert!(answers.borrow().is_empty());
    click(cx, "agent-question:0:0");
    click(cx, "agent-question:0:1");
    click(cx, "agent-question:continue");
    show_question(&view, cx, "two", prompt(false), false);
    click(cx, "agent-question:continue");
    assert_eq!(answers.borrow().len(), 1);
    assert_eq!(answers.borrow()[0].answers, Some(vec![vec!["B".into()]]));
}

#[gpui::test]
fn a_finished_question_releases_native_inputs_and_does_not_prefill_a_reused_id(
    cx: &mut TestAppContext,
) {
    let (view, _, cx) = setup(cx);
    let answers = listen(&view, cx);
    show_question(&view, cx, "repeat", prompt(true), false);
    click(cx, "agent-question:0:0");
    click(cx, "agent-question:input:0");
    cx.simulate_input("private answer");
    cx.run_until_parked();
    view.update(cx, |v, cx| {
        assert_eq!(v.question_inputs.len(), 1);
        assert_eq!(v.question_answers.len(), 1);
        v.set_input(DocksInput::default(), cx);
        assert!(v.question_inputs.is_empty());
        assert!(v.question_answers.is_empty());
    });
    show_question(&view, cx, "repeat", prompt(true), false);
    click(cx, "agent-question:continue");
    assert!(answers.borrow().is_empty());
}

#[gpui::test]
fn reissuing_a_question_in_the_same_turn_drops_the_previous_selection_and_editor(
    cx: &mut TestAppContext,
) {
    let (view, _, cx) = setup(cx);
    let answers = listen(&view, cx);
    show_question(&view, cx, "reissued", prompt(true), false);
    click(cx, "agent-question:0:0");
    click(cx, "agent-question:input:0");
    cx.simulate_input("belongs to the first issue");
    cx.run_until_parked();
    view.update(cx, |v, cx| {
        assert!(!v.question_inputs.is_empty());
        assert!(!v.question_answers.is_empty());
        let mut replacement = v.data.clone();
        replacement.question.as_mut().unwrap().sequence += 1;
        v.set_input(replacement, cx);
        assert!(v.question_inputs.is_empty());
        assert!(v.question_answers.is_empty());
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    click(cx, "agent-question:continue");
    assert!(answers.borrow().is_empty());
    click(cx, "agent-question:0:1");
    click(cx, "agent-question:continue");
    assert_eq!(answers.borrow().len(), 1);
    assert_eq!(answers.borrow()[0].answers, Some(vec![vec!["B".into()]]));
}

#[gpui::test]
fn multi_choice_toggles_and_keeps_custom_text(cx: &mut TestAppContext) {
    let (view, _, cx) = setup(cx);
    let answers = listen(&view, cx);
    show_question(&view, cx, "multi", prompt(true), false);
    for selector in [
        "agent-question:0:0",
        "agent-question:0:1",
        "agent-question:0:0",
        "agent-question:input:0",
    ] {
        click(cx, selector);
    }
    cx.simulate_input("其他");
    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));
    click(cx, "agent-question:continue");
    assert_eq!(answers.borrow().len(), 1);
    assert_eq!(
        answers.borrow()[0].answers,
        Some(vec![vec!["B".into(), "其他".into()]])
    );
}

#[gpui::test]
fn skip_is_an_explicit_rejection_and_no_decision_escapes_while_busy(cx: &mut TestAppContext) {
    let (view, _, cx) = setup(cx);
    let answers = listen(&view, cx);
    show_question(&view, cx, "ask", prompt(false), false);
    click(cx, "agent-question:0:0");
    show_question(&view, cx, "ask", prompt(false), true);
    click(cx, "agent-question:skip");
    click(cx, "agent-question:continue");
    assert!(answers.borrow().is_empty());
    show_question(&view, cx, "ask", prompt(false), false);
    click(cx, "agent-question:skip");
    assert_eq!(
        *answers.borrow(),
        [QuestionResolution {
            rejected: Some(true),
            answers: None
        }]
    );
}
