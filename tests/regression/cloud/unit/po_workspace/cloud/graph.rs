use super::*;
use crate::workspace::cloud::history::Ref;
use core::prelude::v1::test;

fn id(c: char) -> String {
    c.to_string().repeat(40)
}
fn commit(c: char, parents: &[char]) -> Commit {
    Commit {
        id: id(c),
        parents: parents.iter().map(|p| id(*p)).collect(),
        who: String::new(),
        message: String::new(),
        changes: vec![],
        changes_loaded: true,
        created_at: None,
    }
}
fn history(commits: Vec<Commit>, refs: Vec<Ref>, head: Option<char>) -> History {
    History {
        project: "p".into(),
        commits,
        head: head.map(id),
        refs,
        refs_included: true,
        snapshot: "s".into(),
        next_cursor: None,
        has_more: false,
        total: 0,
        degraded: false,
        unreadable: vec![],
    }
}

#[test]
fn a_linear_history_stays_on_one_lane() {
    let rows = rows(&history(
        vec![commit('a', &['b']), commit('b', &['c']), commit('c', &[])],
        vec![],
        Some('a'),
    ));
    assert!(rows.iter().all(|r| r.node_lane == 0 && r.lane_count == 1));
    // The tip has no line above it; the root none below.
    assert_eq!(rows[0].segments.len(), 1);
    assert_eq!(rows[0].segments[0].from, Anchor::Middle);
    assert_eq!(rows[1].segments.len(), 2);
    assert_eq!(rows[2].segments.len(), 1);
    assert_eq!(rows[2].segments[0].to, Anchor::Middle);
    // The Head label is current, so it takes no marker lane.
    assert_eq!(rows[0].labels[0].name, "HEAD");
    assert!(rows[0].ref_markers.is_empty());
}

#[test]
fn a_merge_opens_a_lane_and_closes_it_at_the_common_parent() {
    let rows = rows(&history(
        vec![
            commit('d', &['b', 'c']),
            commit('b', &['a']),
            commit('c', &['a']),
            commit('a', &[]),
        ],
        vec![],
        None,
    ));
    assert_eq!(rows[0].node_lane, 0);
    assert_eq!(rows[0].lane_count, 2);
    // Two lines leave the merge: its first parent keeps the colour.
    let down: Vec<_> = rows[0]
        .segments
        .iter()
        .filter(|s| s.from == Anchor::Middle)
        .collect();
    assert_eq!(down.len(), 2);
    assert_eq!(down[0].color, rows[0].node_color);
    assert_ne!(down[1].color, rows[0].node_color);
    assert_eq!((down[1].from_lane, down[1].to_lane), (0, 1));
    assert_eq!(rows[2].node_lane, 1);
    // Both sides meet at the root: one lane again.
    assert_eq!(rows[3].node_lane, 0);
    assert_eq!(rows[3].lane_count, 1);
}

#[test]
fn duplicate_or_foreign_parents_draw_nothing_extra() {
    let mut c = commit('a', &['b', 'b']);
    c.parents.push("not-a-commit".into());
    let rows = rows(&history(vec![c, commit('b', &[])], vec![], None));
    assert_eq!(rows[0].lane_count, 1);
    assert_eq!(rows[0].segments.len(), 1);
}

#[test]
fn refs_become_markers_beside_the_graph_and_outside_heads_get_their_own_rows() {
    let reference = |name: &str, kind, commit: char| Ref {
        name: name.into(),
        kind,
        commit: id(commit),
    };
    let rows = rows(&history(
        vec![commit('a', &[])],
        vec![
            reference("refs/heads/main", RefKind::Branch, 'a'),
            reference("refs/heads/draft", RefKind::Branch, 'a'),
            reference("refs/tags/v1", RefKind::Tag, 'a'),
            reference("refs/heads/old", RefKind::Branch, 'f'),
        ],
        Some('a'),
    ));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].labels[0].name, "main");
    assert!(rows[0].labels[0].current);
    assert_eq!(rows[0].ref_markers.len(), 2);
    assert_eq!(rows[0].ref_markers[0].label, "draft");
    assert_eq!(rows[0].ref_markers[0].lane, 1);
    assert_eq!(rows[0].ref_markers[1].lane, 2);
    assert_eq!(rows[0].lane_count, 3);
    assert!(!rows[1].commit);
    assert!(rows[1].id.starts_with("ref:"));
    assert_eq!(width(&rows), LEFT_PAD + 3. * LANE_WIDTH + RIGHT_PAD);
    assert_eq!(lane_x(1), 23.);
}
