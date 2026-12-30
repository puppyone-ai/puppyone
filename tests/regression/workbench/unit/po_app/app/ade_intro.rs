use super::*;
use core::prelude::v1::test;

#[test]
fn desktop_scene_is_an_offline_locked_document() {
    for dark in [true, false] {
        let (tx, _) = async_channel::bounded(1);
        let page = content(Ipc(tx), dark, false, true, false);
        assert!(page.locked && page.root.is_none() && page.source.is_none());
        assert!(page.policy.unwrap().contains("default-src 'none'"));
        let Entry::Html(html) = page.entry else {
            panic!("expected embedded scene")
        };
        assert!(html.len() < page.max_bytes as usize);
        assert!(html.contains(if dark {
            r#"body class="dark""#
        } else {
            r#"body class="light""#
        }));
        assert!(html.contains(r#""replay":false"#));
        assert!(!html.contains(r#"id="bar""#) && !html.contains("<script src="));
    }
}

#[test]
fn onboarding_bridge_keeps_only_the_reviewed_provider_ids_in_scene_order() {
    assert_eq!(
        PRODUCTS,
        &[
            "claude",
            "codex",
            "antigravity",
            "cursor",
            "opencode",
            "github-copilot",
            "pi",
            "hermes",
        ]
    );
    let specs = po_provider_catalog::builtin_specs();
    for &id in PRODUCTS {
        assert!(specs.iter().any(|spec| spec.id.as_str() == id), "{id}");
    }
}

#[test]
fn bridge_accepts_a_review_draft_but_no_arbitrary_native_commands() {
    let Message::Create { draft } = serde_json::from_str(
        r#"{"action":"create","draft":{"shape":"imacg3","color":"5c8a8a","name":"Bondi","emails":["lin@example.com"]}}"#
    ).unwrap() else { panic!("missing draft") };
    assert_eq!(draft.name, "Bondi");
    assert!(serde_json::from_str::<Message>(r#"{"action":"openUrl"}"#).is_err());
    assert!(serde_json::from_str::<Message>(r#"{"action":"create","draft":{}}"#).is_err());
}
