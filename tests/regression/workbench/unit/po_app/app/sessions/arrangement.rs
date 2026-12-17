use super::*;
use core::prelude::v1::test;

fn tabs(id: &str) -> Option<Id> {
    id.bytes().next().map(Id::from)
}

/// Each split as `axis[part share …]`, panes by name, for asserting.
fn shape(a: &Arrangement) -> String {
    match a {
        Arrangement::Pane { session } => session.clone(),
        Arrangement::Split { axis, parts } => format!(
            "{}[{}]",
            if *axis == Axis::Horizontal {
                "row"
            } else {
                "col"
            },
            parts
                .iter()
                .map(|p| format!("{} {:.2}", shape(&p.node), p.share))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

#[test]
fn sessions_split_on_any_edge_and_read_in_order() {
    let a = Arrangement::columns(["a", "b"]).unwrap();
    assert_eq!(shape(&a), "row[a 1.00, b 1.00]");
    // c under b: b's column splits top and bottom.
    let a = a.insert_at("b", Edge::Bottom, Arrangement::pane("c"));
    assert_eq!(shape(&a), "row[a 1.00, col[b 1.00, c 1.00] 1.00]");
    // d left of a: the row gains a part, a and d halve a's room.
    let a = a.insert_at("a", Edge::Left, Arrangement::pane("d"));
    assert_eq!(shape(&a), "row[d 0.50, a 0.50, col[b 1.00, c 1.00] 1.00]");
    // e on top of c.
    let a = a.insert_at("c", Edge::Top, Arrangement::pane("e"));
    assert_eq!(
        shape(&a),
        "row[d 0.50, a 0.50, col[b 1.00, e 0.50, c 0.50] 1.00]"
    );
    assert_eq!(a.sessions(), ["d", "a", "b", "e", "c"]);
    // A target that is not here changes nothing.
    let same = a
        .clone()
        .insert_at("zz", Edge::Right, Arrangement::pane("f"));
    assert_eq!(same, a);
}

#[test]
fn a_session_that_leaves_gives_its_room_to_its_neighbours() {
    let a = Arrangement::columns(["a", "b", "c"]).unwrap();
    // The two left share the row evenly, as three did.
    let two = a.clone().without("c").unwrap();
    assert_eq!(shape(&two), "row[a 1.00, b 1.00]");
    // A column left with one pane is that pane.
    let a = a.insert_at("c", Edge::Bottom, Arrangement::pane("d"));
    let a = a.without("d").unwrap();
    assert_eq!(shape(&a), "row[a 1.00, b 1.00, c 1.00]");
    assert!(Arrangement::pane("x").without("x").is_none());
}

#[test]
fn a_card_joins_beside_a_pane_or_as_a_last_column() {
    let left = Arrangement::columns(["a", "b"]).unwrap();
    let right = Arrangement::columns(["c", "d"]).unwrap();
    // Dropped on b's right edge: one row of four.
    let row = left.clone().insert_at("b", Edge::Right, right.clone());
    assert_eq!(shape(&row), "row[a 1.00, b 0.50, c 0.25, d 0.25]");
    // Dropped under a: a's column holds a, then the card's row.
    let under = left.clone().insert_at("a", Edge::Bottom, right);
    assert_eq!(
        shape(&under),
        "row[col[a 1.00, row[c 1.00, d 1.00] 1.00] 1.00, b 1.00]"
    );
    // Appended: a third column as wide as the others.
    let appended = left.append(Arrangement::pane("e"));
    assert_eq!(shape(&appended), "row[a 1.00, b 1.00, e 1.00]");
}

#[test]
fn the_workbench_shows_it_and_its_dividers_come_back_as_shares() {
    let mut a = Arrangement::columns(["a", "b"]).unwrap().insert_at(
        "b",
        Edge::Bottom,
        Arrangement::pane("c"),
    );
    let tree = a.to_tree(&tabs).unwrap();
    let PaneTree::Split { axis, ratio, .. } = &tree else {
        panic!("a row");
    };
    assert_eq!((*axis, *ratio), (Axis::Horizontal, 0.5));
    // The user widens a to 70% and gives b 30% of its column.
    let moved = PaneTree::Split {
        axis: Axis::Horizontal,
        ratio: 0.7,
        first: Box::new(PaneTree::Pane(tabs("a").unwrap())),
        second: Box::new(PaneTree::Split {
            axis: Axis::Vertical,
            ratio: 0.3,
            first: Box::new(PaneTree::Pane(tabs("b").unwrap())),
            second: Box::new(PaneTree::Pane(tabs("c").unwrap())),
        }),
    };
    assert!(a.take_shares(&moved, &tabs));
    assert!(a.to_tree(&tabs).unwrap().same(&moved));
    assert!(!a.take_shares(&moved, &tabs), "nothing more changed");
    // A tree of other panes is not this card's.
    let other = PaneTree::Pane(tabs("z").unwrap());
    assert!(!a.take_shares(&other, &tabs));
    // A session without a tab is left out of what shows.
    let partial = a
        .to_tree(&|s: &str| (s != "c").then(|| tabs(s)).flatten())
        .unwrap();
    let PaneTree::Split { second, .. } = partial else {
        panic!("a row");
    };
    assert_eq!(*second, PaneTree::Pane(tabs("b").unwrap()));
}

#[test]
fn it_saves_and_reads_back() {
    let a =
        Arrangement::columns(["a", "b"])
            .unwrap()
            .insert_at("a", Edge::Top, Arrangement::pane("c"));
    let saved = serde_json::to_value(&a).unwrap();
    assert_eq!(serde_json::from_value::<Arrangement>(saved).unwrap(), a);
}
