use super::*;
use core::prelude::v1::test;

#[test]
fn oversized_data_image_url_is_rejected_before_decode() {
    let payload = "A".repeat(MAX_DATA_ENCODED_LEN + 8);
    let href = format!("data:image/png;base64,{payload}");
    assert_eq!(
        validate_data_image_url(&href),
        Err(AssetFailure::ExceedsLimit {
            limit_bytes: MAX_DATA_BYTES as u64,
        })
    );
}

#[test]
fn workspace_containment_refuses_escaping_symlinks_and_oversized_files() {
    let ws = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(ws.path().join("ok.png"), b"1234").unwrap();
    std::fs::write(outside.path().join("secret.png"), b"secret").unwrap();

    let (_, stamp) =
        verify_workspace_file(ws.path(), Path::new("ok.png"), 1024).expect("valid file");
    assert!(matches!(stamp, ContentStamp::File { len: 4, .. }));

    assert_eq!(
        verify_workspace_file(ws.path(), Path::new("ok.png"), 2),
        Err(AssetFailure::ExceedsLimit { limit_bytes: 2 })
    );
    assert_eq!(
        verify_workspace_file(ws.path(), Path::new("missing.png"), 1024),
        Err(AssetFailure::NotFound)
    );
    assert_eq!(
        verify_workspace_file(ws.path(), Path::new("../secret.png"), 1024),
        Err(AssetFailure::Blocked)
    );

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            outside.path().join("secret.png"),
            ws.path().join("escape.png"),
        )
        .unwrap();
        assert_eq!(
            verify_workspace_file(ws.path(), Path::new("escape.png"), 1024),
            Err(AssetFailure::Blocked)
        );
    }
}
