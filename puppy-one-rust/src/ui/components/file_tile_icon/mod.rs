//! Tactile skeuomorphic file & folder icon component (`FileTileIcon`), powered
//! by PuppyOne's v1.2.1 "Objects on the Desk" 23-kind vector asset library
//! (`assets/library/file-tiles/*.svg`).
//!
//! Architecture:
//! - Classification is owned exclusively by [`po_contracts::formats::semantic_kind`]
//!   (via [`crate::file_kind::resolve`]); zero extension switches live here.
//! - Every semantic kind renders from its canonical `48×48` multi-color vector
//!   SVG in `assets/library/file-tiles/<kind>.svg`, rasterized at exact physical
//!   HiDPI resolution via GPUI's `img()` texture cache.
//! - Scales cleanly from `48×48` (ADE Icons Grid view) down to `16–18px`
//!   (ADE List / Search view) in both Light and Dark mode.
mod spec;

pub(crate) use spec::file_tile_svg;

use super::{FolderIcon, FolderStyle, FolderTone};
use crate::ui::appearance::ActiveAppearance as _;
use gpui::{prelude::*, *};
use spec::tile_asset_path;

/// Canonical optical size matching `assets/library/file-tiles/*.svg` (`48×48`).
pub const FILE_TILE_BASE_SIZE: f32 = 48.;

/// Retained for backwards-compatible public API; v1.2.1 tactile icons convey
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
    size_px: f32,
}

impl FileTileIcon {
    pub fn file(name: impl Into<SharedString>, icon_theme: impl Into<SharedString>) -> Self {
        Self::for_node(name, None, None, icon_theme)
    }

    pub fn folder(icon_theme: impl Into<SharedString>) -> Self {
        Self::for_node("folder", Some("folder".into()), None, icon_theme)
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
            size_px: FILE_TILE_BASE_SIZE,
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

    pub fn badge_style(self, _style: TileBadgeStyle) -> Self {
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

    /// Uniformly scales relative to the canonical `48×48` v1.2.1 tile size.
    pub fn scale(mut self, scale: f32) -> Self {
        let s = if scale.is_finite() {
            scale.clamp(0.25, 3.0)
        } else {
            1.0
        };
        self.size_px = (FILE_TILE_BASE_SIZE * s).clamp(12., 512.);
        self
    }

    pub(crate) fn resource(&self, scale_factor: f32, dark: bool) -> Resource {
        let resolved = crate::file_kind::resolve(
            &self.icon_theme,
            crate::file_kind::RenderContext {
                name: &self.name,
                node_type: self.node_type.as_deref(),
                mime: self.mime.as_deref(),
                size: self.size_px,
            },
        );
        let physical = (self.size_px * scale_factor).ceil().clamp(1., 4096.) as u32;
        Resource::Embedded(SharedString::from(tile_asset_path(
            &resolved.kind,
            dark,
            physical,
        )))
    }
}

impl RenderOnce for FileTileIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let resolved = crate::file_kind::resolve(
            &self.icon_theme,
            crate::file_kind::RenderContext {
                name: &self.name,
                node_type: self.node_type.as_deref(),
                mime: self.mime.as_deref(),
                size: self.size_px,
            },
        );
        if resolved.kind == "folder" && self.folder_style == FolderStyle::Outline {
            return FolderIcon::outline(self.folder_tone, self.icon_theme)
                .size_px(self.size_px)
                .into_any_element();
        }
        let dark = cx.palette().dark;
        let resource = self.resource(window.scale_factor(), dark);
        img(ImageSource::Resource(resource))
            .size(px(self.size_px))
            .object_fit(ObjectFit::Contain)
            .flex_shrink_0()
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn tile_icon_resources_resolve_dark_light_retina_and_every_file_family() {
        for (name, node_type, expected_kind) in [
            ("Archived", Some("folder"), "folder"),
            ("notes.md", None, "markdown"),
            ("codex-note.txt", None, "text"),
            ("contract.rtf", None, "document"),
            ("proposal.docx", None, "word"),
            ("Q4.pdf", None, "pdf"),
            ("budget.xlsx", None, "excel"),
            ("metrics.csv", None, "spreadsheet"),
            ("deck.pptx", None, "presentation"),
            ("index.html", None, "html"),
            ("main.rs", None, "code"),
            ("config.json", None, "json"),
            ("logo.png", None, "image"),
            ("memo.mp3", None, "audio"),
            ("demo.mp4", None, "video"),
            ("backup.zip", None, "archive"),
            ("events.duckdb", None, "database"),
            ("system.contextmap", None, "context-map"),
            ("release.puppyflow", None, "workflow"),
            ("sketch.excalidraw", None, "whiteboard"),
            ("tracker.puppyoneapp", None, "app"),
            ("libcore.dylib", None, "binary"),
            ("unknown.weirdext", None, "file"),
        ] {
            let icon = FileTileIcon::for_node(name, node_type.map(Into::into), None, "default");
            let Resource::Embedded(dark_key) = icon.resource(2.0, true) else {
                panic!("expected embedded resource");
            };
            let Resource::Embedded(light_key) = icon.resource(2.0, false) else {
                panic!("expected embedded resource");
            };
            assert_eq!(dark_key.as_ref(), format!("file-tiles/{expected_kind}/dark/96"));
            assert_eq!(light_key.as_ref(), format!("file-tiles/{expected_kind}/light/96"));
            assert!(file_tile_svg(&dark_key).is_some(), "{name} dark SVG missing");
            assert!(file_tile_svg(&light_key).is_some(), "{name} light SVG missing");
        }

        // Small list-view icon resolves cleanly at 18px (36px physical @ 2x).
        let small = FileTileIcon::file("main.rs", "default").size_px(18.);
        let Resource::Embedded(key) = small.resource(2.0, true) else {
            panic!("expected embedded resource");
        };
        assert_eq!(key.as_ref(), "file-tiles/code/dark/36");
        assert!(file_tile_svg(&key).is_some());
    }
}
