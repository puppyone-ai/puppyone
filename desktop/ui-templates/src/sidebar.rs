//! Public, versioned description of a sidebar. No GPUI entities or actions cross this boundary.
use serde::{Deserialize, Serialize};

pub use crate::author::*;
pub use Button::*;
pub use Rows::*;
pub use Source::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    More,
    NewChat,
    Search,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    SelectedMachine,
    MachineTree,
    MachineSections,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Rows {
    #[default]
    SingleLine,
    TwoLine,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    pub height_px: u8,
    pub after_title: Vec<Button>,
    pub trailing: Vec<Button>,
    pub trailing_gap_px: u8,
}

impl Default for Header {
    fn default() -> Self {
        Self {
            height_px: 32,
            after_title: vec![More],
            trailing: vec![NewChat],
            trailing_gap_px: 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Column,
    Row,
    ComputerGrid,
    ComputerRail,
    MachineHeader,
    NewChatRow,
    SearchBox,
    ChatList,
    AccountFooter,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gap_px: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
}
fn is_zero(value: &u8) -> bool {
    *value == 0
}

impl Node {
    pub fn contains(&self, kind: Kind) -> bool {
        self.kind == kind || self.children.iter().any(|c| c.contains(kind))
    }

    fn check(&self, depth: usize, leaves: &mut Vec<Kind>) -> Result<(), String> {
        use Kind::*;
        if depth > 3 {
            return Err("sidebar nesting exceeds 3".into());
        }
        if self.gap_px > 12
            || (self.gap_px != 0 && !matches!(self.kind, Column | Row | ComputerGrid))
        {
            return Err(format!(
                "{:?}.gap_px must be 0..12 on a container or grid",
                self.kind
            ));
        }
        match self.kind {
            Column => {
                if !self.contains(ChatList)
                    || self
                        .children
                        .iter()
                        .any(|c| matches!(c.kind, Column | ComputerRail))
                {
                    return Err(
                        "columns need a list and cannot directly contain another column or a rail"
                            .into(),
                    );
                }
            }
            Row => {
                if depth != 1
                    || !matches!(self.children.as_slice(), [a,b] if matches!(
                    (a.kind,b.kind), (Column,ComputerRail) | (ComputerRail,Column)))
                {
                    return Err("row must pair a computer rail with one list column".into());
                }
            }
            leaf => {
                if !self.children.is_empty() || leaves.contains(&leaf) {
                    return Err(format!("duplicate or non-leaf sidebar slot: {leaf:?}"));
                }
                if leaf == AccountFooter && depth != 1 {
                    return Err("account must be in the outer column".into());
                }
                leaves.push(leaf);
            }
        }
        for child in &self.children {
            child.check(depth + 1, leaves)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    pub layout: Node,
    pub source: Source,
    pub rows: Rows,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine_header: Option<Header>,
}

impl View {
    pub fn validate(&self) -> Result<(), String> {
        use Kind::*;
        if self.layout.kind != Column {
            return Err("sidebar root must be a column".into());
        }
        let mut leaves = Vec::new();
        self.layout.check(0, &mut leaves)?;
        for required in [SearchBox, ChatList, AccountFooter] {
            if !leaves.contains(&required) {
                return Err(format!("missing {required:?}"));
            }
        }
        let selected = self.source == SelectedMachine;
        let grid = leaves.contains(&ComputerGrid);
        let rail = leaves.contains(&ComputerRail);
        if selected != leaves.contains(&MachineHeader)
            || selected != self.machine_header.is_some()
            || selected == leaves.contains(&NewChatRow)
            || selected != (grid || rail)
            || (grid && rail)
        {
            return Err("selected-machine views require one picker and header, other lists require a new-chat row".into());
        }
        if self.source == MachineTree && self.rows != SingleLine {
            return Err("tree rows must be single-line".into());
        }
        if let Some(header) = &self.machine_header {
            if !(32..=48).contains(&header.height_px) || header.trailing_gap_px > 12 {
                return Err("header height must be 32..48 and trailing gap 0..12".into());
            }
            let count = |button| {
                header
                    .after_title
                    .iter()
                    .chain(&header.trailing)
                    .filter(|b| **b == button)
                    .count()
            };
            if count(NewChat) != 1 || count(More) != 1 || count(Search) > 1 {
                return Err("need one new_chat, one more, and at most one search".into());
            }
        }
        Ok(())
    }
}
