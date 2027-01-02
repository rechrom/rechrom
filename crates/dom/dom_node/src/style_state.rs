//! Document-owned style state. Mutation producers record changes here; the
//! style resolver consumes them only after a successful update.
#![allow(non_snake_case)]
use memory_allocator::MemoryAllocator;
use std::collections::{HashMap, HashSet};

/// A deduplicated node work list that keeps first-insertion order.
///
/// Style recalculation is already parent-first. Keeping that order lets the
/// Layout boundary apply ordinary `SetStyle` work without rebuilding DOM depth
/// for every changed node. Removal leaves a tombstone so the common consume
/// path stays O(1); a later insertion compacts only after tombstones dominate.
#[derive(Clone)]
pub(crate) struct OrderedNodeSet {
    entries: Vec<Option<u64>, MemoryAllocator>,
    positions: HashMap<u64, usize, std::hash::RandomState, MemoryAllocator>,
}

impl Default for OrderedNodeSet {
    fn default() -> Self {
        Self::new_in(Default::default())
    }
}

impl OrderedNodeSet {
    fn new_in(owner: MemoryAllocator) -> Self {
        Self {
            entries: Vec::new_in(owner.clone()),
            positions: HashMap::new_in(owner),
        }
    }

    pub fn insert(&mut self, node: u64) -> bool {
        if self.positions.contains_key(&node) {
            return false;
        }
        if self.entries.len() > self.positions.len().saturating_mul(2).saturating_add(32) {
            self.compact();
        }
        let position = self.entries.len();
        self.entries.push(Some(node));
        self.positions.insert(node, position);
        true
    }

    pub fn remove(&mut self, node: &u64) -> bool {
        let Some(position) = self.positions.remove(node) else {
            return false;
        };
        self.entries[position] = None;
        true
    }

    pub fn contains(&self, node: &u64) -> bool {
        self.positions.contains_key(node)
    }

    pub fn iter(&self) -> impl Iterator<Item = &u64> {
        self.entries.iter().filter_map(Option::as_ref)
    }

    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.positions.clear();
    }

    fn compact(&mut self) {
        self.entries.retain(Option::is_some);
        self.positions.clear();
        for (position, node) in self.entries.iter().enumerate() {
            self.positions
                .insert(node.expect("retained node"), position);
        }
    }
}

type UpdateSet<T> = HashSet<T, std::hash::RandomState, MemoryAllocator>;
mod updates;
pub use style_contracts::style_state::*;
pub(crate) use updates::{LayoutUpdates, PaintUpdates};
