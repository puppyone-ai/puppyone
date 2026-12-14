use super::*;
use core::prelude::v1::test;

fn viewer(path: &str) -> &'static str {
    resolve(&EditorDocument::local(path)).viewer.id
}

/// `databasePreviewContract.test.ts`: SQLite names, in any case, route
/// to the lazy database preview that reads a resource session in a
/// native worker, never a full-file buffer; a `.db` file keeps the
/// generic binary MIME and generic binary data never routes to it.
#[test]
fn sqlite_names_route_to_the_lazy_native_database_session() {
    use manifest::{Capability, ComputeIsolation, Runtime, Source, SurfaceIsolation};
    for name in ["sample.DB", "sample.db3", "sample.sqlite", "sample.sqlite3"] {
        let viewer = resolve(&EditorDocument::local(name)).viewer;
        let d = viewer.definition;
        assert_eq!(viewer.id, "database-preview", "{name}");
        assert_eq!(source_requirement(name), Source::ResourceSession);
        assert_eq!(
            (
                d.capability,
                d.surface_isolation,
                d.compute_isolation,
                d.runtime
            ),
            (
                Capability::Preview,
                SurfaceIsolation::Inline,
                ComputeIsolation::NativeProcess,
                Runtime::Lazy
            ),
            "{name}"
        );
    }
    assert_eq!(
        formats::preferred_mime("sample.db"),
        Some("application/octet-stream")
    );
    assert_ne!(
        formats::resolve(Some("unknown"), Some("application/octet-stream")).default_viewer,
        "database-preview"
    );
}

#[test]
fn source_budgets_follow_the_product_manifest() {
    assert_eq!(source_budget("a.md"), 16 * 1024 * 1024);
    assert_eq!(source_budget("a.txt"), 16 * 1024 * 1024);
    assert_eq!(source_budget("a.csv"), 8 * 1024 * 1024);
    assert_eq!(source_budget("a.json"), 8 * 1024 * 1024);
    assert_eq!(source_budget("a.html"), 4 * 1024 * 1024);
    assert_eq!(viewer_budget("office-preview"), 25 * 1024 * 1024);
    assert_eq!(viewer_budget("database-preview"), 8 * 1024 * 1024 * 1024);
    assert_eq!(viewer_budget("audio-preview"), 512 * 1024 * 1024);
    assert_eq!(viewer_budget("video-preview"), 2 * 1024 * 1024 * 1024);
    assert_eq!(format_byte_limit(8 * 1024 * 1024), "8 MB");
    assert_eq!(format_byte_limit(1500), "2 KB");
}

#[test]
fn rg31_content_sniffing_routes_extensionless_magic_and_utf8_without_overriding_extensions_or_executing_html()
 {
    let sniff_viewer = |path: &str, head: &[u8]| -> &'static str {
        resolve_with_head(&EditorDocument::local(path), Some(head))
            .viewer
            .id
    };
    // Magic numbers on extensionless files.
    assert_eq!(
        sniff_viewer("README_IMAGE", b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"),
        "image-preview"
    );
    assert_eq!(
        sniff_viewer("photo_blob", b"\xFF\xD8\xFF\xE0\x00\x10JFIF"),
        "image-preview"
    );
    assert_eq!(
        sniff_viewer("anim_blob", b"GIF89a\x01\x00"),
        "image-preview"
    );
    assert_eq!(
        sniff_viewer("webp_blob", b"RIFF\x24\x00\x00\x00WEBPVP8 "),
        "image-preview"
    );
    assert_eq!(sniff_viewer("manual_blob", b"%PDF-1.7\n%"), "pdf-preview");
    assert_eq!(
        sniff_viewer("cache_data", b"SQLite format 3\x00\x10\x00"),
        "database-preview"
    );
    assert_eq!(
        sniff_viewer("track_blob", b"ID3\x04\x00\x00\x00\x00\x00\x00"),
        "audio-preview"
    );
    assert_eq!(sniff_viewer("ogg_blob", b"OggS\x00\x02"), "audio-preview");
    assert_eq!(
        sniff_viewer("wav_blob", b"RIFF\x24\x00\x00\x00WAVEfmt "),
        "audio-preview"
    );
    assert_eq!(
        sniff_viewer("clip_blob", b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00"),
        "video-preview"
    );
    assert_eq!(
        sniff_viewer("gzip_blob", b"\x1f\x8b\x08\x00\x00\x00\x00\x00"),
        "document-placeholder"
    );
    assert_eq!(
        sniff_viewer("wasm_blob", b"\0asm\x01\x00\x00\x00"),
        "document-placeholder"
    );
    assert_eq!(
        sniff_viewer("archive_blob", b"PK\x03\x04\x14\x00\x00\x00"),
        "document-placeholder"
    );

    // UTF-8 text vs non-UTF-8 / NUL binary.
    assert_eq!(
        sniff_viewer("AUTHORS_NOTES", "Hello 世界!\nLine two.\n".as_bytes()),
        "text"
    );
    assert_eq!(
        sniff_viewer("raw_dump", b"\x00\xFF\xFE\x80\x01\x02"),
        "document-placeholder"
    );

    // Known extensions are NEVER overridden by sniffing (disguised extension).
    assert_eq!(
        sniff_viewer("disguised.txt", b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"),
        "text"
    );
    assert_eq!(sniff_viewer("notes.md", b"%PDF-1.7\n"), "markdown");

    // Sniffing NEVER selects executable HTML or App Preview viewers.
    let html_sniffed = sniff_viewer(
        "untrusted_payload",
        b"<!DOCTYPE html><html><body><script>alert(1)</script></body></html>",
    );
    assert_eq!(html_sniffed, "text");
    assert_ne!(html_sniffed, "html-artifact");
    assert_ne!(html_sniffed, "app-preview");
}

#[test]
fn documents_resolve_to_the_product_viewers() {
    assert_eq!(viewer("notes/README.md"), "markdown");
    assert_eq!(viewer("data/people.csv"), "csv-table");
    assert_eq!(viewer("src/main.rs"), "text");
    assert_eq!(viewer("package.json"), "json");
    assert_eq!(viewer("assets/logo.png"), "image-preview");
    assert_eq!(viewer("paper.pdf"), "pdf-preview");
    assert_eq!(viewer("Report.docx"), "office-preview");
    assert_eq!(viewer("song.mp3"), "audio-preview");
    assert_eq!(viewer("index.html"), "html-artifact");
    assert_eq!(viewer("model.glb"), "document-placeholder");
    assert_eq!(viewer("blob.qqqq"), "document-placeholder");
}

/// `publishes one immutable, versioned registry covering every source
/// shape`; `declares the layout and first-frame contract for every
/// preset Viewer`.
#[test]
fn the_registry_covers_every_source_shape_and_each_surface_contract() {
    use manifest::{
        ComputeIsolation, ContentSandbox, MemoryClass, ReadinessSignal, Runtime, Source as S,
        SurfaceIsolation, SurfacePreparation as P, SurfaceTrait,
    };
    let registry = registry();
    let shapes: HashSet<_> = registry
        .contributions
        .iter()
        .map(|v| format!("{:?}", v.definition.source))
        .collect();
    let expected: HashSet<_> = [
        S::Content,
        S::Resource,
        S::ContentAndResource,
        S::ResourceSession,
    ]
    .iter()
    .map(|s| format!("{s:?}"))
    .collect();
    assert_eq!(shapes, expected);
    let fallback = registry.fallback();
    assert_eq!(fallback.definition.source, S::None);
    assert_eq!(fallback.id, manifest::manifest().fallback_viewer_id);
    let ids: HashSet<&str> = registry
        .contributions
        .iter()
        .map(|v| v.id)
        .chain([fallback.id])
        .collect();
    let declared: HashSet<&str> = manifest::manifest()
        .viewers
        .iter()
        .map(|v| v.id.as_str())
        .collect();
    assert_eq!(ids, declared);
    let pdf = manifest::manifest().definition("pdf-preview").unwrap();
    assert_eq!(pdf.runtime, Runtime::Eager);
    assert_eq!(pdf.surface_isolation, SurfaceIsolation::Inline);
    assert_eq!(pdf.compute_isolation, ComputeIsolation::BrowserEngine);
    assert_eq!(pdf.content_sandbox, ContentSandbox::None);
    assert_eq!(pdf.resource_policy.memory_class, MemoryClass::Large);
    assert_eq!(pdf.resource_policy.max_source_bytes, 536_870_912);
    assert_eq!(
        (
            pdf.resource_policy.max_canvas_pixels,
            pdf.resource_policy.max_active_canvases,
            pdf.resource_policy.max_workers
        ),
        (0, 0, 0)
    );
    assert_eq!(
        (
            pdf.recovery_policy.max_automatic_retries,
            pdf.recovery_policy.supports_safe_mode
        ),
        (0, false)
    );
    assert_eq!(pdf.surface_preparation, P::RequiresVisible);
    assert_eq!(pdf.readiness_signal, ReadinessSignal::FramePaint);
    for (path, preparation) in [
        ("page.html", P::HiddenSafe),
        ("movie.mp4", P::RequiresVisible),
        ("photo.png", P::HiddenSafe),
    ] {
        let id = viewer(path);
        assert_eq!(
            manifest::manifest()
                .definition(id)
                .unwrap()
                .surface_preparation,
            preparation,
            "{path}"
        );
    }
    for v in &manifest::manifest().viewers {
        assert_eq!(
            v.source == S::None,
            v.resource_policy.max_source_bytes == 0,
            "{}",
            v.id
        );
        assert_eq!(
            v.compute_isolation == ComputeIsolation::Worker,
            v.resource_policy.max_workers > 0,
            "{}",
            v.id
        );
        assert_eq!(
            v.content_sandbox == ContentSandbox::SandboxedFrame,
            v.surface_traits.contains(&SurfaceTrait::Sandboxed),
            "{}",
            v.id
        );
    }
}

/// `viewerRegistryContract.test.ts`: `routes … through the
/// deterministic preset order` — the viewer, what the host hands it and
/// its capability.
#[test]
fn documents_route_to_their_viewer_source_and_capability() {
    use manifest::{Capability as C, Source as S};
    for (path, id, source, capability) in [
        ("Board.excalidraw", "excalidraw", S::Content, C::Edit),
        ("Board.excalidraw.json", "excalidraw", S::Content, C::Edit),
        ("Knowledge.contextmap", "context-map", S::Content, C::Edit),
        ("notes.md", "markdown", S::Content, C::Edit),
        ("settings.json", "json", S::Content, C::Edit),
        ("table.csv", "csv-table", S::Content, C::Edit),
        ("page.html", "html-artifact", S::ContentAndResource, C::Edit),
        ("photo.png", "image-preview", S::Resource, C::Preview),
        ("report.pdf", "pdf-preview", S::Resource, C::Preview),
        ("report.docx", "office-preview", S::Resource, C::Preview),
        ("sound.mp3", "audio-preview", S::Resource, C::Preview),
        ("movie.mp4", "video-preview", S::Resource, C::Preview),
        ("source.ts", "text", S::Content, C::Edit),
        ("scene.glb", "document-placeholder", S::None, C::Placeholder),
    ] {
        assert_eq!(viewer(path), id, "{path}");
        let definition = manifest::manifest().definition(id).unwrap();
        assert_eq!(
            (definition.source, definition.capability),
            (source, capability),
            "{path}"
        );
    }
}

#[test]
fn the_source_requirement_decides_what_the_host_reads() {
    assert!(source_requirement("a.md").reads_content());
    assert!(source_requirement("a.html").reads_content());
    assert_eq!(source_requirement("a.png"), Source::Resource);
    assert_eq!(source_requirement("a.zip"), Source::None);
}

#[test]
fn office_mime_routing_recovers_parser_dispatch_without_a_filename_extension() {
    for (mime, extension) in [
        ("application/msword", "doc"),
        (
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            "docx",
        ),
        (
            "application/vnd.ms-excel.sheet.binary.macroEnabled.12",
            "xlsb",
        ),
        ("application/vnd.ms-excel.sheet.macroEnabled.12", "xlsm"),
        (
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            "xlsx",
        ),
        (
            "application/vnd.openxmlformats-officedocument.presentationml.slideshow",
            "ppsx",
        ),
        (
            "application/vnd.oasis.opendocument.spreadsheet-template",
            "ots",
        ),
    ] {
        let mut document = EditorDocument::local("download");
        document.mime = Some(mime.into());
        let resolved = resolve(&document);
        assert_eq!(resolved.viewer.id, "office-preview", "{mime}");
        assert_eq!(resolved.resolved_extension.as_deref(), Some(extension));
        assert_eq!(resolved.viewer.source(), Source::Resource);
    }
    let mut document = EditorDocument::local("download");
    document.mime = Some("application/vnd.example.untrusted-office-lookalike".into());
    let resolved = resolve(&document);
    assert_eq!(resolved.viewer.id, "document-placeholder");
    assert_eq!(resolved.viewer.source(), Source::None);
    assert_eq!(resolved.resolved_extension, None);
}

#[test]
fn only_editable_viewers_on_editable_formats_edit() {
    let md = EditorDocument::local("a.md");
    let resolved = resolve(&md);
    assert!(resolved.viewer.editable(&resolved.view_match(&md), "# x"));
    let png = EditorDocument::local("a.png");
    let resolved = resolve(&png);
    assert!(!resolved.viewer.editable(&resolved.view_match(&png), ""));
}

#[test]
fn csv_semantics_do_not_override_format_policy_or_make_office_editable() {
    let mut csv = EditorDocument::local("Untitled.csv");
    csv.kind = "spreadsheet".into();
    csv.mime = Some("text/csv; charset=utf-8".into());
    let resolved = resolve(&csv);
    assert_eq!(resolved.viewer.id, "csv-table");
    assert!(
        resolved
            .viewer
            .editable(&resolved.view_match(&csv), "one,two")
    );
    let readonly = resolve(&EditorDocument::local("book.xlsx"));
    assert!(!resolved.viewer.editable(
        &ViewerMatch {
            document: &csv,
            format: readonly.format
        },
        "one,two"
    ));
    for name in ["book.xlsx", "report.docx", "slides.pptx", "table.ods"] {
        let doc = EditorDocument::local(name);
        let resolved = resolve(&doc);
        assert_eq!(resolved.viewer.id, "office-preview", "{name}");
        assert!(
            !resolved
                .viewer
                .editable(&resolved.view_match(&doc), "some text"),
            "{name}"
        );
    }
}

/// The product's pane fixture matrix (`EDITOR_PANE_CASES`): each fixture
/// resolves to its declared viewer, and together they cover every
/// registered viewer and the fallback.
#[test]
fn every_pane_fixture_selects_its_declared_viewer_and_all_viewers_are_covered() {
    const CASES: [(&str, &str, &str, &str, Option<&str>); 20] = [
        (
            "context-map",
            "context-map",
            "map.contextmap",
            "context-map",
            None,
        ),
        ("app", "app-preview", "demo.puppyoneapp", "app", None),
        ("markdown", "markdown", "note.md", "markdown", None),
        ("puppyflow", "puppyflow", "flow.puppyflow", "workflow", None),
        ("json", "json", "settings.json", "json", None),
        (
            "whiteboard",
            "excalidraw",
            "board.excalidraw",
            "whiteboard",
            None,
        ),
        (
            "csv",
            "csv-table",
            "table.csv",
            "spreadsheet",
            Some("text/csv"),
        ),
        (
            "tsv",
            "csv-table",
            "table.tsv",
            "spreadsheet",
            Some("text/tab-separated-values"),
        ),
        ("html", "html-artifact", "page.html", "html", None),
        ("image", "image-preview", "image.png", "image", None),
        ("pdf", "pdf-preview", "document.pdf", "pdf", None),
        ("database", "database-preview", "sample.db", "file", None),
        ("word", "office-preview", "document.docx", "document", None),
        (
            "spreadsheet",
            "office-preview",
            "workbook.xlsx",
            "spreadsheet",
            None,
        ),
        (
            "presentation",
            "office-preview",
            "slides.pptx",
            "presentation",
            None,
        ),
        ("audio", "audio-preview", "tone.wav", "audio", None),
        ("video", "video-preview", "clip.webm", "video", None),
        ("text", "text", "plain.txt", "text", None),
        ("code", "text", "worker.py", "code", None),
        (
            "fallback",
            "document-placeholder",
            "unknown.pane-binary",
            "file",
            None,
        ),
    ];
    for (id, expected, name, kind, mime) in CASES {
        let mut document = EditorDocument::local(name);
        document.kind = kind.into();
        document.mime = mime.map(str::to_owned);
        assert_eq!(resolve(&document).viewer.id, expected, "{id}");
    }
    let mut covered: Vec<&str> = CASES.iter().map(|case| case.1).collect();
    covered.sort_unstable();
    covered.dedup();
    let mut registered: Vec<&str> = registry()
        .contributions
        .iter()
        .map(|viewer| viewer.id)
        .chain([registry().fallback().id])
        .collect();
    registered.sort_unstable();
    assert_eq!(covered, registered);
    let mut ids: Vec<&str> = CASES.iter().map(|case| case.0).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), CASES.len());
}

#[test]
fn registries_breaking_the_contract_are_refused() {
    let all = builtin::contributions();
    // Incomplete: a declared viewer without an implementation.
    let partial = all
        .iter()
        .copied()
        .filter(|c| c.id != "pdf-preview")
        .collect();
    let error = ViewerRegistry::new(partial, builtin::fallback(), manifest())
        .err()
        .unwrap();
    assert!(error.contains("pdf-preview"), "{error}");
    // Duplicate ids.
    let mut twice = all.clone();
    twice.push(all[0]);
    assert!(ViewerRegistry::new(twice, builtin::fallback(), manifest()).is_err());
    // An editable viewer without its veto, and the wrong fallback.
    let mut vetoless = all.clone();
    let markdown = vetoless.iter_mut().find(|c| c.id == "markdown").unwrap();
    markdown.editable = None;
    assert!(ViewerRegistry::new(vetoless, builtin::fallback(), manifest()).is_err());
    let markdown = *all.iter().find(|c| c.id == "markdown").unwrap();
    assert!(ViewerRegistry::new(all.clone(), markdown, manifest()).is_err());
    // The shipped one is valid.
    assert_eq!(registry().fallback().id, "document-placeholder");
}
