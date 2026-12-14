use super::*;
use crate::platform::pdf::{Bitmap, TextRun as PdfTextRun, TileBitmap};
use core::prelude::v1::test;

#[gpui::test]
fn revoked_pdf_inputs_discard_late_open_and_page_replies_and_clear_cached_pages(
    cx: &mut TestAppContext,
) {
    let provider = Arc::new(crate::workspace::testing::Resources::default());
    provider
        .bytes
        .lock()
        .unwrap()
        .insert("a.pdf".into(), pdf::test_pdf());
    let ws = crate::workspace::Workspace::from_provider(provider).unwrap();
    let resource = ws.resource(std::path::Path::new("a.pdf")).unwrap();
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut view = PdfView::new("a.pdf".into(), cx);
        view.resource = Some(resource);
        view
    });
    view.update(cx, |view, cx| {
        view.receive(
            Reply::Opened {
                sizes: vec![pdf::PageSize {
                    width: 1.,
                    height: 1.,
                }],
                bookmarks: vec![],
            },
            cx,
        );
        view.receive(
            Reply::Page(pdf::Bitmap {
                page: 0,
                width: 1,
                height: 1,
                bgra: vec![255; 4],
                generation: view.generation,
            }),
            cx,
        );
        assert_eq!(view.phase, Phase::Ready);
        assert_eq!(view.pages.len(), 1);
    });
    ws.revoke();
    view.update(cx, |view, cx| {
        view.receive(
            Reply::Page(pdf::Bitmap {
                page: 1,
                width: 1,
                height: 1,
                bgra: vec![255; 4],
                generation: view.generation,
            }),
            cx,
        );
        view.receive(
            Reply::Opened {
                sizes: vec![pdf::PageSize {
                    width: 9.,
                    height: 9.,
                }],
                bookmarks: vec![],
            },
            cx,
        );
        assert_eq!(view.phase, Phase::Failed(Failure::Resource));
        assert!(view.pages.is_empty() && view.sizes.is_empty() && view.document.is_none());
    });
}

#[gpui::test]
fn pdf_rebinding_and_terminal_failure_fence_old_generation_callbacks(cx: &mut TestAppContext) {
    use crate::workspace::{contracts::*, ports::*, testing::Memory};
    use std::{
        io::Cursor,
        sync::{Condvar, Mutex},
        time::Duration,
    };
    cx.executor().allow_parking();
    type Gate = Arc<(Mutex<bool>, Condvar)>;
    struct Release(Gate);
    impl Drop for Release {
        fn drop(&mut self) {
            *self.0.0.lock().unwrap() = true;
            self.0.1.notify_all();
        }
    }
    struct Pending {
        memory: Memory,
        gate: Gate,
    }
    impl DataPort for Pending {
        fn descriptor(&self) -> Descriptor {
            self.memory.descriptor()
        }
        fn list(&self, _: &RelativePath) -> Result<Vec<Entry>> {
            Ok(vec![])
        }
    }
    impl DocumentStoragePort for Pending {
        fn read(&self, _: &RelativePath) -> Result<TextSnapshot> {
            Err(Error::unsupported())
        }
        fn write(&self, _: &RelativePath, _: &Revision, _: &str) -> Result<WriteResult> {
            Err(Error::unsupported())
        }
    }
    impl ResourcePort for Pending {
        fn preview(&self, _: &RelativePath) -> Result<PreviewData> {
            Ok(PreviewData::LocalFile("/provider-owned.pdf".into()))
        }
        fn preview_reader(&self, _: &RelativePath) -> Result<ResourceReader> {
            let (ready, timed) = self
                .gate
                .1
                .wait_timeout_while(
                    self.gate.0.lock().unwrap(),
                    Duration::from_secs(5),
                    |ready| !*ready,
                )
                .unwrap();
            if timed.timed_out() && !*ready {
                return Err(Error::new(
                    ErrorKind::Io,
                    "Test did not release PDF admission",
                ));
            }
            let bytes = pdf::test_pdf();
            Ok(ResourceReader {
                length: bytes.len() as u64,
                reader: Box::new(Cursor::new(bytes)),
            })
        }
    }
    impl ResourceWatchPort for Pending {
        fn watch(&self, _: &RelativePath, _: &Revision, _: Notify) -> Result<WatchSubscription> {
            Err(Error::unsupported())
        }
    }
    let gate: Gate = Arc::default();
    let _release = Release(gate.clone());
    let ws = crate::workspace::Workspace::from_provider(Arc::new(Pending {
        memory: Memory::new("memory://pdf-generation/project/"),
        gate,
    }))
    .unwrap();
    let resource = ws.resource(std::path::Path::new("a.pdf")).unwrap();
    let other = ws.resource(std::path::Path::new("b.pdf")).unwrap();
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut view = PdfView::new("a.pdf".into(), cx);
        view.load(Some(resource.clone()), cx);
        view.load(Some(other), cx);
        view.load(Some(resource), cx);
        assert_eq!(view.load, 3);
        view
    });
    view.update(cx, |view, cx| {
        view.receive_for(
            1,
            Reply::Opened {
                sizes: vec![pdf::PageSize {
                    width: 10.,
                    height: 10.,
                }],
                bookmarks: vec![],
            },
            cx,
        );
        view.receive_for(2, Reply::Failed(Failure::Limit), cx);
        assert_eq!(view.phase, Phase::Checking);
        assert!(view.sizes.is_empty());
        view.receive_for(3, Reply::Failed(Failure::Timeout), cx);
        view.receive_for(
            3,
            Reply::Opened {
                sizes: vec![pdf::PageSize {
                    width: 10.,
                    height: 10.,
                }],
                bookmarks: vec![],
            },
            cx,
        );
        view.receive_for(
            3,
            Reply::Page(pdf::Bitmap {
                page: 0,
                width: 1,
                height: 1,
                bgra: vec![255; 4],
                generation: view.generation,
            }),
            cx,
        );
        assert_eq!(view.phase, Phase::Failed(Failure::Timeout));
        assert!(view.pages.is_empty() && view.sizes.is_empty());
    });
}

/// `VW-10`, `VW-11` & `VW-40`: Continuous scrolling across `1,000` pages
/// keeps resident bitmap bytes strictly `<= MAX_BITMAP_BYTES` (`64 MiB`),
/// retains only `visible ± 2` pages, keeps old-generation bitmaps on zoom
/// until the replacement arrives, and switches to `<= 2048px` viewport tiles
/// when zoomed past `2.0`.
#[gpui::test]
fn scrolling_thousand_pages_bounds_bitmap_memory_and_high_zoom_uses_tiles(cx: &mut TestAppContext) {
    let provider = Arc::new(crate::workspace::testing::Resources::default());
    provider
        .bytes
        .lock()
        .unwrap()
        .insert("book-1000.pdf".into(), pdf::test_pdf());
    let ws = crate::workspace::Workspace::from_provider(provider).unwrap();
    let resource = ws.resource(std::path::Path::new("book-1000.pdf")).unwrap();
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut v = PdfView::new("book-1000.pdf".into(), cx);
        v.resource = Some(resource);
        v.viewport.set(Size {
            width: px(900.),
            height: px(800.),
        });
        v
    });

    let sizes = vec![
        PageSize {
            width: 612.,
            height: 792.,
        };
        1_000
    ];
    view.update(cx, |v, cx| {
        v.receive(
            Reply::Opened {
                sizes,
                bookmarks: vec![],
            },
            cx,
        );
    });

    // Each 800×1000 BGRA page bitmap is ~3.05 MiB: 1,000 pages would consume ~3.05 GiB!
    let (bw, bh) = (800u32, 1000u32);
    let single_page_bytes = (bw * bh * 4) as usize;
    for page in 0..1_000usize {
        view.update(cx, |v, cx| {
            v.scroll_to_page(page, cx);
            let generation = v.generation;
            v.receive(
                Reply::Page(Bitmap {
                    page,
                    width: bw,
                    height: bh,
                    bgra: vec![200u8; single_page_bytes],
                    generation,
                }),
                cx,
            );
            let resident = v.resident_bitmap_bytes();
            assert!(
                resident <= MAX_BITMAP_BYTES,
                "page {page}: resident {resident} > {MAX_BITMAP_BYTES}"
            );
            let keep = v.retain_window_range();
            assert!(v.pages.keys().all(|k| keep.contains(k)));
        });
    }

    // Verify zoom transition (`VW-10`): old generation stays on page 999 until new arrives.
    let gen_before = view.read_with(cx, |v, _| v.generation);
    view.update(cx, |v, cx| v.set_zoom(Some(1.5), cx));
    view.read_with(cx, |v, _| {
        assert_eq!(v.pages.get(&999).unwrap().generation, gen_before);
    });
    view.update(cx, |v, cx| {
        let new_gen = v.generation;
        v.receive(
            Reply::Page(Bitmap {
                page: 999,
                width: 1200,
                height: 1500,
                bgra: vec![180u8; 1200 * 1500 * 4],
                generation: new_gen,
            }),
            cx,
        );
        assert_eq!(v.pages.get(&999).unwrap().generation, new_gen);
        assert_eq!(v.pages.get(&999).unwrap().width, 1200);
        assert!(v.resident_bitmap_bytes() <= MAX_BITMAP_BYTES);
    });

    // High-zoom (`zoom = 3.0 > 2.0`, `VW-11`) computes viewport tiles <= 2048x2048.
    view.update(cx, |v, cx| {
        v.set_zoom(Some(3.0), cx);
        let scale = v.scale();
        let sz = v.sizes[999];
        assert!(v.is_tiled_page(sz, scale, 2.0));
        let y = v.page_top_y(999, scale);
        let (fw, fh, tiles) = v.visible_tiles_for_page(999, y, sz, scale, 2.0);
        assert!(fw > pdf::MAX_TILE_PX);
        assert!(!tiles.is_empty());
        for tr in &tiles {
            assert!(tr.width <= pdf::MAX_TILE_PX && tr.height <= pdf::MAX_TILE_PX);
        }
        let cur_gen = v.generation;
        let first_tile = tiles[0];
        v.receive(
            Reply::Tile(TileBitmap {
                page: 999,
                full_width: fw,
                full_height: fh,
                rect: first_tile,
                bgra: vec![255u8; (first_tile.width * first_tile.height * 4) as usize],
                generation: cur_gen,
            }),
            cx,
        );
        assert_eq!(v.tiles.len(), 1);
        assert!(v.resident_bitmap_bytes() <= MAX_BITMAP_BYTES);
    });
}

/// `VW-12`: Text selection + copy, host `FindBar` across evicted pages,
/// internal/external links, and document outline jump items.
#[gpui::test]
fn text_layer_supports_find_selection_copy_links_and_outline(cx: &mut TestAppContext) {
    let provider = Arc::new(crate::workspace::testing::Resources::default());
    provider
        .bytes
        .lock()
        .unwrap()
        .insert("spec.pdf".into(), pdf::test_pdf());
    let ws = crate::workspace::Workspace::from_provider(provider).unwrap();
    let resource = ws.resource(std::path::Path::new("spec.pdf")).unwrap();
    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut v = PdfView::new("spec.pdf".into(), cx);
        v.resource = Some(resource);
        v.viewport.set(Size {
            width: px(800.),
            height: px(600.),
        });
        v
    });
    let surface = PdfSurface { view: view.clone() };

    let sizes = vec![
        PageSize {
            width: 600.,
            height: 800.,
        };
        5
    ];
    let bookmarks = vec![
        BookmarkItem {
            title: "Introduction".into(),
            page: 0,
            depth: 0,
        },
        BookmarkItem {
            title: "Architecture".into(),
            page: 3,
            depth: 1,
        },
    ];

    view.update(cx, |v, cx| {
        v.receive(Reply::Opened { sizes, bookmarks }, cx);
        v.receive(
            Reply::Metadata(PageMetadata {
                page: 0,
                text: PageText {
                    page: 0,
                    full_text: "Hello Rust PDF Viewer".into(),
                    runs: vec![PdfTextRun {
                        byte_range: 0..21,
                        rect: PageRect {
                            x: 40.,
                            y: 60.,
                            width: 210.,
                            height: 14.,
                        },
                    }],
                },
                links: vec![
                    PageLink {
                        rect: PageRect {
                            x: 40.,
                            y: 100.,
                            width: 80.,
                            height: 16.,
                        },
                        target: LinkTarget::Page(4),
                    },
                    PageLink {
                        rect: PageRect {
                            x: 140.,
                            y: 100.,
                            width: 100.,
                            height: 16.,
                        },
                        target: LinkTarget::ExternalUrl("https://puppyone.ai/docs".into()),
                    },
                ],
            }),
            cx,
        );
        // Page 4 has NO resident bitmap in `v.pages`, yet Find searches it!
        v.receive(
            Reply::Metadata(PageMetadata {
                page: 4,
                text: PageText {
                    page: 4,
                    full_text: "Deep Rust Chapter".into(),
                    runs: vec![PdfTextRun {
                        byte_range: 0..17,
                        rect: PageRect {
                            x: 40.,
                            y: 120.,
                            width: 170.,
                            height: 14.,
                        },
                    }],
                },
                links: vec![],
            }),
            cx,
        );
    });

    // 1. Outline items & `find: true` in `PaneEntries`.
    let entries = cx.update(|_, cx| surface.pane(cx));
    assert!(entries.find);
    assert_eq!(entries.items.len(), 3); // Reload + 2 bookmarks
    cx.update(|w, cx| surface.pane_item(PaneItemId::PdfOutline(1), w, cx));
    assert_eq!(
        *view.read_with(cx, |v, _| v.visible_page_range()).start(),
        3
    );

    // 2. Host `FindBar` searches all pages even without bitmaps (`VW-12`).
    let res = cx.update(|w, cx| surface.find(FindEvent::Query("rust".into()), w, cx));
    assert_eq!(res, Some((1, 2)));
    let next = cx.update(|w, cx| surface.find(FindEvent::Move { forward: true }, w, cx));
    assert_eq!(next, Some((2, 2)));
    assert_eq!(
        *view.read_with(cx, |v, _| v.visible_page_range()).start(),
        4
    );
    assert_eq!(
        cx.update(|w, cx| surface.find(FindEvent::Close, w, cx)),
        None
    );

    // 3. Drag text selection + Copy (`⌘C` / `copy_selection`).
    view.update(cx, |v, cx| {
        // "Hello Rust PDF Viewer" at x=40..250 (10 pt per char): x=100..140 -> "Rust"
        v.begin_text_selection(0, 100., 66., cx);
        v.update_text_selection(0, 140., 66., cx);
        assert_eq!(v.selected_text().as_deref(), Some("Rust"));
        assert!(v.copy_selection(cx));
    });
    assert_eq!(
        cx.read_from_clipboard().and_then(|c| c.text()),
        Some("Rust".into())
    );

    // 4. Internal & external links.
    view.update(cx, |v, cx| {
        v.scroll_to_page(0, cx);
        let links = v.page_links.get(&0).unwrap().clone();
        v.activate_link(&links[0].target, cx);
        assert_eq!(*v.visible_page_range().start(), 4);
        v.activate_link(&links[1].target, cx);
    });
    assert_eq!(cx.opened_url().as_deref(), Some("https://puppyone.ai/docs"));
}
