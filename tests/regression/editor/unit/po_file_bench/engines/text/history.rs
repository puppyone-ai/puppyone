use super::*;
use crate::file_bench::engines::text::selection::Selection;

fn type_at(state: &mut EditorState, history: &mut History, pos: usize, text: &str, now: Instant) {
    let tr = Transaction::edit(
        ChangeSet::replace(pos..pos, text),
        Some(Selection::cursor(pos + text.len())),
        UserEvent::Input,
    );
    let applied = state.apply(tr).unwrap();
    history.record(&applied, state, now);
}

/// `invertedEffects`: an invertible effect travels with its edit's undo
/// as its inverse and with the redo as itself; plain effects stay with
/// the original transaction only.
#[test]
fn invertible_effects_travel_with_undo_and_redo() {
    let mut state = EditorState::new("ab");
    let mut history = History::default();
    let mut tr = Transaction::edit(ChangeSet::replace(1..1, "X"), None, UserEvent::Command);
    tr.effects
        .push(StateEffect::invertible("forward", "inverse"));
    tr.effects.push(StateEffect::new("plain"));
    let applied = state.apply(tr).unwrap();
    history.record(&applied, &state, Instant::now());
    let names = |tr: &Transaction| {
        tr.effects
            .iter()
            .filter_map(|e| e.downcast_ref::<&str>().copied())
            .collect::<Vec<_>>()
    };
    let (ticket, undo) = history.begin_step(false).unwrap();
    assert_eq!(names(&undo), ["inverse"]);
    assert!(state.apply(undo).is_some());
    history.finish_step(ticket, true);
    assert_eq!(state.doc.as_str(), "ab");
    let (ticket, redo) = history.begin_step(true).unwrap();
    assert_eq!(names(&redo), ["forward"]);
    assert!(state.apply(redo).is_some());
    history.finish_step(ticket, true);
    assert_eq!(state.doc.as_str(), "aXb");
    // The replayed effect is invertible again: undo after redo inverts it.
    let (_, undo) = history.begin_step(false).unwrap();
    assert_eq!(names(&undo), ["inverse"]);
}

#[test]
fn history_keeps_the_newest_steps_within_the_byte_budget() {
    let mut state = EditorState::new("");
    let mut history = History::default();
    let t0 = Instant::now();
    // Each paste is its own step of 1 MiB (2 MiB by the policy's count).
    let block = "x".repeat(1024 * 1024);
    for n in 0..6 {
        let applied = state
            .apply(Transaction::edit(
                ChangeSet::replace(state.doc.len()..state.doc.len(), &block),
                None,
                UserEvent::Paste,
            ))
            .unwrap();
        history.record(&applied, &state, t0 + Duration::from_secs(n));
    }
    // 8 MiB keeps the four newest steps.
    assert_eq!(history.undo.len(), 4);
    let mut undone = 0;
    while history.step(&mut state, false) {
        undone += 1;
    }
    assert_eq!(undone, 4);
    assert_eq!(state.doc.len(), 2 * block.len());
}

#[test]
fn typing_groups_into_single_composed_changeset_and_undoes_in_one_revision() {
    let mut state = EditorState::new("");
    let mut history = History::default();
    let t0 = Instant::now();
    for (i, ch) in ["h", "e", "l", "l", "o"].into_iter().enumerate() {
        type_at(
            &mut state,
            &mut history,
            i,
            ch,
            t0 + Duration::from_millis(50 * i as u64),
        );
    }
    assert_eq!(state.doc.as_str(), "hello");
    assert_eq!(state.revision, 5);
    assert_eq!(history.undo.len(), 1);
    assert_eq!(history.undo[0].changes.changes().len(), 1);
    assert_eq!(history.undo[0].changes.changes()[0].insert, "hello");

    // Undo applies a single ChangeSet, incrementing `revision` by 1 (not 5!).
    let rev_before = state.revision;
    assert!(history.step(&mut state, false));
    assert_eq!(state.revision, rev_before + 1);
    assert_eq!(state.doc.as_str(), "");

    // Redo also applies a single ChangeSet, incrementing `revision` by 1.
    assert!(history.step(&mut state, true));
    assert_eq!(state.revision, rev_before + 2);
    assert_eq!(state.doc.as_str(), "hello");
}

#[test]
fn typing_groups_and_commands_split_steps() {
    let mut state = EditorState::new("");
    let mut history = History::default();
    let t0 = Instant::now();
    type_at(&mut state, &mut history, 0, "a", t0);
    type_at(
        &mut state,
        &mut history,
        1,
        "b",
        t0 + Duration::from_millis(100),
    );
    type_at(
        &mut state,
        &mut history,
        2,
        "c",
        t0 + Duration::from_millis(900),
    );
    assert_eq!(state.doc.as_str(), "abc");
    assert!(history.step(&mut state, false));
    assert_eq!(state.doc.as_str(), "ab");
    assert!(history.step(&mut state, false));
    assert_eq!(state.doc.as_str(), "");
    assert_eq!(state.selection, Selection::cursor(0));
    assert!(history.step(&mut state, true));
    assert_eq!(state.doc.as_str(), "ab");
    assert_eq!(state.selection.head, 2);
    let applied = state
        .apply(Transaction::edit(
            ChangeSet::replace(0..2, "**ab**"),
            None,
            UserEvent::Command,
        ))
        .unwrap();
    history.record(&applied, &state, t0);
    assert!(!history.can_redo());
    assert!(history.step(&mut state, false));
    assert_eq!(state.doc.as_str(), "ab");
}

fn compose(
    state: &mut EditorState,
    history: &mut History,
    range: std::ops::Range<usize>,
    text: &str,
) {
    let caret = range.start + text.len();
    let tr = Transaction::edit(
        ChangeSet::replace(range, text),
        Some(Selection::cursor(caret)),
        UserEvent::Compose,
    );
    let applied = state.apply(tr).unwrap();
    history.record(&applied, state, Instant::now());
}

#[test]
fn a_composition_is_one_sealed_step_whatever_its_pace() {
    let prefix = "line of context 中文 😀\n".repeat(100); // > 2 KB multi-leaf rope
    let base_len = prefix.len();
    let mut state = EditorState::new(&prefix);
    state.selection = Selection::cursor(base_len);
    let mut history = History::default();
    let t0 = Instant::now();
    type_at(&mut state, &mut history, base_len, "c", t0);
    history.begin_composition(&state);
    // Pinyin preedit updates, then the commit replaces them.
    for (from, text) in [
        (base_len + 1..base_len + 1, "n"),
        (base_len + 1..base_len + 2, "ni"),
        (base_len + 1..base_len + 3, "nih"),
        (base_len + 1..base_len + 4, "nihao"),
        (base_len + 1..base_len + 6, "你好"),
    ] {
        compose(&mut state, &mut history, from, text);
    }
    assert!(history.end_composition(&state, t0 + Duration::from_secs(9)));
    // Neither `apply` nor `end_composition` materialised `flat`!
    assert!(!state.doc.has_materialized_flat());
    assert!(state.doc.eq_str(&format!("{prefix}c你好")));

    // Typing right after the commit does not join the composition.
    type_at(
        &mut state,
        &mut history,
        base_len + 7,
        "d",
        t0 + Duration::from_secs(9),
    );
    assert!(history.step(&mut state, false));
    assert!(state.doc.eq_str(&format!("{prefix}c你好")));
    assert!(history.step(&mut state, false));
    assert!(state.doc.eq_str(&format!("{prefix}c")));
    assert_eq!(state.selection, Selection::cursor(base_len + 1));
    assert!(history.step(&mut state, true));
    assert!(state.doc.eq_str(&format!("{prefix}c你好")));
    assert!(!state.doc.has_materialized_flat());
}

#[test]
fn a_cancelled_composition_leaves_no_step_and_keeps_redo() {
    let mut state = EditorState::new("");
    let mut history = History::default();
    type_at(&mut state, &mut history, 0, "x", Instant::now());
    assert!(history.step(&mut state, false));
    history.begin_composition(&state);
    compose(&mut state, &mut history, 0..0, "ka");
    compose(&mut state, &mut history, 0..2, "");
    assert!(!history.end_composition(&state, Instant::now()));
    assert!(!history.can_undo() && history.can_redo());
}

#[test]
fn the_composition_step_is_the_minimal_replacement() {
    let before = Buffer::new("日本です");
    let after = Buffer::new("二本です");
    let change = replacement(&before, &after).unwrap();
    assert_eq!(change.changes()[0].range, 0..3);
    assert_eq!(change.changes()[0].insert, "二");
    // Shared leading or trailing UTF-8 bytes inside different characters never split a character.
    let change = replacement(&Buffer::new("é"), &Buffer::new("è")).unwrap();
    assert_eq!(
        (
            change.changes()[0].range.clone(),
            change.changes()[0].insert.as_str()
        ),
        (0..2, "è")
    );
    let suffix_collision = replacement(&Buffer::new("é"), &Buffer::new("粤")).unwrap();
    assert_eq!(
        (
            suffix_collision.changes()[0].range.clone(),
            suffix_collision.changes()[0].insert.as_str()
        ),
        (0..2, "粤")
    );
    assert!(replacement(&before, &before).is_none());
}

#[test]
fn external_adoption_is_its_own_sealed_undoable_step_and_preserves_prior_history() {
    let mut state = EditorState::new("hello world");
    state.selection = Selection::cursor(11);
    let mut history = History::default();
    let t0 = Instant::now();

    type_at(&mut state, &mut history, 11, "!", t0);
    assert_eq!(state.doc.as_str(), "hello world!");

    // External agent/disk rewrite changes prefix and suffix minimally.
    let ext = minimal_diff(&state.doc, "hello rust world!").unwrap();
    assert_eq!(ext.changes().len(), 1);
    assert_eq!(ext.changes()[0].range, 6..6);
    assert_eq!(ext.changes()[0].insert, "rust ");

    let applied = state
        .apply(Transaction::edit(ext, None, UserEvent::External))
        .unwrap();
    history.record(&applied, &state, t0 + Duration::from_millis(50));
    assert_eq!(state.doc.as_str(), "hello rust world!");
    assert_eq!(state.selection, Selection::cursor(17));

    // Typing immediately after external adoption does NOT merge into the external step.
    type_at(
        &mut state,
        &mut history,
        17,
        "?",
        t0 + Duration::from_millis(80),
    );
    assert_eq!(state.doc.as_str(), "hello rust world!?");

    // 1st undo removes "?"
    assert!(history.step(&mut state, false));
    assert_eq!(state.doc.as_str(), "hello rust world!");

    // 2nd undo recovers the pre-adoption local state ("hello world!") in one step (DP-03)
    let (ticket, tr) = history.begin_step(false).unwrap();
    assert!(tr.is_annotation(Annotation::UNDO));
    let applied = state.apply(tr).is_some();
    history.finish_step(ticket, applied);
    assert_eq!(state.doc.as_str(), "hello world!");
    assert_eq!(state.selection, Selection::cursor(12));

    // 3rd undo still undoes the earlier local typing step ("hello world")
    assert!(history.step(&mut state, false));
    assert_eq!(state.doc.as_str(), "hello world");

    // Redo replays forward cleanly through both local and external steps
    assert!(history.step(&mut state, true));
    assert_eq!(state.doc.as_str(), "hello world!");
    assert!(history.step(&mut state, true));
    assert_eq!(state.doc.as_str(), "hello rust world!");
}

#[test]
fn minimal_diff_utf16_handles_emoji_surrogates_without_full_replace() {
    let after = Buffer::new("a😀b猫c");
    let (range, insert) = minimal_diff_utf16("a😀x猫c", &after).unwrap();
    // 'a' = 1 UTF-16 unit, '😀' = 2 UTF-16 units => 'x' is at 3..4.
    assert_eq!(range, 3..4);
    assert_eq!(insert, "b");
}
