use super::{ASPECT, LINUX, MAC, NATURAL_PX, PHONE, ROOM, WINDOWS, assign, raster_px};
use gpui::SvgRenderer;
use std::sync::Arc;

#[test]
fn a_computer_gets_a_drawing_of_its_system_and_keeps_it() {
    let list = [
        (Some("darwin"), "local"),
        (Some("linux"), "project-1"),
        (Some("win32"), "remote-1"),
        (Some("linux"), "project-2"),
        (Some("macos"), "remote-2"),
        (Some("linux"), "project-3"),
        (Some("plan9"), "remote-3"),
        (None, "remote-4"),
    ];
    let given = assign(&list);
    for (i, own) in [(0, MAC), (1, LINUX), (2, WINDOWS), (3, LINUX), (4, MAC), (5, LINUX)] {
        assert!(own.contains(&given[i].unwrap()), "{:?}", list[i]);
    }
    assert_eq!(&given[6..], [None, None]);
    // Nobody shares one while another is free.
    assert_ne!(given[0], given[4]);
    let linux: std::collections::HashSet<_> = [given[1], given[3], given[5]].into();
    assert_eq!(linux.len(), 3);
    // Another order in the list changes nothing.
    let mut turned = list;
    turned.reverse();
    let mut again = assign(&turned);
    again.reverse();
    assert_eq!(again, given);
}

#[test]
fn every_drawing_is_shipped_and_drawn_edge_to_edge() {
    let svg = SvgRenderer::new(Arc::new(()));
    for path in MAC.iter().chain(WINDOWS).chain(LINUX).chain([&PHONE]) {
        let bytes = crate::assets::embedded(path).unwrap_or_else(|| panic!("{path}"));
        // It is one flat drawing: nothing it would have to fetch, no words.
        let source = std::str::from_utf8(bytes).unwrap();
        assert!(!source.contains("<image") && !source.contains("<text"), "{path}");
        let picture = svg.render_single_frame(bytes, 1.).unwrap();
        let size = picture.size(0);
        let (w, h) = (size.width.0 as f32, size.height.0 as f32);
        assert_eq!(w, NATURAL_PX, "{path}");
        assert!((w / h - ASPECT).abs() < 0.01, "{path}");
        let pixels = picture.as_bytes(0).unwrap();
        assert!(pixels.chunks_exact(4).all(|pixel| pixel[3] == 255), "{path}");
    }
}

#[test]
fn a_drawing_is_rasterised_near_the_size_it_is_shown_at() {
    for width in 130..900 {
        for scale in [1., 1.5, 2.] {
            let (shown, px) = (width as f32 * scale, raster_px(width as f32, scale) as f32);
            assert!(px >= shown * ROOM, "{width} at {scale}");
            // Below half its size its edges would be jagged.
            assert!(shown < 240. || px <= shown * 2., "{width} at {scale}");
        }
    }
    // A resize within a step draws nothing again.
    assert_eq!(raster_px(210., 2.), raster_px(260., 2.));
}
