use super::*;
use core::prelude::v1::test;

#[test]
fn the_file_type_is_the_upper_cased_extension() {
    assert_eq!(file_type("assets/model.glb").as_deref(), Some("GLB"));
    assert_eq!(file_type(".env"), None);
    assert_eq!(file_type("Makefile"), None);
    assert_eq!(file_type("trailing."), None);
    assert_eq!(format_file_size(512), "512 B");
    assert_eq!(format_file_size(2048), "2.0 KB");
}

#[gpui::test]
fn local_placeholder_resolves_preview_and_size_within_timeout(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().unwrap();
    let img = image::RgbaImage::from_pixel(64, 48, image::Rgba([60, 140, 220, 255]));
    let mut buf = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut buf, image::ImageFormat::Png)
        .unwrap();
    let raw = buf.into_inner();
    let expected_len = raw.len() as u64;
    std::fs::write(dir.path().join("asset.qqqq"), &raw).unwrap();
    let ws = Workspace::open(dir.path()).unwrap();
    let resource = ws.resource(Path::new("asset.qqqq")).unwrap();

    let (view, cx) = cx.add_window_view(|_, cx| {
        let mut preview = DocumentPreview::new("Binary file".into(), "asset.qqqq".into(), Some(ws));
        preview.rebind_resource(&resource, cx);
        preview
    });

    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while !view.read_with(cx, |v, _| v.settled) {
        cx.run_until_parked();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(10));
    }

    view.read_with(cx, |v, _| {
        assert!(v.local_path.is_some());
        assert_eq!(v.byte_size, Some(expected_len));
        assert_eq!(v.file_type.as_deref(), Some("QQQQ"));
        if crate::platform::capabilities::Capabilities::probe()
            .quick_look_thumbnails
            .is_available()
        {
            assert!(v.thumbnail.is_some());
        }
    });
}
