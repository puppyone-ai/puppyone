//! Shared helper entry points for the desktop and standalone Server binaries.
mod budget;
mod platform;
mod service;
mod session;
pub use platform::permission;
pub use service::dispatch;
pub use session::sessions;
