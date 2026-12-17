use super::component_tests::open_html_surface;
use super::*;
use core::prelude::v1::test;

/// `TODO-94`: `rebind_name` updates `Interact`'s bound path and immediately
/// refreshes non-empty documents so `link_script`'s `sourceUrl` matches the
/// renamed file.
#[gpui::test]
fn rebind_name_refreshes_interact_source_url_and_path(cx: &mut TestAppContext) {
    cx.update(|cx| {
        if cx.try_global::<gpui_kit::component::Theme>().is_none() {
            gpui_kit::init(cx);
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    let site = root.join("site");
    std::fs::create_dir(&site).unwrap();
    std::fs::write(site.join("before.html"), "<body><p>Hello</p></body>").unwrap();
    let ws = crate::workspace::Workspace::open(&root).unwrap();

    let (_, cx) = cx.add_window_view(|_, _| EmptyPage);
    let surface: Rc<HtmlSurface> = cx.update(|window, cx| {
        Rc::new(open_html_surface(
            "html-rename",
            "site/before.html",
            "<!doctype html><html><body><p>Hello</p></body></html>",
            Some(ws),
            Some(site),
            window,
            cx,
        ))
    });

    cx.update(|_, cx| {
        let html_before = surface.interact.current_entry_html(cx).unwrap();
        assert!(html_before.contains("puppyone-preview://local/before.html"));
        surface.rebind_name("site/after.html", cx);
        assert_eq!(surface.interact.bound_name(), "site/after.html");
        let html_after = surface.interact.current_entry_html(cx).unwrap();
        assert!(
            html_after.contains("puppyone-preview://local/after.html"),
            "{html_after}"
        );
        assert!(!html_after.contains("before.html"));
    });
}
