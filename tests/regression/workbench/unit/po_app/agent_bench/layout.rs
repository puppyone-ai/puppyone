use super::*;
#[test]
fn stale_drag_targets_do_not_move_the_tab_or_leave_an_unreachable_group() {
    let mut layout = Layout::default();
    let tab = layout.add(0);
    let next = layout.next_id();
    for (target, source) in [(99, Some(tab)), (0, Some(99)), (99, None)] {
        layout.split(target, Axis::Vertical, true, source);
        assert!(layout.valid());
        assert_eq!(layout.next_id(), next);
        assert_eq!(layout.order(), [tab]);
        assert_eq!(layout.active_group, 0);
    }
}

#[test]
fn a_degenerate_resize_does_not_invalidate_the_saved_layout() {
    let mut layout = Layout::default();
    layout.split(0, Axis::Horizontal, true, None);
    let Node::Split { id, .. } = layout.tree else {
        unreachable!()
    };
    for (value, expected) in [
        (0.6, 0.6),
        (f32::NAN, 0.6),
        (f32::INFINITY, 0.6),
        (-1., 0.1),
        (1.5, 0.9),
    ] {
        layout.resize(id, value);
        assert!(layout.valid(), "resize({value})");
        let Node::Split { ratio, .. } = layout.tree else {
            unreachable!()
        };
        assert_eq!(ratio, expected);
    }
}

#[test]
fn generated_moves_splits_and_closes_conserve_every_open_tab() {
    for seed in [1_u64, 13, 42, 97, 2047, 65537, 99001, 0xade] {
        let mut state = seed;
        let mut pick = |len: usize| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 32) as usize % len
        };
        let mut layout = Layout::default();
        let mut expected = vec![layout.add(0)];
        for step in 0..400 {
            let target = *layout.groups.keys().nth(pick(layout.groups.len())).unwrap();
            let tab = expected[pick(expected.len())];
            let op = pick(7);
            match op {
                0 if expected.len() < 12 => expected.push(layout.add(target)),
                1 if expected.len() > 1 => {
                    layout.remove(tab);
                    expected.retain(|id| *id != tab);
                }
                2 => layout.move_tab(tab, target, pick(13)),
                3 | 4 if layout.groups.len() < 6 => {
                    let axis = if op == 3 {
                        Axis::Horizontal
                    } else {
                        Axis::Vertical
                    };
                    layout.split(target, axis, pick(2) == 1, Some(tab));
                }
                5 => {
                    layout.remove_empty_group(target);
                }
                _ => layout.activate(target, tab),
            }
            let mut actual = layout.order();
            actual.sort_unstable();
            assert_eq!(actual, expected, "seed={seed} step={step} op={op}");
            assert!(layout.valid(), "seed={seed} step={step} op={op} {layout:?}");
            if let Some(tree) = layout.pane_tree() {
                let active = layout.groups[&layout.active_group].active;
                let roundtrip = Layout::from_tree(Some(&tree), active, layout.next_id());
                assert!(roundtrip.valid(), "seed={seed} step={step}");
                assert_eq!(roundtrip.pane_tree(), Some(tree), "seed={seed} step={step}");
                assert_eq!(roundtrip.groups[&roundtrip.active_group].active, active);
            }
        }
    }
}

#[test]
fn a_pane_tree_lays_out_and_reads_back() {
    // 7 on the left; on the right, 3 above 9.
    let tree = PaneTree::Split {
        axis: Axis::Horizontal,
        ratio: 0.4,
        first: Box::new(PaneTree::Pane(7)),
        second: Box::new(PaneTree::Split {
            axis: Axis::Vertical,
            ratio: 0.5,
            first: Box::new(PaneTree::Pane(3)),
            second: Box::new(PaneTree::Pane(9)),
        }),
    };
    let l = Layout::from_tree(Some(&tree), Some(3), 10);
    assert!(l.valid());
    assert_eq!(l.order(), [7, 3, 9]);
    assert_eq!(l.groups[&l.active_group].tabs, [3]);
    assert!(l.pane_tree().unwrap().same(&tree));
    assert!(l.next_id() > 10);
    // Without 3, 9 takes the right side alone.
    let kept = tree.keep(&|tab| tab != 3).unwrap();
    assert!(kept.same(&PaneTree::Split {
        axis: Axis::Horizontal,
        ratio: 0.4,
        first: Box::new(PaneTree::Pane(7)),
        second: Box::new(PaneTree::Pane(9)),
    }));
    let empty = Layout::from_tree(None, None, 4);
    assert!(empty.valid() && empty.order().is_empty());
}
#[test]
fn split_bounds_keep_both_sides_at_their_minimum() {
    let mut l = Layout::default();
    let a = l.add(0);
    l.add(0);
    let group = l.split(0, Axis::Horizontal, true, Some(a));
    let leaf = |_: Id| (280., 260.);
    assert_eq!(Layout::min_size(&l.tree, &leaf), (561., 260.));
    let (min, max) = Layout::ratio_bounds(Axis::Horizontal, 701., (280., 260.), (280., 260.));
    assert!((min - 0.4).abs() < 1e-6 && (max - 0.6).abs() < 1e-6);
    assert!(l.groups.contains_key(&group));
}
/// `Terminal split constraints`: minimums add along a split's axis (with
/// its divider) and take the larger across it, recursively; a split is
/// admitted from the items' minimums, not their count; resize bounds
/// come from each child's minimum and fall back to their proportion.
#[test]
fn minimums_nest_admit_splits_and_bound_resizing() {
    let mut l = Layout::default();
    let a = l.add(0);
    let b = l.add(0);
    let c = l.add(0);
    let right = l.split(0, Axis::Horizontal, true, Some(b));
    l.split(right, Axis::Vertical, true, Some(c));
    assert_eq!(a, l.groups[&0].tabs[0]);
    assert_eq!(Layout::min_size(&l.tree, &|_| (100., 80.)), (201., 161.));
    let terminal = crate::features::agent_bench::ItemKind::Terminal.minimum_size();
    assert_eq!(terminal, (188., 196.));
    assert!(Layout::fits(
        Axis::Horizontal,
        (377., 200.),
        terminal,
        terminal
    ));
    assert!(!Layout::fits(
        Axis::Horizontal,
        (376., 200.),
        terminal,
        terminal
    ));
    assert!(Layout::fits(
        Axis::Vertical,
        (300., 393.),
        terminal,
        terminal
    ));
    assert!(!Layout::fits(
        Axis::Vertical,
        (300., 392.),
        terminal,
        terminal
    ));
    assert_eq!(
        Layout::ratio_bounds(Axis::Horizontal, 601., (200., 100.), (100., 100.)),
        (0.333, 0.833)
    );
    assert_eq!(
        Layout::ratio_bounds(Axis::Horizontal, 201., (200., 100.), (100., 100.)),
        (0.667, 0.667)
    );
}
/// `AgentBench split tree model`: taking a nested group's last tab folds
/// its parent; moving a lone tab keeps every unaffected split, and
/// placing it beside its sibling where it already is changes nothing,
/// ratio included; a resize changes only its own split.
#[test]
fn moves_fold_parents_keep_other_splits_and_a_no_op_keeps_the_ratio() {
    let mut l = Layout::default();
    let a = l.add(0);
    let b = l.add(0);
    let c = l.add(0);
    let right = l.split(0, Axis::Horizontal, true, Some(b));
    let lower = l.split(right, Axis::Vertical, true, Some(c));
    let Node::Split { id: outer, .. } = l.tree else {
        panic!("a split")
    };
    let inner = match &l.tree {
        Node::Split { second, .. } => match **second {
            Node::Split { id, .. } => id,
            _ => panic!("a nested split"),
        },
        _ => unreachable!(),
    };
    l.resize(inner, 0.62);
    l.resize(outer, 0.4);
    // Placing `c` below `b` where it already is: nothing moves.
    let before = format!("{:?}", l.tree);
    assert_eq!(l.split(right, Axis::Vertical, true, Some(c)), lower);
    assert_eq!(format!("{:?}", l.tree), before);
    assert_eq!(l.groups[&right].tabs, vec![b]);
    // `c` joins `a`'s bar: its group folds and the inner split goes,
    // while the outer split keeps its identity and ratio.
    l.move_tab(c, 0, 1);
    assert!(!l.groups.contains_key(&lower));
    let Node::Split {
        id,
        ratio,
        first,
        second,
        ..
    } = &l.tree
    else {
        panic!("a split")
    };
    assert_eq!((*id, *ratio), (outer, 0.4));
    assert!(matches!(**first, Node::Group(0)) && matches!(**second, Node::Group(g) if g == right));
    assert_eq!(l.groups[&0].tabs, vec![a, c]);
    // A resize of a split that is gone changes nothing.
    let before = format!("{:?}", l.tree);
    l.resize(inner, 0.2);
    assert_eq!(format!("{:?}", l.tree), before);
    assert!(l.valid());
}
#[test]
fn launchers_are_independent_and_last_close_is_empty() {
    let mut l = Layout::default();
    let a = l.add(0);
    let b = l.add(0);
    assert_ne!(a, b);
    l.remove(b);
    assert_eq!(l.groups[&0].active, Some(a));
    l.remove(a);
    assert!(l.groups[&0].tabs.is_empty());
    assert_eq!(l.groups[&0].active, None);
}
#[test]
fn move_split_preserves_identity_and_order() {
    let mut l = Layout::default();
    let a = l.add(0);
    let b = l.add(0);
    let c = l.add(0);
    l.move_tab(a, 0, 2);
    assert_eq!(l.groups[&0].tabs, vec![b, c, a]);
    let group = l.split(0, Axis::Vertical, true, Some(c));
    assert_eq!(l.groups[&group].tabs, vec![c]);
    assert_eq!(l.groups[&0].tabs, vec![b, a]);
    l.move_tab(c, 0, 1);
    assert_eq!(l.groups[&0].tabs, vec![b, c, a]);
    // The group its only tab left folds away.
    assert!(!l.groups.contains_key(&group));
    assert!(matches!(l.tree, Node::Group(0)));
    assert!(l.valid());
}
/// `moves a sole Tab across the layout without leaving an empty Group`,
/// `inserts a Tab ... and collapses its empty source Group`, `keeps a
/// multi-Tab source Group when one member joins another Bar`, `closes
/// ... and collapses a Group only when ...`: a group whose last tab moves
/// elsewhere (to another bar or into a new split) folds into its
/// sibling; one that keeps a tab stays; closing a group's last tab keeps
/// its slot until the group is closed.
#[test]
fn a_group_its_last_tab_left_folds_away_and_one_left_by_a_close_stays() {
    let mut l = Layout::default();
    let a = l.add(0);
    let b = l.add(0);
    let c = l.add(0);
    let right = l.split(0, Axis::Horizontal, true, Some(b));
    assert_eq!(
        (l.groups[&0].tabs.clone(), l.groups[&right].tabs.clone()),
        (vec![a, c], vec![b])
    );
    // The sole tab moves to a new split on the left: no empty group.
    let left = l.split(0, Axis::Horizontal, false, Some(b));
    assert_eq!(l.groups.keys().copied().collect::<Vec<_>>(), [0, left]);
    assert_eq!(l.groups[&left].tabs, vec![b]);
    assert_eq!(l.active_group, left);
    // A member of a multi-tab group joins another bar: both stay.
    let d = l.add(left);
    l.move_tab(b, 0, 1);
    assert_eq!(l.groups[&0].tabs, vec![a, b, c]);
    assert_eq!(l.groups[&left].tabs, vec![d]);
    // Its last member joins too: the group folds away.
    l.move_tab(d, 0, 3);
    assert_eq!(l.groups.keys().copied().collect::<Vec<_>>(), [0]);
    assert!(matches!(l.tree, Node::Group(0)));
    // Moving within one bar keeps the only group.
    l.move_tab(a, 0, 3);
    assert_eq!(l.groups[&0].tabs, vec![b, c, d, a]);
    // Closing a split group's last tab keeps its slot until it is closed.
    let lone = l.split(0, Axis::Vertical, true, Some(a));
    l.remove(a);
    assert!(l.groups[&lone].tabs.is_empty());
    assert!(l.remove_empty_group(lone));
    assert!(!l.remove_empty_group(0), "the last group stays");
    assert!(l.valid());
}
