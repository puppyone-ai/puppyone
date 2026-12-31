//! Resolve an already identified local binding against one live ADB inventory.
//! Discovery and pairing must establish the binding first. A name, serial,
//! network address or position in the list cannot be passed as a binding.
//! The local bridge handles discovery and user-initiated ADB sessions.
use std::num::NonZeroU64;
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Link {
    Usb,
    Wifi,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Ready,
    Unauthorized,
    Offline,
}

/// A local observation. Unidentified devices still participate in collision checks.
#[derive(Clone, Copy, Debug)]
pub struct Transport {
    pub binding: Option<Uuid>,
    pub id: NonZeroU64,
    pub link: Link,
    pub state: State,
}

pub struct Inventory<'a> {
    /// Rotate on ADB restart or loss of continuity of the device monitor.
    pub epoch: Uuid,
    pub transports: &'a [Transport],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unavailable {
    Unbound,
    Unauthorized,
    Offline,
    Ambiguous,
    Stale,
}

/// Do not persist a selection. A transport ID is only meaningful under its
/// original ADB server, binding and link.
#[derive(Debug, Eq, PartialEq)]
pub struct Selection {
    epoch: Uuid,
    binding: Uuid,
    link: Link,
    id: NonZeroU64,
}

impl Inventory<'_> {
    /// Only new sessions can choose between links. Never break a tie by
    /// enumeration order, even for two endpoints claiming the same binding.
    pub fn select(&self, binding: Uuid) -> Result<Selection, Unavailable> {
        if binding.is_nil() {
            return Err(Unavailable::Unbound);
        }
        if self.epoch.is_nil() {
            return Err(Unavailable::Stale);
        }
        let mut missing = Unavailable::Offline;
        for link in [Link::Usb, Link::Wifi] {
            let mut selected = None;
            for t in self
                .transports
                .iter()
                .filter(|t| t.binding == Some(binding) && t.link == link)
            {
                match t.state {
                    State::Offline => continue,
                    State::Unauthorized => missing = Unavailable::Unauthorized,
                    State::Ready => {
                        if selected.replace(t.id).is_some() {
                            return Err(Unavailable::Ambiguous);
                        }
                    }
                }
            }
            if let Some(id) = selected {
                let target = Selection {
                    epoch: self.epoch,
                    binding,
                    link,
                    id,
                };
                target.validate(self)?;
                return Ok(target);
            }
        }
        Err(missing)
    }
}

impl Selection {
    /// Check the exact transport immediately before use. Replugging, loss of
    /// authorization and replacement must not redirect input to another link.
    pub fn validate(&self, now: &Inventory<'_>) -> Result<NonZeroU64, Unavailable> {
        if self.epoch != now.epoch {
            return Err(Unavailable::Stale);
        }
        let mut matches = now.transports.iter().filter(|t| t.id == self.id);
        let current = matches.next().ok_or(Unavailable::Stale)?;
        if matches.next().is_some() {
            return Err(Unavailable::Ambiguous);
        }
        if current.binding != Some(self.binding) || current.link != self.link {
            return Err(Unavailable::Stale);
        }
        match current.state {
            State::Ready => Ok(self.id),
            State::Unauthorized => Err(Unavailable::Unauthorized),
            State::Offline => Err(Unavailable::Offline),
        }
    }
}

#[cfg(test)]
#[path = "../../../../../../tests/regression/platform/unit/po_platform/adb.rs"]
mod unit_tests;

mod bridge;
mod session;
pub use bridge::{Bridge, Device, Discovery, Error};
pub use session::{Gesture, Session};
