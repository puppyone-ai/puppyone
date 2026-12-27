//! The stream backend selects the native capture and input implementation.
pub use puppyone_stream::desktop::{control_available, displays, permission};
pub(crate) use puppyone_stream::{Access, peer::StreamOptions, serve_supervised};
