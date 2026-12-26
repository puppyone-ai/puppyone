//! Shared helper entry points for the desktop and standalone Server binaries.
mod platform;
mod service;
mod session;
pub use session::sessions;
pub use platform::permission;
pub use service::dispatch;
