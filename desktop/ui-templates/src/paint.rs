//! A small, inert snapshot of a GPUI style. Authors only use Styled. No
//! method names, GPUI internals, callbacks or expression parser in the file.
use crate::author::{DESIGN_REM, pixels};
use gpui_kit::{
    AbsoluteLength, AlignItems, BoxShadow, DefiniteLength, FontStyle, FontWeight, Hsla,
    JustifyContent, Length, StyleRefinement, Styled, px, rgba,
};
use serde::{Deserialize, Serialize};

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Paint {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    font: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    weight: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    width: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    height: Option<u8>,
    // None inherits one edge. Some(0) clears it. Legacy numeric arrays remain valid.
    #[serde(skip_serializing_if = "is_default")]
    padding: [Option<u8>; 4],
    /// `None` keeps the control's native corners; `Some(0)` is square.
    #[serde(skip_serializing_if = "Option::is_none")]
    radius: Option<u8>,
    #[serde(skip_serializing_if = "is_default")]
    border: Option<u8>,
    /// Border widths per side (top, right, bottom, left) when they differ.
    #[serde(skip_serializing_if = "is_default")]
    edges: [Option<u8>; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    stroke: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shadow: Option<Shadow>,
    /// A typeface name the system resolves; missing faces fall back natively.
    #[serde(skip_serializing_if = "Option::is_none")]
    family: Option<String>,
    #[serde(skip_serializing_if = "is_default")]
    italic: bool,
    #[serde(skip_serializing_if = "is_default")]
    center: bool,
    #[serde(skip_serializing_if = "is_default")]
    justify_center: bool,
    #[serde(skip_serializing_if = "is_default")]
    between: bool,
}

/// One drop shadow: offset, blur and spread in pixels, and its colour.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shadow {
    pub x: i8,
    pub y: i8,
    pub blur: u8,
    pub spread: i8,
    pub color: u32,
}

/// A single shadow for `Styled::shadow`, e.g. `.shadow(drop_shadow(4., 4., 0., rgb(0)))`.
pub fn drop_shadow(x: f32, y: f32, blur: f32, color: gpui_kit::Rgba) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(x), px(y), color.into()).blur_radius(px(blur))]
}

fn signed(p: gpui_kit::Pixels) -> Result<i8, String> {
    let v = f32::from(p);
    if v.fract() != 0. || !(-24. ..=24.).contains(&v) {
        return Err("expected a whole shadow offset within 24px".into());
    }
    Ok(v as i8)
}

pub(crate) fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

fn absolute(v: AbsoluteLength) -> Result<u8, String> {
    pixels(v.to_pixels(DESIGN_REM))
}
fn definite(v: DefiniteLength) -> Result<u8, String> {
    match v {
        DefiniteLength::Absolute(v) => absolute(v),
        _ => Err("expected a fixed spacing or size".into()),
    }
}
fn fixed(v: Length) -> Result<u8, String> {
    match v {
        Length::Definite(n) => definite(n),
        _ => Err("expected a fixed width or height".into()),
    }
}
fn packed(c: Hsla) -> Result<u32, String> {
    let c = c.to_rgb();
    let mut out = [0u8; 4];
    for (slot, channel) in out.iter_mut().zip([c.r, c.g, c.b, c.a]) {
        if !channel.is_finite() {
            return Err("expected a finite colour".into());
        }
        *slot = (channel * 255.).round() as u8;
    }
    Ok(u32::from_be_bytes(out))
}

impl Paint {
    pub fn without_background(&self) -> Self {
        Self {
            background: None,
            ..self.clone()
        }
    }
    pub fn width_px(&self) -> Option<u8> {
        self.width
    }
    pub fn height_px(&self) -> Option<u8> {
        self.height
    }
    fn inset(&self, i: usize) -> u16 {
        u16::from(self.padding[i].unwrap_or_default())
            + u16::from(self.edges[i].or(self.border).unwrap_or_default())
    }
    pub fn vertical_inset(&self) -> u16 {
        self.inset(0) + self.inset(2)
    }
    pub fn horizontal_inset(&self) -> u16 {
        self.inset(1) + self.inset(3)
    }

    /// Complete a sparse slot before measurement and painting. No state or
    /// children are inherited. Uniform borders and individual edges compose.
    pub fn inherit_frame(&mut self, base: &Self) {
        for i in 0..4 {
            self.padding[i] = self.padding[i].or(base.padding[i]);
        }
        if self.border.is_none() {
            if self.edges == [None; 4] {
                self.border = base.border;
                self.edges = base.edges;
            } else {
                for i in 0..4 {
                    self.edges[i] = self.edges[i].or(base.edges[i]).or(base.border);
                }
            }
        }
        self.radius = self.radius.or(base.radius);
        self.stroke = self.stroke.or(base.stroke);
        self.shadow = self.shadow.or(base.shadow);
        self.background = self.background.or(base.background);
    }
    pub(crate) fn inherit_size(&mut self, base: &Self) {
        self.width = self.width.or(base.width);
        self.height = self.height.or(base.height);
    }
    pub fn radius_px(&self) -> Option<u8> {
        self.radius
    }
    pub fn has_padding(&self) -> bool {
        self.padding != [None; 4]
    }
    pub fn family(&self) -> Option<&str> {
        self.family.as_deref()
    }
    pub fn italic(&self) -> bool {
        self.italic
    }
    /// Paint the frame of a native control: everything but text and layout.
    pub fn frame(&self) -> Self {
        Self {
            background: self.background,
            radius: self.radius,
            border: self.border,
            edges: self.edges,
            stroke: self.stroke,
            shadow: self.shadow,
            padding: self.padding,
            ..Self::default()
        }
    }
    /// A host that already measured a frame owns its final dimensions.
    pub fn without_size(&self) -> Self {
        Self {
            width: None,
            height: None,
            ..self.clone()
        }
    }
    pub(crate) fn size_only(&self) -> bool {
        self.without_size() == Self::default()
    }
    pub fn has_size(&self) -> bool {
        self.width.is_some() || self.height.is_some()
    }
    pub fn has_alignment(&self) -> bool {
        self.center || self.justify_center || self.between
    }
    pub(crate) fn padding_only(&self) -> bool {
        self == &Self {
            padding: self.padding,
            ..Self::default()
        }
    }
    pub fn frame_only(&self) -> bool {
        !self.has_padding() && !self.has_size() && !self.has_alignment()
    }
    pub(crate) fn text_only(&self) -> bool {
        self.frame_only()
            && self.radius.is_none()
            && self.background.is_none()
            && self.stroke.is_none()
            && self.border.is_none()
            && self.edges == [None; 4]
            && self.shadow.is_none()
    }

    pub(crate) fn paragraph_only(&self) -> bool {
        self == &Self {
            color: self.color,
            font: self.font,
            line: self.line,
            ..Self::default()
        }
    }

    pub(crate) fn colors_only(&self) -> bool {
        self == &Self {
            color: self.color,
            background: self.background,
            ..Self::default()
        }
    }

    pub fn ink(&self) -> Option<u32> {
        self.color
    }
    pub fn weight(&self) -> Option<u16> {
        self.weight
    }
    pub fn line_px(&self) -> Option<u8> {
        self.line
    }
    pub fn font_px(&self) -> Option<u8> {
        self.font
    }

    /// Consume only recognised refinements. The caller rejects any remainder.
    pub(crate) fn capture(
        s: &mut StyleRefinement,
        decorative: bool,
        text: bool,
    ) -> Result<Self, String> {
        let mut paint = Self::default();
        if let Some(fill) = s.background.take() {
            let solid = fill
                .color()
                .and_then(|c| c.as_solid())
                .ok_or("expected a solid background")?;
            paint.background = Some(packed(solid)?);
        }
        if !decorative {
            return Ok(paint);
        }
        paint.width = s.size.width.take().map(fixed).transpose()?;
        paint.height = s.size.height.take().map(fixed).transpose()?;
        let pad = std::mem::take(&mut s.padding);
        for (edge, value) in paint
            .padding
            .iter_mut()
            .zip([pad.top, pad.right, pad.bottom, pad.left])
        {
            *edge = value.map(definite).transpose()?;
        }
        if s.corner_radii == StyleRefinement::default().rounded_full().corner_radii {
            paint.radius = Some(u8::MAX);
            s.corner_radii = Default::default();
        } else if let Some(radius) = s.corner_radii.top_left
            && s.corner_radii == StyleRefinement::default().rounded(radius).corner_radii
        {
            paint.radius = Some(absolute(radius)?);
            s.corner_radii = Default::default();
        }
        let widths = &s.border_widths;
        if let Some(width) = widths.top
            && *widths == StyleRefinement::default().border(width).border_widths
        {
            paint.border = Some(absolute(width)?);
            s.border_widths = Default::default();
        } else if [widths.top, widths.right, widths.bottom, widths.left]
            .iter()
            .any(Option::is_some)
        {
            let sides = [widths.top, widths.right, widths.bottom, widths.left];
            for (edge, side) in paint.edges.iter_mut().zip(sides) {
                *edge = side.map(absolute).transpose()?;
            }
            s.border_widths = Default::default();
        }
        paint.stroke = s.border_color.take().map(packed).transpose()?;
        if let Some(shadows) = s.box_shadow.take() {
            let [shadow] = shadows.as_slice() else {
                return Err("expected one shadow".into());
            };
            let blur = f32::from(shadow.blur_radius);
            if shadow.inset || blur.fract() != 0. || !(0. ..=48.).contains(&blur) {
                return Err("expected an outer shadow with a whole blur up to 48px".into());
            }
            paint.shadow = Some(Shadow {
                x: signed(shadow.offset.x)?,
                y: signed(shadow.offset.y)?,
                blur: blur as u8,
                spread: signed(shadow.spread_radius)?,
                color: packed(shadow.color)?,
            });
        }
        if text {
            paint.color = s.text.color.take().map(packed).transpose()?;
            paint.font = s.text.font_size.take().map(absolute).transpose()?;
            paint.line = s.text.line_height.take().map(definite).transpose()?;
            if let Some(weight) = s.text.font_weight.take() {
                if !weight.0.is_finite() || weight.0.fract() != 0. {
                    return Err("invalid font weight".into());
                }
                paint.weight = Some(weight.0 as u16);
            }
            if let Some(family) = s.text.font_family.take() {
                if family.trim().is_empty()
                    || family.chars().count() > 64
                    || family.chars().any(char::is_control)
                {
                    return Err("expected a typeface name up to 64 characters".into());
                }
                paint.family = Some(family.to_string());
            }
            match s.text.font_style.take() {
                Some(FontStyle::Italic) => paint.italic = true,
                Some(FontStyle::Normal) | None => {}
                Some(_) => return Err("expected normal or italic type".into()),
            }
        }
        if s.align_items == Some(AlignItems::Center) {
            s.align_items = None;
            paint.center = true;
        }
        match s.justify_content {
            Some(JustifyContent::Center) => {
                paint.justify_center = true;
                s.justify_content = None;
            }
            Some(JustifyContent::SpaceBetween) => {
                paint.between = true;
                s.justify_content = None;
            }
            _ => {}
        }
        Ok(paint)
    }

    pub(crate) fn background_only(&self) -> bool {
        self == &Self {
            background: self.background,
            ..Self::default()
        }
    }

    fn line_height(&self) -> u8 {
        self.line
            .unwrap_or(self.font.unwrap_or(14).saturating_add(5))
    }

    /// Calculate a conservative height for one non-interactive block. The
    /// host also clips it, so no text, border or image can cover native actions.
    pub(crate) fn height(&self, text: bool, children: usize) -> Result<usize, String> {
        if self.family.as_ref().is_some_and(|f| {
            f.trim().is_empty() || f.chars().count() > 64 || f.chars().any(char::is_control)
        }) || self.shadow.is_some_and(|s| {
            s.blur > 48 || [s.x, s.y, s.spread].iter().any(|v| v.unsigned_abs() > 24)
        }) || self.padding.iter().flatten().any(|v| *v > 24)
            || self.border.is_some_and(|v| v > 4)
            || self.edges.iter().flatten().any(|v| *v > 4)
            || self.border.is_some() && self.edges != [None; 4]
            || self.width.is_some_and(|w| w == 0)
            || self.height.is_some_and(|h| h == 0 || h > 144)
            || self.font.is_some_and(|f| !(9..=48).contains(&f))
            || self.weight.is_some_and(|w| !(100..=900).contains(&w))
            || self
                .line
                .is_some_and(|h| h < self.font.unwrap_or(14) || h > 64)
            || self.justify_center && self.between
            || !text
                && (self.font.is_some()
                    || self.weight.is_some()
                    || self.line.is_some()
                    || self.color.is_some()
                    || self.family.is_some()
                    || self.italic)
        {
            return Err("invalid decorative size, spacing or text style".into());
        }
        let content = if text {
            usize::from(self.line_height())
        } else {
            children
        };
        Ok(self
            .height
            .map(usize::from)
            .unwrap_or(content + usize::from(self.vertical_inset())))
    }

    pub fn has_border_bottom(&self) -> bool {
        self.border.is_some_and(|w| w > 0) || self.edges[2].is_some_and(|w| w > 0)
    }

    /// Replay validated, concrete values with the same GPUI Styled trait.
    pub fn apply<T: Styled>(&self, mut e: T, text: bool) -> T {
        let [top, right, bottom, left] = self.padding;
        if let Some(v) = top {
            e = e.pt(px(v.into()));
        }
        if let Some(v) = right {
            e = e.pr(px(v.into()));
        }
        if let Some(v) = bottom {
            e = e.pb(px(v.into()));
        }
        if let Some(v) = left {
            e = e.pl(px(v.into()));
        }
        if let Some(bg) = self.background.map(rgba) {
            e = e.bg(bg);
        }
        if let Some(w) = self.width {
            e = e.w(px(w as f32)).flex_shrink_0();
        }
        if let Some(h) = self.height {
            e = e.h(px(h as f32));
        }
        match self.radius {
            Some(u8::MAX) => e = e.rounded_full(),
            Some(r) => e = e.rounded(px(r as f32)),
            None => {}
        }
        if let Some(width) = self.border {
            e = e.border(px(width.into()));
        }
        let [top, right, bottom, left] = self.edges;
        if let Some(v) = top {
            e = e.border_t(px(v.into()));
        }
        if let Some(v) = right {
            e = e.border_r(px(v.into()));
        }
        if let Some(v) = bottom {
            e = e.border_b(px(v.into()));
        }
        if let Some(v) = left {
            e = e.border_l(px(v.into()));
        }
        if let Some(stroke) = self.stroke.map(rgba) {
            e = e.border_color(stroke);
        }
        if let Some(s) = self.shadow {
            let [color] = [s.color].map(rgba);
            e = e.shadow(vec![
                BoxShadow::new(px(s.x as f32), px(s.y as f32), color.into())
                    .blur_radius(px(s.blur as f32))
                    .spread_radius(px(s.spread as f32)),
            ]);
        }
        if self.center {
            e = e.items_center();
        }
        if self.between {
            e = e.justify_between();
        }
        if self.justify_center {
            e = e.justify_center();
        }
        if text {
            e = e
                .text_size(px(self.font.unwrap_or(14) as f32))
                .line_height(px(self.line_height() as f32));
            if let Some(c) = self.color.map(rgba) {
                e = e.text_color(c);
            }
            if let Some(w) = self.weight {
                e = e.font_weight(FontWeight(w as f32));
            }
            if let Some(family) = &self.family {
                e = e.font_family(family.clone());
            }
            if self.italic {
                e = e.italic();
            }
        }
        e
    }
}
