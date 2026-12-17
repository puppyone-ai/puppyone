use super::*;
use core::prelude::v1::test;

fn digest(byte: u8) -> String {
    base64::engine::general_purpose::STANDARD.encode([byte; 64])
}
fn metadata(primary: &str) -> String {
    format!(
        "version: 0.4.5\nfiles:\n  - url: puppyone-gpui-0.4.5-arm64.zip\n    sha512: {a}\n    size: 47276072\n  - url: puppyone-gpui-0.4.5-x64.zip\n    sha512: {b}\n    size: 51000000\npath: {primary}\nsha512: {a}\nreleaseDate: '2026-11-15T00:00:00.000Z'\n",
        a = digest(1),
        b = digest(2)
    )
}

/// `desktopUpdateFeedVerifier.test.mjs`.
#[test]
fn electron_updater_metadata_is_read_and_its_payload_chosen() {
    let parsed = parse(&metadata("puppyone-gpui-0.4.5-arm64.zip")).unwrap();
    assert_eq!(parsed.version, "0.4.5");
    assert_eq!(parsed.files.len(), 2);
    assert_eq!(payload(&parsed, "arm64").unwrap().size, 47276072);
    assert_eq!(
        payload(&parsed, "x64").unwrap().url,
        "puppyone-gpui-0.4.5-x64.zip"
    );
    assert_eq!(payload(&parsed, "ia32"), None);
}

#[test]
fn every_broken_rule_is_reported() {
    assert!(parse("").is_err());
    let errors = parse(&metadata("missing.zip")).unwrap_err();
    assert_eq!(errors, ["path must identify one declared update file"]);
    let bad = "version: v1\nfiles:\n  - url: a.dmg\n    sha512: abc\n    size: 0\npath: a.dmg\nsha512: x\nreleaseDate: soon\n";
    let errors = parse(bad).unwrap_err();
    for expected in [
        "version must be a semantic version",
        "a.dmg must declare a base64 SHA-512 digest",
        "a.dmg must declare a positive byte size",
        "macOS updater metadata must include a ZIP payload",
        "releaseDate must be a valid timestamp",
    ] {
        assert!(
            errors.iter().any(|e| e == expected),
            "{expected}: {errors:?}"
        );
    }
    assert!(!is_sha512_base64(&digest(1)[..84]));
}

#[test]
fn a_payload_stays_under_its_feed() {
    let feed =
        url::Url::parse("https://updates.puppyone.ai/desktop/gpui/stable/mac/latest").unwrap();
    assert_eq!(
        payload_url(&feed, "puppyone-gpui-0.4.5-arm64.zip", false)
            .unwrap()
            .as_str(),
        "https://updates.puppyone.ai/desktop/gpui/stable/mac/latest/puppyone-gpui-0.4.5-arm64.zip"
    );
    for escape in [
        "../x.zip",
        "https://evil.example/x.zip",
        "//evil.example/x.zip",
        "http://updates.puppyone.ai/desktop/gpui/stable/mac/latest/x.zip",
    ] {
        assert!(payload_url(&feed, escape, false).is_err(), "{escape}");
    }
    let local = url::Url::parse("http://127.0.0.1:8765/feed").unwrap();
    assert!(payload_url(&local, "a.zip", false).is_err());
    assert!(payload_url(&local, "a.zip", true).is_ok());
}

#[test]
fn windows_feed_selects_packaged_nsis_setup_exe_and_rejects_zip_only_feeds() {
    let a = digest(1);
    let b = digest(2);
    let c = digest(3);
    let raw = format!(
        "version: 0.4.5\nfiles:\n  - url: puppyone-0.4.5-win-x64.zip\n    sha512: {a}\n    size: 40000000\n  - url: puppyone-0.4.5-x64-setup.exe\n    sha512: {b}\n    size: 41000000\n  - url: puppyone-0.4.5-arm64-setup.exe\n    sha512: {c}\n    size: 42000000\npath: puppyone-0.4.5-x64-setup.exe\nsha512: {b}\nreleaseDate: '2026-11-20T00:00:00.000Z'\n"
    );
    let parsed = parse_for_os(&raw, crate::platform::os::Os::Windows).unwrap();
    assert_eq!(
        payload_for_os(&parsed, "x64", crate::platform::os::Os::Windows)
            .unwrap()
            .url,
        "puppyone-0.4.5-x64-setup.exe"
    );
    assert_eq!(
        payload_for_os(&parsed, "arm64", crate::platform::os::Os::Windows)
            .unwrap()
            .url,
        "puppyone-0.4.5-arm64-setup.exe"
    );
    assert_eq!(
        payload_for_os(&parsed, "ia32", crate::platform::os::Os::Windows),
        None
    );

    let zip_only = format!(
        "version: 0.4.5\nfiles:\n  - url: puppyone-0.4.5-win-x64.zip\n    sha512: {a}\n    size: 40000000\npath: puppyone-0.4.5-win-x64.zip\nsha512: {a}\nreleaseDate: '2026-11-20T00:00:00.000Z'\n"
    );
    let errors = parse_for_os(&zip_only, crate::platform::os::Os::Windows).unwrap_err();
    assert!(
        errors
            .iter()
            .any(|e| e == "Windows updater metadata must include an EXE installer payload"),
        "{errors:?}"
    );
}

#[test]
fn linux_feed_prefers_packaged_appimage_over_deb_for_same_arch() {
    let a = digest(1);
    let b = digest(2);
    let raw = format!(
        "version: 0.4.5\nfiles:\n  - url: puppyone-0.4.5-linux-x64.deb\n    sha512: {a}\n    size: 38000000\n  - url: puppyone-0.4.5-linux-x64.AppImage\n    sha512: {b}\n    size: 45000000\npath: puppyone-0.4.5-linux-x64.AppImage\nsha512: {b}\nreleaseDate: '2026-11-20T00:00:00.000Z'\n"
    );
    let parsed = parse_for_os(&raw, crate::platform::os::Os::Linux).unwrap();
    assert_eq!(
        payload_for_os(&parsed, "x64", crate::platform::os::Os::Linux)
            .unwrap()
            .url,
        "puppyone-0.4.5-linux-x64.AppImage"
    );
}
