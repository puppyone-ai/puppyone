//! View-scoped transient widget UI state keyed by [`BlockId`] (`TA-14`).
use super::identity::BlockId;
use std::{
    any::{Any, TypeId},
    collections::{HashMap, HashSet},
};

/// View-scoped transient UI state indexed by [`BlockId`], automatically evicted
/// when blocks leave the document (`TA-14`).
#[derive(Default)]
pub struct WidgetStateStore {
    states: HashMap<(u64, TypeId), Box<dyn Any>>,
}

impl WidgetStateStore {
    pub fn get<T: 'static>(&self, id: BlockId) -> Option<&T> {
        self.states
            .get(&(id.raw(), TypeId::of::<T>()))
            .and_then(|v| v.downcast_ref::<T>())
    }

    pub fn get_mut<T: 'static>(&mut self, id: BlockId) -> Option<&mut T> {
        self.states
            .get_mut(&(id.raw(), TypeId::of::<T>()))
            .and_then(|v| v.downcast_mut::<T>())
    }

    pub fn get_or_default<T: Default + 'static>(&mut self, id: BlockId) -> &mut T {
        self.states
            .entry((id.raw(), TypeId::of::<T>()))
            .or_insert_with(|| Box::new(T::default()))
            .downcast_mut::<T>()
            .expect("WidgetStateStore type key matches value")
    }

    pub fn insert<T: 'static>(&mut self, id: BlockId, value: T) {
        self.states
            .insert((id.raw(), TypeId::of::<T>()), Box::new(value));
    }

    pub fn retain_live(&mut self, live: &HashSet<BlockId>) {
        let live_raw: HashSet<u64> = live.iter().map(BlockId::raw).collect();
        self.states.retain(|(raw, _), _| live_raw.contains(raw));
    }

    pub fn remove_ids(&mut self, dead: &[BlockId]) {
        if !dead.is_empty() {
            self.states
                .retain(|(raw, _), _| !dead.iter().any(|id| id.raw() == *raw));
        }
    }

    pub fn len(&self) -> usize {
        self.states.len()
    }

    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }
}

