//! Resource-scoped write ordering (`cloudWriteQueue`): ancestors conflict,
//! siblings do not. Waiting operations keep their order on overlapping paths.
use crate::application::workspace::contracts::{RelativePath, Result};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Mutations {
    state: Mutex<State>,
    changed: Condvar,
}
#[derive(Default)]
struct State {
    next: u64,
    queue: Vec<(u64, Vec<RelativePath>)>,
}
pub(super) struct Lease<'a> {
    owner: &'a Mutations,
    id: u64,
}
fn overlaps(a: &[RelativePath], b: &[RelativePath]) -> bool {
    a.iter().any(|a| {
        b.iter()
            .any(|b| a.as_path().starts_with(b.as_path()) || b.as_path().starts_with(a.as_path()))
    })
}
impl Mutations {
    pub fn acquire(
        &self,
        paths: &[&RelativePath],
        mut authorized: impl FnMut() -> Result<()>,
    ) -> Result<Lease<'_>> {
        authorized()?;
        let paths = paths.iter().map(|p| (*p).clone()).collect::<Vec<_>>();
        let mut state = self.state.lock().unwrap();
        state.next += 1;
        let id = state.next;
        state.queue.push((id, paths.clone()));
        loop {
            if let Err(error) = authorized() {
                state.queue.retain(|(ticket, _)| *ticket != id);
                self.changed.notify_all();
                return Err(error);
            }
            if !state
                .queue
                .iter()
                .take_while(|(ticket, _)| *ticket != id)
                .any(|(_, earlier)| overlaps(earlier, &paths))
            {
                return Ok(Lease { owner: self, id });
            }
            // Authority can be revoked without a write completing.
            state = self
                .changed
                .wait_timeout(state, Duration::from_millis(50))
                .unwrap()
                .0;
        }
    }
}
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        self.owner
            .state
            .lock()
            .unwrap()
            .queue
            .retain(|(id, _)| *id != self.id);
        self.owner.changed.notify_all();
    }
}

#[cfg(test)]
#[path = "../../../../tests/regression/cloud/unit/po_client/cloud_access/workbench/mutations.rs"]
mod unit_tests;
