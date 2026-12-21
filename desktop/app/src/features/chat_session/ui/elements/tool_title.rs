//! The tool verb is a single shaped label. Vary only the inherited ink, never
//! its metrics, hit area, the subject next to it or the turn timeline.
use crate::ui::motion::{Loop, LoopExt};
use gpui::{prelude::*, *};
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;

const CYCLE: Duration = Duration::from_millis(2700);

#[derive(Clone, Copy)]
pub struct StepTitle<'a> {
    pub text: &'a str,
    pub moving: Option<&'a str>,
}

impl StepTitle<'_> {
    pub fn mount(self, frame: Div) -> Div {
        let text = SharedString::from(self.text.to_owned());
        let Some(part) = self.moving else {
            return frame.child(text);
        };
        let id = SharedString::from(format!("tool-verb-{part}"));
        let selector = format!("agent-tool-sheen:{part}");
        let label =
            StyledText::new(text.clone()).looping(id, Loop::breathe(CYCLE), move |label, phase| {
                // A third-party tool may use a long custom name in the title slot.
                // Bound the moving span; never split an emoji or combining sequence.
                let clusters = text.grapheme_indices(true).take(32);
                let count = clusters.clone().count();
                let highlights = clusters.enumerate().map(|(i, (start, cluster))| {
                    let x = (i as f32 + 0.5) / count as f32;
                    let style = HighlightStyle {
                        fade_out: Some(fade(x, phase)),
                        ..Default::default()
                    };
                    (start..start + cluster.len(), style)
                });
                label.with_highlights(highlights)
            });
        frame.debug_selector(move || selector).child(label)
    }
}

// A single soft sweep, then a quiet interval before it re-enters from the left.
fn fade(x: f32, phase: f32) -> f32 {
    let travel = (phase / 0.68).clamp(0., 1.);
    let center = travel * 1.78 - 0.39;
    let d = ((x - center).abs() / 0.39).min(1.);
    0.32 * d * d * (3. - 2. * d)
}
