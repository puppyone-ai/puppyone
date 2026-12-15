#[path = "webview/file_tests.rs"]
mod file_tests;
#[path = "webview/stream_tests.rs"]
mod stream_tests;
use super::*;

#[test]
fn disk_assets_serve_their_folder_only_and_never_as_resources() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("fonts/Virgil")).unwrap();
    std::fs::write(dir.path().join("fonts/Virgil/Virgil.woff2"), b"wOF2").unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.txt"), "x").unwrap();
    let content = Content {
        root: None,
        source: None,
        entry: Entry::Html("<p>board</p>".into()),
        max_bytes: 0,
        assets: vec![("excalidraw.js", b"x()")],
        ipc: None,
        policy: None,
        frames: None,
        disk_assets: Some(DiskAssets {
            prefix: "excalidraw",
            dir: dir.path().into(),
            bundles: Vec::new(),
        }),
        locked: false,
    }
    .prepare();
    let (status, mime, body) =
        respond(&content, "/__assets__/excalidraw/fonts/Virgil/Virgil.woff2");
    assert_eq!(
        (status, mime, body.as_slice()),
        (200, "font/woff2", &b"wOF2"[..])
    );
    // The embedded assets are still there; nothing leaves the folder.
    assert_eq!(respond(&content, "/__assets__/excalidraw.js").0, 200);
    assert_eq!(
        respond(&content, "/__assets__/excalidraw/fonts/none.woff2").0,
        404
    );
    assert_eq!(
        respond(&content, "/__assets__/excalidraw/../secret.txt").0,
        404
    );
    assert_eq!(respond(&content, "/__assets__/excalidrawfonts/x").0, 404);
    assert_eq!(
        respond_local(&content, "/__assets__/excalidraw/fonts/Virgil/Virgil.woff2").0,
        404
    );
}

#[test]
fn resources_stay_inside_the_granted_root_and_budget() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    std::fs::write(dir.path().join("assets/a b.css"), "body{}").unwrap();
    std::fs::write(dir.path().join("big.bin"), vec![0u8; 64]).unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.txt"), "x").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        outside.path().join("secret.txt"),
        dir.path().join("link.txt"),
    )
    .unwrap();
    let content = Content {
        root: Some(dir.path().into()),
        source: None,
        entry: Entry::Html("<p>hi</p>".into()),
        max_bytes: 32,
        assets: vec![("r.js", b"x()")],
        ipc: None,
        policy: None,
        frames: None,
        disk_assets: None,
        locked: false,
    }
    .prepare();
    assert_eq!(
        respond(&content, "/__assets__/r.js").1,
        "text/javascript; charset=utf-8"
    );
    assert_eq!(respond(&content, "/__assets__/missing.js").0, 404);
    assert_eq!(respond(&content, "/__entry__").0, 200);
    let (status, mime, body) = respond(&content, "/assets/a%20b.css");
    assert_eq!(
        (status, mime, body.as_slice()),
        (200, "text/css; charset=utf-8", &b"body{}"[..])
    );
    assert_eq!(respond(&content, "/../secret.txt").0, 404);
    assert_eq!(respond(&content, "/link.txt").0, 404);
    assert_eq!(respond(&content, "/big.bin").0, 413);
    assert_eq!(
        url_for("assets/a b.css"),
        "puppyone-preview://local/assets/a%20b.css"
    );
    assert_eq!(mime_for(Path::new("x.MP4")), "video/mp4");
    // The resource scheme never serves the page or its scripts.
    assert_eq!(respond_local(&content, "/__entry__").0, 404);
    assert_eq!(respond_local(&content, "/__assets__/r.js").0, 404);
    assert_eq!(respond_local(&content, "/assets/a%20b.css").0, 200);
    assert_eq!(
        local_url_for("a b.html"),
        "puppyone-local://local/a%20b.html"
    );
}

#[test]
fn imported_images_are_new_files_whose_bytes_match_their_name() {
    let dir = tempfile::tempdir().unwrap();
    let png = [137u8, 80, 78, 71, 13, 10, 26, 10, 0, 0];
    let name = "image-0c9d3f1e-6a1b-4f2e-9c3d-1a2b3c4d5e6f.png";
    import_image(dir.path(), name, &png).unwrap();
    assert_eq!(std::fs::read(dir.path().join(name)).unwrap(), png);
    // No replacement, no other names, no mislabelled bytes.
    assert!(import_image(dir.path(), name, &png).is_err());
    assert!(import_image(dir.path(), "../x.png", &png).is_err());
    assert!(
        import_image(
            dir.path(),
            "image-0c9d3f1e-6a1b-4f2e-9c3d-1a2b3c4d5e70.jpg",
            &png
        )
        .is_err()
    );
    let entry = Ipc(async_channel::unbounded().0);
    assert!(!entry.accept("about:srcdoc", "{}".into()));
}

/// `htmlImageImport.test.ts`: SVG, a mislabelled or empty file and one
/// over 20 MiB are refused without writing anything; a name with a
/// path never leaves the document folder; a failed write is reported.
#[test]
fn image_imports_refuse_unsafe_files_and_report_failed_writes() {
    let dir = tempfile::tempdir().unwrap();
    let uuid = "0c9d3f1e-6a1b-4f2e-9c3d-1a2b3c4d5e6f";
    let png = |len: usize| {
        let mut bytes = vec![137u8, 80, 78, 71, 13, 10, 26, 10];
        bytes.resize(len.max(8), 0);
        bytes
    };
    for (name, bytes) in [
        (format!("image-{uuid}.svg"), b"<svg></svg>".to_vec()),
        (
            format!("image-{uuid}.png"),
            b"<script>bad()</script>".to_vec(),
        ),
        (format!("image-{uuid}.png"), Vec::new()),
        (format!("image-{uuid}.png"), png(20 * 1024 * 1024 + 1)),
        (format!("../private/image-{uuid}.png"), png(9)),
    ] {
        assert!(import_image(dir.path(), &name, &bytes).is_err(), "{name}");
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    let missing = dir.path().join("missing-folder");
    assert!(import_image(&missing, &format!("image-{uuid}.png"), &png(9)).is_err());
}

struct Memory;
impl ResourceSource for Memory {
    fn read(&self, relative: &Path) -> Option<Vec<u8>> {
        match relative.to_str()? {
            "style.css" => Some(b"body{}".to_vec()),
            "img/a.png" => Some(vec![0; 10]),
            "img/b.png" => Some(vec![0; 10]),
            _ => None,
        }
    }
}

#[test]
fn a_provider_source_serves_normal_paths_within_its_budgets() {
    let content = Content {
        root: None,
        source: Some(Source(std::sync::Arc::new(Budgeted::new(Memory, 2, 15)))),
        entry: Entry::Html("<p>hi</p>".into()),
        max_bytes: 64,
        assets: vec![],
        ipc: None,
        policy: None,
        frames: None,
        disk_assets: None,
        locked: false,
    }
    .prepare();
    assert_eq!(respond(&content, "/style.css").0, 200);
    assert_eq!(respond(&content, "/../style.css").0, 404);
    // The second distinct resource fits the reference budget but the
    // total crosses 15 bytes; a third is past the reference budget.
    assert_eq!(respond(&content, "/img/a.png").0, 404);
    assert_eq!(respond(&content, "/img/b.png").0, 404);
}

/// A resource that exists but cannot be read now is a `503`, not a
/// missing file, and the page's owner hears which one it was; a file
/// that is not there is not reported.
#[test]
fn an_unreadable_resource_is_unavailable_and_reported_and_a_missing_one_is_not() {
    let reader = Source::with_size(
        |_| None,
        |relative| match relative.to_str() {
            Some("page.js") => Err(SourceError::Unavailable),
            Some("style.css") => Ok(b"body{}".to_vec()),
            _ => Err(SourceError::NotFound),
        },
    );
    let (unavailable, reports) = async_channel::unbounded();
    let budgeted = Budgeted::new(reader, 8, 1024);
    let content = Content {
        root: None,
        source: Some(Source(std::sync::Arc::new(Reporting::new(
            budgeted,
            unavailable,
        )))),
        entry: Entry::Html("<p>hi</p>".into()),
        max_bytes: 64,
        assets: vec![],
        ipc: None,
        policy: None,
        frames: None,
        disk_assets: None,
        locked: false,
    }
    .prepare();
    assert_eq!(respond(&content, "/page.js").0, 503);
    assert_eq!(respond(&content, "/missing.js").0, 404);
    assert_eq!(respond(&content, "/style.css").0, 200);
    assert_eq!(reports.try_recv(), Ok(PathBuf::from("page.js")));
    assert!(reports.try_recv().is_err());
}

#[test]
fn oversized_provider_resource_checks_size_before_read_and_returns_413() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let reads = Arc::new(AtomicUsize::new(0));
    let reads_in_cb = reads.clone();
    let reader = Source::with_size(
        |relative| match relative.to_str()? {
            "huge.mp4" => Some(128),
            "fit.css" => Some(6),
            "unprobed_big.bin" => None,
            _ => None,
        },
        move |relative| match relative.to_str() {
            Some("huge.mp4") => {
                reads_in_cb.fetch_add(1, Ordering::SeqCst);
                Ok(vec![0u8; 128])
            }
            Some("fit.css") => {
                reads_in_cb.fetch_add(1, Ordering::SeqCst);
                Ok(b"body{}".to_vec())
            }
            Some("unprobed_big.bin") => {
                reads_in_cb.fetch_add(1, Ordering::SeqCst);
                Ok(vec![1u8; 64])
            }
            _ => Err(SourceError::NotFound),
        },
    );
    let content = Content {
        root: None,
        source: Some(Source(Arc::new(Budgeted::new(reader, 8, 32)))),
        entry: Entry::Html("<p>hi</p>".into()),
        max_bytes: 32,
        assets: vec![],
        ipc: None,
        policy: None,
        frames: None,
        disk_assets: None,
        locked: false,
    };
    // Pre-read size check rejects `huge.mp4` with HTTP 413 without reading bytes into memory.
    assert_eq!(respond(&content.clone().prepare(), "/huge.mp4").0, 413);
    assert_eq!(
        reads.load(Ordering::SeqCst),
        0,
        "oversized resource with known size must not be read into memory"
    );
    // Unprobed oversized single resource also returns HTTP 413 (not 404).
    assert_eq!(
        respond(&content.clone().prepare(), "/unprobed_big.bin").0,
        413
    );
    assert_eq!(reads.load(Ordering::SeqCst), 1);
    // Normal in-budget resource still succeeds with 200, and missing resource returns 404.
    assert_eq!(respond(&content.clone().prepare(), "/fit.css").0, 200);
    assert_eq!(respond(&content.clone().prepare(), "/missing.png").0, 404);
}
