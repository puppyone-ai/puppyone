use super::*;
use core::prelude::v1::test;

/// The loop's keyframes, and the still frame for less motion.
#[test]
fn the_drawing_ends_each_pass_on_the_answered_chat() {
    assert_eq!(frame(0., &[(0., 0.), (1., 10.)]), 0.);
    assert_eq!(frame(1., &[(0., 0.), (1., 10.)]), 10.);
    // Eased: slow out of the first key, past halfway at the middle.
    assert!(frame(0.5, &[(0., 0.), (1., 10.)]) > 5.);
    assert_eq!(frame(0.2, &[(0.3, 1.), (0.5, 0.)]), 1.);
    assert_eq!(frame(0.9, &[(0.3, 1.), (0.5, 0.)]), 0.);
    let pasting = at(Some(0.2));
    assert!(pasting.sheet.0 == 1. && pasting.key == 1. && pasting.out == 0.);
    let answered = at(Some(0.8));
    assert!(answered.tick == 1. && answered.dots == 0. && answered.out == 1.);
    let still = at(None);
    assert!(still.tick == 1. && still.sheet.0 == 0. && still.key == 0.);
}

/// `PasteScene`: a picture of pasting with the paste keys, another Agent
/// each pass of the drawing.
#[test]
fn each_pass_draws_another_agent_pasting_with_the_paste_keys() {
    let passes: Vec<_> = (0..5).map(drawn).collect();
    assert_eq!(passes, ["claude", "codex", "cursor", "gemini", "claude"]);
    assert_eq!(tr("cloud.share.agent.invite.scene.pasteMac"), "⌘V");
    assert_eq!(tr("cloud.share.agent.invite.scene.pasteOther"), "Ctrl+V");
}
