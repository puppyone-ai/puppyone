use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub type Id = u64;
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Axis {
    Horizontal,
    Vertical,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Node {
    Group(Id),
    Split {
        id: Id,
        axis: Axis,
        ratio: f32,
        first: Box<Node>,
        second: Box<Node>,
    },
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Group {
    pub tabs: Vec<Id>,
    pub active: Option<Id>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Layout {
    pub tree: Node,
    pub groups: BTreeMap<Id, Group>,
    pub active_group: Id,
    next: Id,
}
/// Panes as a tree of splits, each pane one tab: how Puppy Two lays out a
/// card's sessions. `Horizontal` splits put `first` on the left, `Vertical`
/// ones on top; `ratio` is `first`'s share.
#[derive(Clone, Debug, PartialEq)]
pub enum PaneTree {
    Pane(Id),
    Split {
        axis: Axis,
        ratio: f32,
        first: Box<PaneTree>,
        second: Box<PaneTree>,
    },
}
impl PaneTree {
    /// The tree with only the panes `keep` keeps, a split left with one
    /// side becoming that side.
    pub fn keep(&self, keep: &impl Fn(Id) -> bool) -> Option<Self> {
        match self {
            Self::Pane(tab) => keep(*tab).then_some(Self::Pane(*tab)),
            Self::Split {
                axis,
                ratio,
                first,
                second,
            } => match (first.keep(keep), second.keep(keep)) {
                (Some(a), Some(b)) => Some(Self::Split {
                    axis: *axis,
                    ratio: *ratio,
                    first: Box::new(a),
                    second: Box::new(b),
                }),
                (a, b) => a.or(b),
            },
        }
    }
    /// The same panes split the same ways, ratios within rounding.
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Pane(a), Self::Pane(b)) => a == b,
            (
                Self::Split {
                    axis: a,
                    ratio: ra,
                    first: fa,
                    second: sa,
                },
                Self::Split {
                    axis: b,
                    ratio: rb,
                    first: fb,
                    second: sb,
                },
            ) => a == b && (ra - rb).abs() < 1e-3 && fa.same(fb) && sa.same(sb),
            _ => false,
        }
    }
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            tree: Node::Group(0),
            groups: BTreeMap::from([(0, Group::default())]),
            active_group: 0,
            next: 1,
        }
    }
}
impl Layout {
    pub fn valid(&self) -> bool {
        fn visit(
            node: &Node,
            depth: usize,
            nodes: &mut std::collections::HashSet<Id>,
            groups: &mut std::collections::HashSet<Id>,
        ) -> bool {
            if depth > 8 {
                return false;
            }
            match node {
                Node::Group(id) => nodes.insert(*id) && groups.insert(*id),
                Node::Split {
                    id,
                    ratio,
                    first,
                    second,
                    ..
                } => {
                    ratio.is_finite()
                        && (0.1..=0.9).contains(ratio)
                        && nodes.insert(*id)
                        && visit(first, depth + 1, nodes, groups)
                        && visit(second, depth + 1, nodes, groups)
                }
            }
        }
        let mut nodes = std::collections::HashSet::new();
        let mut groups = std::collections::HashSet::new();
        if self.groups.is_empty()
            || self.groups.len() > 16
            || !visit(&self.tree, 0, &mut nodes, &mut groups)
            || groups.len() != self.groups.len()
            || !self.groups.contains_key(&self.active_group)
        {
            return false;
        }
        for (id, g) in &self.groups {
            if !groups.contains(id) || g.active.is_some_and(|id| !g.tabs.contains(&id)) {
                return false;
            }
            for tab in &g.tabs {
                if !nodes.insert(*tab) {
                    return false;
                }
            }
        }
        nodes.len() <= 95 && nodes.iter().all(|id| *id < self.next)
    }

    pub fn remove_empty_group(&mut self, id: Id) -> bool {
        if self.groups.len() == 1 || self.groups.get(&id).is_none_or(|g| !g.tabs.is_empty()) {
            return false;
        }
        fn remove(node: Node, id: Id) -> Option<Node> {
            match node {
                Node::Group(group) => (group != id).then_some(Node::Group(group)),
                Node::Split {
                    id: split,
                    axis,
                    ratio,
                    first,
                    second,
                } => match (remove(*first, id), remove(*second, id)) {
                    (Some(a), Some(b)) => Some(Node::Split {
                        id: split,
                        axis,
                        ratio,
                        first: Box::new(a),
                        second: Box::new(b),
                    }),
                    (a, b) => a.or(b),
                },
            }
        }
        self.tree = remove(self.tree.clone(), id).unwrap();
        self.groups.remove(&id);
        if self.active_group == id {
            self.active_group = *self.groups.keys().next().unwrap();
        }
        true
    }
    pub fn navigate(&mut self, group: Id, key: &str) {
        let Some(g) = self.groups.get_mut(&group) else {
            return;
        };
        if g.tabs.is_empty() {
            return;
        }
        let current = g
            .active
            .and_then(|id| g.tabs.iter().position(|t| *t == id))
            .unwrap_or(0);
        let index = match key {
            "left" => (current + g.tabs.len() - 1) % g.tabs.len(),
            "right" => (current + 1) % g.tabs.len(),
            "home" => 0,
            "end" => g.tabs.len() - 1,
            _ => return,
        };
        g.active = Some(g.tabs[index]);
        self.active_group = group;
    }
    fn id(&mut self) -> Id {
        let id = self.next;
        self.next += 1;
        id
    }
    /// `tree`'s panes, each tab in a group of its own, split as `tree`
    /// splits them; `active` (else the first) is in the active group. Group
    /// and split ids start at `next`, past every tab id in use. No tree is
    /// one empty group.
    pub fn from_tree(tree: Option<&PaneTree>, active: Option<Id>, next: Id) -> Self {
        let mut layout = Self {
            tree: Node::Group(0),
            groups: BTreeMap::new(),
            active_group: 0,
            next,
        };
        fn build(layout: &mut Layout, tree: &PaneTree, active: Option<Id>) -> Node {
            match tree {
                PaneTree::Pane(tab) => {
                    let group = layout.id();
                    layout.groups.insert(
                        group,
                        Group {
                            tabs: vec![*tab],
                            active: Some(*tab),
                        },
                    );
                    if active == Some(*tab) || layout.groups.len() == 1 {
                        layout.active_group = group;
                    }
                    Node::Group(group)
                }
                PaneTree::Split {
                    axis,
                    ratio,
                    first,
                    second,
                } => {
                    let id = layout.id();
                    let first = build(layout, first, active);
                    let second = build(layout, second, active);
                    Node::Split {
                        id,
                        axis: *axis,
                        ratio: ratio.clamp(0.1, 0.9),
                        first: Box::new(first),
                        second: Box::new(second),
                    }
                }
            }
        }
        match tree {
            Some(tree) => layout.tree = build(&mut layout, tree, active),
            None => {
                let group = layout.id();
                layout.groups.insert(group, Group::default());
                layout.tree = Node::Group(group);
                layout.active_group = group;
            }
        }
        layout
    }
    /// The layout as panes, each group as the tab it shows; `None` when a
    /// group shows none.
    pub fn pane_tree(&self) -> Option<PaneTree> {
        fn visit(node: &Node, layout: &Layout) -> Option<PaneTree> {
            Some(match node {
                Node::Group(id) => PaneTree::Pane(layout.groups.get(id)?.active?),
                Node::Split {
                    axis,
                    ratio,
                    first,
                    second,
                    ..
                } => PaneTree::Split {
                    axis: *axis,
                    ratio: *ratio,
                    first: Box::new(visit(first, layout)?),
                    second: Box::new(visit(second, layout)?),
                },
            })
        }
        visit(&self.tree, self)
    }
    /// Every tab, in the tree's order (left to right, top to bottom).
    #[cfg(test)]
    pub fn order(&self) -> Vec<Id> {
        fn visit(node: &Node, layout: &Layout, out: &mut Vec<Id>) {
            match node {
                Node::Group(id) => {
                    out.extend(layout.groups.get(id).into_iter().flat_map(|g| &g.tabs));
                }
                Node::Split { first, second, .. } => {
                    visit(first, layout, out);
                    visit(second, layout, out);
                }
            }
        }
        let mut out = Vec::new();
        visit(&self.tree, self, &mut out);
        out
    }
    /// The next id this layout hands out.
    pub fn next_id(&self) -> Id {
        self.next
    }
    pub fn add(&mut self, group: Id) -> Id {
        let id = self.id();
        let group = self.groups.get_mut(&group).unwrap();
        group.tabs.push(id);
        group.active = Some(id);
        id
    }
    pub fn activate(&mut self, group: Id, tab: Id) {
        if let Some(g) = self.groups.get_mut(&group)
            && g.tabs.contains(&tab)
        {
            g.active = Some(tab);
            self.active_group = group;
        }
    }
    pub fn remove(&mut self, tab: Id) {
        for g in self.groups.values_mut() {
            if let Some(index) = g.tabs.iter().position(|id| *id == tab) {
                g.tabs.remove(index);
                if g.active == Some(tab) {
                    g.active = g
                        .tabs
                        .get(index.min(g.tabs.len().saturating_sub(1)))
                        .copied();
                }
                break;
            }
        }
    }
    /// `moveItem`: `tab` joins `target` at `index`. A group its last tab
    /// left for another group folds into its sibling; closing a group's
    /// last tab keeps the slot (see [`Layout::remove`]).
    pub fn move_tab(&mut self, tab: Id, target: Id, index: usize) {
        let Some(source) = self
            .groups
            .iter()
            .find(|(_, g)| g.tabs.contains(&tab))
            .map(|(id, _)| *id)
        else {
            return;
        };
        if !self.groups.contains_key(&target) {
            return;
        }
        self.remove(tab);
        let g = self.groups.get_mut(&target).unwrap();
        g.tabs.insert(index.min(g.tabs.len()), tab);
        g.active = Some(tab);
        self.active_group = target;
        if source != target {
            self.remove_empty_group(source);
        }
    }
    pub fn split(&mut self, target: Id, axis: Axis, after: bool, tab: Option<Id>) -> Id {
        // A drag may outlive its source tab or destination group.
        if !self.groups.contains_key(&target)
            || tab.is_some_and(|id| !self.groups.values().any(|g| g.tabs.contains(&id)))
        {
            return self.active_group;
        }
        // A lone tab dropped on the side of its sibling it already holds
        // stays where it is, with its split and ratio.
        if let Some(tab) = tab
            && let Some(source) = self.lone_group(tab)
            && self.adjacent(target, source, axis, after)
        {
            self.activate(source, tab);
            return source;
        }
        let group = self.id();
        let split = self.id();
        self.groups.insert(group, Group::default());
        fn replace(node: &mut Node, target: Id, group: Id, split: Id, axis: Axis, after: bool) {
            match node {
                Node::Group(id) if *id == target => {
                    let (a, b) = if after {
                        (target, group)
                    } else {
                        (group, target)
                    };
                    *node = Node::Split {
                        id: split,
                        axis,
                        ratio: 0.5,
                        first: Box::new(Node::Group(a)),
                        second: Box::new(Node::Group(b)),
                    };
                }
                Node::Split { first, second, .. } => {
                    replace(first, target, group, split, axis, after);
                    replace(second, target, group, split, axis, after);
                }
                _ => {}
            }
        }
        replace(&mut self.tree, target, group, split, axis, after);
        self.active_group = group;
        if let Some(tab) = tab {
            self.move_tab(tab, group, 0);
        }
        group
    }
    /// The group holding only `tab`, if any.
    fn lone_group(&self, tab: Id) -> Option<Id> {
        self.groups
            .iter()
            .find(|(_, g)| g.tabs == [tab])
            .map(|(id, _)| *id)
    }
    /// Whether `source` is already `target`'s sibling on that side of a
    /// split along `axis`.
    fn adjacent(&self, target: Id, source: Id, axis: Axis, after: bool) -> bool {
        fn visit(node: &Node, pair: (Id, Id), along: Axis) -> bool {
            match node {
                Node::Group(_) => false,
                Node::Split {
                    axis,
                    first,
                    second,
                    ..
                } => {
                    (*axis == along
                        && matches!(**first, Node::Group(a) if a == pair.0)
                        && matches!(**second, Node::Group(b) if b == pair.1))
                        || visit(first, pair, along)
                        || visit(second, pair, along)
                }
            }
        }
        let pair = if after {
            (target, source)
        } else {
            (source, target)
        };
        visit(&self.tree, pair, axis)
    }
    /// `workbenchSplitNodeMinimumSize`: a split adds its children along its
    /// axis (plus the 1px divider) and takes the larger across it.
    pub fn min_size(node: &Node, leaf: &impl Fn(Id) -> (f32, f32)) -> (f32, f32) {
        match node {
            Node::Group(id) => leaf(*id),
            Node::Split {
                axis,
                first,
                second,
                ..
            } => {
                let (a, b) = (Self::min_size(first, leaf), Self::min_size(second, leaf));
                match axis {
                    Axis::Horizontal => (a.0 + DIVIDER + b.0, a.1.max(b.1)),
                    Axis::Vertical => (a.0.max(b.0), a.1 + DIVIDER + b.1),
                }
            }
        }
    }
    /// `workbenchSplitRatioBounds`: the first child's share that keeps both
    /// sides at their minimum, given the split's size along its axis, to a
    /// thousandth within 1%..99%. When both minimums cannot fit, the share
    /// is fixed in proportion to them.
    pub fn ratio_bounds(
        axis: Axis,
        total: f32,
        first: (f32, f32),
        second: (f32, f32),
    ) -> (f32, f32) {
        let round = |ratio: f32| ((ratio * 1_000.).round() / 1_000.).clamp(0.01, 0.99);
        let available = (total - DIVIDER).max(1.);
        let (a, b) = match axis {
            Axis::Horizontal => (first.0, second.0),
            Axis::Vertical => (first.1, second.1),
        };
        if a + b > available {
            let proportional = round(a / (a + b).max(1.));
            return (proportional, proportional);
        }
        (round(a / available), round(1. - b / available))
    }
    /// `canPlaceWorkbenchSplit`: a target of `size` splits along `axis` when
    /// both sides keep their minimums, with the divider between them.
    pub fn fits(axis: Axis, size: (f32, f32), source: (f32, f32), target: (f32, f32)) -> bool {
        match axis {
            Axis::Horizontal => {
                size.0 >= source.0 + DIVIDER + target.0 && size.1 >= source.1.max(target.1)
            }
            Axis::Vertical => {
                size.1 >= source.1 + DIVIDER + target.1 && size.0 >= source.0.max(target.0)
            }
        }
    }
    pub fn find(&self, id: Id) -> Option<&Node> {
        fn find(node: &Node, id: Id) -> Option<&Node> {
            match node {
                Node::Split {
                    id: own,
                    first,
                    second,
                    ..
                } => {
                    if *own == id {
                        Some(node)
                    } else {
                        find(first, id).or_else(|| find(second, id))
                    }
                }
                Node::Group(_) => None,
            }
        }
        find(&self.tree, id)
    }
    pub fn resize(&mut self, id: Id, value: f32) {
        if !value.is_finite() {
            return;
        }
        fn resize(node: &mut Node, id: Id, value: f32) {
            if let Node::Split {
                id: own,
                ratio,
                first,
                second,
                ..
            } = node
            {
                if *own == id {
                    *ratio = (value.clamp(0.1, 0.9) * 1_000.).round() / 1_000.;
                } else {
                    resize(first, id, value);
                    resize(second, id, value);
                }
            }
        }
        resize(&mut self.tree, id, value);
    }
}
/// `WORKBENCH_SPLIT_DIVIDER_SIZE`.
pub const DIVIDER: f32 = 1.;
#[cfg(test)]
mod unit_tests {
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
        assert!(
            matches!(**first, Node::Group(0)) && matches!(**second, Node::Group(g) if g == right)
        );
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
}
