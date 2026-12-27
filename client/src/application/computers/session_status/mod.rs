//! Rules for reporting local session status and projecting peers into the
//! account's directory. Cloud Access only carries opaque, typed observations.
mod publication;
mod scope;
mod store;

pub use publication::{LocalSessionObservation, PublicationState, StatusTransport};
pub use scope::SharedAgentScope;
pub use store::{RemoteDeviceEntry, RemoteSessionEntry, RemoteStatusStore, StatusNotification};

mod feed;
pub use feed::{DirectoryRefresh, FeedEffect, FeedMessage, SessionFeed};
