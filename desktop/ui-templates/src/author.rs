//! Only ordinary Rust and GPUI Styled on the author side. Export validates the
//! resulting style, independent of the chain of methods that produced it.
use crate::paint::Paint;
use crate::sidebar::{Button, Controls, Header, Kind, Node, Rows, Source, View};
use gpui_kit::{DefiniteLength, FlexDirection, Length, Pixels, StyleRefinement, Styled, px};

pub struct Sidebar {
    kind: Kind,
    style: StyleRefinement,
    children: Vec<Self>,
    list: Option<(Source, Rows)>,
    header: Option<Header>,
    trailing_gap: Option<Pixels>,
    value: Option<String>,
    controls: Controls,
}

impl Styled for Sidebar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

fn node(kind: Kind) -> Sidebar {
    Sidebar {
        kind,
        style: StyleRefinement::default(),
        children: Vec::new(),
        list: None,
        header: None,
        trailing_gap: None,
        value: None,
        controls: Controls::default(),
    }
}
pub fn sidebar() -> Sidebar {
    stack().flex().flex_col()
}
pub fn stack() -> Sidebar {
    node(Kind::Column)
}
/// Plain, non-interactive text with the same GPUI Styled API as stacks.
pub fn text(value: impl Into<String>) -> Sidebar {
    Sidebar {
        value: Some(value.into()),
        ..node(Kind::Text)
    }
}

/// The one local background is always below every native control.
pub fn wallpaper(file: impl Into<String>) -> Sidebar {
    Sidebar {
        value: Some(file.into()),
        ..node(Kind::Wallpaper)
    }
}

pub fn computer_grid() -> Sidebar {
    node(Kind::ComputerGrid).gap(px(4.))
}
pub fn computer_rail() -> Sidebar {
    node(Kind::ComputerRail)
}
pub fn account_footer() -> Sidebar {
    node(Kind::AccountFooter)
}
pub fn search_box() -> Sidebar {
    node(Kind::SearchBox)
}
pub fn new_chat_row() -> Sidebar {
    node(Kind::NewChatRow)
}
pub fn machine_header() -> Sidebar {
    node(Kind::MachineHeader).h(px(32.))
}
pub fn chat_list(source: Source, rows: Rows) -> Sidebar {
    Sidebar {
        list: Some((source, rows)),
        ..node(Kind::ChatList)
    }
}

// The package is device-independent: GPUI spacing utilities use a 16px
// authoring rem. Store concrete logical pixels, not internal GPUI enums.
pub(crate) const DESIGN_REM: Pixels = px(16.);
pub(crate) fn pixels(p: Pixels) -> Result<u8, String> {
    let n = f32::from(p);
    if n.is_finite() && n.fract() == 0. && (0. ..=255.).contains(&n) {
        Ok(n as u8)
    } else {
        Err("expected a non-negative whole number of pixels".into())
    }
}

impl Sidebar {
    pub fn child(mut self, child: Self) -> Self {
        self.children.push(child);
        self
    }
    /// Present the selected computer and its working directories in one list.
    pub fn group_by_path(mut self) -> Self {
        self.header.get_or_insert_default().group_by_path = true;
        self
    }
    /// Machine name and count follow the user's ADE content and meta scales.
    pub fn title_size(mut self, size: Pixels) -> Self {
        self.header.get_or_insert_default().title_size_half_px =
            Some(pixels(size * 2.).unwrap_or(u8::MAX));
        self
    }
    pub fn count_size(mut self, size: Pixels) -> Self {
        self.header.get_or_insert_default().count_size_half_px =
            Some(pixels(size * 2.).unwrap_or(u8::MAX));
        self
    }
    pub fn after_title(mut self, actions: impl IntoIterator<Item = Button>) -> Self {
        self.header.get_or_insert_default().after_title = actions.into_iter().collect();
        self
    }
    pub fn trailing(mut self, actions: impl IntoIterator<Item = Button>) -> Self {
        self.header.get_or_insert_default().trailing = actions.into_iter().collect();
        self
    }
    pub fn trailing_gap(mut self, gap: Pixels) -> Self {
        self.trailing_gap = Some(gap);
        self
    }

    /// Native controls sit straight on the sidebar's own colour or picture,
    /// without the host's light panels behind them. Use with a colour and
    /// text that already contrast; on the sidebar root only.
    pub fn plain_controls(mut self) -> Self {
        self.controls = Controls::Plain;
        self
    }

    pub fn export(self) -> Result<View, String> {
        let controls = self.controls;
        let mut list = None;
        let mut machine_header = None;
        let layout = self.compile(&mut list, &mut machine_header, true)?;
        let (source, rows) = list.ok_or("missing chat list")?;
        let view = View {
            layout,
            source,
            rows,
            machine_header,
            controls,
        };
        view.validate()?;
        Ok(view)
    }

    fn compile(
        mut self,
        list: &mut Option<(Source, Rows)>,
        header: &mut Option<Header>,
        root: bool,
    ) -> Result<Node, String> {
        let children = self
            .children
            .into_iter()
            .map(|child| child.compile(list, header, false))
            .collect::<Result<Vec<_>, _>>()?;
        let mut kind = self.kind;
        let mut allowed = StyleRefinement::default();
        if kind == Kind::Column {
            if self.style.display.is_some() {
                allowed = allowed.flex();
            }
            match self.style.flex_direction {
                Some(FlexDirection::Row) => {
                    kind = Kind::Row;
                    allowed = allowed.flex_row();
                }
                Some(FlexDirection::Column) => allowed = allowed.flex_col(),
                _ => return Err("stack needs flex_row() or flex_col()".into()),
            }
        }
        let decorative = matches!(kind, Kind::Text | Kind::Column | Kind::Row)
            && !children.iter().any(|n| n.contains(Kind::ChatList));
        if kind == Kind::Wallpaper && self.style.size == StyleRefinement::default().size_full().size
        {
            allowed = allowed.size_full();
        }
        if !decorative
            && self.style.flex_grow.is_some()
            && matches!(kind, Kind::Column | Kind::Row | Kind::ChatList)
        {
            allowed = allowed.flex_1();
        }
        let mut gap_px = 0;
        if let Some(DefiniteLength::Absolute(p)) = self.style.gap.width {
            gap_px = pixels(p.to_pixels(DESIGN_REM))?;
            allowed = allowed.gap(p);
        }
        if kind == Kind::MachineHeader {
            let mut h = self.header.unwrap_or_default();
            if let Some(Length::Definite(DefiniteLength::Absolute(p))) = self.style.size.height {
                h.height_px = pixels(p.to_pixels(DESIGN_REM))?;
                allowed = allowed.h(p);
            }
            if let Some(p) = self.trailing_gap {
                h.trailing_gap_px = pixels(p)?;
            }
            *header = Some(h);
        } else if self.header.is_some() || self.trailing_gap.is_some() {
            return Err("header controls require a machine header".into());
        }
        if self.controls != Controls::default() && !root {
            return Err("plain_controls belongs on the sidebar root".into());
        }
        let paint = Paint::capture(&mut self.style, decorative, kind == Kind::Text)?;
        if self.style != allowed {
            return Err(format!(
                "{kind:?}: unsupported GPUI style or unit on this element"
            ));
        }
        if self.list.is_some() {
            *list = self.list;
        }
        Ok(Node {
            kind,
            value: self.value,
            paint,
            gap_px,
            children,
        })
    }
}
