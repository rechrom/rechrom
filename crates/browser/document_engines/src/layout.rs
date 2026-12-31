//! A resident layout tree. Each new document gets an independent instance.
use ::layout::{lifecycle::ILayoutEngine, mutation::LayoutMutation};
use dom::DOM;
use memory_allocator::MemoryAllocator;
use std::{cell::RefCell, rc::Rc};

/// The returned layout tree must be independent of the current one.
/// A RefCell around any ILayoutEngine already implements this adapter.
pub trait PageLayout {
    fn for_document(&self, allocator: MemoryAllocator) -> Rc<dyn PageLayout>;
    fn layout(&self) -> &RefCell<dyn ILayoutEngine>;
}

impl<T: ILayoutEngine> PageLayout for RefCell<T> {
    fn for_document(&self, allocator: MemoryAllocator) -> Rc<dyn PageLayout> {
        Rc::new(RefCell::new(self.borrow().for_document(allocator)))
    }
    fn layout(&self) -> &RefCell<dyn ILayoutEngine> {
        self
    }
}

impl dyn PageLayout {
    pub fn Apply(
        &self,
        owner: &DOM,
        mutation: LayoutMutation<'_>,
    ) -> foundation::LifecycleInvalidation {
        self.layout()
            .borrow_mut()
            .Apply(owner.GetDocument(), mutation)
    }
    pub(crate) fn Detach(&self, owner: &DOM) {
        dom::DOMLayoutMutations::DetachLayoutTreeFromEngine(
            owner,
            &mut *self.layout().borrow_mut(),
        );
    }
}
