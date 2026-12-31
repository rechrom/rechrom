// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! replace_node_with_span_command.cc:47-100. The elementary undo command swaps
//! native node identity while moving the original children and attributes.
use super::{
    editing_document::EditingDocument,
    paragraph_editing_context::{EditResult, EditingAborted},
    simple_edit_commands::SimpleEditCommand,
};
use std::{cell::RefCell, rc::Rc};
pub struct ReplaceNodeWithSpanCommand {
    dom: Rc<EditingDocument>,
    element: u64,
    span: RefCell<Option<u64>>,
}
impl ReplaceNodeWithSpanCommand {
    pub fn new(dom: Rc<EditingDocument>, element: u64) -> Self {
        Self {
            dom,
            element,
            span: RefCell::new(None),
        }
    }
    pub fn SpanElement(&self) -> Option<u64> {
        *self.span.borrow()
    }
    fn Swap(&self, new: &u64, old: &u64) -> EditResult {
        let parent = self.dom.Parent(old).ok_or(EditingAborted)?;
        if !self.dom.InsertBefore(&parent, new, Some(old)) {
            return Err(EditingAborted);
        }
        for child in self.dom.Children(old) {
            if !self.dom.AppendChild(new, &child) {
                return Err(EditingAborted);
            }
        }
        for (name, _) in self.dom.Attributes(new) {
            self.dom.SetAttribute(new, &name, None);
        }
        // Source snapshots attributes before synchronous attribute callbacks.
        let attributes = self.dom.Attributes(old);
        for (name, value) in attributes {
            self.dom.SetAttribute(new, &name, Some(&value));
        }
        self.dom.Remove(old).then_some(()).ok_or(EditingAborted)
    }
}
impl SimpleEditCommand for ReplaceNodeWithSpanCommand {
    fn DoApply(&self) -> EditResult {
        if !self.dom.IsConnected(&self.element) {
            return Ok(());
        }
        if self.span.borrow().is_none() {
            *self.span.borrow_mut() = Some(self.dom.CreateSpan());
        }
        let span = self.span.borrow().unwrap();
        self.Swap(&span, &self.element)
    }
    fn DoUnapply(&self) {
        let span = *self.span.borrow();
        if let Some(span) = span.filter(|n| self.dom.IsConnected(n)) {
            let _ = self.Swap(&self.element, &span);
        }
    }
}
