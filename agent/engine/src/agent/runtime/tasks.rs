//! Work on the Agent engine's single-threaded runtime: callbacks after a
//! delay and results several callers await. Local tasks themselves are
//! `tokio::task::spawn_local`; cancellation with a reason is
//! `po_platform::platform::cancellation`, re-exported here.
pub use crate::platform::cancellation::{CancelSignal, Canceller, until_cancelled};
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use std::future::Future;
use std::time::Duration;
use tokio::task::{JoinHandle, spawn_local};

/// Runs `callback` after `delay` on the host's local task set. Aborting the
/// handle cancels the callback; dropping it does not.
pub fn spawn_after(delay: Duration, callback: impl FnOnce() + 'static) -> JoinHandle<()> {
    spawn_local(async move {
        tokio::time::sleep(delay).await;
        callback();
    })
}

/// A result several callers await (`session.closePromise`).
pub type SharedTask<T> = Shared<LocalBoxFuture<'static, T>>;

/// `future`, held so several callers can await one settlement.
pub fn shared<T: Clone + 'static>(future: impl Future<Output = T> + 'static) -> SharedTask<T> {
    future.boxed_local().shared()
}
