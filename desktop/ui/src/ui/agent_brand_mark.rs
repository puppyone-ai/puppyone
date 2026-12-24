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

/// Sidebar and pane marks use one theme ink, even when the catalogue only
/// supplies colour artwork. Keep the original assets for launchers and menus.
pub fn navigation_mark(runtime: AgentMark, size: f32, theme: &crate::theme::Theme) -> Div {
    // Match the Web host list and pane title: a 50% muted mask over the
    // actual surface, including selected rows in both colour schemes.
    navigation_mark_with_ink(runtime, size, theme, crate::theme::alpha(theme.muted, 0.5))
}

/// The same mask and metrics as the sidebar, with an explicit SDK tint.
pub fn navigation_mark_with_ink(
    runtime: AgentMark,
    size: f32,
    theme: &crate::theme::Theme,
    ink: Rgba,
) -> Div {
    let slot = div()
        .size(px(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center();
    let Some(spec) = runtime.spec() else {
        return slot;
    };
    let brand = &spec.brand;
    let asset = asset_file(&spec, theme.dark);
    let path = brand
        .monochrome_svg
        .as_deref()
        .or_else(|| (asset.ends_with(".svg") && !brand.monochrome_on_canvas).then_some(asset));
    if let Some(path) = path {
        // GPUI paints the SVG alpha mask in the specified ink, ignoring gradients.
        let glyph = if std::path::Path::new(path).is_absolute() {
            svg().external_path(SharedString::from(path.to_owned()))
        } else if path.starts_with("agents/") {
            svg().path(SharedString::from(path.to_owned()))
        } else {
            svg().path(SharedString::from(format!("agents/{path}")))
        };
        return slot.child(glyph.size_full().text_color(ink));
    }
    let ImageSource::Resource(resource) = asset_source(&spec, theme.dark) else {
        return slot;
    };
    let scale = if brand.tile_full_bleed {
        brand.optical_scale
    } else {
        1.
    };
    let key = (resource, u32::from(ink));
    slot.child(
        img(move |window: &mut Window, cx: &mut App| window.use_asset::<NavigationImage>(&key, cx))
            .size(px(size * scale))
            .object_fit(ObjectFit::Contain)
            .flex_none(),
    )
}

/// Raster marks and logos on opaque tiles cannot use a plain alpha mask.
/// Decode and tint once per asset and theme ink, outside the list's draw pass.
enum NavigationImage {}

impl Asset for NavigationImage {
    type Source = (Resource, u32);
    type Output = Result<std::sync::Arc<RenderImage>, ImageCacheError>;

    fn load(
        (resource, ink): Self::Source,
        cx: &mut App,
    ) -> impl Future<Output = Self::Output> + Send + 'static {
        let original = ImageAssetLoader::load(resource, cx);
        async move {
            let image = original.await?;
            let size = image.size(0);
            let mut pixels = image.as_bytes(0).unwrap_or_default().to_vec();
            tint_navigation_pixels(&mut pixels, ink);
            crate::ui::media::render_image_from_bgra(
                size.width.0 as u32,
                size.height.0 as u32,
                pixels,
                0,
            )
            .ok_or_else(|| anyhow::anyhow!("Invalid provider mark").into())
        }
    }
}

fn tint_navigation_pixels(pixels: &mut [u8], ink: u32) {
    let [r, g, b, a] = ink.to_be_bytes();
    // With a transparent background, coverage already describes the shape.
    // For opaque tiles, separate the artwork from the dominant background.
    let mut dark = 0;
    let mut light = 0;
    for p in pixels.chunks_exact(4).filter(|p| p[3] > 127) {
        if p[0].min(p[1]).min(p[2]) > 127 {
            light += 1;
        } else {
            dark += 1;
        }
    }
    // At least 80% of the bounding box is painted on full-bleed tiles.
    let tile = (light + dark) * 5 > pixels.len();
    for p in pixels.chunks_exact_mut(4) {
        let mut alpha = u16::from(p[3]) * u16::from(a) / 255;
        if tile {
            let value = p[0].min(p[1]).min(p[2]);
            let contrast = if dark >= light { value } else { 255 - value };
            alpha = alpha * u16::from(contrast.saturating_sub(96).saturating_mul(3)) / 255;
        }
        p.copy_from_slice(&[b, g, r, alpha as u8]);
    }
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

#[cfg(test)]
#[path = "../../../../tests/regression/ui/unit/po_ui/navigation_mark.rs"]
mod unit_tests;
