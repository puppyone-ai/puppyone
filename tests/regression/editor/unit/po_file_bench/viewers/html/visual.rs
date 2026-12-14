use super::*;
use core::prelude::v1::test;

fn change(from: usize, to: usize, insert: &str) -> Change {
    Change {
        from,
        to,
        insert: insert.into(),
    }
}

#[test]
fn utf16_changes_apply_to_the_mirror_or_are_refused() {
    let text = "<p>é😀x</p>";
    assert_eq!(
        apply(text, &[change(3, 4, "e"), change(6, 7, "y")]).as_deref(),
        Some("<p>e😀y</p>")
    );
    assert_eq!(apply(text, &[change(5, 5, "!")]), None);
    assert_eq!(apply(text, &[change(11, 12, "")]), None);
    assert_eq!(apply(text, &[change(3, 6, ""), change(4, 7, "")]), None);
    assert_eq!(apply(text, &[change(4, 3, "")]), None);
    assert_eq!(apply(text, &[]).as_deref(), Some(text));
    assert_eq!(
        apply(text, &[change(11, 11, "!")]).as_deref(),
        Some("<p>é😀x</p>!")
    );
}

#[test]
fn page_messages_are_typed_and_unknown_ones_are_ignored() {
    let edit: Inbound = serde_json::from_str(
        r#"{"type":"edit","generation":3,"edits":[{"from":1,"to":2,"insert":"a"}]}"#,
    )
    .unwrap();
    assert_eq!(
        edit,
        Inbound::Edit {
            generation: 3,
            edits: vec![change(1, 2, "a")]
        }
    );
    assert_eq!(
        serde_json::from_str::<Inbound>(r#"{"type":"history","direction":"redo"}"#).unwrap(),
        Inbound::History {
            direction: "redo".into()
        }
    );
    assert_eq!(
        serde_json::from_str::<Inbound>(r#"{"type":"prepared","request":9}"#).unwrap(),
        Inbound::Prepared { request: 9 }
    );
    assert_eq!(
        serde_json::from_str::<Inbound>(r#"{"type":"scroll","ratio":0.65}"#).unwrap(),
        Inbound::Scroll { ratio: 0.65 }
    );
    assert!(serde_json::from_str::<Inbound>(r#"{"type":"navigate","url":"x"}"#).is_err());
}

#[test]
fn the_entry_page_boots_the_bundle_without_letting_text_close_its_script() {
    let params = Params {
        text: "<p>x</p></script><script>alert(1)</script>\u{2028}".into(),
        name: "Report one.html".into(),
        folder: Some(PathBuf::from("/tmp")),
        assets: None,
        dark: true,
        enabled: true,
        budget: 1,
        initial_scroll: 0.25,
    };
    let html = page(&params, 4);
    assert!(html.contains("<script src=\"__assets__/html-visual.js\"></script>"));
    assert!(html.contains("class=\"dark\" data-initial-theme=\"dark\""));
    assert_eq!(html.matches("</script>").count(), 2);
    assert!(!html.contains('\u{2028}'));
    let boot = html
        .split("window.__PUPPYONE_HTML_VISUAL=")
        .nth(1)
        .and_then(|rest| rest.split("</script>").next())
        .unwrap();
    let boot: serde_json::Value = serde_json::from_str(boot).unwrap();
    assert_eq!(boot["text"], params.text);
    assert_eq!(boot["fileUrl"], "puppyone-local://local/Report%20one.html");
    assert_eq!(boot["canImport"], true);
    assert_eq!(boot["generation"], 4);
    assert_eq!(boot["messages"]["editor.html.editBlock"], "Edit block");
    // Block and link controls copy, projected ahead of the pin.
    assert_eq!(boot["messages"]["editor.html.moveUp"], "Move up");
    assert_eq!(boot["messages"]["editor.html.linkUrl"], "Link URL");
    assert!(html.contains("--po-canvas:"));
    assert!(html.contains("registerPrepare"));
}

#[test]
fn edit_mode_admits_html_documents_within_the_visual_budget() {
    assert!(admits("a.HTML", "<p>x</p>"));
    assert!(admits("a.htm", ""));
    assert!(!admits("a.xhtml", "<p>x</p>"));
    assert!(!admits("a.html", &"x".repeat(MAX_CHARS + 1)));
}
