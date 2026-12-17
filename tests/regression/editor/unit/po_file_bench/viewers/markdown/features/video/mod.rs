use super::*;
use crate::file_bench::viewers::markdown::shared::media::parse_video_size;
use core::prelude::v1::test;

fn embeds(text: &str) -> Vec<VideoBlock> {
    use crate::file_bench::engines::text::buffer::Buffer;
    use crate::file_bench::viewers::markdown::{
        composition::FEATURES, core::plans, core::state::FeatureStateStore,
    };
    let doc = Buffer::new(text);
    let syntax =
        crate::file_bench::viewers::markdown::core::syntax::Syntax::parse_with(&doc, FEATURES);
    plans::compile(&doc, &syntax, &FeatureStateStore::default(), FEATURES)
        .iter()
        .filter_map(|p| p.embed()?.model::<VideoBlock>().cloned())
        .collect()
}

#[test]
fn a_video_embed_alone_on_its_line_is_a_player() {
    let text =
        "![[clip.mp4]]\n\nsee ![[clip.mp4]] here\n\n![[demo.webm|640x360]]\n\n![[a.mov|Intro]]\n";
    let blocks = embeds(text);
    assert_eq!(blocks.len(), 3, "beside text it stays source");
    assert_eq!(blocks[0].range, 0..13);
    assert_eq!(blocks[0].label(), "clip.mp4");
    assert_eq!((blocks[1].width, blocks[1].height), (Some(640), Some(360)));
    assert_eq!(blocks[1].title, None);
    assert_eq!(blocks[2].title.as_deref(), Some("Intro"));
    assert!(embeds("![[a.png]]\n\n![[notes.md]]\n").is_empty());
}

#[test]
fn sizes_follow_the_product() {
    assert_eq!(parse_video_size("640"), Some((640, None)));
    assert_eq!(parse_video_size(" 640x360 "), Some((640, Some(360))));
    assert_eq!(parse_video_size("0"), None);
    assert_eq!(parse_video_size("5000"), None);
    assert_eq!(parse_video_size("12345"), None);
    assert_eq!(parse_video_size("wide"), None);
}
