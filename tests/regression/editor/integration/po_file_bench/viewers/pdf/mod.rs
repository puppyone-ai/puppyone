use super::*;
use core::prelude::v1::test;

#[cfg(unix)]
#[test]
fn pdf_workspace_source_uses_retained_authority_and_rechecks_revocation_before_opening() {
    use std::io::Read;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("workspace");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("a.pdf"), b"%PDF-1.7 admitted").unwrap();
    let ws = crate::workspace::Workspace::open(&root).unwrap();
    let resource = ws.resource(std::path::Path::new("a.pdf")).unwrap();
    let pdf::Source::Reader(open) = pdf_source(resource.clone()) else {
        panic!("Workspace PDF must use provider authority")
    };
    std::fs::rename(&root, temp.path().join("moved")).unwrap();
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("a.pdf"), b"%PDF-1.7 substituted").unwrap();
    let mut reader = open().unwrap();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, b"%PDF-1.7 admitted");
    let pdf::Source::Reader(open) = pdf_source(resource) else {
        unreachable!()
    };
    ws.revoke();
    assert!(matches!(open(), Err(Failure::Resource)));
    assert!(reader.read(&mut [0; 1]).is_err());
}

#[gpui::test]
fn pdf_input_failures_never_reach_ready_and_keep_the_retry_control(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (view, cx) = cx.add_window_view(|_, cx| PdfView::new("a.pdf".into(), cx));
    for case in ["missing", "revoked", "oversized", "empty", "html", "mime"] {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("a.pdf");
        std::fs::write(&path, pdf::test_pdf()).unwrap();
        let ws = crate::workspace::Workspace::open(temp.path()).unwrap();
        let mut resource = ws.resource(std::path::Path::new("a.pdf")).unwrap();
        match case {
            "missing" => std::fs::remove_file(&path).unwrap(),
            "revoked" => ws.revoke(),
            "oversized" => std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap()
                .set_len(crate::file_bench::registry::source_budget("a.pdf") + 1)
                .unwrap(),
            "empty" => std::fs::write(&path, b"").unwrap(),
            "html" => std::fs::write(&path, b"<html>error page</html>").unwrap(),
            "mime" => {
                // This provider deliberately reports application/octet-stream,
                // even though its bytes contain a valid PDF.
                let provider = Arc::new(crate::workspace::testing::Resources::default());
                provider
                    .bytes
                    .lock()
                    .unwrap()
                    .insert("a.pdf".into(), pdf::test_pdf());
                resource = crate::workspace::Workspace::from_provider(provider)
                    .unwrap()
                    .resource(std::path::Path::new("a.pdf"))
                    .unwrap();
            }
            _ => unreachable!(),
        }
        view.update(cx, |view, cx| view.load(Some(resource), cx));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            cx.run_until_parked();
            if view.read_with(cx, |view, _| view.phase != Phase::Checking) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "{case}");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let expected = if case == "oversized" {
            Failure::Limit
        } else {
            Failure::Resource
        };
        view.read_with(cx, |view, _| {
            assert_eq!(view.phase, Phase::Failed(expected), "{case}");
            assert!(view.pages.is_empty() && view.sizes.is_empty());
        });
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("pdf-retry").is_some(), "{case}");
    }
}

#[gpui::test]
fn a_non_pdf_reports_the_resource_failure_with_retry(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.pdf"), b"not a pdf").unwrap();
    let ws = crate::workspace::Workspace::open(dir.path()).unwrap();
    let resource = ws.resource(std::path::Path::new("a.pdf")).unwrap();
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut view = PdfView::new("a.pdf".into(), cx);
        view.load(Some(resource), cx);
        view
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while view.read_with(cx, |v, _| v.phase == Phase::Checking) {
        cx.run_until_parked();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    view.read_with(cx, |v, _| {
        assert_eq!(v.phase, Phase::Failed(Failure::Resource))
    });
}
