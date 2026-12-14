use super::*;
use crate::file_bench::viewers::markdown::shared::media::MAX_DATA_BYTES;
use core::prelude::v1::test;
use std::path::PathBuf;

#[test]
fn sources_follow_the_asset_policy() {
    let doc = Path::new("notes/day.md");
    let ws = |p: &str| Some(MediaSource::Workspace(PathBuf::from(p)));
    assert_eq!(
        resolve_markdown(doc, "img/a%20b.png?x=1").ok(),
        ws("notes/img/a b.png")
    );
    assert_eq!(resolve_markdown(doc, "../top.png").ok(), ws("top.png"));
    assert_eq!(
        resolve_markdown(doc, "/assets/x.png").ok(),
        ws("assets/x.png")
    );
    assert_eq!(resolve_markdown(doc, "../../out.png").ok(), None);
    assert_eq!(resolve_markdown(doc, "http://x.test/a.png").ok(), None);
    assert_eq!(resolve_markdown(doc, "file:///etc/a.png").ok(), None);
    assert_eq!(
        resolve_markdown(doc, "https://x.test/a.png").ok(),
        Some(MediaSource::Remote("https://x.test/a.png".into()))
    );
    assert_eq!(
        resolve_markdown(doc, "data:image/png;base64,iVBO").ok(),
        Some(MediaSource::Data(vec![0x89, 0x50, 0x4e]))
    );
    assert_eq!(resolve_markdown(doc, "data:text/html,<b>").ok(), None);
    assert_eq!(
        resolve_embed(doc, "pic.png", None).ok(),
        ws("notes/pic.png")
    );
    assert_eq!(
        resolve_embed(doc, "media/pic.png", None).ok(),
        ws("media/pic.png")
    );
}

#[test]
fn oversized_data_image_url_returns_exceeds_limit_before_decode() {
    let doc = Path::new("notes/day.md");
    let huge = format!(
        "data:image/png;base64,{}",
        "!".repeat(MAX_DATA_BYTES * 4 / 3 + 128)
    );
    assert_eq!(
        resolve_markdown(doc, &huge),
        Err(AssetFailure::ExceedsLimit {
            limit_bytes: MAX_DATA_BYTES as u64,
        })
    );
}
