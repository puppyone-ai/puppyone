use super::*;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0
    }
    fn range(&mut self, upper: usize) -> usize {
        if upper == 0 {
            0
        } else {
            (self.next() >> 16) as usize % upper
        }
    }
}

fn random_changeset(doc: &Buffer, rng: &mut Rng) -> ChangeSet {
    let text = doc.as_str();
    let bounds: Vec<usize> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(text.len()))
        .collect();
    let count = 1 + rng.range(4);
    let mut cursor = 0usize;
    let mut changes = Vec::new();
    let tokens = ["", "a", "XYZ", "中文", "😀", "\n", "👨‍👩‍👧‍👦"];
    for _ in 0..count {
        if cursor >= bounds.len() {
            break;
        }
        let i0 = cursor + rng.range(bounds.len() - cursor);
        let i1 = i0 + rng.range((bounds.len() - i0).min(5));
        let r = bounds[i0]..bounds[i1];
        let ins = tokens[rng.range(tokens.len())];
        if !(r.is_empty() && ins.is_empty()) {
            changes.push(Change {
                range: r,
                insert: ins.to_owned(),
            });
        }
        cursor = (i1 + 1).min(bounds.len());
    }
    ChangeSet::new(changes)
}

#[test]
fn mapping_application_and_inversion_round_trip() {
    let mut buffer = Buffer::new("hello world");
    let set = ChangeSet::new(vec![
        Change {
            range: 0..5,
            insert: "hi".into(),
        },
        Change {
            range: 6..6,
            insert: "big ".into(),
        },
    ]);
    assert_eq!(set.map(8, Assoc::After), 9);
    assert_eq!(set.map(6, Assoc::Before), 3);
    assert_eq!(set.map(6, Assoc::After), 7);
    assert_eq!(set.map(2, Assoc::Before), 0);
    assert_eq!(set.map(2, Assoc::After), 2);
    let before = buffer.clone();
    set.apply(&mut buffer);
    assert_eq!(buffer.as_str(), "hi big world");
    set.invert(&before).apply(&mut buffer);
    assert_eq!(buffer, before);
}

#[test]
fn compose_invert_and_map_set_satisfy_algebraic_laws_under_random_edits() {
    let mut rng = Rng(0xA1B2_C3D4_E5F6_0718);
    for _ in 0..500 {
        let base = Buffer::new("alpha 中文 😀\nbeta γδ\nthird line!");
        let cs1 = random_changeset(&base, &mut rng);

        let mut after1 = base.clone();
        cs1.apply(&mut after1);

        let cs2 = random_changeset(&after1, &mut rng);
        let mut after12 = after1.clone();
        cs2.apply(&mut after12);

        let cs3 = random_changeset(&after12, &mut rng);
        let mut after123 = after12.clone();
        cs3.apply(&mut after123);

        // Law 1: `compose` equivalence (`apply(cs1.compose(&cs2)) == apply(cs2, apply(cs1))`).
        let composed12 = cs1.compose(&cs2);
        let mut via_composed = base.clone();
        composed12.apply(&mut via_composed);
        assert_eq!(via_composed, after12);

        // Law 2: `compose` associativity (`(cs1 ∘ cs2) ∘ cs3 == cs1 ∘ (cs2 ∘ cs3)`).
        let lhs = composed12.compose(&cs3);
        let rhs = cs1.compose(&cs2.compose(&cs3));
        assert_eq!(lhs, rhs);
        let mut via_composed3 = base.clone();
        lhs.apply(&mut via_composed3);
        assert_eq!(via_composed3, after123);

        // Law 3: `invert` of composed changeset restores `base` in a single step!
        let inv12 = cs2.invert(&after1).compose(&cs1.invert(&base));
        let mut restored = after12.clone();
        inv12.apply(&mut restored);
        assert_eq!(restored, base);

        let direct_inv = composed12.invert(&base);
        let mut restored_direct = after12.clone();
        direct_inv.apply(&mut restored_direct);
        assert_eq!(restored_direct, base);

        // Law 4: Concurrent `map_set` diamond convergence (`cs_a` and `cs_b` both on `base`).
        let cs_b = random_changeset(&base, &mut rng);
        let mut branch_a = base.clone();
        cs1.apply(&mut branch_a);
        cs_b.map_set(&cs1).apply(&mut branch_a);

        let mut branch_b = base.clone();
        cs_b.apply(&mut branch_b);
        cs1.map_set_assoc(&cs_b, true).apply(&mut branch_b);

        assert_eq!(branch_a, branch_b);
    }
}
