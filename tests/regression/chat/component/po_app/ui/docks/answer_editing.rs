use super::*;

const OTHER: &str = "agent-question:input:0";
const NEXT: &str = "agent-question:continue";
const FIRST: &str = "agent-question:0:0";

fn single() -> QuestionPrompt {
    QuestionPrompt {
        custom: true,
        ..prompt(false)
    }
}
fn free() -> QuestionPrompt {
    QuestionPrompt {
        question: "Why?".into(),
        ..Default::default()
    }
}
fn type_answer(cx: &mut VisualTestContext, text: &str) {
    click(cx, OTHER);
    cx.simulate_input(text);
    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));
}
fn field(view: &Entity<DocksView>, cx: &mut VisualTestContext) -> String {
    view.read_with(cx, |v, cx| {
        v.question_inputs["q:0"].read(cx).current_text(cx)
    })
}

#[gpui::test]
fn a_single_preset_replaces_custom_text_visually_as_well_as_in_the_payload(
    cx: &mut TestAppContext,
) {
    let (view, _, cx) = setup(cx);
    let sent = listen(&view, cx);
    show_question(&view, cx, "q", single(), false);
    type_answer(cx, "not this");
    click(cx, FIRST);
    assert_eq!(field(&view, cx), "");
    click(cx, NEXT);
    assert_eq!(sent.borrow()[0].answers, Some(vec![vec!["A".into()]]));
}

#[gpui::test]
fn typing_custom_text_replaces_a_single_preset(cx: &mut TestAppContext) {
    let (view, _, cx) = setup(cx);
    let sent = listen(&view, cx);
    show_question(&view, cx, "q", single(), false);
    click(cx, FIRST);
    type_answer(cx, "instead");
    click(cx, NEXT);
    assert_eq!(sent.borrow()[0].answers, Some(vec![vec!["instead".into()]]));
}

#[gpui::test]
fn custom_text_equal_to_a_label_does_not_duplicate_the_multi_choice(cx: &mut TestAppContext) {
    let (view, _, cx) = setup(cx);
    let sent = listen(&view, cx);
    show_question(&view, cx, "q", prompt(true), false);
    click(cx, FIRST);
    type_answer(cx, "A");
    click(cx, NEXT);
    assert_eq!(sent.borrow()[0].answers, Some(vec![vec!["A".into()]]));
}

#[gpui::test]
fn editing_a_custom_value_that_matched_a_preset_never_selects_it(cx: &mut TestAppContext) {
    let (view, _, cx) = setup(cx);
    let sent = listen(&view, cx);
    show_question(&view, cx, "q", prompt(true), false);
    type_answer(cx, "A");
    cx.simulate_input("lpha");
    click(cx, NEXT);
    assert_eq!(sent.borrow()[0].answers, Some(vec![vec!["Alpha".into()]]));
}

#[gpui::test]
fn whitespace_is_not_a_second_answer(cx: &mut TestAppContext) {
    let (view, _, cx) = setup(cx);
    let sent = listen(&view, cx);
    show_question(&view, cx, "q", prompt(true), false);
    click(cx, FIRST);
    type_answer(cx, "   ");
    click(cx, NEXT);
    assert_eq!(sent.borrow()[0].answers, Some(vec![vec!["A".into()]]));
}

#[gpui::test]
fn a_focused_free_answer_freezes_during_submission_but_recovers_on_failure(
    cx: &mut TestAppContext,
) {
    let (view, _, cx) = setup(cx);
    let sent = listen(&view, cx);
    show_question(&view, cx, "q", free(), false);
    type_answer(cx, "frozen");
    show_question(&view, cx, "q", free(), true);
    cx.simulate_input("late");
    click(cx, NEXT);
    assert!(sent.borrow().is_empty());
    assert_eq!(field(&view, cx), "frozen");
    show_question(&view, cx, "q", free(), false);
    type_answer(cx, "!");
    click(cx, NEXT);
    assert_eq!(sent.borrow()[0].answers, Some(vec![vec!["frozen!".into()]]));
}

#[gpui::test]
fn replacing_a_prompt_in_the_same_request_requires_a_new_answer(cx: &mut TestAppContext) {
    let (view, _, cx) = setup(cx);
    let sent = listen(&view, cx);
    show_question(&view, cx, "q", free(), false);
    type_answer(cx, "private");
    show_question(
        &view,
        cx,
        "q",
        QuestionPrompt {
            question: "Different question".into(),
            ..free()
        },
        false,
    );
    assert_eq!(field(&view, cx), "");
    click(cx, NEXT);
    assert!(sent.borrow().is_empty());
}

#[gpui::test]
fn a_delayed_editor_notification_cannot_restore_a_retired_answer(cx: &mut TestAppContext) {
    let (view, _, cx) = setup(cx);
    let sent = listen(&view, cx);
    show_question(&view, cx, "q", free(), false);
    let old = view.read_with(cx, |v, _| v.question_inputs["q:0"].clone());
    view.update(cx, |v, cx| v.set_input(DocksInput::default(), cx));
    show_question(&view, cx, "q", free(), false);
    old.update(cx, |input, cx| input.set_text("old answer", cx));
    cx.run_until_parked();
    cx.update(|w, cx| w.draw(cx).clear(cx));
    click(cx, NEXT);
    assert!(sent.borrow().is_empty(), "invisible answer was sent");
}

#[gpui::test]
fn two_prompts_require_both_answers_and_preserve_question_order(cx: &mut TestAppContext) {
    let (view, _, cx) = setup(cx);
    let sent = listen(&view, cx);
    view.update(cx, |v, cx| {
        v.set_input(
            DocksInput {
                question: Some(Question {
                    request_id: "q".into(),
                    questions: vec![free(), prompt(false)],
                    ..Default::default()
                }),
                questions: 1,
                ..Default::default()
            },
            cx,
        )
    });
    cx.update(|w, cx| w.draw(cx).clear(cx));
    click(cx, "agent-question:1:1");
    click(cx, NEXT);
    assert!(sent.borrow().is_empty());
    type_answer(cx, "先回答");
    click(cx, NEXT);
    assert_eq!(
        sent.borrow()[0].answers,
        Some(vec![vec!["先回答".into()], vec!["B".into()]])
    );
}
