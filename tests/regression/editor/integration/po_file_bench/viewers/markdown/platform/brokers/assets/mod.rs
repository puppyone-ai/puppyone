use super::*;
use core::prelude::v1::test;

#[test]
fn modified_local_file_invalidates_stale_cached_bitmap() {
    let dir = tempfile::tempdir().unwrap();
    let img_path = dir.path().join("diagram.png");
    std::fs::write(&img_path, b"v1").unwrap();
    let assets = DocumentAssets {
        workspace: url::Url::from_directory_path(dir.path())
            .unwrap()
            .to_string(),
        document: "notes/readme.md".into(),
        read: Arc::new(|_| None),
    };
    let source = MediaSource::Workspace("diagram.png".into());

    let mut broker: BrokerCore<&'static str> = BrokerCore::new(16, 4096);
    let key_v1 = resolve_key(&source, Some(&assets)).unwrap();
    let (gen_v1, _) = broker.get_or_begin(key_v1.clone()).err().unwrap();
    broker.settle(key_v1.clone(), gen_v1, Ok(("bitmap-v1", 32., 32., 64)));
    assert!(matches!(
        broker.get_or_begin(key_v1.clone()),
        Ok(AssetState::Ready {
            image: "bitmap-v1",
            ..
        })
    ));

    // Modify the local file on disk (changing size / content stamp).
    std::fs::write(&img_path, b"version-2-updated-bytes").unwrap();
    let key_v2 = resolve_key(&source, Some(&assets)).unwrap();
    assert_ne!(key_v1, key_v2, "file content stamp must change on edit");

    // Requesting `key_v2` misses cache AND purges stale `key_v1`!
    let (gen_v2, _) = broker
        .get_or_begin(key_v2.clone())
        .err()
        .expect("modified file must trigger fresh decode");
    assert_eq!(broker.total_bytes(), 0, "stale v1 bitmap bytes freed");
    broker.settle(key_v2.clone(), gen_v2, Ok(("bitmap-v2", 64., 64., 128)));
    assert!(matches!(
        broker.get_or_begin(key_v2),
        Ok(AssetState::Ready {
            image: "bitmap-v2",
            ..
        })
    ));
}
