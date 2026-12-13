//! A small, inert snapshot of a GPUI style. Authors only use Styled. No
//! method names, GPUI internals, callbacks or expression parser in the file.
use crate::author::{DESIGN_REM, pixels};
use gpui_kit::{
    AbsoluteLength, AlignItems, DefiniteLength, FontWeight, Hsla, JustifyContent, Length,
    StyleRefinement, Styled, px, rgba,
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
    #[serde(skip_serializing_if = "is_default")]
    padding: [u8; 4],
    #[serde(skip_serializing_if = "is_default")]
    radius: u8,
    #[serde(skip_serializing_if = "is_default")]
    border: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    stroke: Option<u32>,
    #[serde(skip_serializing_if = "is_default")]
    center: bool,
    #[serde(skip_serializing_if = "is_default")]
    justify_center: bool,
    #[serde(skip_serializing_if = "is_default")]
    between: bool,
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
    pub fn vertical_inset(&self) -> u16 {
        u16::from(self.padding[0]) + u16::from(self.padding[2]) + 2 * u16::from(self.border)
    }
    pub fn horizontal_inset(&self) -> u16 {
        u16::from(self.padding[1]) + u16::from(self.padding[3]) + 2 * u16::from(self.border)
    }
    pub fn has_size(&self) -> bool {
        self.width.is_some() || self.height.is_some()
    }
    pub fn has_alignment(&self) -> bool {
        self.center || self.justify_center || self.between
    }
    pub fn frame_only(&self) -> bool {
        self.padding == [0; 4] && !self.has_size() && !self.has_alignment()
    }
    pub(crate) fn text_only(&self) -> bool {
        self.frame_only() && self.radius == 0 && self.background.is_none() && self.stroke.is_none()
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
            *edge = value.map(definite).transpose()?.unwrap_or_default();
        }
        if s.corner_radii == StyleRefinement::default().rounded_full().corner_radii {
            paint.radius = u8::MAX;
            s.corner_radii = Default::default();
        } else if let Some(radius) = s.corner_radii.top_left
            && s.corner_radii == StyleRefinement::default().rounded(radius).corner_radii
        {
            paint.radius = absolute(radius)?;
            s.corner_radii = Default::default();
        }
        if let Some(width) = s.border_widths.top
            && s.border_widths == StyleRefinement::default().border(width).border_widths
        {
            paint.border = absolute(width)?;
            s.border_widths = Default::default();
        }
        paint.stroke = s.border_color.take().map(packed).transpose()?;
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
        if self.padding.iter().any(|v| *v > 24)
            || self.border > 4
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
                    || self.color.is_some())
        {
            return Err("invalid decorative size, spacing or text style".into());
        }
        let content = if text {
            usize::from(self.line_height())
        } else {
            children
        };
        Ok(self.height.map(usize::from).unwrap_or(
            content
                + usize::from(self.padding[0])
                + usize::from(self.padding[2])
                + 2 * usize::from(self.border),
        ))
    }

    /// Replay validated, concrete values with the same GPUI Styled trait.
    pub fn apply<T: Styled>(&self, mut e: T, text: bool) -> T {
        let [top, right, bottom, left] = self.padding.map(|v| px(v as f32));
        // Preserve the native padding of an existing control when the author
        // supplied only ink, background or alignment.
        if self.padding != [0; 4] {
            e = e.pt(top).pr(right).pb(bottom).pl(left);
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
        if self.radius == u8::MAX {
            e = e.rounded_full();
        } else if self.radius > 0 {
            e = e.rounded(px(self.radius as f32));
        }
        if self.border > 0 {
            e = e.border(px(self.border as f32));
        }
        if let Some(stroke) = self.stroke.map(rgba) {
            e = e.border_color(stroke);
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
        }
        e
    }
}
