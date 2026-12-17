use super::*;
use core::prelude::v1::test;

fn moved(text: &str, caret: usize, up: bool) -> Option<String> {
    let mut state = EditorState::new(text);
    state.selection = Selection::cursor(caret);
    let syntax = Syntax::parse(&state.doc);
    let boundaries = BlockBoundaries::of(&syntax, state.revision, true);
    let movable = movable_at_boundaries(&state.doc, &boundaries, caret)?;
    let boundary = if up {
        movable.index.checked_sub(1)?
    } else {
        movable.index + 2
    };
    let tr = move_block_boundaries(&state, &movable, boundary)?;
    state.apply(tr);
    Some(state.doc.as_str().to_owned())
}

#[test]
fn blocks_swap_and_keep_their_gaps() {
    assert_eq!(
        moved("# A\n\npara\n\n\nlast\n", 6, true).as_deref(),
        Some("para\n\n# A\n\n\nlast\n")
    );
    assert_eq!(
        moved("# A\n\npara\n\n\nlast\n", 0, false).as_deref(),
        Some("para\n\n# A\n\n\nlast\n")
    );
    assert_eq!(moved("one\n\ntwo\n", 0, true), None);
    // A list item moves among its siblings; ordered lists renumber.
    assert_eq!(
        moved("- a\n- b\n- c\n", 4, false).as_deref(),
        Some("- a\n- c\n- b\n")
    );
    assert_eq!(
        moved("1. a\n2. b\n", 5, true).as_deref(),
        Some("1. b\n2. a\n")
    );
    // Front matter stays put.
    assert_eq!(moved("---\nt: x\n---\nbody\n\nend\n", 13, true), None);
}
