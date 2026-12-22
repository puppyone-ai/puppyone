// Keep Windows GUI launches free of a stray console window while preserving
// console stdout/stderr when running `cargo test`.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
// Use Kit as the single public UI dependency, including GPUI macros.
extern crate gpui_kit as gpui;
mod app;
#[cfg(all(test, target_os = "macos", feature = "perf-bench"))]
// The benchmark helpers the editor's benchmarks build too (po-file-bench).
#[path = "../../file-bench/src/bench.rs"]
mod bench;
mod capture;
mod features;
#[cfg(feature = "dev-capture")]
mod lab;
#[cfg(test)]
mod test_support;

mod screen_helper;
mod startup;
use startup::*;
fn main() {
    if let Some(status) = workspace::hosts::computer::cli::dispatch() {
        std::process::exit(status);
    }
    if !screen_helper::dispatch() {
        startup::run();
    }
}

/// The architecture's boundaries are part of the suite: a feature reached
/// past its facade, a render that writes state, untyped JSON in a view or a
/// provider named outside its runtime fails `cargo test`
/// (`tools/check-ui-boundaries.py`).
#[cfg(test)]
#[path = "../../../tests/regression/workbench/integration/po_app/main.rs"]
mod integration_tests;
