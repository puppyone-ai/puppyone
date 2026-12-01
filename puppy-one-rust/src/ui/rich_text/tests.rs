use super::boundary::{CapturedBoundary, RowTextProvider, append_run_text, stitch_offscreen_span};
use core::prelude::v1::test;
use gpui::{IndentAdjustment, LineFragment, TestAppContext, font, px};
use std::rc::Rc;

/// Chinese answers wrap as Chinese text does: closing punctuation never
/// starts a line and an opening bracket never ends one
/// (`vendor/gpui-pre/PUPPYONE_PATCH.md`).
#[gpui::test]
fn chinese_punctuation_stays_off_line_edges(cx: &mut TestAppContext) {
    let text = "网关是可选服务，要单独部署。还要配好（三个变量）才能用？是的！接下来改哪个界面？";
    let closing = ['，', '。', '）', '？', '！'];
    let system = cx.text_system().clone();
    let mut wrapper = system.line_wrapper(font(crate::theme::sans()), px(14.));
    let mut wrapped = 0;
    for width in (60..420).step_by(7) {
        for boundary in wrapper.wrap_line(
            &[LineFragment::text(text)],
            px(width as f32),
            IndentAdjustment::default(),
        ) {
            wrapped += 1;
            let next = text[boundary.ix..].chars().next().unwrap();
            let previous = text[..boundary.ix].chars().next_back().unwrap();
            assert!(
                !closing.contains(&next),
                "a line starts with {next:?} at {width}px"
            );
            assert_ne!(
                previous, '（',
                "a line ends with an opening bracket at {width}px"
            );
        }
    }
    assert!(wrapped > 0, "the sentence wrapped");
}

#[test]
fn offscreen_span_stitching_handles_same_row_and_multi_row_ranges() {
    let start_same = CapturedBoundary {
        endpoint: None,
        row_index: 1,
        row_text: "alpha beta gamma".into(),
        prefix_end: 6,
        suffix_start: 6,
    };
    let end_same = CapturedBoundary {
        endpoint: None,
        row_index: 1,
        row_text: "alpha beta gamma".into(),
        prefix_end: 10,
        suffix_start: 10,
    };
    assert_eq!(stitch_offscreen_span(&start_same, &end_same, None), "beta");

    let end_later = CapturedBoundary {
        endpoint: None,
        row_index: 3,
        row_text: "delta epsilon".into(),
        prefix_end: 5,
        suffix_start: 5,
    };
    let provider: RowTextProvider = Rc::new(|ix| match ix {
        2 => Some("middle row".into()),
        _ => None,
    });
    assert_eq!(
        stitch_offscreen_span(&start_same, &end_later, Some(&provider)),
        "beta gamma\n\nmiddle row\n\ndelta"
    );
}

#[test]
fn append_run_text_omits_leading_and_empty_separators() {
    let mut buf = String::new();
    append_run_text(&mut buf, "first", "\n");
    append_run_text(&mut buf, "", "\n");
    append_run_text(&mut buf, "second", "\t");
    append_run_text(&mut buf, "third", "");
    assert_eq!(buf, "first\tsecondthird");
}
