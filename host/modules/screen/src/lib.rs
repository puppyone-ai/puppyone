//! Shared helper entry points for the desktop and standalone Host binaries.
mod platform;
mod service;
pub use platform::permission;
pub use service::dispatch;
