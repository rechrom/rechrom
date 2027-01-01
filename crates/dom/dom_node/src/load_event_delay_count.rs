//! Document's canonical load-event delay count and source RAII lease.
//! Chromium increment_load_event_delay_count.h:20-54; document.cc:8856-8882.
use crate::persistent_document::{DOMNodeType, PersistentDocument};
use std::{cell::Cell, rc::Rc};
#[derive(Default)]
pub struct LoadEventDelayCounter {
    count: Cell<u32>,
}
impl LoadEventDelayCounter {
    pub fn Count(&self) -> u32 {
        self.count.get()
    }
    pub fn Increment(&self) {
        self.count.set(
            self.Count()
                .checked_add(1)
                .expect("Document load delay count"),
        );
    }
    pub fn Decrement(&self) -> bool {
        assert_ne!(self.Count(), 0, "balanced Document load delay");
        self.count.set(self.Count() - 1);
        self.Count() == 0
    }
    pub fn Acquire(self: &Rc<Self>) -> LoadEventDelayLease {
        self.Increment();
        LoadEventDelayLease {
            counter: self.clone(),
        }
    }
}
pub struct LoadEventDelayLease {
    counter: Rc<LoadEventDelayCounter>,
}
impl Drop for LoadEventDelayLease {
    fn drop(&mut self) {
        self.counter.Decrement();
    }
}

impl crate::supplementable::Supplement<crate::document_metadata::DocumentMetadata>
    for LoadEventDelayCounter
{
}

impl PersistentDocument {
    /// Document.h:1659,3066; Document.cc:8856-8882. Each native Document node
    /// owns an initially-zero counter, including secondary documents in arena.
    pub fn LoadEventDelayCount(&self) -> u32 {
        self.LoadEventDelayCountForDocument(self.RootHandle())
    }
    pub fn LoadEventDelayCounterForDocument(
        &self,
        document: crate::Node,
    ) -> Rc<LoadEventDelayCounter> {
        let index = self
            .FindNodeById(document.Id())
            .expect("load delay document");
        assert_eq!(self.NodeHandle(index), document);
        assert_eq!(self.Node(index).Type(), DOMNodeType::kDocument);
        self.document_metadata
            .get(&document.Id())
            .expect("Document metadata")
            .supplements
            .Ensure()
    }
    pub fn LoadEventDelayCountForDocument(&self, document: crate::Node) -> u32 {
        if document.ArenaId() != self.ArenaId() {
            return 0;
        }
        self.document_metadata
            .get(&document.Id())
            .and_then(|metadata| metadata.supplements.Get::<LoadEventDelayCounter>())
            .map_or(0, |count| count.Count())
    }
    pub fn IncrementLoadEventDelayCountForDocument(&self, document: crate::Node) {
        self.LoadEventDelayCounterForDocument(document).Increment();
    }
    pub fn DecrementLoadEventDelayCountForDocument(&self, document: crate::Node) -> bool {
        self.LoadEventDelayCounterForDocument(document).Decrement()
    }
}
