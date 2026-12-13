//! Native GPUI authoring, with a bounded data-only representation at the app boundary.
use crate::{
    author::{DESIGN_REM, pixels},
    package::{WALLPAPER, valid_id},
    paint::Paint,
};
use gpui_kit::{DefiniteLength, FlexDirection, Pixels, StyleRefinement, Styled};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    Workbench,
    Pane,
    PaneHeader,
    Launcher,
    Layout,
    Composer,
    UserMessage,
    AssistantMessage,
    Activity,
    Markdown,
    Panel,
}

impl Region {
    pub fn area(self) -> &'static str {
        match self {
            Self::Workbench | Self::Pane | Self::PaneHeader | Self::Launcher => "agent_bench",
            Self::Panel => "panels",
            _ => "chat",
        }
    }
    pub fn from_source(area: &str, id: &str) -> Result<Self, String> {
        use Region::*;
        let region = match (area, id) {
            ("panels", name) if valid_id(name) => Panel,
            ("agent_bench", "workbench") => Workbench,
            ("agent_bench", "pane") => Pane,
            ("agent_bench", "pane_header") => PaneHeader,
            ("agent_bench", "launcher") => Launcher,
            ("chat", "layout") => Layout,
            ("chat", "composer") => Composer,
            ("chat", "user_message") => UserMessage,
            ("chat", "assistant_message") => AssistantMessage,
            ("chat", "activity") => Activity,
            ("chat", "markdown") => Markdown,
            _ => return Err(format!("unknown template: {area}/{id}")),
        };
        Ok(region)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Column,
    Row,
    Text,
    Wallpaper,
    Clock,
    RunningCount,
    WaitingCount,
    ToggleDetails,
    Details,
    NewChat,
    PaneTree,
    PaneHeader,
    PaneContent,
    SplitRight,
    SplitDown,
    Close,
    LauncherBody,
    TaskBar,
    StatusRegion,
    Transcript,
    Dock,
    EmptyState,
    Editor,
    Attachments,
    Leading,
    Picker,
    Primary,
    Spacer,
    Identity,
    Body,
    Indicator,
    Actions,
    ActivityBody,
    CodeBlock,
    Table,
    Quote,
    Heading,
    Paragraph,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Metrics {
    pub width: Option<u16>,
    pub gutter: Option<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub slot: Slot,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
    #[serde(default, skip_serializing_if = "crate::paint::is_default")]
    pub paint: Paint,
    #[serde(default, skip_serializing_if = "crate::paint::is_default")]
    pub gap: u8,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub value: String,
}
impl Node {
    pub fn find(&self, slot: Slot) -> Option<&Self> {
        if self.slot == slot {
            Some(self)
        } else {
            self.children.iter().find_map(|n| n.find(slot))
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    pub root: Node,
    #[serde(default, skip_serializing_if = "crate::paint::is_default")]
    pub metrics: Metrics,
}
impl Layout {
    pub fn wallpaper(&self) -> bool {
        self.root.find(Slot::Wallpaper).is_some()
    }
    pub fn validate(&self, region: Region) -> Result<(), String> {
        use Slot::*;
        if self.root.slot != Column
            || self
                .metrics
                .width
                .is_some_and(|w| !(400..=1440).contains(&w))
            || self.metrics.gutter.is_some_and(|g| g > 40)
            || (region != Region::Layout && self.metrics != Metrics::default())
        {
            return Err("invalid template root or column metrics".into());
        }
        let mut count = 0;
        let mut leaves = Vec::new();
        self.root.validate(region, 0, &mut count, &mut leaves)?;
        let has = |s| leaves.contains(&s);
        let once = |s| leaves.iter().filter(|&&v| v == s).count() == 1;
        let exact =
            |required: &[Slot]| leaves.len() == required.len() && required.iter().all(|&s| once(s));
        if has(Wallpaper) && !once(Wallpaper) {
            return Err("one background per surface".into());
        }
        let slots: Vec<_> = leaves
            .iter()
            .copied()
            .filter(|s| !matches!(s, Wallpaper | Text))
            .collect();
        let valid = match region {
            Region::Panel => {
                count <= 96
                    && leaves.iter().all(|s| {
                        matches!(
                            s,
                            Text | Wallpaper
                                | Clock
                                | RunningCount
                                | WaitingCount
                                | NewChat
                                | ToggleDetails
                        )
                    })
                    && (!has(ToggleDetails) || once(ToggleDetails))
                    && (self.root.find(Details).is_some() == has(ToggleDetails))
                    && (!has(NewChat) || once(NewChat))
            }
            Region::Workbench => slots == [PaneTree],
            Region::Pane => slots == [PaneHeader, PaneContent],
            Region::PaneHeader => exact(&[SplitRight, SplitDown, Close]),
            Region::Launcher => slots == [LauncherBody],
            Region::Layout => {
                slots == [TaskBar, StatusRegion, Transcript, Dock]
                    || slots == [TaskBar, StatusRegion, Transcript, EmptyState, Dock]
            }
            Region::Composer => {
                let rows = &self.root.children;
                let shapes = rows.iter().all(|r| match r.slot {
                    Attachments | Editor => true,
                    Row => {
                        !r.children.is_empty()
                            && r.children.iter().all(|n| {
                                matches!(n.slot, Leading | Spacer | Picker | Primary | Editor)
                            })
                    }
                    _ => false,
                });
                shapes
                    && exact(&[Attachments, Editor, Leading, Spacer, Picker, Primary])
                    && rows.iter().all(|r| {
                        r.find(Editor).is_none()
                            || r.children
                                .iter()
                                .all(|n| matches!(n.slot, Editor | Primary))
                    })
            }
            Region::UserMessage | Region::AssistantMessage => {
                once(Body)
                    && once(Actions)
                    && (!has(Identity) || once(Identity))
                    && (!has(Indicator) || once(Indicator))
                    && slots
                        .iter()
                        .all(|s| matches!(s, Body | Identity | Actions | Indicator))
                    && leaves.len() <= 6
                    && (region == Region::AssistantMessage || !has(Indicator))
            }
            Region::Activity => slots == [ActivityBody],
            Region::Markdown => {
                !slots.is_empty()
                    && slots.iter().all(|s| {
                        matches!(s, CodeBlock | Table | Heading | Paragraph | Quote) && once(*s)
                    })
            }
        };
        if !valid {
            return Err(format!(
                "{region:?}: missing, duplicated or misplaced native slot"
            ));
        }
        Ok(())
    }
}
impl Node {
    fn validate(
        &self,
        r: Region,
        d: usize,
        count: &mut usize,
        out: &mut Vec<Slot>,
    ) -> Result<(), String> {
        use Slot::*;
        *count += 1;
        let panel = r == Region::Panel;
        let group = matches!(self.slot, Column | Row | Details);
        let label = matches!(self.slot, Text | Clock | RunningCount | WaitingCount);
        let ink = label
            || matches!(
                self.slot,
                Heading | Paragraph | Quote | Indicator | Identity
            );
        let bound = match r {
            Region::Panel => 7,
            Region::Composer => 2,
            _ => 1,
        };
        if d > bound
            || *count > 96
            || self.gap > 24
            || (self.slot == Wallpaper
                && (d != 1 || !matches!(r, Region::Workbench | Region::Layout | Region::Panel)))
            || (self.slot == Text
                && (!matches!(
                    r,
                    Region::Panel
                        | Region::AssistantMessage
                        | Region::UserMessage
                        | Region::Launcher
                ) || self.value.chars().count() > 96
                    || self.value.chars().any(char::is_control)))
            || (self.slot != Text && !self.value.is_empty())
            || (d > 0 && group && !panel && !(r == Region::Composer && self.slot == Row))
            || (!group && (!self.children.is_empty() || self.gap != 0))
            || (self.slot == Details
                && (d != 1
                    || self
                        .children
                        .iter()
                        .any(|c| c.find(ToggleDetails).is_some())))
        {
            return Err(format!("illegal node in {r:?}: {:?}", self.slot));
        }
        self.paint.height(ink, 0)?;
        if !panel {
            let root = d == 0;
            if root && r == Region::Markdown && self.paint != Paint::default()
                || self.slot == Quote
                    && (self.paint.font_px().is_some()
                        || self.paint.line_px().is_some()
                        || self.paint.weight().is_some())
                || (r == Region::Activity && self.gap != 0)
                || root && (self.paint.has_size() || self.paint.has_alignment())
                || root
                    && matches!(
                        r,
                        Region::Pane
                            | Region::Workbench
                            | Region::Layout
                            | Region::PaneHeader
                            | Region::Markdown
                    )
                    && (!self.paint.frame_only() || (self.gap != 0 && r != Region::PaneHeader))
                || !root
                    && !ink
                    && !matches!(self.slot, Row | CodeBlock | Table | EmptyState)
                    && self.paint != Paint::default()
                || !root && !label && self.paint.has_size()
                || r == Region::Launcher && out.len() > 2
                || (r == Region::Composer && (self.gap > 12 || self.paint.horizontal_inset() > 24))
            {
                return Err(format!("unsupported control style: {:?}", self.slot));
            }
        } else if matches!(self.slot, Wallpaper | NewChat | ToggleDetails)
            && self.paint != Paint::default()
        {
            return Err("host owns the action and wallpaper style".into());
        }
        if group {
            for child in &self.children {
                child.validate(r, d + 1, count, out)?;
            }
            if self.slot == Details && self.children.iter().any(|n| n.find(NewChat).is_some()) {
                return Err("actions must stay visible".into());
            }
        } else {
            out.push(self.slot)
        }
        Ok(())
    }
}

pub struct Widget {
    slot: Slot,
    style: StyleRefinement,
    children: Vec<Widget>,
    value: String,
    metrics: Metrics,
}
impl Styled for Widget {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}
pub type Pane = Widget;
pub type Workbench = Widget;
pub type Panel = Widget;
pub type ChatPage = Widget;
pub type AssistantMessage = Widget;
pub type ChatNode = Widget;
fn widget(slot: Slot) -> Widget {
    Widget {
        slot,
        style: Default::default(),
        children: Vec::new(),
        value: String::new(),
        metrics: Metrics::default(),
    }
}
pub fn stack() -> Widget {
    widget(Slot::Column)
}
pub fn text(value: impl Into<String>) -> Widget {
    Widget {
        value: value.into(),
        ..widget(Slot::Text)
    }
}
pub fn wallpaper(file: &str) -> Widget {
    Widget {
        value: file.into(),
        ..widget(Slot::Wallpaper)
    }
}
pub fn panel() -> Widget {
    stack().flex_col()
}
pub use panel as workbench;
pub use panel as pane;
pub use panel as chat_page;
pub use panel as composer;
pub use panel as assistant_message;
pub use panel as user_message;
pub use panel as launcher;
pub use panel as activity;
pub use panel as markdown;
pub use panel as header_actions;
macro_rules! slots {
    ($($name:ident => $kind:ident),* $(,)?) => {$(
        pub fn $name()->Widget{widget(Slot::$kind)}
    )*};
}
slots! {
    local_time=>Clock, running_count=>RunningCount, waiting_count=>WaitingCount,
    toggle_details=>ToggleDetails, details=>Details, new_chat_button=>NewChat,
    pane_tree=>PaneTree,pane_header=>PaneHeader,pane_content=>PaneContent,
    split_right=>SplitRight,split_down=>SplitDown,close_pane=>Close,
    launcher_body=>LauncherBody,task_bar=>TaskBar,status_region=>StatusRegion,transcript_region=>Transcript,dock=>Dock,empty_state=>EmptyState,
    text_editor=>Editor,attachments=>Attachments,leading_actions=>Leading,model_picker=>Picker,primary_action=>Primary,spacer=>Spacer,
    agent_identity=>Identity,message_body=>Body,streaming_indicator=>Indicator,message_actions=>Actions,
    activity_body=>ActivityBody,code_block=>CodeBlock,table=>Table,quote=>Quote,heading=>Heading,paragraph=>Paragraph,
}
impl Widget {
    pub fn child(mut self, child: Self) -> Self {
        self.children.push(child);
        self
    }
    pub fn column_width(mut self, w: Pixels) -> Self {
        let v = f32::from(w);
        self.metrics.width = Some(if v.fract() == 0. { v as u16 } else { 0 });
        self
    }
    pub fn gutter(mut self, g: Pixels) -> Self {
        self.metrics.gutter = Some(pixels(g).unwrap_or(u8::MAX));
        self
    }
    pub fn export(mut self, region: Region) -> Result<Layout, String> {
        let metrics = std::mem::take(&mut self.metrics);
        let view = Layout {
            root: self.compile()?,
            metrics,
        };
        view.validate(region)?;
        Ok(view)
    }
    fn compile(mut self) -> Result<Node, String> {
        use Slot::*;
        let mut allowed = StyleRefinement::default();
        if self.metrics != Metrics::default() {
            return Err("metrics belong on the chat root".into());
        }
        if matches!(self.slot, Column | Details) {
            if self.style.display.is_some() {
                allowed = allowed.flex();
            }
            match self.style.flex_direction {
                Some(FlexDirection::Row) if self.slot == Column => {
                    self.slot = Row;
                    allowed = allowed.flex_row();
                }
                Some(FlexDirection::Column) => allowed = allowed.flex_col(),
                None if self.slot == Details => {}
                _ => return Err("use flex_row or flex_col on each stack".into()),
            }
        }
        if self.slot == Wallpaper {
            if self.value != WALLPAPER {
                return Err("expected wallpaper.jpg".into());
            }
            self.value.clear();
            if self.style.size == StyleRefinement::default().size_full().size {
                self.style.size = Default::default();
            }
        }
        if self.style.flex_grow.is_some()
            && matches!(
                self.slot,
                PaneTree | PaneContent | Transcript | Editor | Spacer
            )
        {
            allowed = allowed.flex_1();
        }
        let gap = if let Some(DefiniteLength::Absolute(p)) = self.style.gap.width {
            allowed = allowed.gap(p);
            pixels(p.to_pixels(DESIGN_REM))?
        } else {
            0
        };
        let mut paint = Paint::default();
        if self.style != allowed {
            paint = Paint::capture(
                &mut self.style,
                true,
                matches!(
                    self.slot,
                    Text | Clock
                        | RunningCount
                        | WaitingCount
                        | Identity
                        | Indicator
                        | Quote
                        | Heading
                        | Paragraph
                ),
            )?;
        }
        if self.style != allowed {
            return Err(format!("{:?}: unsupported GPUI style", self.slot));
        }
        Ok(Node {
            slot: self.slot,
            paint,
            gap,
            value: self.value,
            children: self
                .children
                .into_iter()
                .map(Self::compile)
                .collect::<Result<_, _>>()?,
        })
    }
}
