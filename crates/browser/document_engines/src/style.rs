//! A borrow-checked style instance bound to one DOM.
use ::style::{media_queries::FrameMediaFacts, mutation::StyleMutation, queries::IStyleEngine};
use document::engine::IDocumentEngine;
use dom::DOM;
use std::{cell::RefCell, rc::Rc};

/// Provide a new instance bound to the requested DOM on every replacement.
/// A RefCell around any IStyleEngine already implements this adapter.
pub trait PageStyle {
    fn for_document(&self, owner: &DOM) -> Rc<dyn PageStyle>;
    fn style(&self) -> &RefCell<dyn IStyleEngine>;
}

impl<T: IStyleEngine> PageStyle for RefCell<T> {
    fn for_document(&self, owner: &DOM) -> Rc<dyn PageStyle> {
        Rc::new(RefCell::new(self.borrow().for_document(owner)))
    }
    fn style(&self) -> &RefCell<dyn IStyleEngine> {
        self
    }
}

impl dyn PageStyle {
    pub fn MediaChanged(
        &self,
        document: &Rc<dyn IDocumentEngine>,
        facts: &FrameMediaFacts,
    ) -> foundation::LifecycleInvalidation {
        self.style().borrow_mut().Apply(
            &mut document.borrow_mut(),
            StyleMutation::FrameMediaChanged(facts),
        )
    }
    pub(crate) fn Detach(&self, document: &Rc<dyn IDocumentEngine>) {
        let _ = self
            .style()
            .borrow_mut()
            .Apply(&mut document.borrow_mut(), StyleMutation::Detach);
    }
}
