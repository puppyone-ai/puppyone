//! Following the session's display: the one way the conversation reaches
//! the chat.
//!
//! The client keeps a copy of the display ([`FollowedDisplay`]) and asks
//! the port only for what changed after the copy's revision. A port that
//! wakes the client when its session changes is read on the next look after
//! the wake, at once. Any other is followed by a worker that reads until the
//! session settles. A turn waiting for a person is still live: they may
//! answer elsewhere, so keep watching at a slower cadence.
use super::client::ControllerCore;
use crate::agent::contract::dto::AgentProjection;
use crate::agent::contract::session_port::{
    AgentSessionPort, DisplayRead, FollowedDisplay, SessionStatus,
};
use crate::features::chat_session::domain::session_activity::SessionActivity;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// The least time between two reads of a port that answers at once with
/// nothing new (one that waits for changes paces itself).
const EMPTY_READ_BACKOFF: Duration = Duration::from_millis(25);
const WAITING_READ_BACKOFF: Duration = Duration::from_secs(2);

impl ControllerCore {
    /// The display as the client knows it now; a port that wakes the client
    /// is read first when it changed since.
    pub(super) fn current_display(&self, port: &Arc<dyn AgentSessionPort>) -> AgentProjection {
        self.current_frame(port).display
    }

    /// A push can land between reading the display and its status. Catch up
    /// once from the in-memory feed; never long-poll or spin on a UI thread.
    pub(super) fn session_frame(
        &self,
        port: &Arc<dyn AgentSessionPort>,
    ) -> (AgentProjection, SessionStatus) {
        let mut frame = self.current_frame(port);
        let id = self.state.lock().unwrap().session_id.clone();
        let mut status = port.status(id.as_deref());
        if self.pushes.load(Ordering::SeqCst)
            && status
                .observed_run
                .as_ref()
                .is_some_and(|head| head.display_revision > frame.revision)
        {
            self.display_stale.store(true, Ordering::SeqCst);
            frame = self.current_frame(port);
            status = port.status(id.as_deref());
        }
        (frame.display, status)
    }

    fn current_frame(&self, port: &Arc<dyn AgentSessionPort>) -> FollowedDisplay {
        if self.pushes.load(Ordering::SeqCst) && self.display_stale.swap(false, Ordering::SeqCst) {
            let session_id = self.state.lock().unwrap().session_id.clone();
            let mut followed = self.display.lock().unwrap();
            match port.read_display(session_id.as_deref(), followed.revision) {
                Ok(read) => {
                    if followed.apply(read) {
                        drop(followed);
                        self.saw_progress();
                    }
                }
                Err(err) => {
                    drop(followed);
                    self.patch(|s| s.error = Some(err));
                }
            }
        }
        self.display.lock().unwrap().clone()
    }

    /// The session moved now (it was sent a turn or its display changed).
    pub(super) fn saw_progress(&self) {
        self.state.lock().unwrap().last_progress_at = Some(Instant::now());
    }

    /// The port's session changed (or may have): read its display again.
    pub(super) fn follow(self: &Arc<Self>) {
        if self.pushes.load(Ordering::SeqCst) {
            self.display_stale.store(true, Ordering::SeqCst);
            self.wake.notify();
            return;
        }
        self.follow_wanted.store(true, Ordering::SeqCst);
        if self.following.swap(true, Ordering::SeqCst) {
            self.wake_waiting_reader();
            return;
        }
        let core = self.clone();
        std::thread::spawn(move || {
            loop {
                core.follow_wanted.store(false, Ordering::SeqCst);
                core.follow_until_settled();
                core.following.store(false, Ordering::SeqCst);
                if !core.follow_wanted.load(Ordering::SeqCst)
                    || core.following.swap(true, Ordering::SeqCst)
                {
                    break;
                }
            }
        });
    }

    /// Reads the display of a port that does not wake the client until the
    /// session settles.
    fn follow_until_settled(self: &Arc<Self>) {
        while !self.closed.load(Ordering::SeqCst) && Arc::strong_count(self) > 1 {
            let port = self.current_port();
            let session_id = self.state.lock().unwrap().session_id.clone();
            let revision = self.display.lock().unwrap().revision;
            let started = Instant::now();
            let read = match port.read_display(session_id.as_deref(), revision) {
                Ok(read) => read,
                Err(err) => {
                    self.patch(|s| {
                        s.loading = false;
                        s.error = Some(err);
                    });
                    return;
                }
            };
            let changed = !matches!(read, DisplayRead::Unchanged) && {
                let mut followed = self.display.lock().unwrap();
                // Another read moved the copy on meanwhile: this one is stale.
                followed.revision == revision && followed.apply(read)
            };
            if self.state.lock().unwrap().loading {
                self.patch(|s| s.loading = false);
            }
            if changed {
                self.saw_progress();
                self.wake.notify();
                continue;
            }
            let Some(backoff) = self.next_read(&port, session_id.as_deref()) else {
                return;
            };
            if let Some(delay) = backoff.checked_sub(started.elapsed()) {
                *self.waiting_reader.lock().unwrap() = Some(std::thread::current());
                if !self.closed.load(Ordering::SeqCst) && !self.follow_wanted.load(Ordering::SeqCst)
                {
                    std::thread::park_timeout(delay);
                }
                self.waiting_reader.lock().unwrap().take();
            }
            // Hand a local action back to the outer loop to consume follow_wanted.
            if self.follow_wanted.load(Ordering::SeqCst) {
                return;
            }
        }
    }

    pub(super) fn wake_waiting_reader(&self) {
        if let Some(reader) = self.waiting_reader.lock().unwrap().as_ref() {
            reader.unpark();
        }
    }

    fn next_read(
        &self,
        port: &Arc<dyn AgentSessionPort>,
        session_id: Option<&str>,
    ) -> Option<Duration> {
        if self.state.lock().unwrap().submitting {
            return Some(EMPTY_READ_BACKOFF);
        }
        let status = port.status(session_id);
        let display = self.display.lock().unwrap();
        if status
            .observed_run
            .as_ref()
            .is_some_and(|head| head.display_revision > display.revision)
        {
            return Some(EMPTY_READ_BACKOFF);
        }
        let activity = SessionActivity::resolve(&status, &display.display);
        activity
            .running
            .then_some(if activity.approval || activity.question {
                WAITING_READ_BACKOFF
            } else {
                EMPTY_READ_BACKOFF
            })
    }
}
