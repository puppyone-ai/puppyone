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
#[path = "../../../../../tests/regression/workbench/unit/po_app/app/sessions/arrangement.rs"]
mod unit_tests;
