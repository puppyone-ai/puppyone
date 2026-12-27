//! Rules for reporting local session status and projecting peers into the
//! account's directory. Cloud Access only carries opaque, typed observations.
mod feed;
mod publication;
mod reporter;
mod scope;
mod store;

pub use crate::cloud_access::devices::status::RemoteSessionState;
pub use feed::{DirectoryRefresh, FeedEffect, FeedMessage, SessionFeed};
use publication::{LocalSessionObservation, PublicationState, StatusTransport};
pub use reporter::{LocalRemoteSessionInfo, SessionList, StatusReporter};
pub use scope::SharedAgentScope;
pub use store::{RemoteDeviceEntry, RemoteSessionEntry, RemoteStatusStore, StatusNotification};
