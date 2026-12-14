use super::*;

fn make_row(id: u64, val: &str) -> Arc<Row> {
    Arc::new(Row::new(id, Arc::new(vec![Arc::from(val)]), None, false))
}

#[test]
fn persistent_tree_shares_untouched_rows_across_edits_inserts_removes_and_moves() {
    let initial: Vec<Arc<Row>> = (0..500)
        .map(|i| make_row(i as u64 + 1, &format!("r{i}")))
        .collect();
    let v0 = RowVec::from_vec(initial);
    assert_eq!(v0.len(), 500);

    let v1 = v0.set(250, make_row(251, "edited"));
    assert_eq!(v0[250].cell_or_empty(0), "r250");
    assert_eq!(v1[250].cell_or_empty(0), "edited");
    // Untouched rows share exact Arc<Row> allocations!
    assert!(Arc::ptr_eq(v0.get_arc(0).unwrap(), v1.get_arc(0).unwrap()));
    assert!(Arc::ptr_eq(
        v0.get_arc(499).unwrap(),
        v1.get_arc(499).unwrap()
    ));

    // Insert and remove across multiple leaf splits/merges match a reference Vec.
    let mut tree = v1;
    let mut reference: Vec<Arc<Row>> = tree.iter().cloned().collect();
    for step in 0..120usize {
        let at = (step * 37) % (tree.len() + 1);
        let r = make_row(10_000 + step as u64, &format!("ins{step}"));
        tree = tree.insert(at, r.clone());
        reference.insert(at, r);
    }
    for step in 0..200usize {
        let at = (step * 53) % tree.len();
        let (next, removed) = tree.remove(at);
        let expected = reference.remove(at);
        assert!(Arc::ptr_eq(&removed, &expected));
        tree = next;
    }
    tree = tree.move_row(10, 300);
    let moved = reference.remove(10);
    reference.insert(300, moved);

    assert_eq!(tree.len(), reference.len());
    for (i, expected) in reference.iter().enumerate() {
        assert!(Arc::ptr_eq(tree.get_arc(i).unwrap(), expected));
    }
    let slice: Vec<u64> = tree.range(100..150).map(|r| r.id).collect();
    let expected_slice: Vec<u64> = reference[100..150].iter().map(|r| r.id).collect();
    assert_eq!(slice, expected_slice);
}
