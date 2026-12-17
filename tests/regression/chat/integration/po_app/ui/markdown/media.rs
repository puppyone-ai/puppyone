use super::unit_tests::sample_png_bytes;
use super::*;

#[test]
fn workspace_media_source_reads_via_abstract_workspace_provider() {
    let dir = tempfile::tempdir().expect("tempdir");
    let assets = dir.path().join("assets");
    std::fs::create_dir_all(&assets).expect("mkdir");
    let png = sample_png_bytes();
    std::fs::write(assets.join("preview.png"), &png).expect("write png");

    let ws = Workspace::open(dir.path()).expect("open workspace");
    let source = WorkspaceMediaSource::from_workspace(ws);
    let fetched = source
        .load_bytes("assets/preview.png")
        .expect("Channel 2 workspace read");
    assert_eq!(fetched, png);
    assert!(source.load_bytes("../escape.png").is_none());
    assert!(source.load_bytes("assets/missing.png").is_none());
}
