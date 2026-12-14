use super::*;
use crate::agent::contract::dto::{Model, RuntimeReadiness};
use gpui::TestAppContext;

pub(super) fn readiness(status: &str, code: &str, message: &str) -> RuntimeReadiness {
    RuntimeReadiness {
        status: status.into(),
        code: code.into(),
        message: message.into(),
        ..Default::default()
    }
}

pub(super) fn ready_with(model: &str) -> RuntimeInspection {
    RuntimeInspection {
        readiness: Some(readiness("ready", "READY", "Cursor is ready.")),
        models: vec![Model {
            id: model.into(),
            model: model.into(),
            display_name: model.into(),
            ..Default::default()
        }],
        commands: Some(vec![]),
        warnings: vec!["noise".into()],
        ..Default::default()
    }
}

#[gpui::test]
fn a_sign_in_keeps_the_models_and_a_ready_check_restores_them(cx: &mut TestAppContext) {
    let book = cx.new(|_| ModelBook::open(None));
    book.update(cx, |book, cx| {
        assert!(book.wants_check("cursor", 0));
        book.record("cursor", Ok(ready_with("auto")), cx);
        assert_eq!(book.access("cursor"), Some(Access::Ready));
        let models = book.models("cursor").expect("ready models");
        assert_eq!(models.models[0].id, "auto");
        assert!(models.commands.is_none() && models.warnings.is_empty());
        assert!(!book.wants_check("cursor", crate::clock::now_ms()));

        let signed_out = RuntimeInspection {
            readiness: Some(readiness(
                "installed-not-authenticated",
                "AUTHENTICATION_EXPIRED",
                "Cursor Agent's local sign-in has expired.",
            )),
            ..Default::default()
        };
        book.record("cursor", Ok(signed_out), cx);
        assert!(book.needs_sign_in("cursor"));
        assert!(book.models("cursor").is_none());
        assert_eq!(
            book.message("cursor"),
            Some("Cursor Agent's local sign-in has expired.")
        );
        // Not ready: every menu opening checks it again.
        assert!(book.wants_check("cursor", crate::clock::now_ms()));

        book.record("cursor", Ok(ready_with("composer")), cx);
        assert_eq!(book.models("cursor").unwrap().models[0].id, "composer");
    });
}

#[gpui::test]
fn failures_and_staleness_ask_for_a_new_check(cx: &mut TestAppContext) {
    let book = cx.new(|_| ModelBook::open(None));
    book.update(cx, |book, cx| {
        book.record("codex", Ok(ready_with("gpt")), cx);
        let now = crate::clock::now_ms();
        assert!(!book.wants_check("codex", now));
        assert!(book.wants_check("codex", now + FRESH_MS));
        book.mark_stale(cx);
        assert!(book.wants_check("codex", now));
        book.record("codex", Err("The Agent host is unavailable.".into()), cx);
        assert_eq!(book.access("codex"), Some(Access::Unavailable));
        assert!(!book.needs_sign_in("codex"));
    });
}

/// The book never files one Agent's models under another's name.
#[gpui::test]
fn an_answer_about_another_agent_is_not_filed_under_this_one(cx: &mut TestAppContext) {
    let book = cx.new(|_| ModelBook::open(None));
    book.update(cx, |book, cx| {
        let mut foreign = ready_with("gemini-3");
        foreign.selected_runtime_id = Some("antigravity".into());
        book.record("codex", Ok(foreign), cx);
        assert!(book.models("codex").is_none());
        assert_eq!(book.access("codex"), Some(Access::Unavailable));

        let mut own = ready_with("gpt-5.5");
        own.selected_runtime_id = Some("codex".into());
        book.record("codex", Ok(own), cx);
        assert_eq!(book.models("codex").unwrap().models[0].id, "gpt-5.5");
        assert_eq!(book.access("codex"), Some(Access::Ready));
    });
}

#[gpui::test]
fn a_rescan_discards_an_inspection_already_in_flight(cx: &mut TestAppContext) {
    let book = cx.new(|_| ModelBook::open(None));
    let (send, receive) = tokio::sync::oneshot::channel::<RuntimeInspection>();
    book.update(cx, |book, cx| {
        book.check(
            "cursor".into(),
            Box::pin(async move { receive.await.map_err(|_| "dropped".to_string()) }),
            false,
            cx,
        );
        book.mark_stale(cx);
        book.check(
            "cursor".into(),
            Box::pin(async { Ok(ready_with("new")) }),
            false,
            cx,
        );
    });
    cx.run_until_parked();
    let _ = send.send(ready_with("old"));
    cx.run_until_parked();
    book.read_with(cx, |book, _| {
        assert_eq!(book.models("cursor").unwrap().models[0].id, "new");
        assert!(!book.is_checking("cursor"));
    });
}

#[gpui::test]
fn startup_failure_keeps_saved_models_and_never_loops(cx: &mut TestAppContext) {
    let book = cx.new(|_| ModelBook::open(None));
    book.update(cx, |book, cx| {
        book.record("cursor", Ok(ready_with("cached")), cx);
        book.mark_stale(cx);
        assert!(book.claim_startup("cursor"));
        book.check(
            "cursor".into(),
            Box::pin(async { Err("offline".into()) }),
            true,
            cx,
        );
        assert!(!book.wants_check("cursor", crate::clock::now_ms()));
    });
    cx.run_until_parked();
    book.update(cx, |book, _| {
        assert!(!book.claim_startup("codex"));
        assert!(book.wants_check("cursor", crate::clock::now_ms()));
        assert_eq!(book.models("cursor").unwrap().models[0].id, "cached");
    });
}

#[gpui::test]
fn one_check_runs_at_a_time_and_lands_in_the_book(cx: &mut TestAppContext) {
    let book = cx.new(|_| ModelBook::open(None));
    let (send, receive) = tokio::sync::oneshot::channel::<RuntimeInspection>();
    book.update(cx, |book, cx| {
        book.check(
            "cursor".into(),
            Box::pin(async move { receive.await.map_err(|_| "dropped".to_string()) }),
            false,
            cx,
        );
        assert!(book.is_checking("cursor"));
        assert!(!book.wants_check("cursor", 0));
        // A second request while the first runs is the same check.
        book.check(
            "cursor".into(),
            Box::pin(async { panic!("a second check must not run") }),
            false,
            cx,
        );
    });
    send.send(ready_with("auto")).unwrap();
    cx.run_until_parked();
    book.read_with(cx, |book, _| {
        assert!(!book.is_checking("cursor"));
        assert_eq!(book.access("cursor"), Some(Access::Ready));
    });
}
