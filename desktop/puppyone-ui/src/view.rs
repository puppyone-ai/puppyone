use super::{Action, SessionId};
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Kind {
    Column,
    Row,
    Text(String),
    Polyline {
        points: Vec<[f32; 2]>,
        stroke: f32,
        color: u32,
    },
    /// Resolved by the host from the visible session. No icon paths, device names
    /// or time information are returned to the program.
    SessionIcon(SessionId),
    SessionAge(SessionId),
    SessionAgent(SessionId),
    ComputerName,
    Sidebar,
    Workbench,
    Panel(String),
    Drawer,
    Chat(SessionId),
    TaskBar,
    Status,
    Stream,
    Composer,
    User,
    Activity,
    Assistant,
    ActivityPart(super::ActivityPart),
    DefaultActivity,
}
impl Kind {
    pub fn view(self) -> View {
        View {
            kind: self,
            style: Style::default(),
            action: None,
            children: vec![],
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shadow(pub f32, pub f32, pub f32, pub u32);
pub fn drop_shadow(x: f32, y: f32, blur: f32, rgba: u32) -> Shadow {
    Shadow(x, y, blur, rgba)
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    pub w: Option<f32>,
    pub h: Option<f32>,
    pub max_w: Option<f32>,
    pub gutter: Option<f32>,
    pub pad: f32,
    pub gap: f32,
    pub mb: f32,
    pub corners: [f32; 4],
    pub font: Option<f32>,
    pub scroll: bool,
    pub full: bool,
    pub flex: bool,
    pub centered: bool,
    pub wrap: bool,
    pub bold: bool,
    pub bg: Option<u32>,
    pub gradient: Option<u32>,
    pub ink: Option<u32>,
    pub hover: Option<u32>,
    pub shadow: Option<Shadow>,
    pub resizable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_drag: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub padding: Option<[f32; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outline: Option<(f32, u32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weight: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub align: Option<Alignment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub justify: Option<Alignment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compact: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub center_text: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lanes: Option<super::LaneColors>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct View {
    pub kind: Kind,
    pub style: Style,
    pub children: Vec<View>,
    pub action: Option<Action>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Alignment {
    Start,
    Center,
    End,
}
pub fn column() -> View {
    Kind::Column.view()
}
pub fn row() -> View {
    Kind::Row.view()
}
pub fn div() -> View {
    column()
}
/// Points are fractions of the measured canvas width and height.
pub fn polyline(points: impl IntoIterator<Item = [f32; 2]>, stroke: f32, color: u32) -> View {
    Kind::Polyline {
        points: points.into_iter().collect(),
        stroke,
        color,
    }
    .view()
}
pub fn text(t: impl Into<String>) -> View {
    Kind::Text(t.into()).view()
}
pub const fn px(n: f32) -> f32 {
    n
}
// Expose the GPUI spellings. These pack caller-supplied channels, without a palette.
pub use pack_rgb as rgb;
pub use pack_rgba as rgba;
pub const fn pack_rgb(n: u32) -> u32 {
    n << 8 | 255
}
pub const fn pack_rgba(n: u32) -> u32 {
    n
}
macro_rules! prop {
    ($( $name:ident :$ty:ty=>$field:ident ),*) => {
        $(pub fn $name(mut self,v:$ty)->Self{self.style.$field=Some(v);self})*
    }
}
impl View {
    prop!(w:f32=>w,h:f32=>h,max_w:f32=>max_w,column_width:f32=>max_w,gutter:f32=>gutter,
       text_size:f32=>font,bg:u32=>bg,text_color:u32=>ink,hover_bg:u32=>hover,shadow:Shadow=>shadow);
    /// Clockwise edge padding in logical pixels (top, right, bottom, left).
    pub fn padding(mut self, edges: [f32; 4]) -> Self {
        self.style.padding = Some(edges);
        self
    }
    pub fn lane_colors(mut self, colors: super::LaneColors) -> Self {
        self.style.lanes = Some(colors);
        self
    }
    pub fn border(mut self, width: f32, color: u32) -> Self {
        self.style.outline = Some((width, color));
        self
    }
    pub fn font_family(mut self, family: impl Into<String>) -> Self {
        self.style.family = Some(family.into());
        self
    }
    pub fn font_weight(mut self, weight: u16) -> Self {
        self.style.weight = Some(weight);
        self
    }
    pub fn line_height(mut self, height: f32) -> Self {
        self.style.line = Some(height);
        self
    }
    pub fn items_center(mut self) -> Self {
        self.style.align = Some(Alignment::Center);
        self
    }
    pub fn items_end(mut self) -> Self {
        self.style.align = Some(Alignment::End);
        self
    }
    pub fn items_start(mut self) -> Self {
        self.style.align = Some(Alignment::Start);
        self
    }
    pub fn justify_center(mut self) -> Self {
        self.style.justify = Some(Alignment::Center);
        self
    }
    pub fn justify_end(mut self) -> Self {
        self.style.justify = Some(Alignment::End);
        self
    }
    pub fn overflow_hidden(mut self) -> Self {
        self.style.clip = Some(true);
        self
    }
    /// Paint a decorative path behind the other children of a container.
    pub fn backdrop(mut self) -> Self {
        self.style.backdrop = Some(true);
        self
    }
    /// Request a compact native presentation. Supported on the workbench header,
    /// chat stream, composer, user prompt and activity list. Events stay in the host.
    pub fn compact(mut self) -> Self {
        self.style.compact = Some(true);
        self
    }
    pub fn line_clamp(mut self, n: u8) -> Self {
        self.style.lines = Some(n);
        self
    }
    pub fn text_center(mut self) -> Self {
        self.style.center_text = Some(true);
        self
    }
    pub fn scroll_y(mut self) -> Self {
        self.style.scroll = true;
        self
    }
    pub fn gap(mut self, v: f32) -> Self {
        self.style.gap = v;
        self
    }
    pub fn p(mut self, v: f32) -> Self {
        self.style.padding = None;
        self.style.pad = v;
        self
    }
    pub fn mb(mut self, v: f32) -> Self {
        self.style.mb = v;
        self
    }
    pub fn rounded(mut self, v: f32) -> Self {
        self.style.corners = [v; 4];
        self
    }
    pub fn corners(mut self, v: [f32; 4]) -> Self {
        self.style.corners = v;
        self
    }
    pub fn gradient(mut self, a: u32, b: u32) -> Self {
        self.style.bg = Some(a);
        self.style.gradient = Some(b);
        self
    }
    pub fn size_full(mut self) -> Self {
        self.style.full = true;
        self
    }
    pub fn flex_1(mut self) -> Self {
        self.style.flex = true;
        self
    }
    pub fn flex_wrap(mut self) -> Self {
        self.style.wrap = true;
        self
    }
    pub fn bold(mut self) -> Self {
        self.style.bold = true;
        self
    }
    pub fn mx_auto(mut self) -> Self {
        self.style.centered = true;
        self
    }
    /// Let the OS move the window from this passive row or column. Keep
    /// actions and native controls in siblings, outside the drag region.
    pub fn window_drag(mut self) -> Self {
        self.style.window_drag = Some(true);
        self
    }
    pub fn resizable(mut self, v: f32) -> Self {
        self.style.resizable = true;
        self.w(v)
    }
    pub fn on_click(mut self, a: Action) -> Self {
        self.action = Some(a);
        self
    }
    pub fn child(mut self, v: View) -> Self {
        self.children.push(v);
        self
    }
    pub fn children(mut self, vs: impl IntoIterator<Item = View>) -> Self {
        self.children.extend(vs);
        self
    }
    pub fn when(self, condition: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if condition { f(self) } else { self }
    }
    pub fn find(&self, kind: &Kind) -> Option<&View> {
        if self.kind == *kind {
            Some(self)
        } else {
            self.children.iter().find_map(|v| v.find(kind))
        }
    }
    pub fn has(&self, kind: &Kind) -> bool {
        self.find(kind).is_some()
    }
}
