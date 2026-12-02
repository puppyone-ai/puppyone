//! GPUI-native editor layout host (`engines/view/layout/`):
//! - `element.rs`: `EditorElement` with synchronous `layout_as_root` for `BlockLayout::Auto`
//! - `heights.rs`: virtualized `HeightMap` prefix-sum index
//! - `geometry.rs`: `DocLayout`, `BlockGeometry`, `Leaf`, `ScrollAnchor`, coordinate hit-testing
//! - `projection.rs`: hidden/replaced range projection to `LeafText`
//! - `render/`: `RenderCx`, Chromium baseline placement, paragraph & measure caches
pub mod element;
pub mod geometry;
pub(in crate::file_bench::engines::view) mod heights;
pub mod projection;
pub mod render;

pub use geometry::*;
