//! Native-surface compositor contract (`po-ui` ↔ `po-file-bench::web_host`).
//!
//! A native child view (an HTML page's `WKWebView` / `WebView2`) always renders
//! and hit-tests above everything GPUI paints. GPUI components declare their
//! per-frame occlusion and clipping intents here without taking any OS or
//! WebView dependency:
//! - [`visual_hole`] / [`reporter`]: opaque floating surfaces (menus, popovers,
//!   tooltips, find bars, dialogs) requiring both visual mask cutouts and
//!   pointer pass-through.
//! - [`pointer_passthrough`]: transparent interactive lanes (`ResizeHandle`)
//!   requiring pointer pass-through ONLY, with zero visual mask hole and never
//!   hiding non-cutout backends (Windows WebView2).
//! - [`drag_shield`]: window-wide pointer isolation while a sash or split drag
//!   is in flight.
//! - [`viewport_clip`] / [`current_clip`]: visible pane-frame clipping so
//!   native child views never bleed past animating or scrolled pane bounds.
mod clip;
mod region;
mod reporter;

pub use clip::{NativeViewportClip, current_clip, viewport_clip};
pub use region::{
    Cutout, FrameOcclusion, report, report_drag_shield, report_passthrough, take, take_frame,
};
pub use reporter::{drag_shield, pointer_passthrough, reporter, visual_hole};

#[cfg(test)]
#[path = "../../../../../tests/regression/ui/component/po_ui/native_surface/mod.rs"]
mod component_tests;
