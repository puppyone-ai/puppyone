//! The window a request came from (Electron's `event.sender`, a
//! `WebContents`): its id owns sessions, frames are sent to it, and its
//! destruction releases what it owned.
use crate::agent::contract::dto::SessionFrame;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Delivers one session frame (`agent:session-frame`) to the window, in
/// its checked transport form; legacy tests consume raw JSON frames.
pub type FrameSink = Rc<dyn Fn(Value)>;

/// Delivers one already-validated, strongly-typed [`SessionFrame`] directly
/// to the host window without a second JSON validation/deserialization hop.
pub type TypedFrameSink = Rc<dyn Fn(SessionFrame)>;

enum FrameDelivery {
    Raw(FrameSink),
    Typed(TypedFrameSink),
}

type Listeners = RefCell<Vec<(u64, Rc<dyn Fn()>)>>;

struct SenderState {
    id: u64,
    delivery: FrameDelivery,
    destroyed: Cell<bool>,
    listeners: Listeners,
    next: Cell<u64>,
}

#[derive(Clone)]
pub struct Sender(Rc<SenderState>);

impl Sender {
    pub fn new(id: u64, sink: FrameSink) -> Self {
        Self(Rc::new(SenderState {
            id,
            delivery: FrameDelivery::Raw(sink),
            destroyed: Cell::new(false),
            listeners: RefCell::default(),
            next: Cell::new(0),
        }))
    }

    /// Construct a window sender backed by a strongly-typed [`SessionFrame`] sink.
    pub fn new_typed(id: u64, sink: TypedFrameSink) -> Self {
        Self(Rc::new(SenderState {
            id,
            delivery: FrameDelivery::Typed(sink),
            destroyed: Cell::new(false),
            listeners: RefCell::default(),
            next: Cell::new(0),
        }))
    }

    /// `sender.id`.
    pub fn id(&self) -> u64 {
        self.0.id
    }

    /// `sender.isDestroyed()`.
    pub fn is_destroyed(&self) -> bool {
        self.0.destroyed.get()
    }

    /// `sender.send("agent:session-frame", frame)`.
    pub fn send_frame(&self, frame: Value) {
        if self.is_destroyed() {
            return;
        }
        match &self.0.delivery {
            FrameDelivery::Raw(sink) => sink(frame),
            FrameDelivery::Typed(sink) => sink(SessionFrame::read(&frame)),
        }
    }

    /// Deliver a frame that has already passed `assert_agent_session_frame`,
    /// building the typed [`SessionFrame`] directly for typed window sinks
    /// without re-validating the frame schema.
    pub fn send_validated_frame(
        &self,
        frame: Value,
        build_typed: impl FnOnce(&Value) -> SessionFrame,
    ) {
        if self.is_destroyed() {
            return;
        }
        match &self.0.delivery {
            FrameDelivery::Raw(sink) => sink(frame),
            FrameDelivery::Typed(sink) => sink(build_typed(&frame)),
        }
    }

    /// `sender.once("destroyed", listener)`.
    pub fn once_destroyed(&self, listener: impl Fn() + 'static) -> u64 {
        let id = self.0.next.get() + 1;
        self.0.next.set(id);
        self.0.listeners.borrow_mut().push((id, Rc::new(listener)));
        id
    }

    /// `sender.removeListener("destroyed", listener)`.
    pub fn remove_destroyed_listener(&self, id: u64) {
        self.0
            .listeners
            .borrow_mut()
            .retain(|(listener, _)| *listener != id);
    }

    #[cfg(test)]
    pub(crate) fn destroyed_listener_count(&self) -> usize {
        self.0.listeners.borrow().len()
    }

    /// The window closed.
    pub fn destroy(&self) {
        if self.0.destroyed.replace(true) {
            return;
        }
        let listeners: Vec<Rc<dyn Fn()>> = self
            .0
            .listeners
            .borrow_mut()
            .drain(..)
            .map(|(_, l)| l)
            .collect();
        for listener in listeners {
            listener();
        }
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use core::prelude::v1::test;
    use serde_json::json;

    #[test]
    fn typed_sender_delivers_validated_frames_directly_and_stops_after_destroy() {
        let delivered = Rc::new(RefCell::new(Vec::new()));
        let sink = delivered.clone();
        let sender = Sender::new_typed(7, Rc::new(move |frame| sink.borrow_mut().push(frame)));
        sender.send_validated_frame(
            json!({ "type": "resync-required", "subscriptionId": "sub-1", "streamId": "s-1", "revision": 3 }),
            |_| SessionFrame::ResyncRequired {
                subscription_id: "sub-1".into(),
                stream_id: "s-1".into(),
                revision: 3,
            },
        );
        assert_eq!(
            *delivered.borrow(),
            [SessionFrame::ResyncRequired {
                subscription_id: "sub-1".into(),
                stream_id: "s-1".into(),
                revision: 3,
            }]
        );
        sender.destroy();
        sender.send_validated_frame(json!({}), |_| SessionFrame::ResyncRequired {
            subscription_id: "sub-2".into(),
            stream_id: "s-1".into(),
            revision: 4,
        });
        assert_eq!(delivered.borrow().len(), 1);
    }
}
