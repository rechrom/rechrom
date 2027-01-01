// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/platform/supplementable.h
//! A host retains one owner per installed supplement. The concrete Rust
//! type is the key, in place of Blink's per-class kSupplementName. Only the
//! host's small list is heterogeneous. Callers always receive the original Rc.
use std::{any::Any, cell::RefCell, marker::PhantomData, rc::Rc};

pub(crate) trait Supplement<Host>: Any {}

pub(crate) struct Supplementable<Host> {
    // The common case has no supplements. No allocation until first use.
    entries: RefCell<Vec<Rc<dyn Any>>>,
    host: PhantomData<fn(&Host)>,
}

impl<Host> Default for Supplementable<Host> {
    fn default() -> Self {
        Self { entries: Default::default(), host: PhantomData }
    }
}

impl<Host> Clone for Supplementable<Host> {
    fn clone(&self) -> Self {
        // Preserve the arena node's existing Rc owners but give the copy
        // independent membership (in particular, attribute invalidation).
        Self { entries: self.entries.clone(), host: PhantomData }
    }
}

impl<Host> Supplementable<Host> {
    pub(crate) fn Get<T: Supplement<Host>>(&self) -> Option<Rc<T>> {
        let entries = self.entries.borrow();
        let value = entries.iter().find(|item| item.is::<T>())?;
        value.clone().downcast().ok()
    }

    pub(crate) fn Provide<T: Supplement<Host>>(&self, value: Rc<T>) {
        let mut entries = self.entries.borrow_mut();
        assert!(!entries.iter().any(|item| item.is::<T>()), "duplicate supplement");
        entries.push(value);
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
        let mut entries = self.entries.borrow_mut();
        if let Some(index) = entries.iter().position(|item| item.is::<T>()) {
            let removed = entries.swap_remove(index);
            drop(entries);
            drop(removed);
        }
    }
}
