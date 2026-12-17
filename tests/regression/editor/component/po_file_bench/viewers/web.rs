use super::*;
use crate::web_host::{MAX_LIVE_WEBVIEWS_PER_WINDOW, live_host_count};
use core::prelude::v1::test;
use std::cell::Cell;

fn dummy_content(label: &str) -> Content {
    Content {
        root: None,
        source: None,
        entry: Entry::Html(format!("<!doctype html><p>{label}</p>")),
        max_bytes: 0,
        assets: vec![],
        ipc: None,
        policy: None,
        frames: None,
        disk_assets: None,
        locked: false,
    }
}

struct Switcher {
    frames: Vec<Entity<WebFrame>>,
    active: usize,
}

impl Render for Switcher {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .children(self.frames.get(self.active).cloned())
    }
}

#[gpui::test]
fn wb20_webframe_find_evaluates_treewalker_search_and_parses_ipc_results(cx: &mut TestAppContext) {
    let (frame, cx) =
        cx.add_window_view(|_, _| WebFrame::new(Some(dummy_content("hello world")), false));
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    frame.read_with(cx, |f, cx| {
        assert_eq!(f.find(FindEvent::Query("hello".into()), cx), None);
        assert_eq!(f.find(FindEvent::Move { forward: true }, cx), None);
        assert_eq!(f.find(FindEvent::Close, cx), None);
        let scripts = f.evaluated_scripts();
        assert_eq!(scripts.len(), 3);
        assert!(scripts[0].contains(r#""action":"query""#));
        assert!(scripts[0].contains(r#""query":"hello""#));
        assert!(scripts[1].contains(r#""action":"move""#));
        assert!(scripts[2].contains(r#""action":"close""#));
    });
    assert_eq!(
        parse_find_result(r#"{"type":"poFindResult","current":2,"total":5}"#),
        Some((2, 5))
    );
    assert_eq!(parse_find_result(r#"{"type":"ready"}"#), None);
}

#[gpui::test]
fn document_overlays_leave_the_community_browser_visible_but_modal_overlays_hide_both(
    cx: &mut TestAppContext,
) {
    use crate::web_host::{Overlay, set_overlay, visible_host_count};
    let (switcher, cx) = cx.add_window_view(|_, cx| {
        let url = url::Url::parse("https://example.com/").unwrap();
        let frames = [dummy_content("document"), Content::same_origin_page(&url)]
            .into_iter()
            .map(|page| cx.new(|_| WebFrame::new(Some(page), false)))
            .collect();
        Switcher { frames, active: 0 }
    });
    for (active, overlay, expected) in [
        (0, Overlay::None, 1),
        (0, Overlay::Documents, 0),
        (1, Overlay::Documents, 1),
        (1, Overlay::All, 0),
        (0, Overlay::All, 0),
        (1, Overlay::None, 1),
    ] {
        switcher.update(cx, |s, cx| {
            s.active = active;
            cx.notify();
        });
        cx.update(|w, cx| {
            set_overlay(w, overlay);
            w.draw(cx).clear(cx);
            w.draw(cx).clear(cx);
            assert_eq!(visible_host_count(w), expected, "active page {active}");
        });
    }
}

#[gpui::test]
fn community_webviews_cannot_displace_pinned_hosts_or_exceed_the_window_cap(
    cx: &mut TestAppContext,
) {
    let (_, cx) = cx.add_window_view(|_, _| Switcher {
        frames: vec![],
        active: 0,
    });
    cx.update(|w, _| {
        let mut pinned: Vec<_> = (0..MAX_LIVE_WEBVIEWS_PER_WINDOW)
            .map(|_| WebHost::new_managed(w, dummy_content("pinned"), false, true).unwrap())
            .collect();
        let url = url::Url::parse("https://example.com/").unwrap();
        let open = || WebHost::new_managed(w, Content::same_origin_page(&url), false, false);
        assert!(open().is_err());
        assert!(pinned.iter().all(WebHost::is_alive));
        assert_eq!(live_host_count(w), MAX_LIVE_WEBVIEWS_PER_WINDOW);
        pinned.pop();
        let _page = open().unwrap();
        assert_eq!(live_host_count(w), MAX_LIVE_WEBVIEWS_PER_WINDOW);
    });
}

/// `VW-20` & `VW-40`: Opening > 6 `WebFrame`s in a window caps resident
/// `WebHost`s at `MAX_LIVE_WEBVIEWS_PER_WINDOW` (`6`), never evicts pinned
/// frames, and seamlessly recreates evicted frames with restore state when
/// shown again.
#[gpui::test]
fn live_webviews_per_window_stay_within_lru_cap_and_preserve_pinned_frames(
    cx: &mut TestAppContext,
) {
    let recreated_zero = Rc::new(Cell::new(0usize));
    let recreated_counter = recreated_zero.clone();

    let (switcher, cx) = cx.add_window_view(|_, cx| {
        let frames: Vec<Entity<WebFrame>> = (0..9)
            .map(|i| {
                let recreated_counter = recreated_counter.clone();
                cx.new(|_| {
                    let mut f = WebFrame::new(Some(dummy_content(&format!("page-{i}"))), false);
                    if i == 0 {
                        f.set_restore_script(Some("window.__restored = 42;".into()));
                        f.set_on_recreated(Some(Rc::new(move |_| {
                            recreated_counter.set(recreated_counter.get() + 1);
                        })));
                    }
                    if i == 1 {
                        f.set_pinned(true);
                    }
                    f
                })
            })
            .collect();
        Switcher { frames, active: 0 }
    });

    for idx in 0..9 {
        switcher.update(cx, |s, cx| {
            s.active = idx;
            cx.notify();
        });
        cx.update(|w, cx| {
            w.draw(cx).clear(cx);
            let live = live_host_count(w);
            assert!(
                live <= MAX_LIVE_WEBVIEWS_PER_WINDOW,
                "step {idx}: live={live} exceeded cap {MAX_LIVE_WEBVIEWS_PER_WINDOW}"
            );
        });
        cx.run_until_parked();
    }

    switcher.read_with(cx, |s, cx| {
        assert!(!s.frames[0].read(cx).is_resident());
        assert!(s.frames[1].read(cx).is_resident());
        assert!(!s.frames[2].read(cx).is_resident());
        assert!(s.frames[8].read(cx).is_resident());
    });

    switcher.update(cx, |s, cx| {
        s.active = 0;
        cx.notify();
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
        assert_eq!(live_host_count(w), MAX_LIVE_WEBVIEWS_PER_WINDOW);
    });
    cx.run_until_parked();

    assert_eq!(recreated_zero.get(), 1);
    switcher.read_with(cx, |s, cx| {
        assert!(s.frames[0].read(cx).is_resident());
        assert!(s.frames[1].read(cx).is_resident());
        assert_eq!(
            s.frames[0].read(cx).evaluated_scripts(),
            vec!["window.__restored = 42;".to_string()]
        );
    });
}

#[gpui::test]
fn fallback_card_exposes_actionable_native_controls_when_web_unavailable(cx: &mut TestAppContext) {
    let clicked = Rc::new(Cell::new(false));
    let clicked_cb = clicked.clone();
    let (frame, cx) = cx.add_window_view(|_, _| {
        let mut f = WebFrame::new(None, false);
        f.set_fallback_actions(vec![WebFallbackAction::view_source(move |_, _| {
            clicked_cb.set(true);
        })]);
        f.fail_for_test("Embedded web preview is not available on this platform.");
        f
    });
    cx.update(|w, cx| {
        w.draw(cx).clear(cx);
    });
    frame.read_with(cx, |f, _| {
        assert_eq!(f.fallback_actions().len(), 1);
        assert_eq!(f.fallback_actions()[0].label_key, "native.web.viewSource");
    });
    let action = frame.read_with(cx, |f, _| f.fallback_actions()[0].on_click.clone());
    cx.update(|w, cx| action(w, cx));
    assert!(clicked.get());
}
