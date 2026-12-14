use super::*;
use core::prelude::v1::test;

/// `keeps image and video policy capabilities distinct`: an embed is an
/// image or a video by its extension, never both.
#[test]
fn images_and_videos_are_distinct_kinds() {
    assert!(is_video_path("assets/clip.mp4") && !is_image_path("assets/clip.mp4"));
    assert!(is_image_path("assets/poster.png") && !is_video_path("assets/poster.png"));
}
