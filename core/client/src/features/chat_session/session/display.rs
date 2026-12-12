//! Following the session's display: the one way the conversation reaches
//! the chat.
//!
//! The client keeps a copy of the display ([`FollowedDisplay`]) and asks
//! the port only for what changed after the copy's revision. A port that
//! wakes the client when its session changes is read on the next look after
//! the wake, at once. Any other is followed by a worker that reads until the
//! session settles (nothing going out, nothing running, or a turn waiting
//! for the person); sending, controlling or opening a session starts it
//! again.
use super::client::ControllerCore;
use crate::agent::contract::dto::AgentProjection;
use crate::agent::contract::session_port::{AgentSessionPort, DisplayRead};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// The least time between two reads of a port that answers at once with
/// nothing new (one that waits for changes paces itself).
const EMPTY_READ_BACKOFF: Duration = Duration::from_millis(25);

impl ControllerCore {
    /// The display as the client knows it now; a port that wakes the client
    /// is read first when it changed since.
    pub(super) fn current_display(&self, port: &Arc<dyn AgentSessionPort>) -> AgentProjection {
        if self.pushes.load(Ordering::SeqCst) && self.display_stale.swap(false, Ordering::SeqCst)
        {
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
        self.display.lock().unwrap().display.clone()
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
    fn follow_until_settled(&self) {
        while !self.closed.load(Ordering::SeqCst) {
            let port = self.current_port();
            let session_id = self.state.lock().unwrap().session_id.clone();
            let revision = self.display.lock().unwrap().revision;
            let started = Instant::now();
            let read = match port.read_display(session_id.as_deref(), revision) {
                Ok(read) => read,
                Err(err) => {
                    self.patch(|s| s.error = Some(err));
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
            if self.settled(&port, session_id.as_deref()) {
                return;
            }
            let elapsed = started.elapsed();
            if elapsed < EMPTY_READ_BACKOFF {
                std::thread::sleep(EMPTY_READ_BACKOFF - elapsed);
            }
        }
    }

    /// Nothing is going out or running, or the running turn waits for the
    /// person (an approval or a question).
    fn settled(&self, port: &Arc<dyn AgentSessionPort>, session_id: Option<&str>) -> bool {
        if self.state.lock().unwrap().submitting {
            return false;
        }
        let status = port.status(session_id);
        let display = self.display.lock().unwrap();
        let running = status.running || display.display.running_turn().is_some();
        let waiting = status.waiting_approval
            || status.waiting_question
            || !display.display.approvals.is_empty()
            || !display.display.questions.is_empty();
        !running || waiting
    }
}
