//! Host-local adapters. Neither a Cloud directory record nor a desktop view
//! is a live input target. Native video dependencies stay behind desktop-video.
pub mod adb;
#[cfg(feature = "desktop-video")]
pub mod iphone_mirroring;
