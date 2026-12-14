use super::*;
use core::prelude::v1::test;

#[test]
fn the_page_boots_the_product_bundle_and_reads_only_typed_messages() {
    let boot = serde_json::json!({ "name": "a</script><script>x</script>.docx" });
    let html = page(&boot, false);
    assert!(html.contains(r#"<script src="__assets__/office-viewer.js">"#));
    assert!(!html.contains("a</script>"));
    assert_eq!(
        serde_json::from_str::<Inbound>(r#"{"type":"openUrl","url":"https://x"}"#).unwrap(),
        Inbound::OpenUrl {
            url: "https://x".into()
        }
    );
    assert!(serde_json::from_str::<Inbound>(r#"{"type":"navigate"}"#).is_err());
    assert!(convertible("rtf") && convertible("doc") && !convertible("docx"));
}
