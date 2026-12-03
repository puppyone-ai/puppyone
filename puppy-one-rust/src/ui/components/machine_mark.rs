//! `MachineMark` and `MachinePlanBadge`: a Cloud Machine (`Personal Machine`
//! or `<Team> Machine`) is a rounded square everywhere it appears (the Header,
//! the project menu, the Homepage, ADE sidebar, and Settings); a person is a
//! circle and a local/remote computer a line icon, so the shape alone says
//! which kind of thing is named.
use crate::theme;
use crate::ui::appearance::ActiveAppearance as _;
use crate::ui::livery::LiverySurface;
use crate::workspace::cloud::livery::LiverySpec;
use gpui::{prelude::*, *};

/// `data-size`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MachineMarkSize {
    Small,
    /// A list heading's mark: smaller than the rows under it.
    Compact,
    #[default]
    Medium,
    Large,
}

#[derive(IntoElement)]
pub struct MachineMark {
    tone: usize,
    initial: SharedString,
    size: MachineMarkSize,
    livery: Option<LiverySpec>,
}
impl MachineMark {
    /// `tone` is the Machine's (`mark_tone`), `initial` its letter.
    pub fn new(tone: usize, initial: impl Into<SharedString>) -> Self {
        Self {
            tone,
            initial: initial.into(),
            size: MachineMarkSize::Medium,
            livery: None,
        }
    }
    pub fn size(mut self, size: MachineMarkSize) -> Self {
        self.size = size;
        self
    }
    /// Render the Cloud Machine's procedural livery patch instead of a flat tone + letter.
    pub fn livery(mut self, spec: LiverySpec) -> Self {
        self.livery = Some(spec);
        self
    }
}
impl RenderOnce for MachineMark {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = &theme::ty().ui;
        // Side, corner radius and letter size by `data-size`.
        let (side, radius, text) = match self.size {
            MachineMarkSize::Small => (12., 3., ui.glyph),
            MachineMarkSize::Compact => (14., 3.5, ui.glyph),
            MachineMarkSize::Medium => (16., 4., ui.micro),
            MachineMarkSize::Large => (22., 6., ui.meta),
        };
        if let Some(spec) = self.livery {
            return div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(side))
                .rounded(px(radius))
                .overflow_hidden()
                .child(
                    LiverySurface::new(spec)
                        .size(side, side)
                        .rounded(radius)
                        .preview_mode(true)
                        .inner_border(true),
                );
        }
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(side))
            .rounded(px(radius))
            .bg(theme::machine_mark(self.tone, cx.is_dark()))
            .text_color(theme::space_mark_letter())
            .text_size(px(text))
            .line_height(px(text))
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.initial)
    }
}

/// A person: a circle in their tone with their initial, beside a Space's
/// rounded square wherever both appear (the Header's account, Settings'
/// switcher, Members).
#[derive(IntoElement)]
pub struct PersonMark {
    tone: usize,
    initial: SharedString,
    side: f32,
}
impl PersonMark {
    /// `tone` is the person's (`spaceMarkTone` of their email or id).
    pub fn new(tone: usize, initial: impl Into<SharedString>) -> Self {
        Self {
            tone,
            initial: initial.into(),
            side: 16.,
        }
    }
    /// The circle's diameter: 16 beside a row's label (a Space mark's
    /// size), 22 in the Header, 28 beside a name and an email.
    pub fn side(mut self, side: f32) -> Self {
        self.side = side;
        self
    }
}
impl RenderOnce for PersonMark {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = &theme::ty().ui;
        let text = if self.side <= 16. {
            ui.micro
        } else if self.side <= 22. {
            ui.caption
        } else {
            ui.meta
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(self.side))
            .rounded_full()
            .bg(theme::machine_mark(self.tone, cx.is_dark()))
            .text_color(theme::space_mark_letter())
            .text_size(px(text))
            .line_height(px(text))
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.initial)
    }
}

/// `MachinePlanBadge`: the plan's name, accent-tinted unless it is Free.
#[derive(IntoElement)]
pub struct MachinePlanBadge {
    label: SharedString,
    paid: bool,
}
impl MachinePlanBadge {
    pub fn new(label: impl Into<SharedString>, paid: bool) -> Self {
        Self {
            label: label.into(),
            paid,
        }
    }
}
impl RenderOnce for MachinePlanBadge {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = cx.palette();
        let size = theme::ty().ui.micro;
        // `.po-space-plan:not([data-plan="free"])`: an accent tint.
        let (border, color) = if self.paid {
            (
                theme::fade(p.accent, 0.32),
                theme::mix(p.accent, p.text, 0.78),
            )
        } else {
            (p.divider, p.subtle)
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .min_h(px(17.))
            .px(px(6.))
            .border_1()
            .border_color(border)
            .rounded_full()
            .text_color(color)
            .font_family(theme::mono())
            .text_size(px(size))
            .line_height(px(size))
            .whitespace_nowrap()
            .child(self.label.to_uppercase())
    }
}
