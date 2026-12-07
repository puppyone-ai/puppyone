//! How a card's sessions share it, as a terminal's panes do (tmux, Rex): a
//! tree of splits. A split lays its parts side by side (`Horizontal`) or one
//! above another (`Vertical`), each with its share of the room. A session
//! dropped on another's edge splits that one's room with it; one that
//! leaves gives its room to its neighbours in proportion. Dividers the user
//! drags come back as shares, so a card keeps its shape.
use crate::features::agent_bench::{Axis, Edge, Id, PaneTree};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Arrangement {
    Pane {
        session: String,
    },
    /// Two parts or more, left to right (or top to bottom), never split
    /// along the same axis inside.
    Split {
        axis: Axis,
        parts: Vec<Part>,
    },
}

/// One part of a split and its share of the room (relative to its
/// siblings').
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub share: f32,
    pub node: Arrangement,
}

impl Arrangement {
    pub fn pane(session: &str) -> Self {
        Self::Pane {
            session: session.to_owned(),
        }
    }

    /// `sessions` side by side, in equal widths.
    pub fn columns<'a>(sessions: impl IntoIterator<Item = &'a str>) -> Option<Self> {
        let parts: Vec<Part> = sessions
            .into_iter()
            .map(|s| Part {
                share: 1.,
                node: Self::pane(s),
            })
            .collect();
        Self::Split {
            axis: Axis::Horizontal,
            parts,
        }
        .normalized()
    }

    /// Its sessions in reading order: left to right, top to bottom.
    pub fn sessions(&self) -> Vec<&str> {
        match self {
            Self::Pane { session } => vec![session.as_str()],
            Self::Split { parts, .. } => parts.iter().flat_map(|p| p.node.sessions()).collect(),
        }
    }

    pub fn contains(&self, session: &str) -> bool {
        match self {
            Self::Pane { session: s } => s == session,
            Self::Split { parts, .. } => parts.iter().any(|p| p.node.contains(session)),
        }
    }

    /// Without session `id`: its room goes to its neighbours, and a split
    /// left with one part becomes that part. `None` when nothing is left.
    pub fn without(self, id: &str) -> Option<Self> {
        match self {
            Self::Pane { ref session } if session == id => None,
            Self::Pane { .. } => Some(self),
            Self::Split { axis, parts } => Self::Split {
                axis,
                parts: parts
                    .into_iter()
                    .filter_map(|p| {
                        Some(Part {
                            share: p.share,
                            node: p.node.without(id)?,
                        })
                    })
                    .collect(),
            }
            .normalized(),
        }
    }

    /// `insert` (a session, or a whole card's arrangement) on session
    /// `target`'s `edge`: the two halve the room `target` had. Unchanged
    /// when `target` is not here.
    pub fn insert_at(self, target: &str, edge: Edge, insert: Self) -> Self {
        let (axis, after) = edge.split();
        fn place(
            node: Arrangement,
            target: &str,
            axis: Axis,
            after: bool,
            insert: &mut Option<Arrangement>,
        ) -> Arrangement {
            match node {
                Arrangement::Pane { ref session } if session == target => {
                    let Some(new) = insert.take() else {
                        return node;
                    };
                    let (first, second) = if after { (node, new) } else { (new, node) };
                    Arrangement::Split {
                        axis,
                        parts: vec![
                            Part {
                                share: 1.,
                                node: first,
                            },
                            Part {
                                share: 1.,
                                node: second,
                            },
                        ],
                    }
                }
                Arrangement::Pane { .. } => node,
                Arrangement::Split { axis: along, parts } => Arrangement::Split {
                    axis: along,
                    parts: parts
                        .into_iter()
                        .map(|p| Part {
                            share: p.share,
                            node: place(p.node, target, axis, after, insert),
                        })
                        .collect(),
                },
            }
        }
        let mut insert = Some(insert);
        place(self, target, axis, after, &mut insert)
            .normalized()
            .expect("a tree keeps its panes")
    }

    /// `insert` as a column of its own on the right, as wide as the
    /// others are on average.
    pub fn append(self, insert: Self) -> Self {
        let parts = match self {
            Self::Split {
                axis: Axis::Horizontal,
                mut parts,
            } => {
                let share = parts.iter().map(|p| p.share).sum::<f32>() / parts.len().max(1) as f32;
                parts.push(Part {
                    share,
                    node: insert,
                });
                parts
            }
            node => vec![
                Part { share: 1., node },
                Part {
                    share: 1.,
                    node: insert,
                },
            ],
        };
        Self::Split {
            axis: Axis::Horizontal,
            parts,
        }
        .normalized()
        .expect("a tree keeps its panes")
    }

    /// The panes as the workbench lays them out, each session by its tab;
    /// sessions without one are left out.
    pub fn to_tree(&self, tab: &impl Fn(&str) -> Option<Id>) -> Option<PaneTree> {
        match self {
            Self::Pane { session } => tab(session).map(PaneTree::Pane),
            Self::Split { axis, parts } => {
                let shown: Vec<(f32, PaneTree)> = parts
                    .iter()
                    .filter_map(|p| Some((p.share.max(0.), p.node.to_tree(tab)?)))
                    .collect();
                // A row of parts as nested halves: each part's share of what
                // is left from it on.
                fn chain(axis: Axis, parts: &[(f32, PaneTree)]) -> Option<PaneTree> {
                    match parts {
                        [] => None,
                        [(_, only)] => Some(only.clone()),
                        [(share, first), rest @ ..] => {
                            let total = share + rest.iter().map(|(s, _)| s).sum::<f32>();
                            let ratio = if total > 0. { share / total } else { 0.5 };
                            Some(PaneTree::Split {
                                axis,
                                ratio,
                                first: Box::new(first.clone()),
                                second: Box::new(chain(axis, rest)?),
                            })
                        }
                    }
                }
                chain(*axis, &shown)
            }
        }
    }

    /// Takes the shares the workbench shows in `tree` (the user dragged a
    /// divider), when `tree` shows exactly this arrangement with every
    /// session in its tab. Returns whether a share changed.
    pub fn take_shares(&mut self, tree: &PaneTree, tab: &impl Fn(&str) -> Option<Id>) -> bool {
        fn take(
            node: &mut Arrangement,
            flat: &Flat,
            tab: &impl Fn(&str) -> Option<Id>,
            changed: &mut bool,
        ) -> bool {
            match (node, flat) {
                (Arrangement::Pane { session }, Flat::Pane(t)) => tab(session) == Some(*t),
                (Arrangement::Split { axis, parts }, Flat::Split(along, flat_parts)) => {
                    if axis != along || parts.len() != flat_parts.len() {
                        return false;
                    }
                    let mut same = true;
                    for (part, (_, flat)) in parts.iter_mut().zip(flat_parts) {
                        same &= take(&mut part.node, flat, tab, changed);
                    }
                    if same {
                        let total: f32 = parts.iter().map(|p| p.share).sum();
                        for (part, (share, _)) in parts.iter_mut().zip(flat_parts) {
                            let share = share * total;
                            if (part.share - share).abs() > 1e-4 {
                                part.share = share;
                                *changed = true;
                            }
                        }
                    }
                    same
                }
                _ => false,
            }
        }
        let flat = Flat::of(tree);
        let mut copy = self.clone();
        let mut changed = false;
        if !take(&mut copy, &flat, tab, &mut changed) {
            return false;
        }
        *self = copy;
        changed
    }

    /// A split of one part is that part; a part split along its parent's
    /// axis joins the parent's parts, its share spread over them.
    fn normalized(self) -> Option<Self> {
        match self {
            Self::Pane { .. } => Some(self),
            Self::Split { axis, parts } => {
                let mut flat = Vec::new();
                for part in parts {
                    let Some(node) = part.node.normalized() else {
                        continue;
                    };
                    match node {
                        Self::Split {
                            axis: inner,
                            parts: inner_parts,
                        } if inner == axis => {
                            let total: f32 = inner_parts.iter().map(|p| p.share).sum();
                            for p in inner_parts {
                                flat.push(Part {
                                    share: if total > 0. {
                                        part.share * p.share / total
                                    } else {
                                        part.share
                                    },
                                    node: p.node,
                                });
                            }
                        }
                        node => flat.push(Part {
                            share: part.share,
                            node,
                        }),
                    }
                }
                match flat.len() {
                    0 => None,
                    1 => flat.pop().map(|p| p.node),
                    _ => Some(Self::Split { axis, parts: flat }),
                }
            }
        }
    }
}

/// A pane tree with its same-axis halves joined: each split's parts and
/// their shares of it (summing to one).
enum Flat {
    Pane(Id),
    Split(Axis, Vec<(f32, Flat)>),
}
impl Flat {
    fn of(tree: &PaneTree) -> Self {
        match tree {
            PaneTree::Pane(tab) => Self::Pane(*tab),
            PaneTree::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let mut parts = Vec::new();
                for (share, side) in [(*ratio, first), (1. - ratio, second)] {
                    match Self::of(side) {
                        Self::Split(inner, inner_parts) if inner == *axis => {
                            parts.extend(inner_parts.into_iter().map(|(s, f)| (share * s, f)));
                        }
                        flat => parts.push((share, flat)),
                    }
                }
                Self::Split(*axis, parts)
            }
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;

    fn tabs(id: &str) -> Option<Id> {
        id.bytes().next().map(|b| Id::from(b))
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
        let a = Arrangement::columns(["a", "b"]).unwrap().insert_at(
            "a",
            Edge::Top,
            Arrangement::pane("c"),
        );
        let saved = serde_json::to_value(&a).unwrap();
        assert_eq!(serde_json::from_value::<Arrangement>(saved).unwrap(), a);
    }
}
