use super::*;
use core::prelude::v1::test;

#[test]
fn media_sources_and_oversized_data_urls_follow_policy() {
    let doc = Path::new("notes/day.md");
    let ws = |p: &str| Some(MediaSource::Workspace(PathBuf::from(p)));
    assert_eq!(markdown(doc, "img/a%20b.png?x=1"), ws("notes/img/a b.png"));
    assert_eq!(markdown(doc, "../top.png"), ws("top.png"));
    assert_eq!(markdown(doc, "/assets/x.png"), ws("assets/x.png"));
    assert_eq!(
        resolve_markdown_media(doc, "../../out.png"),
        Err(MediaSourceError::OutsideWorkspace)
    );
    assert_eq!(markdown(doc, "http://x.test/a.png"), None);
    assert_eq!(markdown(doc, "file:///etc/a.png"), None);
    assert_eq!(
        markdown(doc, "https://x.test/a.png"),
        Some(MediaSource::Remote("https://x.test/a.png".into()))
    );
    assert_eq!(
        markdown(doc, "data:image/png;base64,iVBO"),
        Some(MediaSource::Data(vec![0x89, 0x50, 0x4e]))
    );
    assert_eq!(markdown(doc, "data:text/html,<b>"), None);
    assert_eq!(markdown(doc, "data:image/svg+xml;base64,PHN2Zz4="), None);
    assert_eq!(embed(doc, "pic.png", None), ws("notes/pic.png"));
    assert_eq!(embed(doc, "media/pic.png", None), ws("media/pic.png"));
    assert_eq!(embed(doc, "https://x.test/v.mp4", None), None);

    // Oversized encoded `data:image/png;base64,...` (> MAX_DATA_BYTES * 4 / 3 + 64)
    // is rejected immediately before Base64 decoding (even with invalid Base64 characters!).
    let oversized = format!(
        "data:image/png;base64,{}",
        "!".repeat(MAX_DATA_ENCODED_LEN + 1)
    );
    assert_eq!(
        resolve_markdown_media(doc, &oversized),
        Err(MediaSourceError::DataTooLarge {
            limit_bytes: MAX_DATA_BYTES as u64,
        })
    );
}

/// `markdownAssetPolicy.test.ts` #0: in a hosted document, relative,
/// root and absolute `puppyone-cloud:` references inside the complete
/// account/project/scope root resolve to the same workspace path; escapes,
/// a sibling root, another host and a token query are refused, and an
/// absolute reference needs the document's root.
#[test]
fn hosted_absolute_references_resolve_only_inside_the_documents_root() {
    let root = "puppyone-cloud://cloud.example/https/api/v1/owner/project/scope/";
    let base = Base {
        document: Path::new("notes/doc.md"),
        root,
    };
    let inside = format!("{root}assets/a.png");
    for href in ["../assets/a.png", "/assets/a.png", inside.as_str()] {
        assert_eq!(
            markdown(base, href),
            Some(MediaSource::Workspace(PathBuf::from("assets/a.png"))),
            "{href}"
        );
    }
    let sibling = format!("{}-other/a.png", root.trim_end_matches('/'));
    let above = format!("{root}../a.png");
    let encoded_above = format!("{root}%2e%2e/a.png");
    for href in [
        "../../secret.png",
        "/../../secret.png",
        sibling.as_str(),
        above.as_str(),
        encoded_above.as_str(),
        "puppyone-cloud://other.example/https/api/v1/owner/project/scope/a.png",
    ] {
        assert_eq!(markdown(base, href), None, "{href}");
    }
    for href in [format!("{inside}?token=secret"), format!("{inside}#part")] {
        assert_eq!(
            resolve_markdown_media(base, &href),
            Err(MediaSourceError::Blocked),
            "{href}"
        );
    }
    // Without the document's root an absolute reference is refused, and
    // a root of another kind never admits one.
    assert_eq!(markdown(base.document, &inside), None);
    for other in ["", "workspace:local", "file:///Users/me/project/"] {
        let base = Base {
            root: other,
            ..base
        };
        assert_eq!(markdown(base, &inside), None, "{other}");
    }
    // The URL scheme is case-insensitive; the root without its trailing
    // slash is the same root.
    let upper = inside.replacen("puppyone-cloud", "PUPPYONE-CLOUD", 1);
    let bare = Base {
        root: root.trim_end_matches('/'),
        ..base
    };
    for (base, href) in [(base, upper.as_str()), (bare, inside.as_str())] {
        assert_eq!(
            markdown(base, href),
            Some(MediaSource::Workspace(PathBuf::from("assets/a.png"))),
            "{href}"
        );
    }
}

/// `markdownAssetPolicy.test.ts` under the product's settings (images
/// `https-only`, video `deny`): executable and local schemes, capability
/// URLs, credentials, plain http, SVG and oversized data and workspace
/// escapes are refused; small raster data, credential-free https images
/// and workspace paths beside the document load; a video never loads
/// remotely.
#[test]
fn markdown_assets_follow_the_products_image_and_video_settings() {
    let doc = Path::new("notes/doc.md");
    for href in [
        "file:///etc/passwd.png",
        "javascript:alert(1)",
        "vbscript:msgbox",
        "blob:https://app.example/id",
        "puppyone-local://file/token/root/a.png",
        "https://user:pass@example.com/a.png",
        "http://example.com/a.png",
        "data:image/svg+xml;base64,PHN2Zz4=",
        "../../secret.png",
    ] {
        assert_eq!(markdown(doc, href), None, "{href}");
    }
    assert_eq!(
        markdown(doc, "data:image/png;base64,iVBO"),
        Some(MediaSource::Data(vec![0x89, 0x50, 0x4e]))
    );
    assert_eq!(
        markdown(doc, "https://example.com/a.png"),
        Some(MediaSource::Remote("https://example.com/a.png".into()))
    );
    assert_eq!(
        markdown(doc, "./img/a.png"),
        Some(MediaSource::Workspace(PathBuf::from("notes/img/a.png")))
    );
    assert_eq!(embed(doc, "https://example.com/clip.mp4", None), None);
    assert_eq!(markdown(doc, "data:video/mp4;base64,AAAA"), None);
    assert_eq!(
        embed(doc, "assets/clip.mp4", None),
        Some(MediaSource::Workspace(PathBuf::from("assets/clip.mp4")))
    );
}
