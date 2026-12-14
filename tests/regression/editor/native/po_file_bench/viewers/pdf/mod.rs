use super::*;
use core::prelude::v1::test;

#[gpui::test]
fn native_pdf_retry_click_requests_fresh_input_and_a_new_reader_can_render(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    assert!(pdf::library_path().is_some());
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("a.pdf"), pdf::test_pdf()).unwrap();
    let ws = crate::workspace::Workspace::open(temp.path()).unwrap();
    let resource = ws.resource(std::path::Path::new("a.pdf")).unwrap();
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut view = PdfView::new("a.pdf".into(), cx);
        view.resource = Some(resource.clone());
        view.phase = Phase::Failed(Failure::Timeout);
        view
    });
    let retries = Rc::new(Cell::new(0));
    let count = retries.clone();
    let subscription = cx.update(|_, cx| {
        PdfSurface { view: view.clone() }.subscribe(
            Rc::new(move |event, _| {
                if matches!(event, SurfaceEvent::RetryInput) {
                    count.set(count.get() + 1);
                }
            }),
            cx,
        )
    });
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    let retry = cx.debug_bounds("pdf-retry").unwrap();
    cx.simulate_click(retry.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!(retries.get(), 1);
    cx.update(|_, cx| PdfSurface { view: view.clone() }.rebind_resource(&resource, cx));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        if view.read_with(cx, |v, _| {
            v.phase == Phase::Ready && v.pages.contains_key(&0)
        }) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "fresh input did not render after Retry"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    drop(subscription);
}

#[gpui::test]
fn a_pdf_opens_fits_the_pane_and_renders_its_page(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    assert!(
        pdf::library_path().is_some(),
        "PDFium missing: run tools/fetch-pdfium.py"
    );
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.pdf"), crate::platform::pdf::test_pdf()).unwrap();
    let ws = crate::workspace::Workspace::open(dir.path()).unwrap();
    let resource = ws.resource(std::path::Path::new("a.pdf")).unwrap();
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut view = PdfView::new("a.pdf".into(), cx);
        view.load(Some(resource), cx);
        view
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
        });
        if view.read_with(cx, |v, _| {
            v.phase == Phase::Ready && v.pages.contains_key(&0)
        }) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the page never rendered"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    view.read_with(cx, |v, _| {
        assert_eq!(v.sizes.len(), 1);
        assert!((v.effective_zoom() - 1.).abs() < 0.01 || v.effective_zoom() < 1.);
    });
    let before = view.read_with(cx, |v, _| v.generation);
    view.update(cx, |v, cx| v.step_zoom(1, cx));
    view.read_with(cx, |v, _| assert_eq!(v.generation, before + 1));
}
