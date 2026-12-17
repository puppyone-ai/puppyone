//! Port of `AgentBrandMark`: official local product assets shared by the
//! launcher, workbench tabs and the empty state.
//!
//! Reads every mark's assets, optical scales, backing surface, and monochrome
//! SVGs strictly from [`crate::provider_catalog::ProviderSpec`].
use crate::provider_catalog::{ProviderId, ProviderSpec, lookup_provider};
use crate::ui::components::Icon;
use gpui::{prelude::*, *};
use gpui_kit::component::Sizable as _;

/// Thin handle identifying an Agent product's visual mark via its canonical
/// [`ProviderId`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AgentMark(ProviderId);

impl AgentMark {
    /// The mark an `iconKey`, canonical ID, or legacy alias names.
    pub fn from_icon_key(key: &str) -> Option<Self> {
        lookup_provider(key).map(|spec| Self(spec.id))
    }

    /// Resolves a mark from a [`ProviderId`].
    pub fn from_provider_id(id: &ProviderId) -> Option<Self> {
        Self::from_icon_key(id.as_str())
    }

    /// The canonical [`ProviderId`] backing this mark.
    pub fn provider_id(&self) -> &ProviderId {
        &self.0
    }

    fn spec(&self) -> Option<ProviderSpec> {
        lookup_provider(self.0.as_str())
    }
}

fn asset_file(spec: &ProviderSpec, dark: bool) -> &str {
    if dark {
        spec.brand
            .dark_asset
            .as_deref()
            .unwrap_or(spec.brand.light_asset.as_ref())
    } else {
        spec.brand.light_asset.as_ref()
    }
}

fn asset_source(spec: &ProviderSpec, dark: bool) -> ImageSource {
    crate::ui::agent_brands::brand_asset_source(asset_file(spec, dark))
}

pub fn brand_image(runtime: AgentMark, dark: bool, size: f32) -> Img {
    let source = runtime
        .spec()
        .map(|spec| asset_source(&spec, dark))
        .unwrap_or_else(|| ImageSource::from(SharedString::default()));
    img(source).size(px(size)).object_fit(ObjectFit::Contain)
}

/// SVG mark path for monochrome presentation (`appearance="monochrome"`);
/// raster marks have no monochrome form.
pub fn svg_path(runtime: AgentMark, dark: bool) -> Option<String> {
    let spec = runtime.spec()?;
    if let Some(svg) = spec.brand.launcher_svg.as_deref() {
        return Some(svg.to_owned());
    }
    let file = asset_file(&spec, dark);
    // `svg()` reads bundled assets only: an icon file on disk draws as an image.
    if !file.ends_with(".svg") || std::path::Path::new(file).is_absolute() {
        return None;
    }
    Some(if file.starts_with("agents/") {
        file.to_owned()
    } else {
        format!("agents/{file}")
    })
}

/// `AgentBrandMark appearance="monochrome"` inside `.desktop-agent-history-option`:
/// a 14px slot (radius 3, `--desktop-agent-brand-mark-scale: 1`, overflow
/// visible). Single-colour marks render as SVG in `color`; other brands keep
/// their image at `optical_scale` (and optional canvas backing).
pub fn monochrome_mark(
    runtime: AgentMark,
    dark: bool,
    size: f32,
    color: Rgba,
    canvas: Rgba,
) -> Div {
    let slot = div()
        .size(px(size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(3.));
    let Some(spec) = runtime.spec() else {
        return slot;
    };
    if let Some(path) = spec.brand.monochrome_svg.as_deref() {
        return slot.child(
            svg()
                .path(SharedString::from(path.to_owned()))
                .size(px(size))
                .flex_shrink_0()
                .text_color(color),
        );
    }
    let scale = if spec.brand.monochrome_on_canvas || spec.brand.tile_full_bleed {
        spec.brand.optical_scale
    } else {
        1.
    };
    slot.when(spec.brand.monochrome_on_canvas, |d| d.bg(canvas))
        .child(
            brand_image(runtime, dark, size * scale)
                .grayscale(true)
                .flex_shrink_0(),
        )
}

/// What `AgentLauncherIcon` draws: an Agent brand or the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LauncherIdentity {
    Brand(AgentMark),
    Shell,
}

impl LauncherIdentity {
    /// The brand `icon_key` names, or the shell's glyph for none.
    pub fn brand(icon_key: &str) -> Self {
        AgentMark::from_icon_key(icon_key).map_or(Self::Shell, Self::Brand)
    }
}

/// `AgentLauncherIcon` with `src/components/brand/agent-launcher-icon.css`:
/// an 18px (14px compact) clipped slot in `--po-text-muted`, the brand's
/// optical scale and its resting opacity. Hover owners raise the opacity to 1.
pub fn launcher_icon(identity: LauncherIdentity, compact: bool, dark: bool, color: Rgba) -> Div {
    mark_at(
        identity,
        if compact { 14. } else { 18. },
        compact,
        dark,
        color,
        false,
    )
}

/// [`launcher_icon`] drawn at `size` (the session menu's 28px state mark) and,
/// with `gray`, without its colour (an Agent one install away).
pub fn launcher_icon_at(
    identity: LauncherIdentity,
    size: f32,
    dark: bool,
    color: Rgba,
    gray: bool,
) -> Div {
    mark_at(identity, size, size < 16., dark, color, gray)
}

fn mark_at(
    identity: LauncherIdentity,
    size: f32,
    compact: bool,
    dark: bool,
    color: Rgba,
    gray: bool,
) -> Div {
    // Radii and glyphs are drawn for the 18px (14px compact) slot.
    let ratio = size / if compact { 14. } else { 18. };
    let mut radius = if compact { 3. } else { 4. };
    let mut opacity = if compact { 0.78 } else { 0.72 };
    let mut backing = None;
    let inner: AnyElement = match identity {
        LauncherIdentity::Brand(runtime) => match runtime.spec() {
            Some(spec) => {
                if let Some(r) = spec.brand.launcher_radius {
                    radius = r;
                }
                if let Some(op) = spec.brand.launcher_opacity {
                    opacity = op;
                }
                if let Some(hex) = spec.brand.backing_rgb {
                    backing = Some(crate::theme::brand_backing(hex));
                }
                if let Some(svg_file) = spec.brand.launcher_svg.as_deref() {
                    svg()
                        .path(SharedString::from(svg_file.to_owned()))
                        .size(px(size * spec.brand.launcher_svg_scale))
                        .text_color(color)
                        .into_any_element()
                } else {
                    let scale = if compact {
                        spec.brand
                            .compact_optical_scale
                            .unwrap_or(spec.brand.optical_scale)
                    } else {
                        spec.brand.optical_scale
                    };
                    brand_image(runtime, dark, size * scale)
                        .grayscale(gray)
                        .flex_shrink_0()
                        .into_any_element()
                }
            }
            None => Icon::new("bot")
                .with_size(px(ratio * if compact { 14. } else { 16. }))
                .stroke(1.6)
                .color(color)
                .into_any_element(),
        },
        LauncherIdentity::Shell => Icon::new("square-terminal")
            .with_size(px(ratio * if compact { 14. } else { 16. }))
            .stroke(1.6)
            .color(color)
            .into_any_element(),
    };
    div()
        .size(px(size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(px(radius * ratio))
        .opacity(opacity)
        .when_some(backing, |d, bg| d.bg(bg))
        .child(inner)
}

/// The brand glyph on a list row's tile at `glyph` (the open marks' size:
/// 14 on the Puppy Two sidebar's 18px tile, 7 in a quarter of it): every
/// brand at one optical size.
pub fn tile_glyph_at(
    identity: LauncherIdentity,
    glyph: f32,
    dark: bool,
    color: Rgba,
) -> AnyElement {
    match identity {
        LauncherIdentity::Brand(runtime) => match runtime.spec() {
            Some(spec) => {
                if let Some(svg_file) = spec.brand.launcher_svg.as_deref() {
                    return svg()
                        .path(SharedString::from(svg_file.to_owned()))
                        .size(px(glyph * spec.brand.tile_svg_scale))
                        .flex_shrink_0()
                        .text_color(color)
                        .into_any_element();
                }
                if let Some(hex) = spec.brand.backing_rgb {
                    return div()
                        .size(px(glyph))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .overflow_hidden()
                        .rounded(px(glyph / 4.))
                        .bg(crate::theme::brand_backing(hex))
                        .child(brand_image(
                            runtime,
                            dark,
                            glyph * spec.brand.tile_optical_scale,
                        ))
                        .into_any_element();
                }
                brand_image(runtime, dark, glyph * spec.brand.tile_optical_scale)
                    .flex_shrink_0()
                    .opacity(0.85)
                    .into_any_element()
            }
            None => Icon::new("bot")
                .with_size(px(glyph))
                .stroke(if glyph < 12. { 2. } else { 1.6 })
                .color(color)
                .into_any_element(),
        },
        // The shell's glyph is a framed square: at the open marks' size it
        // reads as large as they do.
        LauncherIdentity::Shell => Icon::new("square-terminal")
            .with_size(px(glyph))
            .stroke(if glyph < 12. { 2. } else { 1.6 })
            .color(color)
            .into_any_element(),
    }
}
