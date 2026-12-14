use super::*;
use core::prelude::v1::test;

#[test]
fn tile_icon_resources_resolve_dark_light_retina_and_every_file_family() {
    for (name, node_type, folder_empty, expected_kind) in [
        ("Archived", Some("folder"), false, "folder"),
        ("New Folder", Some("folder"), true, "folder-empty"),
        ("notes.md", None, false, "markdown"),
        ("codex-note.txt", None, false, "text"),
        ("contract.rtf", None, false, "document"),
        ("proposal.docx", None, false, "word"),
        ("Q4.pdf", None, false, "pdf"),
        ("budget.xlsx", None, false, "excel"),
        ("metrics.csv", None, false, "spreadsheet"),
        ("deck.pptx", None, false, "presentation"),
        ("index.html", None, false, "html"),
        ("main.rs", None, false, "code"),
        ("config.json", None, false, "json"),
        ("logo.png", None, false, "image"),
        ("memo.mp3", None, false, "audio"),
        ("demo.mp4", None, false, "video"),
        ("backup.zip", None, false, "archive"),
        ("events.duckdb", None, false, "database"),
        ("system.contextmap", None, false, "context-map"),
        ("release.puppyflow", None, false, "workflow"),
        ("sketch.excalidraw", None, false, "whiteboard"),
        ("tracker.puppyoneapp", None, false, "app"),
        ("libcore.dylib", None, false, "binary"),
        ("unknown.weirdext", None, false, "file"),
    ] {
        let icon = FileTileIcon::for_node(name, node_type.map(Into::into), None, "default")
            .folder_empty(folder_empty);
        let Resource::Embedded(dark_key) = icon.resource(2.0, true) else {
            panic!("expected embedded resource");
        };
        let Resource::Embedded(light_key) = icon.resource(2.0, false) else {
            panic!("expected embedded resource");
        };
        assert_eq!(
            dark_key.as_ref(),
            format!("file-tiles/{expected_kind}/dark/96")
        );
        assert_eq!(
            light_key.as_ref(),
            format!("file-tiles/{expected_kind}/light/96")
        );
        assert!(
            file_tile_svg(&dark_key).is_some(),
            "{name} dark SVG missing"
        );
        assert!(
            file_tile_svg(&light_key).is_some(),
            "{name} light SVG missing"
        );
    }

    // Small list-view icon resolves cleanly at 18px (36px physical @ 2x).
    let small = FileTileIcon::file("main.rs", "default").size_px(18.);
    let Resource::Embedded(key) = small.resource(2.0, true) else {
        panic!("expected embedded resource");
    };
    assert_eq!(key.as_ref(), "file-tiles/code/dark/36");
    assert!(file_tile_svg(&key).is_some());
}
