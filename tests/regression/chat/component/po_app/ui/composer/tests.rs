use super::*;
use core::prelude::v1::test;
use gpui::{TestAppContext, VisualTestContext};
use std::cell::RefCell;
use std::rc::Rc;

#[path = "editor_tests.rs"]
mod editor;

type Log = Rc<RefCell<Vec<String>>>;

/// A composer as its container sees it: what it asks for, as text.
fn setup(cx: &mut TestAppContext) -> (Entity<ComposerView>, Log, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ui::form_input::bind_keys(cx);
    });
    let (composer, cx) = cx.add_window_view(|window, cx| {
        let pickers = cx.new(|cx| SessionPickers::new(window, cx));
        ComposerView::new(pickers, window, cx)
    });
    let log: Log = Rc::default();
    composer.update_in(cx, |c, window, cx| {
        c.input.focus_handle(cx).focus(window, cx);
        let log = log.clone();
        cx.subscribe_in(
            &cx.entity(),
            window,
            move |_, _, event: &ComposerEvent, _, _| log.borrow_mut().push(describe(event)),
        )
        .detach();
    });
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    (composer, log, cx)
}

fn describe(event: &ComposerEvent) -> String {
    match event {
        ComposerEvent::DraftChanged {
            text,
            mentions,
            removed,
        } => format!(
            "draft {text:?} mentions {:?} removed {removed:?}",
            mentions.iter().map(|m| &m.reference_id).collect::<Vec<_>>()
        ),
        ComposerEvent::RemoveReference(id) => format!("remove {id}"),
        ComposerEvent::RetryReference(id) => format!("retry {id}"),
        ComposerEvent::Submit => "submit".into(),
        ComposerEvent::Stop => "stop".into(),
        ComposerEvent::Paste(_) => "paste".into(),
        ComposerEvent::PickFiles => "pick files".into(),
        ComposerEvent::Computer(action) => format!("computer {action:?}"),
        ComposerEvent::Command(name) => format!("command {name}"),
        ComposerEvent::SetShared(shared) => format!("shared {shared}"),
        ComposerEvent::SetChatSync(synced) => format!("chat-sync {synced}"),
    }
}

fn text(composer: &Entity<ComposerView>, cx: &mut VisualTestContext) -> String {
    composer.read_with(cx, |c, cx| c.input.read(cx).text().to_owned())
}

#[gpui::test]
fn the_container_draft_shows_and_typing_reports_it(cx: &mut TestAppContext) {
    let (composer, log, cx) = setup(cx);
    composer.update_in(cx, |c, window, cx| {
        c.set_input(
            ComposerInput {
                draft: "hello".into(),
                ..Default::default()
            },
            window,
            cx,
        )
    });
    assert_eq!(text(&composer, cx), "hello");
    // Showing the container's own draft asks nothing of it.
    assert!(log.borrow().is_empty(), "{:?}", log.borrow());
    cx.simulate_input("!");
    assert_eq!(
        log.borrow().last().map(String::as_str),
        Some("draft \"hello!\" mentions [] removed []")
    );
}

#[gpui::test]
fn a_path_reference_becomes_a_mention_and_leaves_with_it(cx: &mut TestAppContext) {
    let (composer, log, cx) = setup(cx);
    let reference: DraftReference = serde_json::from_value(serde_json::json!({
        "id": "ref-file", "kind": "workspace-entry", "entryType": "file",
        "relativePath": "README.md", "displayName": "README.md", "status": "ready"
    }))
    .unwrap();
    composer.update_in(cx, |c, window, cx| {
        c.set_input(
            ComposerInput {
                references: vec![reference],
                ..Default::default()
            },
            window,
            cx,
        )
    });
    cx.run_until_parked();
    let inserted = log.borrow().last().cloned().unwrap_or_default();
    assert!(
        inserted.contains("mentions [\"ref-file\"]") && inserted.contains("removed []"),
        "{inserted}"
    );
    // Deleting the mention takes its reference with it.
    cx.simulate_keystrokes("secondary-a backspace");
    let removed = log.borrow().last().cloned().unwrap_or_default();
    assert!(removed.contains("removed [\"ref-file\"]"), "{removed}");
}

#[gpui::test]
fn pending_submit_does_not_reinsert_a_reference_before_the_server_takes_it(
    cx: &mut TestAppContext,
) {
    let (composer, log, cx) = setup(cx);
    let reference: DraftReference = serde_json::from_value(serde_json::json!({
        "id": "ref-file", "kind": "workspace-entry", "entryType": "file",
        "relativePath": "canvas.rs", "displayName": "canvas.rs", "status": "ready"
    }))
    .unwrap();
    let show = |draft: &str, submitting, references, cx: &mut VisualTestContext| {
        composer.update_in(cx, |c, window, cx| {
            c.set_input(
                ComposerInput {
                    draft: draft.into(),
                    submitting,
                    references,
                    ..Default::default()
                },
                window,
                cx,
            );
        });
        cx.run_until_parked();
    };
    show("new colors", false, vec![reference.clone()], cx);
    assert!(text(&composer, cx).contains("canvas.rs"));
    log.borrow_mut().clear();
    show("", true, vec![reference.clone()], cx);
    assert_eq!(text(&composer, cx), "");
    show("", false, vec![], cx);
    assert_eq!(text(&composer, cx), "");
    assert!(log.borrow().is_empty());
    show("", false, vec![reference], cx);
    assert!(text(&composer, cx).contains("canvas.rs"));
}

#[gpui::test]
fn enter_asks_to_send(cx: &mut TestAppContext) {
    let (_, log, cx) = setup(cx);
    cx.simulate_input("go");
    cx.simulate_keystrokes("enter");
    assert_eq!(log.borrow().last().map(String::as_str), Some("submit"));
}

/// `uses Shift+Enter for a newline and plain Enter for one submission`.
#[gpui::test]
fn shift_enter_breaks_the_line_and_enter_sends_once(cx: &mut TestAppContext) {
    let (composer, log, cx) = setup(cx);
    cx.simulate_input("first");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("second");
    assert_eq!(text(&composer, cx), "first\nsecond");
    assert!(!log.borrow().iter().any(|l| l == "submit"));
    cx.simulate_keystrokes("enter");
    assert_eq!(log.borrow().iter().filter(|l| *l == "submit").count(), 1);
}

/// `keeps a useful placeholder when the caller supplies blank copy`;
/// `morphs the single send action into stop while a turn is running`.
#[gpui::test]
fn a_blank_placeholder_keeps_the_default_and_a_running_turn_offers_stop(cx: &mut TestAppContext) {
    crate::localization::set_current("en");
    let (composer, log, cx) = setup(cx);
    let show =
        |composer: &Entity<ComposerView>, cx: &mut VisualTestContext, input: ComposerInput| {
            composer.update_in(cx, |c, window, cx| c.set_input(input, window, cx));
            cx.update(|window, cx| window.draw(cx).clear(cx));
        };
    show(
        &composer,
        cx,
        ComposerInput {
            placeholder: "   ".into(),
            ..Default::default()
        },
    );
    let placeholder = composer.read_with(cx, |c, cx| c.input.read(cx).placeholder().to_owned());
    assert_eq!(
        placeholder,
        crate::localization::t("agent.composer.placeholder.default")
    );
    for draft in ["", "My edit", ""] {
        show(
            &composer,
            cx,
            ComposerInput {
                draft: draft.to_owned(),
                placeholder: "default should not return after sending".into(),
                hide_placeholder: true,
                ..Default::default()
            },
        );
        assert!(composer.read_with(cx, |c, cx| c.input.read(cx).placeholder().is_empty()));
    }
    let action = cx
        .debug_bounds("agent-composer-action")
        .expect("one action");
    cx.simulate_click(action.center(), Modifiers::default());
    assert!(log.borrow().is_empty(), "nothing to send");
    show(
        &composer,
        cx,
        ComposerInput {
            draft: "Follow up".into(),
            running: true,
            ..Default::default()
        },
    );
    let action = cx
        .debug_bounds("agent-composer-action")
        .expect("one action");
    cx.simulate_click(action.center(), Modifiers::default());
    assert_eq!(log.borrow().last().map(String::as_str), Some("stop"));
}

/// `hides the configured Model in Minimal Mode without removing the
/// composer`; `keeps the session-level Agent in the header and only Model in
/// the composer`; `shows Agent in the header and withholds Model until a
/// connected runtime is selected`: the composer's only configuration is the
/// session's controls — a Model when the session has one, nothing (and still
/// the input and its action) when it has none.
#[gpui::test]
fn the_composer_offers_only_the_sessions_model_and_works_without_one(cx: &mut TestAppContext) {
    use crate::features::chat_session::domain::session_controls::{
        AgentSessionControl, AgentSessionControlId, AgentSessionControlOption,
    };
    crate::localization::set_current("en");
    let (composer, log, cx) = setup(cx);
    let model = AgentSessionControl {
        id: AgentSessionControlId::Model,
        value: Some("gpt-5".into()),
        options: vec![AgentSessionControlOption {
            value: "gpt-5".into(),
            label: "GPT-5".into(),
            description: None,
            keywords: None,
            provider: None,
            efforts: Vec::new(),
            default_effort: None,
        }],
    };
    composer.update_in(cx, |c, window, cx| {
        c.set_input(
            ComposerInput {
                draft: "Continue".into(),
                session_controls: vec![model],
                ..Default::default()
            },
            window,
            cx,
        )
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("agent-unified-picker:GPT-5").is_some());
    assert!(cx.debug_bounds("agent-picker-Effort").is_none());
    assert!(cx.debug_bounds("agent-picker-Mode").is_none());

    composer.update_in(cx, |c, window, cx| {
        c.set_input(
            ComposerInput {
                draft: "Hello".into(),
                composer_disabled: true,
                ..Default::default()
            },
            window,
            cx,
        )
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("agent-unified-picker:GPT-5").is_none());
    let action = cx
        .debug_bounds("agent-composer-action")
        .expect("the action stays");
    cx.simulate_click(action.center(), Modifiers::default());
    assert!(!log.borrow().iter().any(|l| l == "submit"), "blocked");
}

/// `keeps only an accessible remove action on a resolving / ready / error
/// image`; `shows resolving files inline while retaining failed images as
/// visual attachments` (the image half); `renders images in the media area
/// and Markdown as an atomic inline prompt mention`: raster images sit on
/// the shelf with their status and one remove action; Markdown and SVG
/// references are inline mentions.
#[gpui::test]
fn images_sit_on_the_shelf_with_one_remove_and_files_become_mentions(cx: &mut TestAppContext) {
    use crate::agent::contract::dto::DraftReference;
    crate::localization::set_current("en");
    let (composer, log, cx) = setup(cx);
    cx.update(|window, cx| {
        let mut style = po_theme::visuals::Visuals::for_mode(true);
        style.attachments.card = 54.;
        style.attachments.remove_button = 26.;
        crate::ui::appearance::Appearance::default()
            .with_visuals(style.into())
            .apply(Some(window), cx);
    });
    let reference =
        |value: serde_json::Value| -> DraftReference { serde_json::from_value(value).unwrap() };
    for status in ["resolving", "ready", "error"] {
        let mut image = serde_json::json!({
            "id": "image", "kind": "staged-attachment", "displayName": "capture.png",
            "mime": "image/png", "size": 8, "status": status,
        });
        if status == "error" {
            image["error"] = serde_json::json!({"code": "staging-failed", "message": "Image could not be prepared"});
        }
        composer.update_in(cx, |c, window, cx| {
            c.set_input(
                ComposerInput {
                    references: vec![reference(image)],
                    ..Default::default()
                },
                window,
                cx,
            )
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let card: &'static str =
            Box::leak(format!("agent-attachment:capture.png:{status}").into_boxed_str());
        let card = cx.debug_bounds(card).expect(status);
        assert_eq!(card.size.width, px(54.));
        cx.simulate_mouse_move(card.center(), None, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let remove = cx
            .debug_bounds("agent-attachment-remove:capture.png")
            .expect("one remove action");
        assert_eq!(remove.size.width, px(26.));
        log.borrow_mut().clear();
        cx.simulate_click(remove.center(), Modifiers::default());
        assert_eq!(*log.borrow(), ["remove image"], "{status}");
    }

    cx.update(|window, cx| {
        crate::ui::appearance::Appearance::default().apply(Some(window), cx);
    });

    composer.update_in(cx, |c, window, cx| {
        c.set_input(
            ComposerInput {
                draft: "Describe this image".into(),
                references: vec![
                    reference(serde_json::json!({
                        "id": "markdown-ref", "kind": "workspace-entry", "entryType": "file",
                        "relativePath": "docs/SECURITY.md", "displayName": "SECURITY.md",
                        "mime": "text/markdown", "size": 12, "status": "ready",
                    })),
                    reference(serde_json::json!({
                        "id": "image-ref", "kind": "staged-attachment", "displayName": "capture.png",
                        "mime": "image/png", "size": 5, "status": "ready",
                    })),
                    reference(serde_json::json!({
                        "id": "svg-ref", "kind": "staged-attachment", "displayName": "diagram.svg",
                        "mime": "image/svg+xml", "size": 8, "status": "ready",
                    })),
                ],
                ..Default::default()
            },
            window,
            cx,
        )
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("agent-attachment:capture.png:ready")
            .is_some()
    );
    assert!(
        cx.debug_bounds("agent-attachment:diagram.svg:ready")
            .is_none()
    );
    let mentioned = log.borrow().last().cloned().unwrap_or_default();
    assert!(
        mentioned.contains("\"markdown-ref\"") && mentioned.contains("\"svg-ref\""),
        "{mentioned}"
    );
    assert!(!mentioned.contains("\"image-ref\""), "{mentioned}");
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn draft_reference(value: serde_json::Value) -> DraftReference {
    serde_json::from_value(value).unwrap()
}

/// The labels of the buttons whose label contains `text`.
fn buttons(cx: &mut VisualTestContext, text: &str) -> Vec<gpui::Bounds<Pixels>> {
    use gpui_kit::test::TestQueryExt as _;
    cx.update(|w, _| {
        w.find_all_by_role(gpui::Role::Button)
            .iter()
            .filter(|b| b.label().is_some_and(|l| l.contains(text)))
            .map(|b| b.bounds())
            .collect()
    })
}

/// `shows resolving files inline while retaining failed images as visual
/// attachments`: a resolving file is its own `@name` mention, resolving;
/// a failed image stays one card on the shelf; no generic placeholder.
#[gpui::test]
fn resolving_files_are_their_own_mentions_and_failed_images_stay_cards(cx: &mut TestAppContext) {
    crate::localization::set_current("en");
    let (composer, _log, cx) = setup(cx);
    composer.update_in(cx, |c, window, cx| {
        c.set_input(
            ComposerInput {
                references: vec![
                    draft_reference(serde_json::json!({
                        "id": "pending-file", "kind": "staged-attachment", "displayName": "notes.txt",
                        "mime": "text/plain", "size": 0, "status": "resolving",
                    })),
                    draft_reference(serde_json::json!({
                        "id": "failed-image", "kind": "staged-attachment", "displayName": "capture.png",
                        "mime": "image/png", "size": 0, "status": "error",
                        "error": {"code": "image-unsupported", "message": "Image rejected"},
                    })),
                ],
                ..Default::default()
            },
            window,
            cx,
        )
    });
    draw(cx);
    assert!(
        cx.debug_bounds("agent-mention:@notes.txt:resolving")
            .is_some()
    );
    assert_eq!(text(&composer, cx).matches("@notes.txt").count(), 1);
    assert!(
        cx.debug_bounds("agent-mention:Adding reference:resolving")
            .is_none()
    );
    assert!(cx.debug_bounds("agent-mention:Adding reference").is_none());
    assert!(
        cx.debug_bounds("agent-attachment:capture.png:error")
            .is_some()
    );
    assert!(
        cx.debug_bounds("agent-attachment:notes.txt:resolving")
            .is_none()
    );
}

/// `opens the file picker directly and keeps failed non-image references
/// inline` (the inline half): a failed workspace file stays an `@name`
/// mention whose error is its description, never shown; Retry acquires it
/// again in place without releasing it, and its replacement is mentioned
/// once; Remove releases it.
#[gpui::test]
fn failed_mentions_retry_in_place_or_remove(cx: &mut TestAppContext) {
    crate::localization::set_current("en");
    let (composer, log, cx) = setup(cx);
    let failed = draft_reference(serde_json::json!({
        "id": "failed-ref", "kind": "workspace-entry", "entryType": "file",
        "relativePath": "missing.md", "displayName": "missing.md", "status": "error",
        "error": {"code": "workspace-resolution-failed", "message": "File no longer exists"},
    }));
    let title = reference_title(&failed);
    assert!(
        title.contains("This workspace item could not be added"),
        "{title}"
    );
    assert!(title.contains("File no longer exists"), "{title}");
    let show = |cx: &mut VisualTestContext, references: Vec<DraftReference>| {
        composer.update_in(cx, |c, window, cx| {
            let (draft, draft_mentions) = c.document(cx);
            c.set_input(
                ComposerInput {
                    draft,
                    draft_mentions,
                    references,
                    ..Default::default()
                },
                window,
                cx,
            )
        });
        draw(cx);
    };
    for action in ["Retry reference", "Remove reference"] {
        show(cx, vec![]);
        composer.update_in(cx, |c, window, cx| {
            c.input.update(cx, |input, cx| {
                input.set_content(InputContent::new(String::new()), window, cx)
            });
            c.changed(cx);
        });
        show(cx, vec![failed.clone()]);
        assert!(cx.debug_bounds("agent-mention:@missing.md:error").is_some());
        assert!(
            cx.debug_bounds("agent-attachment:missing.md:error")
                .is_none()
        );
        let button = buttons(cx, action);
        assert_eq!(button.len(), 1, "{action}");
        log.borrow_mut().clear();
        cx.simulate_click(button[0].center(), Modifiers::default());
        draw(cx);
        let asked = log.borrow().clone();
        if action == "Retry reference" {
            assert_eq!(asked[0], "retry failed-ref");
            assert!(
                asked.iter().all(|l| !l.contains("failed-ref\"]")),
                "a retried reference is not released: {asked:?}"
            );
            show(
                cx,
                vec![draft_reference(serde_json::json!({
                    "id": "ready-ref", "kind": "workspace-entry", "entryType": "file",
                    "relativePath": "missing.md", "displayName": "missing.md", "status": "ready",
                }))],
            );
            assert!(cx.debug_bounds("agent-mention:@missing.md:ready").is_some());
            assert!(cx.debug_bounds("agent-mention:@missing.md:error").is_none());
            assert_eq!(text(&composer, cx).matches("@missing.md").count(), 1);
            let ids = composer.read_with(cx, |c, cx| c.input.read(cx).token_ids(cx));
            assert_eq!(ids, ["ready-ref"]);
        } else {
            assert!(!asked.iter().any(|l| l.starts_with("retry")), "{asked:?}");
            assert!(
                asked
                    .iter()
                    .any(|l| l.ends_with("removed [\"failed-ref\"]")),
                "Remove releases it: {asked:?}"
            );
            assert_eq!(text(&composer, cx).matches("@missing.md").count(), 0);
        }
    }
}

#[gpui::test]
fn an_idle_reply_replaces_the_place_prompt_without_changing_a_new_chat(cx: &mut TestAppContext) {
    crate::localization::set_current("en");
    let (composer, log, cx) = setup(cx);
    let mut show = |is_reply, running, hide_placeholder, prompt: &str| {
        composer.update_in(cx, |c, window, cx| {
            c.set_input(
                ComposerInput {
                    is_reply,
                    running,
                    hide_placeholder,
                    placeholder: prompt.into(),
                    ..Default::default()
                },
                window,
                cx,
            );
            c.input.read(cx).placeholder().to_owned()
        })
    };
    assert_eq!(show(false, false, false, "Ask This Mac"), "Ask This Mac");
    assert_eq!(show(true, false, false, "Ask This Mac"), "Reply");
    assert_eq!(show(true, true, false, "Running"), "Running");
    assert_eq!(show(true, false, true, "Ask in project"), "");
    assert_eq!(
        show(false, false, false, "Ask in project"),
        "Ask in project"
    );
    assert_eq!(show(true, false, false, "Ask in project"), "Reply");
    draw(cx);
    let action = cx.debug_bounds("agent-composer-action").unwrap();
    cx.simulate_click(action.center(), Modifiers::none());
    assert!(log.borrow().is_empty());
}

#[gpui::test]
fn replies_keep_actions_inline_and_model_and_effort_below_the_card(cx: &mut TestAppContext) {
    use crate::features::chat_session::domain::session_controls::{
        AgentSessionControl, AgentSessionControlId, AgentSessionControlOption,
    };
    crate::localization::set_current("en");
    let (composer, log, cx) = setup(cx);
    let control = |id, value: &str, label: &str| AgentSessionControl {
        id,
        value: Some(value.into()),
        options: vec![AgentSessionControlOption {
            value: value.into(),
            label: label.into(),
            description: None,
            keywords: None,
            provider: None,
            efforts: Vec::new(),
            default_effort: None,
        }],
    };
    composer.update_in(cx, |c, window, cx| {
        c.set_input(
            ComposerInput {
                is_reply: true,
                accepts_files: true,
                draft: "Hello".into(),
                submittable: true,
                session_controls: vec![
                    control(AgentSessionControlId::Model, "gpt-5", "GPT-5"),
                    control(AgentSessionControlId::Effort, "low", "Low"),
                ],
                ..Default::default()
            },
            window,
            cx,
        )
    });
    for width in [320., 900.] {
        cx.simulate_resize(size(px(width), px(480.)));
        draw(cx);
        let card = cx.debug_bounds("agent-composer-card").unwrap();
        let attach = cx.debug_bounds("agent-template-attach").unwrap();
        let editor = cx.debug_bounds("agent-composer-input").unwrap();
        let send = cx.debug_bounds("agent-composer-action").unwrap();
        let picker = cx.debug_bounds("agent-unified-picker:GPT-5").unwrap();
        assert!(attach.right() <= editor.left() && editor.right() <= send.left());
        assert_eq!(attach.center().y, send.center().y);
        assert!((editor.center().y - send.center().y).abs() <= px(1.));
        assert!(card.size.height <= px(48.), "{card:?}");
        assert!(picker.top() > card.bottom(), "{picker:?} {card:?}");
        assert_eq!(picker.size.height, px(24.));
        assert!(picker.size.height < send.size.height);
        assert!(picker.left() >= card.left() && (picker.right() - card.right()).abs() <= px(1.));
        assert!(cx.debug_bounds("agent-picker-Effort").is_none());
    }
    let attach = cx.debug_bounds("agent-template-attach").unwrap();
    let send = cx.debug_bounds("agent-composer-action").unwrap();
    cx.simulate_click(attach.center(), Modifiers::none());
    cx.simulate_click(send.center(), Modifiers::none());
    assert_eq!(*log.borrow(), ["pick files", "submit"]);
}

#[gpui::test]
fn a_new_chat_keeps_two_rows_above_the_actions(cx: &mut TestAppContext) {
    crate::localization::set_current("en");
    let (composer, _log, cx) = setup(cx);
    draw(cx);
    let line = crate::theme::ty().left.content * 1.5;
    let layout = |cx: &mut VisualTestContext| {
        let input = cx.debug_bounds("agent-composer-input").expect("input");
        let action = cx.debug_bounds("agent-composer-action").expect("action");
        assert!(
            action.origin.y >= input.bottom(),
            "send sits under the prompt: input={input:?} action={action:?}"
        );
        input
    };
    let empty = layout(cx);
    assert!(
        f32::from(empty.size.height) >= 2. * line,
        "two rows at rest: {empty:?}"
    );
    cx.simulate_input("first");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("second");
    draw(cx);
    assert_eq!(text(&composer, cx), "first\nsecond");
    let typed = layout(cx);
    assert_eq!(typed.size.width, empty.size.width);
    composer.update_in(cx, |c, window, cx| {
        c.set_input(ComposerInput::default(), window, cx)
    });
    draw(cx);
    assert_eq!(layout(cx), empty);
}

#[gpui::test]
fn a_reply_grows_from_one_line_and_shrinks_back_without_replacing_the_editor(
    cx: &mut TestAppContext,
) {
    let (composer, _, cx) = setup(cx);
    let editor = composer.read_with(cx, |c, _| c.input.entity_id());
    let editor_style = |cx: &mut VisualTestContext| {
        composer.read_with(cx, |c, cx| {
            let input = c.input.read(cx);
            (
                input.prompt_text,
                input.placeholder_color.unwrap()(&cx.palette()),
            )
        })
    };
    let new_chat_style = editor_style(cx);
    let reply = ComposerInput {
        is_reply: true,
        ..Default::default()
    };
    composer.update_in(cx, |c, window, cx| c.set_input(reply, window, cx));
    assert_eq!(editor_style(cx), new_chat_style);
    let measure = |cx: &mut VisualTestContext| {
        draw(cx);
        let input = cx.debug_bounds("agent-composer-input").unwrap();
        let action = cx.debug_bounds("agent-composer-action").unwrap();
        assert!(input.right() <= action.left());
        input.size
    };
    let empty = measure(cx);
    assert!(empty.height < px(crate::theme::ty().left.content * 3.));
    cx.simulate_input("你好");
    assert_eq!(measure(cx), empty);
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("世界");
    let two = measure(cx);
    assert!(two.height > empty.height);
    assert_eq!(two.width, empty.width);
    assert_eq!(text(&composer, cx), "你好\n世界");
    cx.simulate_keystrokes("secondary-a backspace");
    assert_eq!(measure(cx), empty);
    assert_eq!(composer.read_with(cx, |c, _| c.input.entity_id()), editor);
}

#[gpui::test]
fn composer_respects_shared_chat_column_max_width(cx: &mut TestAppContext) {
    crate::localization::set_current("en");
    let (_composer, _log, cx) = setup(cx);
    cx.simulate_resize(size(px(1100.), px(400.)));
    draw(cx);
    let input = cx
        .debug_bounds("agent-composer-input")
        .expect("composer input");
    let action = cx
        .debug_bounds("agent-composer-action")
        .expect("composer action");
    let col_max = super::super::CHAT_COLUMN_MAX;
    let col_left = (1100. - col_max) / 2.;
    let col_right = col_left + col_max;
    assert!(
        f32::from(input.origin.x) >= col_left,
        "composer input sits inside centered {col_max}px column: {input:?}"
    );
    assert!(
        f32::from(action.right()) <= col_right + 1.,
        "composer action stays inside centered {col_max}px column: {action:?}"
    );
}

#[gpui::test]
fn studio_switch_preserves_the_active_editor_and_submits_once(cx: &mut TestAppContext) {
    check_editor_switch(cx, crate::features::ui_templates::studio_skin());
}

#[gpui::test]
fn afterglow_split_controls_preserve_editor_and_submit_once(cx: &mut TestAppContext) {
    check_editor_switch(cx, crate::features::ui_templates::afterglow_skin());
}

#[gpui::test]
fn template_inline_editor_keeps_the_draft_and_restores_normal_metrics(cx: &mut TestAppContext) {
    use po_ui_templates::ui::{Overrides, Scene};
    let mut skin = (*crate::features::ui_templates::official()).clone();
    let scene = Scene::render(
        &Default::default(),
        Overrides {
            chat: |ui, id| {
                po_ui_templates::ui::column()
                    .child(ui.task_bar(id))
                    .child(ui.status_region(id))
                    .child(ui.chat_stream(id).flex_1())
                    .child(ui.composer(id).compact().text_size(24.).line_height(32.))
            },
            ..Default::default()
        },
    );
    scene.validate(&Default::default()).unwrap();
    skin.scene = Some(std::sync::Arc::new(scene));
    check_editor_switch(cx, std::sync::Arc::new(skin));
}

fn check_editor_switch(
    cx: &mut TestAppContext,
    skin: std::sync::Arc<crate::features::ui_templates::Skin>,
) {
    let (composer, log, cx) = setup(cx);
    cx.simulate_resize(size(px(920.), px(480.)));
    let metrics =
        |cx: &mut VisualTestContext| composer.read_with(cx, |c, cx| c.input.read(cx).prompt_text);
    let normal = metrics(cx);
    let compact = skin.compact_composer();
    cx.simulate_input("你好");
    let before = composer.read_with(cx, |s, _| s.input.entity_id());
    composer.update(cx, |s, cx| s.set_skin(skin, cx));
    draw(cx);
    let input = cx.debug_bounds("agent-composer-input").unwrap();
    let send = cx.debug_bounds("agent-composer-action").unwrap();
    if compact {
        assert_eq!(metrics(cx), Some((24., 32.)));
    }
    assert!(
        input.right() <= send.left(),
        "editor {input:?} should sit beside send {send:?}"
    );
    assert_eq!(text(&composer, cx), "你好");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("世界");
    composer.update(cx, |s, cx| {
        s.set_skin(crate::features::ui_templates::official(), cx)
    });
    draw(cx);
    assert_eq!(text(&composer, cx), "你好\n世界");
    assert_eq!(composer.read_with(cx, |s, _| s.input.entity_id()), before);
    assert_eq!(metrics(cx), normal);
    cx.simulate_keystrokes("enter");
    assert_eq!(log.borrow().iter().filter(|l| *l == "submit").count(), 1);
}

#[gpui::test]
fn afterglow_controls_follow_capabilities_and_running_state(cx: &mut TestAppContext) {
    let (composer, log, cx) = setup(cx);
    composer.update_in(cx, |c, w, cx| {
        c.set_skin(crate::features::ui_templates::afterglow_skin(), cx);
        c.set_input(
            ComposerInput {
                accepts_files: true,
                ..Default::default()
            },
            w,
            cx,
        );
    });
    draw(cx);
    let attach = cx.debug_bounds("agent-template-attach").unwrap();
    let send = cx.debug_bounds("agent-composer-action").unwrap();
    assert!(attach.top() < send.top());
    cx.simulate_click(attach.center(), Modifiers::none());
    cx.simulate_click(send.center(), Modifiers::none());
    assert_eq!(log.borrow().as_slice(), ["pick files"]);
    composer.update_in(cx, |c, w, cx| {
        c.set_input(
            ComposerInput {
                accepts_files: false,
                running: true,
                ..Default::default()
            },
            w,
            cx,
        );
    });
    draw(cx);
    assert!(cx.debug_bounds("agent-template-attach").is_none());
    let stop = cx.debug_bounds("agent-composer-action").unwrap();
    cx.simulate_click(stop.center(), Modifiers::none());
    assert_eq!(log.borrow().as_slice(), ["pick files", "stop"]);
}
