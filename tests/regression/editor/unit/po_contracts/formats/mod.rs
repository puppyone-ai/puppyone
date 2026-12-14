use super::*;
use core::prelude::v1::test;

#[test]
#[should_panic(expected = "Unknown semantic kind for file format xlsx")]
fn invalid_declared_semantic_kind_fails_at_the_format_boundary() {
    let mut format = of("model.xlsx").clone();
    format.semantic_kind = Some("unknown-office-product".into());
    format.semantic_kind();
}

#[test]
fn office_families_keep_extension_specific_mime_types() {
    for (name, expected) in [
        ("report.doc", "application/msword"),
        (
            "report.docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
        ("book.xls", "application/vnd.ms-excel"),
        (
            "book.xlsb",
            "application/vnd.ms-excel.sheet.binary.macroEnabled.12",
        ),
        (
            "book.xlsm",
            "application/vnd.ms-excel.sheet.macroEnabled.12",
        ),
        (
            "book.xlsx",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ),
        (
            "slides.ppsx",
            "application/vnd.openxmlformats-officedocument.presentationml.slideshow",
        ),
        (
            "template.ots",
            "application/vnd.oasis.opendocument.spreadsheet-template",
        ),
    ] {
        assert_eq!(preferred_mime(name), Some(expected), "{name}");
    }
}

#[test]
fn semantic_identity_preserves_binary_admission_and_office_families() {
    for name in [
        "data.db",
        "data.db3",
        "data.sqlite",
        "data.sqlite3",
        "DATA.DB",
    ] {
        let format = of(name);
        assert_eq!(format.id, "database-candidate");
        assert_eq!(format.semantic_kind.as_deref(), Some("database"));
        assert_eq!(format.category, Category::Binary);
        assert_eq!(format.default_viewer, "database-preview");
        assert!(!format.editable);
        assert_eq!(format.ingest_strategy, "raw");
        for node in ["file", "binary"] {
            assert_eq!(semantic_kind(name, Some(node), None), "database");
        }
    }
    for mime in [
        "application/vnd.sqlite3",
        "application/x-sqlite3",
        "application/vnd.duckdb",
    ] {
        assert_eq!(resolve(None, Some(mime)).semantic_kind(), "database");
    }
    for name in ["data.db", "data.db3"] {
        assert_eq!(preferred_mime(name), Some("application/octet-stream"));
    }
    assert_eq!(semantic_kind("firmware.bin", None, None), "file");
    assert_eq!(
        semantic_kind("firmware.bin", Some("binary"), None),
        "binary"
    );
    assert_eq!(semantic_kind("unknown.unregistered", None, None), "file");
    assert_ne!(
        resolve(None, Some("application/octet-stream")).semantic_kind(),
        "database"
    );
    for (names, kind) in [
        (&["table.csv", "table.tsv", "table.ods"][..], "spreadsheet"),
        (&["table.xls", "table.xlsm", "table.xlsx"][..], "excel"),
        (&["proposal.doc", "proposal.docx"][..], "word"),
        (
            &["deck.ppt", "deck.pptx", "show.ppsx", "deck.odp"][..],
            "presentation",
        ),
        (&["movie.mp4", "movie.mov", "movie.webm"][..], "video"),
        (&["Knowledge.contextmap"][..], "context-map"),
    ] {
        for name in names {
            assert_eq!(semantic_kind(name, None, None), kind, "{name}");
        }
    }
    for (name, kind) in [
        ("proposal.docx", "word"),
        ("model.xlsx", "excel"),
        ("deck.pptx", "presentation"),
        ("Knowledge.contextmap", "context-map"),
    ] {
        assert_eq!(of(name).semantic_kind.as_deref(), Some(kind));
    }
}

#[test]
fn names_resolve_like_the_product_registry() {
    assert_eq!(of("README.md").id, "markdown");
    assert_eq!(of("docs/Guide.MARKDOWN").default_viewer, "markdown-editor");
    assert_eq!(of("data.csv").default_viewer, "csv-table");
    assert_eq!(of("photo.PNG").default_viewer, "image-preview");
    assert_eq!(of("src/index.ts").default_viewer, "monaco-code");
    // Compound extensions win over their last segment; exact names and
    // directory-qualified patterns win over extensions.
    assert_eq!(of("flow.puppyflow.json").id, "puppyflow");
    // v0.4.4: a whiteboard, in either spelling, ahead of plain JSON.
    for name in ["plan.excalidraw", "plan.excalidraw.json"] {
        let board = of(name);
        assert_eq!(board.id, "excalidraw");
        assert_eq!(board.semantic_kind(), "whiteboard");
        assert!(board.is_text_like());
    }
    assert_eq!(of("app.js.map").id, "json");
    assert_eq!(of("CMakeLists.txt").id, "cmake");
    assert_eq!(of("repo/.claude/agents/review.md").id, "markdown");
    assert_eq!(of("Dockerfile.dev").id, "dockerfile");
    assert!(of("archive.zip").category == Category::Archive);
    assert!(!of("blob.qqqq").is_known());
    assert_eq!(of("blob.qqqq").default_viewer, "binary-placeholder");
}

#[test]
fn duckdb_extensions_route_to_binary_placeholder() {
    for name in ["warehouse.duckdb", "warehouse.ddb", "WAREHOUSE.DUCKDB"] {
        let fmt = of(name);
        assert_eq!(fmt.id, "duckdb");
        assert_eq!(fmt.category, Category::Binary);
        assert_eq!(fmt.default_viewer, "binary-placeholder");
        assert!(!fmt.editable);
    }
    for name in ["app.db", "app.db3", "app.sqlite", "app.sqlite3"] {
        assert_eq!(of(name).default_viewer, "database-preview");
    }
}

#[test]
fn globs_and_matched_extensions_follow_the_product() {
    assert!(glob("**/.github/agents/*.md", ".github/agents/a.md"));
    assert!(glob("**/.github/agents/*.md", "repo/.github/agents/a.md"));
    assert!(!glob("*.md", "a/b.md"));
    assert!(glob("*.log.?", "server.log.1"));
    assert_eq!(
        matched_extension("flow.puppyflow.json").as_deref(),
        Some("puppyflow.json")
    );
    assert_eq!(
        matched_extension("archive.tar.gz").as_deref(),
        Some("tar.gz")
    );
    assert_eq!(matched_extension("notes.v2.txt").as_deref(), Some("txt"));
    assert_eq!(matched_extension("Makefile"), None);
}

#[test]
fn mime_types_fill_in_for_unregistered_names() {
    assert_eq!(
        resolve(Some("scan"), Some("image/x-thing")).id,
        "image-unknown"
    );
    let text = resolve(None, Some("text/x-custom; charset=utf-8"));
    assert_eq!((text.id.as_str(), text.editable), ("text-unknown", true));
    assert_eq!(
        resolve(None, Some("application/octet-stream")).id,
        "unknown"
    );
}

#[test]
fn semantic_kinds_and_extensions_follow_the_format() {
    assert_eq!(semantic_kind("a.md", None, None), "markdown");
    assert_eq!(semantic_kind("a.csv", None, None), "spreadsheet");
    assert_eq!(semantic_kind("a.qqqq", Some("image"), None), "image");
    assert_eq!(semantic_kind("a.qqqq", Some("nonsense"), None), "file");
    let docx = of("Report.DOCX");
    assert_eq!(
        resolved_extension(Some("Report.DOCX"), None, docx).as_deref(),
        Some("docx")
    );
    assert!(of("a.json").is_text_like());
    assert!(!of("a.png").is_text_like());
    // The extension's own MIME first, else the format's first MIME.
    assert_eq!(preferred_mime("old.doc"), Some("application/msword"));
    assert_eq!(preferred_mime("a.png"), Some("image/apng"));
    assert_eq!(
        resolved_extension(None, Some("application/vnd.ms-excel"), of("a.xlsx")).as_deref(),
        Some("xls")
    );
}

#[test]
fn every_default_viewer_is_declared_by_the_viewer_manifest() {
    let manifest: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../assets/formats/preset-viewers.json"
    ))
    .unwrap();
    let declared: Vec<String> = manifest["viewers"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|v| {
            std::iter::once(v["id"].as_str().unwrap().to_owned()).chain(
                v["formatViewerIds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|id| id.as_str().unwrap().to_owned()),
            )
        })
        .collect();
    for format in all().iter().chain([unknown()]) {
        // `json-table` is the product's special JSON route to `json`.
        let viewer = format.default_viewer.as_str();
        assert!(
            declared.iter().any(|d| d == viewer) || viewer == "json-table",
            "{} → {viewer}",
            format.id
        );
    }
}

#[test]
fn content_sniffing_detects_magic_signatures_utf8_and_respects_security_invariants() {
    // RG-31: every supported magic signature.
    let cases: &[(&[u8], &str, &str)] = &[
        (
            b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR",
            "png",
            "image-preview",
        ),
        (b"\xff\xd8\xff\xe0\x00\x10JFIF", "jpeg", "image-preview"),
        (b"GIF87a\x01\x00\x01\x00", "gif", "image-preview"),
        (b"GIF89a\x01\x00\x01\x00", "gif", "image-preview"),
        (b"RIFF\x24\x00\x00\x00WEBPVP8 ", "webp", "image-preview"),
        (b"%PDF-1.7\n1 0 obj\n", "pdf", "pdf-preview"),
        (
            b"SQLite format 3\0\x10\x00\x01\x01",
            "database-candidate",
            "database-preview",
        ),
        (b"PK\x03\x04\x14\x00\x00\x00", "zip", "binary-placeholder"),
        (
            b"\x1f\x8b\x08\x00\x00\x00\x00\x00",
            "gzip",
            "binary-placeholder",
        ),
        (b"ID3\x04\x00\x00\x00\x00\x00\x00", "mp3", "audio-preview"),
        (b"\xff\xfb\x90\x64\x00\x00", "mp3", "audio-preview"),
        (b"\x00\x00\x00\x18ftypisom", "mp4", "video-preview"),
        (
            b"OggS\x00\x02\x00\x00\x00\x00",
            "ogg-audio",
            "audio-preview",
        ),
        (b"RIFF\x2c\x00\x00\x00WAVEfmt ", "wav", "audio-preview"),
        (b"\0asm\x01\x00\x00\x00", "executable", "binary-placeholder"),
    ];
    for (magic, expected_id, expected_viewer) in cases {
        let fmt = sniff(magic).unwrap_or_else(|| panic!("expected match for {expected_id}"));
        assert_eq!(fmt.id, *expected_id);
        assert_eq!(fmt.default_viewer, *expected_viewer);
        assert!(!matches!(fmt.id.as_str(), "html" | "puppyone-app"));
    }

    // Plain UTF-8 text (including incomplete multi-byte sequence cut at 4096).
    let text_fmt = sniff("Hello, 世界!\nfn main() {}\n".as_bytes()).unwrap();
    assert_eq!(text_fmt.id, "text-unknown");
    assert_eq!(text_fmt.default_viewer, "plain-text");

    let mut cut = vec![b'a'; SNIFF_HEAD_BYTES - 2];
    // First 2 bytes of '世' (`E4 B8 96`) cut right at 4096.
    cut.extend_from_slice(&[0xe4, 0xb8]);
    assert_eq!(cut.len(), SNIFF_HEAD_BYTES);
    assert_eq!(sniff(&cut).unwrap().id, "text-unknown");

    // Incomplete UTF-8 BEFORE 4096 (short file) is genuinely invalid UTF-8.
    assert!(sniff(&[b'a', 0xe4, 0xb8]).is_none());
    // Empty, non-UTF-8 and NUL-containing binary return None.
    assert!(sniff(b"").is_none());
    assert!(sniff(b"\xfe\xff\x80\x90").is_none());
    assert!(sniff(b"hello\0world").is_none());

    // RG-01 security invariant: HTML / PuppyOne app payloads never sniff into executable viewers.
    for payload in [
        b"<!doctype html><html><body><script>alert(1)</script></body></html>".as_slice(),
        b"<html><head></head></html>".as_slice(),
        br#"{"name":"app","entry":"index.html","command":"npm run dev"}"#.as_slice(),
    ] {
        let fmt = resolve_with_sniff(Some("UNTITLED_BLOB"), None, Some(payload));
        assert_eq!(fmt.id, "text-unknown");
        assert_ne!(fmt.id, "html");
        assert_ne!(fmt.id, "puppyone-app");
    }

    // Disguised extensions: known extension wins over magic bytes; extensionless uses sniff.
    let txt_with_pdf = resolve_with_sniff(Some("notes.txt"), None, Some(b"%PDF-1.7\ndisguised"));
    assert_eq!(txt_with_pdf.id, "plaintext");
    assert_ne!(txt_with_pdf.id, "pdf");

    let md_with_png = resolve_with_sniff(
        Some("README.md"),
        None,
        Some(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"),
    );
    assert_eq!(md_with_png.id, "markdown");

    let extensionless_pdf =
        resolve_with_sniff(Some("README_BLOB"), None, Some(b"%PDF-1.7\n1 0 obj\n"));
    assert_eq!(extensionless_pdf.id, "pdf");

    let unknown_ext_png = resolve_with_sniff(
        Some("artifact.qqqq"),
        Some("application/octet-stream"),
        Some(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"),
    );
    assert_eq!(unknown_ext_png.id, "png");
}
