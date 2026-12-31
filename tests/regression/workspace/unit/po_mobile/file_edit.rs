use super::*;
use crate::{MarkKind, file_markup};

#[test]
fn registry_does_not_grant_writes_for_unknown_or_office_files() {
    use po_client::application::workspace::testing::Memory;
    let provider = Memory::new("memory://editor-registry/test/");
    let ws = Workspace::from_provider(Arc::new(provider)).unwrap();
    for file in [
        "a.mdx", "a.docx", "a.xlsx", "a.nope", "a.html", "a.pdf", "a.png",
    ] {
        assert_eq!(
            ws.mobile_editor(file).kind(),
            FileEditorKind::Preview,
            "{file}"
        );
    }
    for (file, kind) in [
        ("a.md", FileEditorKind::Markdown),
        ("a.csv", FileEditorKind::Csv),
        ("a.tsv", FileEditorKind::Tsv),
        ("a.json", FileEditorKind::Text),
        ("a.txt", FileEditorKind::Text),
    ] {
        assert_eq!(ws.mobile_editor(file).kind(), kind);
    }
}

#[test]
fn marks_are_utf16_and_opaque_blocks_do_not_emit_nested_styles() {
    let text = "---\nkey: **locked**\n---\n# 🐕中文 **好**\n- [x] hello\n\n|a|b|\n|-|-|\n|**x**|y|\n\n$$x$$\n";
    let marks = file_markup(text.into());
    let strong: Vec<_> = marks
        .iter()
        .filter(|m| m.kind == MarkKind::Strong)
        .collect();
    assert_eq!(strong.len(), 1);
    let m = strong[0];
    let utf16: Vec<_> = text.encode_utf16().collect();
    assert_eq!(
        String::from_utf16(&utf16[m.body_start as usize..m.body_end as usize]).unwrap(),
        "好"
    );
    for kind in [
        MarkKind::Heading,
        MarkKind::Task,
        MarkKind::Table,
        MarkKind::Locked,
    ] {
        assert!(marks.iter().any(|m| m.kind == kind));
    }
}
