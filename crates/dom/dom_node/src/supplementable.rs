// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/platform/supplementable.h
//! A host retains one owner per installed supplement. The concrete Rust
//! type is the key, in place of Blink's per-class kSupplementName. Only the
//! host's small list is heterogeneous. Callers always receive the original Rc.
use std::{
    any::{Any, TypeId},
    cell::RefCell,
    marker::PhantomData,
    rc::Rc,
};

pub(crate) trait Supplement<Host>: Any {}

pub(crate) struct Supplementable<Host> {
    store: SupplementStore,
    host: PhantomData<fn(&Host)>,
}

impl<Host> Default for Supplementable<Host> {
    fn default() -> Self {
        Self {
            store: SupplementStore(RefCell::new(Entries::Inline(None))),
            host: PhantomData,
        }
    }
}

impl<Host> Clone for Supplementable<Host> {
    fn clone(&self) -> Self {
        // Snapshots share the owners but invalidate entries independently.
        Self {
            store: self.store.clone(),
            host: PhantomData,
        }
    }
}

impl<Host> Supplementable<Host> {
    pub(crate) fn Get<T: Supplement<Host>>(&self) -> Option<Rc<T>> {
        self.store.Get(TypeId::of::<T>())?.downcast().ok()
    }

    pub(crate) fn Provide<T: Supplement<Host>>(&self, value: Rc<T>) {
        self.store.Provide(value);
    }

    pub(crate) fn Ensure<T: Supplement<Host> + Default>(&self) -> Rc<T> {
        if let Some(value) = self.Get() {
            return value;
        }
        let value = Rc::new(T::default());
        self.Provide(value.clone());
        value
    }

    pub(crate) fn Remove<T: Supplement<Host>>(&self) {
        self.store.Remove(TypeId::of::<T>());
    }
}

// Keep borrowing, lookup and list growth shared across all hosts and types.
#[derive(Clone)]
struct SupplementStore(RefCell<Entries>);

#[derive(Clone)]
enum Entries {
    // Most nodes have no supplements or just one, e.g. an image loader.
    Inline(Option<Rc<dyn Any>>),
    List(Vec<Rc<dyn Any>>),
}

impl Entries {
    fn AsSlice(&self) -> &[Rc<dyn Any>] {
        match self {
            Self::Inline(entry) => entry.as_slice(),
            Self::List(entries) => entries,
        }
    }

    fn IndexOf(&self, key: TypeId) -> Option<usize> {
        self.AsSlice()
            .iter()
            .position(|entry| entry.as_ref().type_id() == key)
    }
}

impl SupplementStore {
    fn Get(&self, key: TypeId) -> Option<Rc<dyn Any>> {
        let entries = self.0.borrow();
        let index = entries.IndexOf(key)?;
        Some(entries.AsSlice()[index].clone())
    }

    fn Provide(&self, value: Rc<dyn Any>) {
        let mut entries = self.0.borrow_mut();
        assert!(
            entries.IndexOf(value.as_ref().type_id()).is_none(),
            "duplicate supplement"
        );
        match &mut *entries {
            Entries::Inline(slot) => match slot.take() {
                None => *slot = Some(value),
                Some(first) => *entries = Entries::List(vec![first, value]),
            },
            Entries::List(list) => list.push(value),
        }
    }

    fn Remove(&self, key: TypeId) {
        let mut entries = self.0.borrow_mut();
        let Some(index) = entries.IndexOf(key) else {
            return;
        };
        let removed = match &mut *entries {
            Entries::Inline(slot) => slot.take(),
            // Reuse the allocation when the next attribute read repopulates the cache.
            Entries::List(list) => Some(list.swap_remove(index)),
        };
        // A supplement's destructor may consult its host.
        drop(entries);
        drop(removed);
    }
}
