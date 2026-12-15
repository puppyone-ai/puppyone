#[path = "pdf/resource_tests.rs"]
mod resource_tests;
use super::*;

#[cfg(feature = "native-probes")]
pub(super) fn owner() -> super::super::tasks::Owner {
    super::super::tasks::Owner::new("test", "pdf", 1)
}
pub(crate) fn sample_pdf() -> Vec<u8> {
    super::test_pdf()
}

#[test]
fn preflight_refuses_oversized_and_non_pdf_sources() {
    assert_eq!(
        resource::admit(Source::Bytes(sample_pdf()), 10).map(|_| ()),
        Err(Failure::Limit)
    );
    assert_eq!(
        resource::admit(Source::Bytes(b"hello".to_vec()), 1 << 20).map(|_| ()),
        Err(Failure::Resource)
    );
    assert_eq!(
        resource::admit(Source::Bytes(sample_pdf()), 1 << 20).map(|_| ()),
        Ok(())
    );
    let missing = Source::File("/nonexistent/file.pdf".into());
    assert_eq!(
        resource::admit(missing, 1 << 20).map(|_| ()),
        Err(Failure::Resource)
    );
}

#[test]
fn external_urls_and_tile_rects_are_strictly_validated_and_bounded() {
    assert_eq!(
        validate_external_url("https://example.com/paper"),
        Some("https://example.com/paper".into())
    );
    assert_eq!(
        validate_external_url("mailto:author@example.com"),
        Some("mailto:author@example.com".into())
    );
    assert_eq!(validate_external_url("javascript:alert(1)"), None);
    assert_eq!(validate_external_url("file:///etc/passwd"), None);
    assert_eq!(validate_external_url("https://user:pw@example.com/"), None);

    let tile = TileRect {
        x: 1500,
        y: 1000,
        width: 4000,
        height: 4000,
    };
    let clamped = tile.clamped(5000, 2200).unwrap();
    assert_eq!(
        clamped,
        TileRect {
            x: 1500,
            y: 1000,
            width: MAX_TILE_PX,
            height: 1200,
        }
    );
    assert!(
        (TileRect {
            x: 5000,
            y: 0,
            width: 100,
            height: 100,
        })
        .clamped(5000, 2200)
        .is_none()
    );
}

#[test]
fn library_candidates_match_packaged_layouts_on_all_platforms() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");

    // Linux .deb layout: /usr/bin/puppy-one-rust + /usr/lib/puppyone/libpdfium.so
    let deb_bin = dir.path().join("deb/usr/bin");
    let deb_lib = dir.path().join("deb/usr/lib/puppyone/libpdfium.so");
    std::fs::create_dir_all(&deb_bin).unwrap();
    std::fs::create_dir_all(deb_lib.parent().unwrap()).unwrap();
    std::fs::write(&deb_lib, b"fake").unwrap();
    let resolved = library_candidates(Some(&deb_bin), None, &repo, crate::platform::os::Os::Linux)
        .into_iter()
        .find(|p| p.is_file());
    assert_eq!(
        resolved
            .as_deref()
            .and_then(|p| crate::platform::paths::canonical_user_path(p).ok()),
        crate::platform::paths::canonical_user_path(&deb_lib).ok()
    );

    // Linux AppImage layout: usr/bin/puppy-one-rust + usr/lib/libpdfium.so
    let appimage_bin = dir.path().join("appimage/usr/bin");
    let appimage_lib = dir.path().join("appimage/usr/lib/libpdfium.so");
    std::fs::create_dir_all(&appimage_bin).unwrap();
    std::fs::create_dir_all(appimage_lib.parent().unwrap()).unwrap();
    std::fs::write(&appimage_lib, b"fake").unwrap();
    let resolved = library_candidates(
        Some(&appimage_bin),
        None,
        &repo,
        crate::platform::os::Os::Linux,
    )
    .into_iter()
    .find(|p| p.is_file());
    assert_eq!(
        resolved
            .as_deref()
            .and_then(|p| crate::platform::paths::canonical_user_path(p).ok()),
        crate::platform::paths::canonical_user_path(&appimage_lib).ok()
    );

    // Windows packaged layout: pdfium.dll next to executable
    let win_bin = dir.path().join("win");
    let win_dll = win_bin.join("pdfium.dll");
    std::fs::create_dir_all(&win_bin).unwrap();
    std::fs::write(&win_dll, b"fake").unwrap();
    let resolved = library_candidates(
        Some(&win_bin),
        None,
        &repo,
        crate::platform::os::Os::Windows,
    )
    .into_iter()
    .find(|p| p.is_file());
    assert_eq!(resolved.as_deref(), Some(win_dll.as_path()));

    // macOS .app layout: Contents/MacOS + Contents/Frameworks/libpdfium.dylib
    let mac_bin = dir.path().join("mac/Contents/MacOS");
    let mac_dylib = dir.path().join("mac/Contents/Frameworks/libpdfium.dylib");
    std::fs::create_dir_all(&mac_bin).unwrap();
    std::fs::create_dir_all(mac_dylib.parent().unwrap()).unwrap();
    std::fs::write(&mac_dylib, b"fake").unwrap();
    let resolved = library_candidates(Some(&mac_bin), None, &repo, crate::platform::os::Os::Macos)
        .into_iter()
        .find(|p| p.is_file());
    assert_eq!(
        resolved
            .as_deref()
            .and_then(|p| crate::platform::paths::canonical_user_path(p).ok()),
        crate::platform::paths::canonical_user_path(&mac_dylib).ok()
    );

    // Explicit env override always wins.
    let override_lib = dir.path().join("override/custom.so");
    std::fs::create_dir_all(override_lib.parent().unwrap()).unwrap();
    std::fs::write(&override_lib, b"fake").unwrap();
    let resolved = library_candidates(
        Some(&deb_bin),
        Some(&override_lib),
        &repo,
        crate::platform::os::Os::Linux,
    )
    .into_iter()
    .find(|p| p.is_file());
    assert_eq!(resolved.as_deref(), Some(override_lib.as_path()));
}
