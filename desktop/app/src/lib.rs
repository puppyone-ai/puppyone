//! The desktop runtime for the separate developer process. Linked by the same
//! rustc build as the SDK. No native user code is loaded by the official binary.
#![cfg(feature = "native-ui-sdk")]
// Use Kit as the single public UI dependency, including GPUI macros.
extern crate gpui_kit as gpui;
mod app;
#[cfg(all(test, target_os = "macos", feature = "perf-bench"))]
// The benchmark helpers the editor's benchmarks build too (po-file-bench).
#[path = "../../file-bench/src/bench.rs"]
mod bench;
mod features;
mod platform;
#[cfg(feature = "dev-capture")]
mod lab;
#[cfg(test)]
mod test_support;

mod startup;
use startup::*;

pub use gpui_kit;
pub use po_ui_templates;
pub use po_ui_templates::ui as puppyone_ui;

/// Called in the newly linked developer executable, never in the launcher.
pub fn launch<C: po_ui_templates::visuals::IntoComponentStyles + 'static>(
    style: po_ui_templates::native::Style<C>,
) {
    launch_with_regions(style, |r| r);
}

pub fn launch_with_regions<C: po_ui_templates::visuals::IntoComponentStyles + 'static>(
    style: po_ui_templates::native::Style<C>,
    regions: fn(po_ui_templates::native::Regions) -> po_ui_templates::native::Regions,
) {
    let developer = features::ui_templates::Developer::new(style, regions);
    if features::ui_templates::DEVELOPER.set(developer).is_err() {
        panic!("only one developer style can own this window");
    }
    startup::run();
}
