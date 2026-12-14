//! Unified folder asset component (`FolderIcon`) for the PuppyOne icon library.
//!
//! One single vector silhouette and token table covers every folder presentation
//! in the product across two styles and two tones:
//!
//! - **Styles ([`FolderStyle`])**:
//!   - [`FolderStyle::Skeuomorphic`]: layered two-tone vector folder built from
//!     `assets/home/folder-back.svg`, `assets/home/folder-front.svg`, and an
//!     optional curved top-lip highlight (`assets/home/folder-rim.svg`). Scales
//!     crisply from `18×13.5` (ADE List mini folder) to `56×42` (ADE Icons Grid)
//!     and `104×78` (Homepage / IDE project folder).
//!   - [`FolderStyle::Outline`]: canonical vector line glyph from
//!     `assets/file-icons.json` (`FileIcon::folder`), used in menus, buttons,
//!     and wireframe controls.
//! - **Tones ([`FolderTone`])**:
//!   - [`FolderTone::Blue`]: PuppyOne / Finder sky-blue derived from `Theme::brand_blue`.
//!   - [`FolderTone::Gray`]: quiet neutral gray derived from `Theme::text` / `Theme::canvas`.
//!
//! Tree / Explorer views intentionally do NOT render a folder icon next to the
//! disclosure chevron — only `Icons`, `List`, Homepage, and action menus consume
//! `FolderIcon`.
use super::FileIcon;
pub use crate::theme::FolderTone;
use crate::{theme::Theme, ui::appearance::ActiveAppearance as _};
use gpui::{prelude::*, *};

/// Folder presentation style in the PuppyOne asset library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FolderStyle {
    /// Layered two-tone vector silhouette (`home/folder-back.svg` + `home/folder-front.svg`).
    #[default]
    Skeuomorphic,
    /// Single-stroke wireframe vector glyph (`assets/file-icons.json` `folder`).
    Outline,
}

/// Canonical 4:3 folder sizes shared across surfaces.
pub const FOLDER_TILE_SIZE: (f32, f32) = (56., 42.);
pub const FOLDER_MINI_SIZE: (f32, f32) = (18., 13.5);
pub const FOLDER_HOME_GRID_SIZE: (f32, f32) = (104., 78.);
pub const FOLDER_HOME_LIST_SIZE: (f32, f32) = (34., 26.);
pub const FOLDER_TINY_SIZE: (f32, f32) = (24., 18.);

fn folder_layer(path: &'static str, w: f32, h: f32, color: Rgba) -> Svg {
    svg()
        .path(path)
        .absolute()
        .top_0()
        .left_0()
        .w(px(w))
        .h(px(h))
        .text_color(color)
}

/// Unified folder icon with explicit style (`Skeuomorphic` / `Outline`) and
/// color tone (`Blue` / `Gray`) variants.
#[derive(IntoElement)]
pub struct FolderIcon {
    style: FolderStyle,
    tone: FolderTone,
    size: (f32, f32),
    icon_theme: SharedString,
    lit: bool,
    fade: Option<f32>,
    rim: Option<bool>,
    theme: Option<Theme>,
    between_layers: Vec<AnyElement>,
    overlay: Option<AnyElement>,
}

impl FolderIcon {
    /// Layered skeuomorphic vector folder (`home/folder-back.svg` + `home/folder-front.svg`).
    pub fn skeuomorphic(tone: FolderTone) -> Self {
        Self {
            style: FolderStyle::Skeuomorphic,
            tone,
            size: FOLDER_TILE_SIZE,
            icon_theme: "default".into(),
            lit: false,
            fade: None,
            rim: None,
            theme: None,
            between_layers: Vec::new(),
            overlay: None,
        }
    }

    /// Clean wireframe vector folder (`FileIcon::folder`) in the chosen tone.
    pub fn outline(tone: FolderTone, icon_theme: impl Into<SharedString>) -> Self {
        Self {
            style: FolderStyle::Outline,
            tone,
            size: (18., 18.),
            icon_theme: icon_theme.into(),
            lit: false,
            fade: None,
            rim: Some(false),
            theme: None,
            between_layers: Vec::new(),
            overlay: None,
        }
    }

    /// Shorthand for the default sky-blue skeuomorphic folder.
    pub fn blue() -> Self {
        Self::skeuomorphic(FolderTone::Blue)
    }

    /// Shorthand for the neutral gray skeuomorphic folder.
    pub fn gray() -> Self {
        Self::skeuomorphic(FolderTone::Gray)
    }

    /// Shorthand for the sky-blue outline folder.
    pub fn outline_blue(icon_theme: impl Into<SharedString>) -> Self {
        Self::outline(FolderTone::Blue, icon_theme)
    }

    /// Shorthand for the neutral gray outline folder.
    pub fn outline_gray(icon_theme: impl Into<SharedString>) -> Self {
        Self::outline(FolderTone::Gray, icon_theme)
    }

    /// Explicit width and height in logical pixels.
    pub fn size(mut self, w: f32, h: f32) -> Self {
        self.size = (w, h);
        self
    }

    /// Sets size from a single pixel dimension (square for `Outline`, 4:3 width for `Skeuomorphic`).
    pub fn size_px(mut self, px: f32) -> Self {
        self.size = match self.style {
            FolderStyle::Skeuomorphic => (px, px * 0.75),
            FolderStyle::Outline => (px, px),
        };
        self
    }

    /// Uniformly scales the current dimensions.
    pub fn scale(mut self, scale: f32) -> Self {
        let s = if scale.is_finite() {
            scale.clamp(0.2, 4.0)
        } else {
            1.0
        };
        self.size = (self.size.0 * s, self.size.1 * s);
        self
    }

    /// `56 × 42` — ADE right-sidebar `Files` Icons (Grid) tile.
    pub fn tile(self) -> Self {
        self.size(FOLDER_TILE_SIZE.0, FOLDER_TILE_SIZE.1)
    }

    /// `18 × 13.5` — ADE right-sidebar `Files` List mini skeuomorphic folder.
    pub fn mini(self) -> Self {
        self.size(FOLDER_MINI_SIZE.0, FOLDER_MINI_SIZE.1)
    }

    /// `104 × 78` — Homepage / IDE Grid project folder.
    pub fn home_grid(self) -> Self {
        self.size(FOLDER_HOME_GRID_SIZE.0, FOLDER_HOME_GRID_SIZE.1)
    }

    /// `34 × 26` — Homepage / IDE List project folder.
    pub fn home_list(self) -> Self {
        self.size(FOLDER_HOME_LIST_SIZE.0, FOLDER_HOME_LIST_SIZE.1)
    }

    /// `24 × 18` — Compact plain folder tile.
    pub fn tiny(self) -> Self {
        self.size(FOLDER_TINY_SIZE.0, FOLDER_TINY_SIZE.1)
    }

    /// Highlighted hover/active fill variant.
    pub fn lit(mut self, lit: bool) -> Self {
        self.lit = lit;
        self
    }

    /// Fades an unavailable or offline folder into the active canvas.
    pub fn fade(mut self, fade: Option<f32>) -> Self {
        self.fade = fade;
        self
    }

    /// Explicitly enables or disables the top specular lip (`home/folder-rim.svg`).
    pub fn with_rim(mut self, enabled: bool) -> Self {
        self.rim = Some(enabled);
        self
    }

    /// Overrides the active theme palette (e.g., for Space-tinted Homepage folders).
    pub fn theme(mut self, theme: Theme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Inserts elements between `folder-back.svg` and `folder-front.svg`
    /// (used by Homepage project folders for peeking file-sheet previews).
    pub fn between_layers(mut self, layers: Vec<AnyElement>) -> Self {
        self.between_layers = layers;
        self
    }

    /// Optional foreground overlay centered/positioned over `folder-front.svg`.
    pub fn overlay(mut self, element: AnyElement) -> Self {
        self.overlay = Some(element);
        self
    }
}

impl RenderOnce for FolderIcon {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.theme.unwrap_or_else(|| cx.palette());
        let pal = t.folder_palette(self.tone, self.lit).faded(self.fade, t.canvas);
        let (w, h) = self.size;
        match self.style {
            FolderStyle::Skeuomorphic => {
                // Blue skeuomorphic tiles (>= 22px wide) get the crisp curved specular lip
                // by default; tiny 18px List minis and matte Gray Homepage folders stay pure
                // two-tone unless explicitly enabled via `.with_rim(true)`.
                let show_rim = self
                    .rim
                    .unwrap_or(matches!(self.tone, FolderTone::Blue) && w >= 22.);
                div()
                    .relative()
                    .flex_none()
                    .w(px(w))
                    .h(px(h))
                    .child(folder_layer("home/folder-back.svg", w, h, pal.back))
                    .children(self.between_layers)
                    .child(folder_layer("home/folder-front.svg", w, h, pal.front))
                    .when(show_rim, |d| {
                        d.child(folder_layer("home/folder-rim.svg", w, h, pal.rim))
                    })
                    .children(self.overlay)
                    .into_any_element()
            }
            FolderStyle::Outline => {
                let side = w.max(h);
                div()
                    .flex_none()
                    .size(px(side))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(pal.outline)
                    .child(FileIcon::folder(self.icon_theme).size_px(side))
                    .into_any_element()
            }
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::{
        FOLDER_HOME_GRID_SIZE, FOLDER_MINI_SIZE, FOLDER_TILE_SIZE, FolderIcon, FolderStyle,
        FolderTone,
    };
    use crate::theme;
    use core::prelude::v1::test;

    #[test]
    fn all_four_folder_variants_resolve_clean_palettes_across_all_skins() {
        for (skin_id, _) in theme::pack_choices() {
            for dark in [false, true] {
                let t = theme::pack_theme(skin_id, dark);
                for tone in [FolderTone::Blue, FolderTone::Gray] {
                    for lit in [false, true] {
                        let pal = t.folder_palette(tone, lit);
                        assert!(pal.back.a > 0.99);
                        assert!(pal.front.a > 0.99);
                        assert!(pal.outline.a > 0.99);
                        assert_ne!(
                            pal.back, pal.front,
                            "back and front layers must separate for {tone:?} in {skin_id} (dark={dark})"
                        );
                        if tone == FolderTone::Blue {
                            // Blue folders must stay genuinely sky-blue across every skin
                            // (including monochrome `github` and sepia `newspaper`).
                            assert!(
                                pal.front.b > pal.front.r + 0.15 && pal.back.b > pal.back.r + 0.15,
                                "Blue folder must remain clearly blue in {skin_id} (dark={dark}): back={:?}, front={:?}",
                                pal.back,
                                pal.front
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn skeuomorphic_and_outline_presets_preserve_optical_proportions() {
        let tile = FolderIcon::blue().tile();
        assert_eq!(tile.style, FolderStyle::Skeuomorphic);
        assert_eq!(tile.tone, FolderTone::Blue);
        assert_eq!(tile.size, FOLDER_TILE_SIZE);
        assert!((tile.size.0 / tile.size.1 - (4. / 3.)).abs() < 1e-4);

        let mini = FolderIcon::blue().mini();
        assert_eq!(mini.size, FOLDER_MINI_SIZE);
        assert!((mini.size.0 / mini.size.1 - (4. / 3.)).abs() < 1e-4);

        let home = FolderIcon::gray().home_grid();
        assert_eq!(home.tone, FolderTone::Gray);
        assert_eq!(home.size, FOLDER_HOME_GRID_SIZE);

        let outline_blue = FolderIcon::outline_blue("default");
        assert_eq!(outline_blue.style, FolderStyle::Outline);
        assert_eq!(outline_blue.tone, FolderTone::Blue);

        let outline_gray = FolderIcon::outline_gray("default");
        assert_eq!(outline_gray.style, FolderStyle::Outline);
        assert_eq!(outline_gray.tone, FolderTone::Gray);
    }
}
