//! Tactile skeuomorphic file & folder icon component (`FileTileIcon`), powered
//! by PuppyOne's v1.2.3 "Objects on the Desk" 24-kind vector asset library
//! (`assets/library/file-tiles/*.svg`).
//!
//! Architecture:
//! - Classification is owned exclusively by [`po_contracts::formats::semantic_kind`]
//!   (via [`crate::file_kind::resolve`]); zero extension switches live here.
//! - Folders split into populated (`folder`: peeking white paper strip) and
//!   empty (`folder-empty`: clean interior, no paper).
//! - At `16–18px` (ADE List / Search view) or when Reduce Motion is active,
//!   each kind renders from its canonical composite `48×48` SVG rasterized at
//!   exact HiDPI resolution via GPUI's `img()` cache.
//! - At `48×48` in interactive mode (ADE Icons Grid view), each kind renders
//!   via [`paint::render_layered_tile`] with independent GPU-animated shadow,
//!   body, and moving crack layers (folder flap & papers, 15-paper corner curl,
//!   hinged archive lid, lifting database cap, straightening photo/slide,
//!   spinning audio/video reels, head-tilting app puppy).
mod motion;
mod paint;
mod spec;

pub use motion::{TileMotionMap, TilePose};
pub use spec::spin_period_secs;
pub(crate) use spec::file_tile_svg;

use super::{FolderIcon, FolderStyle, FolderTone};
use crate::ui::appearance::ActiveAppearance as _;
use gpui::{prelude::*, *};
use spec::{canonical_kind, tile_asset_path};

/// Canonical optical size matching `assets/library/file-tiles/*.svg` (`48×48`).
pub const FILE_TILE_BASE_SIZE: f32 = 48.;

/// Retained for backwards-compatible public API; v1.2.3 tactile icons convey
/// file identity directly through real-world content rather than text pills.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TileBadgeStyle {
    #[default]
    Tinted,
    Solid,
}

/// Tactile skeuomorphic file or folder icon (`48×48` by default, scalable via
/// [`FileTileIcon::size_px`] or [`FileTileIcon::scale`]).
#[derive(IntoElement, Clone)]
pub struct FileTileIcon {
    name: SharedString,
    node_type: Option<SharedString>,
    mime: Option<SharedString>,
    icon_theme: SharedString,
    folder_style: FolderStyle,
    folder_tone: FolderTone,
    folder_empty: bool,
    size_px: f32,
    pose: Option<TilePose>,
}

impl FileTileIcon {
    pub fn file(name: impl Into<SharedString>, icon_theme: impl Into<SharedString>) -> Self {
        Self::for_node(name, None, None, icon_theme)
    }

    pub fn folder(icon_theme: impl Into<SharedString>) -> Self {
        Self::for_node("folder", Some("folder".into()), None, icon_theme)
    }

    pub fn empty_folder(icon_theme: impl Into<SharedString>) -> Self {
        Self::folder(icon_theme).folder_empty(true)
    }

    pub fn for_node(
        name: impl Into<SharedString>,
        node_type: Option<SharedString>,
        mime: Option<SharedString>,
        icon_theme: impl Into<SharedString>,
    ) -> Self {
        Self {
            name: name.into(),
            node_type,
            mime,
            icon_theme: icon_theme.into(),
            folder_style: FolderStyle::Skeuomorphic,
            folder_tone: FolderTone::Blue,
            folder_empty: false,
            size_px: FILE_TILE_BASE_SIZE,
            pose: None,
        }
    }

    pub fn folder_style(mut self, style: FolderStyle) -> Self {
        self.folder_style = style;
        self
    }

    pub fn folder_tone(mut self, tone: FolderTone) -> Self {
        self.folder_tone = tone;
        self
    }

    /// Renders a folder without the peeking paper strip when `empty` is `true`
    /// (`v1.2.3` `folder0`). Ignored for non-folder items.
    pub fn folder_empty(mut self, empty: bool) -> Self {
        self.folder_empty = empty;
        self
    }

    pub fn badge_style(self, _style: TileBadgeStyle) -> Self {
        self
    }

    /// Enables the layered GPU-animated renderer with the given live [`TilePose`]
    /// (hover lift, crack opening, press, open, or media spin).
    pub fn pose(mut self, pose: TilePose) -> Self {
        self.pose = Some(pose);
        self
    }

    /// Sets the rendered square side length in logical pixels (default `48.0`).
    pub fn size_px(mut self, size: f32) -> Self {
        self.size_px = if size.is_finite() {
            size.clamp(12., 512.)
        } else {
            FILE_TILE_BASE_SIZE
        };
        self
    }

    /// Uniformly scales relative to the canonical `48×48` v1.2.3 tile size.
    pub fn scale(mut self, scale: f32) -> Self {
        let s = if scale.is_finite() {
            scale.clamp(0.25, 3.0)
        } else {
            1.0
        };
        self.size_px = (FILE_TILE_BASE_SIZE * s).clamp(12., 512.);
        self
    }

    pub(crate) fn resolved_asset_kind(&self) -> &'static str {
        let resolved = crate::file_kind::resolve(
            &self.icon_theme,
            crate::file_kind::RenderContext {
                name: &self.name,
                node_type: self.node_type.as_deref(),
                mime: self.mime.as_deref(),
                size: self.size_px,
            },
        );
        canonical_kind(&resolved.kind, self.folder_empty)
    }

    pub(crate) fn resource(&self, scale_factor: f32, dark: bool) -> Resource {
        let kind = self.resolved_asset_kind();
        let physical = (self.size_px * scale_factor).ceil().clamp(1., 4096.) as u32;
        Resource::Embedded(SharedString::from(tile_asset_path(kind, dark, physical)))
    }
}

impl RenderOnce for FileTileIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let kind = self.resolved_asset_kind();
        if (kind == "folder" || kind == spec::EMPTY_FOLDER_KIND)
            && self.folder_style == FolderStyle::Outline
        {
            return FolderIcon::outline(self.folder_tone, self.icon_theme)
                .size_px(self.size_px)
                .into_any_element();
        }
        let palette = cx.palette();
        if let Some(pose) = self.pose
            && self.size_px > 24.0
            && !cx.reduce_motion()
        {
            return paint::render_layered_tile(
                kind,
                self.size_px,
                palette.dark,
                palette.canvas.into(),
                pose,
                window,
            );
        }
        let resource = self.resource(window.scale_factor(), palette.dark);
        img(ImageSource::Resource(resource))
            .size(px(self.size_px))
            .object_fit(ObjectFit::Contain)
            .flex_shrink_0()
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/ui/unit/po_ui/components/file_tile_icon/mod.rs"]
mod unit_tests;
