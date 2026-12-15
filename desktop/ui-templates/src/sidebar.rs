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

/// How native controls meet a sidebar that has its own colour or picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Controls {
    /// The host sets each control on a light panel so it reads over any art.
    #[default]
    Framed,
    /// Controls sit straight on the sidebar's colour or picture.
    Plain,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Header {
    /// One machine title with home chats and flat folder groups below it.
    #[serde(default, skip_serializing_if = "crate::paint::is_default")]
    pub group_by_path: bool,
    /// Medium preset, stored in half-pixels to preserve fractional type sizes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_size_half_px: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_size_half_px: Option<u8>,
    pub height_px: u8,
    pub after_title: Vec<Button>,
    pub trailing: Vec<Button>,
    pub trailing_gap_px: u8,
}

impl Default for Header {
    fn default() -> Self {
        Self {
            group_by_path: false,
            title_size_half_px: None,
            count_size_half_px: None,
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
    Text,
    Wallpaper,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "crate::paint::is_default")]
    pub paint: crate::paint::Paint,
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

    pub fn decorative(&self) -> bool {
        self.kind == Kind::Text
            || (matches!(self.kind, Kind::Column | Kind::Row) && !self.contains(Kind::ChatList))
    }

    fn decoration_height(&self, depth: usize, count: &mut usize) -> Result<usize, String> {
        use Kind::*;
        *count += 1;
        if depth > 5 || *count > 32 || self.gap_px > 12 {
            return Err("decoration too deep, large or widely spaced".into());
        }
        if self.kind == Text {
            if self.gap_px != 0
                || !self.children.is_empty()
                || !self
                    .value
                    .as_ref()
                    .is_some_and(|s| s.chars().count() <= 96 && !s.chars().any(char::is_control))
            {
                return Err("expected a short single-line text leaf".into());
            }
            return self.paint.height(true, 0);
        }
        if !matches!(self.kind, Column | Row) || self.value.is_some() {
            return Err("decorations cannot contain native controls".into());
        }
        let mut height = 0;
        for child in &self.children {
            let h = child.decoration_height(depth + 1, count)?;
            height = if self.kind == Row {
                height.max(h)
            } else {
                height + h
            };
        }
        if self.kind == Column {
            height += self.children.len().saturating_sub(1) * usize::from(self.gap_px);
        }
        self.paint.height(false, height)
    }

    fn check(
        &self,
        depth: usize,
        leaves: &mut Vec<Kind>,
        count: &mut usize,
        total: &mut usize,
    ) -> Result<(), String> {
        use Kind::*;
        if self.decorative() {
            if depth != 1 {
                return Err("decorative blocks belong directly in the sidebar".into());
            }
            *total += self.decoration_height(depth, count)?;
            if *total > 144 {
                return Err("decorations exceed 144px".into());
            }
            return Ok(());
        }
        if self.kind == Wallpaper {
            if depth != 1 || self.value.as_deref() != Some(crate::package::WALLPAPER) {
                return Err("expected wallpaper.jpg on the root sidebar".into());
            }
        } else if self.value.is_some() {
            return Err("unexpected element content".into());
        }
        if !self.paint.background_only() || depth != 0 && self.paint.background.is_some() {
            return Err("styles on native controls are host-owned".into());
        }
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
                        .any(|c| !c.decorative() && matches!(c.kind, Column | ComputerRail))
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
            child.check(depth + 1, leaves, count, total)?;
            if child.decorative() {
                *total += usize::from(self.gap_px);
            }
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
    #[serde(default, skip_serializing_if = "crate::paint::is_default")]
    pub controls: Controls,
}

impl View {
    pub fn has_wallpaper(&self) -> bool {
        self.layout.contains(Kind::Wallpaper)
    }

    pub fn validate(&self) -> Result<(), String> {
        use Kind::*;
        if self.layout.kind != Column {
            return Err("sidebar root must be a column".into());
        }
        let mut leaves = Vec::new();
        let (mut count, mut height) = (0, 0);
        self.layout.check(0, &mut leaves, &mut count, &mut height)?;
        if height > 144 {
            return Err("decorations exceed 144px".into());
        }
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
            if header
                .title_size_half_px
                .is_some_and(|v| !(22..=36).contains(&v))
                || header
                    .count_size_half_px
                    .is_some_and(|v| !(20..=32).contains(&v))
            {
                return Err("machine title must be 11..18px and count 10..16px".into());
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
