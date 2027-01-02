//! TreeScope::elements_by_id_ (core/dom/tree_scope.cc:121-160).
//! Each Document or ShadowRoot owns its entries. The first match and the
//! ordered list are filled independently, as in core/dom/tree_ordered_map.cc.
use super::{MemoryAllocator, PersistentDocument};
use std::cell::{Cell, OnceCell};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct TreeOrderedMap {
    entries: HashMap<String, MapEntry>,
}

// tree_ordered_map.h:105-116. The arena owns the nodes. Only a request for
// all matches needs to allocate an ordered list.
struct MapEntry {
    element: Cell<Option<usize>>,
    count: usize,
    ordered_list: OnceCell<Vec<usize, MemoryAllocator>>,
}

impl TreeOrderedMap {
    pub(super) fn IsEmpty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(super) fn Contains(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    pub(super) fn ContainsMultiple(&self, id: &str) -> bool {
        self.entries.get(id).is_some_and(|entry| entry.count > 1)
    }

    // TreeOrderedMap::Add / Remove (tree_ordered_map.cc:76-113).
    pub(super) fn Add(&mut self, id: &str, element: usize) {
        if let Some(entry) = self.entries.get_mut(id) {
            entry.element.set(None);
            entry.count += 1;
            entry.ordered_list.take();
        } else {
            self.entries.insert(
                id.to_owned(),
                MapEntry {
                    element: Cell::new(Some(element)),
                    count: 1,
                    ordered_list: OnceCell::new(),
                },
            );
        }
    }

    pub(super) fn Remove(&mut self, id: &str, element: usize) {
        let Some(entry) = self.entries.get_mut(id) else {
            return;
        };
        if entry.count == 1 {
            self.entries.remove(id);
            return;
        }
        if entry.element.get() == Some(element) {
            let next = entry.ordered_list.get().and_then(|list| list.get(1));
            entry.element.set(next.copied());
        }
        entry.count -= 1;
        entry.ordered_list.take();
    }

    // TreeOrderedMap::Get<KeyMatchesId> (tree_ordered_map.cc:115-152).
    pub(super) fn GetElementById(
        &self,
        document: &PersistentDocument,
        scope: usize,
        id: &str,
    ) -> Option<usize> {
        let entry = self.entries.get(id)?;
        if let Some(element) = entry.element.get() {
            return Some(element);
        }
        let mut current = scope;
        while let Some(node) = document.NextNodeWithin(current, Some(scope), false) {
            if document.Node(node).GetIdAttribute() == Some(id) {
                entry.element.set(Some(node));
                return Some(node);
            }
            current = node;
        }
        None
    }

    // TreeOrderedMap::GetAllElementsById (tree_ordered_map.cc:154-186).
    pub(super) fn GetAllElementsById(
        &self,
        document: &PersistentDocument,
        scope: usize,
        id: &str,
    ) -> &[usize] {
        let Some(entry) = self.entries.get(id) else {
            return &[];
        };
        entry.ordered_list.get_or_init(|| {
            let mut list = Vec::with_capacity_in(entry.count, document.arena.allocator().clone());
            let mut current = entry
                .element
                .get()
                .or_else(|| document.FirstElementChild(scope));
            while let Some(node) = current {
                if document.Node(node).GetIdAttribute() == Some(id) {
                    list.push(node);
                    if list.len() == entry.count {
                        break;
                    }
                }
                current = document.NextNodeWithin(node, Some(scope), false);
            }
            entry.element.set(list.first().copied());
            list
        })
    }
}
